use crate::config::StorePaths;
use crate::ipc_types::{RpcRequest, RpcResponse};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_IPC_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const IPC_TRANSPORT_UNIX: &str = "unix_socket";
pub const IPC_TRANSPORT_UNIX_REDIRECT: &str = "unix_socket_redirect";
pub const IPC_TRANSPORT_WINDOWS_PIPE: &str = "windows_named_pipe";

/// Pure cross-platform helper formatting the owner-only Windows Named Pipe path.
pub fn windows_pipe_name_for_sid(sid: &str) -> String {
    format!(r"\\.\pipe\sync-safe-vault-{sid}")
}

/// Pure cross-platform helper producing an explicit owner-only SDDL DACL.
/// Grants Generic All (`GA`) solely to the supplied user SID and denies all other accounts.
pub fn build_owner_only_sddl(sid: &str) -> String {
    format!("D:(A;;GA;;;{sid})")
}

/// Reports the active IPC transport identifier for diagnostics and doctor output.
pub fn active_ipc_transport(paths: &StorePaths) -> &'static str {
    #[cfg(windows)]
    {
        let _ = paths;
        IPC_TRANSPORT_WINDOWS_PIPE
    }
    #[cfg(unix)]
    {
        let resolved = paths.resolve_ipc_sock();
        if resolved != paths.ipc_sock {
            IPC_TRANSPORT_UNIX_REDIRECT
        } else {
            IPC_TRANSPORT_UNIX
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = paths;
        IPC_TRANSPORT_UNIX
    }
}

/// Reads a single 4-byte big-endian length-prefixed JSON-RPC frame.
/// Returns `Ok(None)` on clean EOF before the header.
pub async fn read_frame_async<R: AsyncRead + Unpin>(
    stream: &mut R,
) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match stream.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let frame_len = u32::from_be_bytes(len_buf) as usize;
    if frame_len == 0 || frame_len > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid IPC frame length: {frame_len}"),
        ));
    }
    let mut payload = vec![0u8; frame_len];
    stream.read_exact(&mut payload).await?;
    Ok(Some(payload))
}

/// Writes a single 4-byte big-endian length-prefixed NDJSON JSON-RPC response frame.
pub async fn write_frame_async<W: AsyncWrite + Unpin>(
    stream: &mut W,
    resp: &RpcResponse,
) -> io::Result<()> {
    let mut encoded = serde_json::to_vec(resp)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    encoded.push(b'\n');
    let len = (encoded.len() as u32).to_be_bytes();
    stream.write_all(&len).await?;
    stream.write_all(&encoded).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use tokio::net::{UnixListener, UnixStream};

    pub type IpcStream = UnixStream;

    pub struct IpcListener {
        inner: UnixListener,
        sock_path: PathBuf,
        paths: StorePaths,
    }

    impl IpcListener {
        pub fn bind(paths: &StorePaths) -> io::Result<Self> {
            paths
                .ensure_dirs()
                .map_err(|e| io::Error::other(e.to_string()))?;
            let sock_path = paths.resolve_ipc_sock();
            if sock_path.exists() {
                let _ = std::fs::remove_file(&sock_path);
            }
            let inner = UnixListener::bind(&sock_path)?;
            set_socket_owner_only(&sock_path);
            paths
                .record_ipc_sock(&sock_path)
                .map_err(|e| io::Error::other(e.to_string()))?;
            Ok(Self {
                inner,
                sock_path,
                paths: paths.clone(),
            })
        }

        pub fn endpoint_display(&self) -> String {
            self.sock_path.display().to_string()
        }

        pub fn record_display(&self) -> String {
            self.paths.ipc_sock_record.display().to_string()
        }

        pub async fn accept(&self) -> io::Result<IpcStream> {
            let (stream, _) = self.inner.accept().await?;
            Ok(stream)
        }

        pub fn cleanup(&self) {
            let _ = std::fs::remove_file(&self.sock_path);
            self.paths.clear_ipc_sock_record(&self.sock_path);
        }
    }

    fn set_socket_owner_only(path: &Path) {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }

    pub fn send_rpc_request(
        paths: &StorePaths,
        method: &str,
        params: serde_json::Value,
    ) -> Option<io::Result<RpcResponse>> {
        let sock = paths.discover_ipc_sock();
        if !sock.exists() {
            return None;
        }
        let mut stream = StdUnixStream::connect(&sock).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        send_over_rw(&mut stream, method, params)
    }

    fn send_over_rw<S: Read + Write>(
        stream: &mut S,
        method: &str,
        params: serde_json::Value,
    ) -> Option<io::Result<RpcResponse>> {
        let req = RpcRequest {
            jsonrpc: "2.0".to_string(),
            id: serde_json::json!(1),
            method: method.to_string(),
            params,
        };
        let mut body = serde_json::to_vec(&req).ok()?;
        body.push(b'\n');
        let len = (body.len() as u32).to_be_bytes();
        if stream.write_all(&len).is_err()
            || stream.write_all(&body).is_err()
            || stream.flush().is_err()
        {
            return None;
        }
        let mut rlen = [0u8; 4];
        if stream.read_exact(&mut rlen).is_err() {
            return None;
        }
        let flen = u32::from_be_bytes(rlen) as usize;
        if flen == 0 || flen > MAX_IPC_FRAME_BYTES {
            return Some(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid IPC response length: {flen}"),
            )));
        }
        let mut buf = vec![0u8; flen];
        if let Err(e) = stream.read_exact(&mut buf) {
            return Some(Err(e));
        }
        Some(
            serde_json::from_slice(&buf)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        )
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::io::{Read, Write};
    use std::ptr;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, FALSE, HANDLE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub type IpcStream = NamedPipeServer;

    pub fn current_user_sid_string() -> io::Result<String> {
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == FALSE {
                return Err(io::Error::last_os_error());
            }
            let mut needed: u32 = 0;
            GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
            if needed == 0 {
                CloseHandle(token);
                return Err(io::Error::last_os_error());
            }
            let mut buf = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr() as *mut c_void,
                needed,
                &mut needed,
            ) == FALSE
            {
                let err = io::Error::last_os_error();
                CloseHandle(token);
                return Err(err);
            }
            CloseHandle(token);

            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut str_sid: *mut u16 = ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut str_sid) == FALSE {
                return Err(io::Error::last_os_error());
            }
            let mut len = 0usize;
            while *str_sid.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(str_sid, len);
            let sid = String::from_utf16_lossy(slice);
            LocalFree(str_sid as *mut c_void);
            Ok(sid)
        }
    }

    pub fn current_windows_pipe_name() -> io::Result<String> {
        let sid = current_user_sid_string()?;
        Ok(windows_pipe_name_for_sid(&sid))
    }

    fn create_owner_only_pipe_instance(
        pipe_name: &str,
        sddl: &str,
        first: bool,
    ) -> io::Result<NamedPipeServer> {
        let sddl_wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut sd: *mut c_void = ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            ) == FALSE
            {
                return Err(io::Error::last_os_error());
            }
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: FALSE,
            };
            let res = ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(
                    pipe_name,
                    (&mut sa as *mut SECURITY_ATTRIBUTES).cast::<c_void>(),
                );
            LocalFree(sd);
            res
        }
    }

    pub struct IpcListener {
        pipe_name: String,
        sddl: String,
        next_server: tokio::sync::Mutex<Option<NamedPipeServer>>,
    }

    impl IpcListener {
        pub fn bind(paths: &StorePaths) -> io::Result<Self> {
            paths
                .ensure_dirs()
                .map_err(|e| io::Error::other(e.to_string()))?;
            let sid = current_user_sid_string()?;
            let pipe_name = windows_pipe_name_for_sid(&sid);
            let sddl = build_owner_only_sddl(&sid);
            let server = create_owner_only_pipe_instance(&pipe_name, &sddl, true)?;
            Ok(Self {
                pipe_name,
                sddl,
                next_server: tokio::sync::Mutex::new(Some(server)),
            })
        }

        pub fn endpoint_display(&self) -> String {
            self.pipe_name.clone()
        }

        pub fn record_display(&self) -> String {
            "windows_named_pipe".to_string()
        }

        pub async fn accept(&self) -> io::Result<IpcStream> {
            let server = {
                let mut guard = self.next_server.lock().await;
                match guard.take() {
                    Some(s) => s,
                    None => create_owner_only_pipe_instance(&self.pipe_name, &self.sddl, false)?,
                }
            };
            server.connect().await?;
            let next = create_owner_only_pipe_instance(&self.pipe_name, &self.sddl, false)?;
            *self.next_server.lock().await = Some(next);
            Ok(server)
        }

        pub fn cleanup(&self) {}
    }

    pub fn send_rpc_request(
        _paths: &StorePaths,
        method: &str,
        params: serde_json::Value,
    ) -> Option<io::Result<RpcResponse>> {
        let pipe_name = current_windows_pipe_name().ok()?;
        let mut stream = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pipe_name)
            .ok()?;
        let req = RpcRequest {
            jsonrpc: "2.0".to_string(),
            id: serde_json::json!(1),
            method: method.to_string(),
            params,
        };
        let mut body = serde_json::to_vec(&req).ok()?;
        body.push(b'\n');
        let len = (body.len() as u32).to_be_bytes();
        if stream.write_all(&len).is_err()
            || stream.write_all(&body).is_err()
            || stream.flush().is_err()
        {
            return None;
        }
        let mut rlen = [0u8; 4];
        if stream.read_exact(&mut rlen).is_err() {
            return None;
        }
        let flen = u32::from_be_bytes(rlen) as usize;
        if flen == 0 || flen > MAX_IPC_FRAME_BYTES {
            return Some(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid IPC response length: {flen}"),
            )));
        }
        let mut buf = vec![0u8; flen];
        if let Err(e) = stream.read_exact(&mut buf) {
            return Some(Err(e));
        }
        Some(
            serde_json::from_slice(&buf)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        )
    }
}

pub use platform::{send_rpc_request, IpcListener, IpcStream};

#[cfg(windows)]
pub use platform::{current_user_sid_string, current_windows_pipe_name};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pipe_name_and_sddl_are_owner_only() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert_eq!(
            windows_pipe_name_for_sid(sid),
            r"\\.\pipe\sync-safe-vault-S-1-5-21-3623811015-3361044348-30300820-1013"
        );
        let sddl = build_owner_only_sddl(sid);
        assert_eq!(
            sddl,
            "D:(A;;GA;;;S-1-5-21-3623811015-3361044348-30300820-1013)"
        );
        assert!(!sddl.contains("WD")); // No Everyone
        assert!(!sddl.contains("NU")); // No NETWORK
    }
}
