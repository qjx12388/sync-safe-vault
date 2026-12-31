use crate::config::{now_ns, now_sec};
use crate::db::{get_watched_root, list_watched_roots, update_root_health};
use crate::error::Result;
use crate::ipc_types::{WatchHealth, WatchedRoot};
use globset::{Glob, GlobSetBuilder};
use rusqlite::{params, Connection};
use std::path::Path;
#[cfg(not(windows))]
use std::process::Command;
use walkdir::WalkDir;

#[cfg(target_os = "macos")]
pub const MACOS_SF_DATALESS: u32 = 0x4000_0000;

/// Abstraction over OS process liveness and network state so tests can inject
/// deterministic Obsidian disconnect / offline scenarios without touching the network.
pub trait HealthProbeEnv: Send + Sync {
    fn is_process_running(&self, name: &str) -> bool;
    fn is_network_online(&self) -> bool;
    fn now_sec(&self) -> i64 {
        now_sec()
    }
}

/// Real local-only OS probe (makes zero outbound TCP/UDP/DNS connections).
#[derive(Debug, Default)]
pub struct SystemProbeEnv;

impl HealthProbeEnv for SystemProbeEnv {
    fn is_process_running(&self, name: &str) -> bool {
        #[cfg(unix)]
        {
            Command::new("pgrep")
                .args(["-if", name])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{CloseHandle, FALSE, INVALID_HANDLE_VALUE};
            use windows_sys::Win32::System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            };

            let needle = name.to_ascii_lowercase();
            unsafe {
                let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
                if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                    return false;
                }
                let mut entry: PROCESSENTRY32W = std::mem::zeroed();
                entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                let mut found = false;
                if Process32FirstW(snap, &mut entry) != FALSE {
                    loop {
                        let len = entry
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(entry.szExeFile.len());
                        let exe = String::from_utf16_lossy(&entry.szExeFile[..len])
                            .to_ascii_lowercase();
                        if exe.contains(&needle) {
                            found = true;
                            break;
                        }
                        if Process32NextW(snap, &mut entry) == FALSE {
                            break;
                        }
                    }
                }
                CloseHandle(snap);
                found
            }
        }
    }

    fn is_network_online(&self) -> bool {
        // Strictly local check via interface flags / routing state; ZERO outbound packets!
        #[cfg(target_os = "macos")]
        {
            let out = Command::new("ifconfig").arg("-u").output();
            if let Ok(o) = out {
                let text = String::from_utf8_lossy(&o.stdout);
                for block in text.split("\n") {
                    if block.contains("inet ")
                        && !block.contains("127.0.0.1")
                        && !block.contains("169.254.")
                    {
                        return true;
                    }
                }
                return false;
            }
            true
        }
        #[cfg(target_os = "linux")]
        {
            if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name == "lo" {
                        continue;
                    }
                    let oper = std::fs::read_to_string(entry.path().join("operstate"))
                        .unwrap_or_default();
                    if oper.trim() == "up" {
                        return true;
                    }
                }
                return false;
            }
            true
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
            use windows_sys::Win32::NetworkManagement::IpHelper::{
                GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
                GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
            };
            use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
            use windows_sys::Win32::Networking::WinSock::{
                AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
            };

            let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
            let mut buf_len: u32 = 16 * 1024;
            let mut buf = vec![0u8; buf_len as usize];
            unsafe {
                let mut rc = GetAdaptersAddresses(
                    AF_UNSPEC as u32,
                    flags,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                    &mut buf_len,
                );
                if rc == ERROR_BUFFER_OVERFLOW {
                    buf.resize(buf_len as usize, 0);
                    rc = GetAdaptersAddresses(
                        AF_UNSPEC as u32,
                        flags,
                        std::ptr::null_mut(),
                        buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                        &mut buf_len,
                    );
                }
                if rc != NO_ERROR {
                    return false;
                }
                let mut adapter = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
                while !adapter.is_null() {
                    let a = &*adapter;
                    if a.OperStatus == IfOperStatusUp && a.IfType != IF_TYPE_SOFTWARE_LOOPBACK {
                        let mut unicast = a.FirstUnicastAddress;
                        while !unicast.is_null() {
                            let sa = (*unicast).Address.lpSockaddr;
                            if !sa.is_null() {
                                let family = (*sa).sa_family;
                                if family == AF_INET {
                                    let sin = &*(sa as *const SOCKADDR_IN);
                                    let octets = sin.sin_addr.S_un.S_un_b;
                                    let is_loopback = octets.s_b1 == 127;
                                    let is_link_local = octets.s_b1 == 169 && octets.s_b2 == 254;
                                    if !is_loopback && !is_link_local {
                                        return true;
                                    }
                                } else if family == AF_INET6 {
                                    let sin6 = &*(sa as *const SOCKADDR_IN6);
                                    let bytes = sin6.sin6_addr.u.Byte;
                                    let is_loopback = bytes == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
                                    let is_link_local = bytes[0] == 0xfe && (bytes[1] & 0xc0) == 0x80;
                                    if !is_loopback && !is_link_local {
                                        return true;
                                    }
                                }
                            }
                            unicast = (*unicast).Next;
                        }
                    }
                    adapter = a.Next;
                }
                false
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProbeSample {
    pub root_id: String,
    pub process_name: Option<String>,
    pub process_alive: bool,
    pub heartbeat_mtime_sec: Option<i64>,
    pub heartbeat_age_sec: Option<i64>,
    pub dataless_count: i64,
    pub permission_denied: bool,
    pub network_online: bool,
    pub sampled_at_sec: i64,
}

pub fn expected_process_for_profile(profile: &str) -> Option<&'static str> {
    match profile {
        "obsidian" => Some("Obsidian"),
        "cloud-sync" => {
            #[cfg(target_os = "macos")]
            {
                Some("cloudd")
            }
            #[cfg(not(target_os = "macos"))]
            {
                Some("OneDrive")
            }
        }
        _ => None,
    }
}

pub fn is_dataless_placeholder(path: &Path) -> bool {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    #[cfg(target_os = "macos")]
    {
        use std::os::darwin::fs::MetadataExt;
        (meta.st_flags() & MACOS_SF_DATALESS) != 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
        const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        let attrs = meta.file_attributes();
        (attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)) != 0
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

pub fn latest_heartbeat_mtime_sec(root_path: &Path, heartbeat_glob: Option<&str>) -> (Option<i64>, bool) {
    let Some(glob_str) = heartbeat_glob.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, false);
    };
    if !glob_str.contains(['*', '?', '[', '{'])
        && (glob_str.contains('/') || glob_str.contains('\\'))
    {
        return match std::fs::metadata(root_path.join(glob_str)) {
            Ok(meta) => {
                let secs = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64);
                (secs, false)
            }
            Err(e) => (None, e.kind() == std::io::ErrorKind::PermissionDenied),
        };
    }
    let mut builder = GlobSetBuilder::new();
    let Ok(glob) = Glob::new(glob_str) else {
        return (None, false);
    };
    builder.add(glob);
    let Ok(matcher) = builder.build() else {
        return (None, false);
    };

    let mut newest: Option<i64> = None;
    let mut perm_denied = false;
    for entry in WalkDir::new(root_path).max_depth(4).follow_links(false) {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if e.io_error()
                    .map(|ioe| ioe.kind() == std::io::ErrorKind::PermissionDenied)
                    .unwrap_or(false)
                {
                    perm_denied = true;
                }
                continue;
            }
        };
        let rel = match entry.path().strip_prefix(root_path) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        if rel.is_empty() {
            continue;
        }
        if matcher.is_match(&rel)
            || entry
                .file_name()
                .to_str()
                .map(|n| matcher.is_match(n))
                .unwrap_or(false)
        {
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                        let secs = dur.as_secs() as i64;
                        newest = Some(newest.map(|cur| cur.max(secs)).unwrap_or(secs));
                    }
                }
            }
        }
    }
    (newest, perm_denied)
}

pub fn count_dataless_files(root_path: &Path, max_scan: usize) -> (i64, bool) {
    let mut dataless = 0i64;
    let mut perm_denied = false;
    for (idx, entry) in WalkDir::new(root_path).follow_links(false).into_iter().enumerate() {
        if idx >= max_scan {
            break;
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if e.io_error()
                    .map(|ioe| ioe.kind() == std::io::ErrorKind::PermissionDenied)
                    .unwrap_or(false)
                {
                    perm_denied = true;
                }
                continue;
            }
        };
        if entry.file_type().is_file() && is_dataless_placeholder(entry.path()) {
            dataless += 1;
        }
    }
    (dataless, perm_denied)
}

pub fn probe_root(root: &WatchedRoot, env: &dyn HealthProbeEnv) -> ProbeSample {
    let root_path = Path::new(&root.path);
    let sampled_at_sec = env.now_sec();
    let network_online = env.is_network_online();
    let proc_name = expected_process_for_profile(&root.profile).map(|s| s.to_string());
    let process_alive = proc_name
        .as_deref()
        .map(|n| env.is_process_running(n))
        .unwrap_or(true);

    let (hb_mtime, hb_perm) =
        latest_heartbeat_mtime_sec(root_path, root.heartbeat_glob.as_deref());
    let (dataless_count, scan_perm) = if root_path.exists() {
        count_dataless_files(root_path, 5_000)
    } else {
        (0, false)
    };
    let hb_age = hb_mtime.map(|m| (sampled_at_sec - m).max(0));

    ProbeSample {
        root_id: root.id.clone(),
        process_name: proc_name,
        process_alive,
        heartbeat_mtime_sec: hb_mtime,
        heartbeat_age_sec: hb_age,
        dataless_count,
        permission_denied: hb_perm || scan_perm,
        network_online,
        sampled_at_sec,
    }
}

pub fn evaluate_and_record_health(
    conn: &Connection,
    root_id: &str,
    env: &dyn HealthProbeEnv,
) -> Result<(WatchHealth, ProbeSample)> {
    let root = get_watched_root(conn, root_id)?;
    let sample = probe_root(&root, env);

    let open_alerts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM alerts WHERE root_id = ?1 AND acked_at IS NULL",
        params![root.id],
        |r| r.get(0),
    )?;
    let open_conflicts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM conflicts WHERE root_id = ?1 AND resolved_at IS NULL",
        params![root.id],
        |r| r.get(0),
    )?;
    let snapshot_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM snapshots WHERE root_id = ?1",
        params![root.id],
        |r| r.get(0),
    )?;
    let last_snapshot_at: Option<i64> = conn.query_row(
        "SELECT MAX(created_at) FROM snapshots WHERE root_id = ?1",
        params![root.id],
        |r| r.get(0),
    )?;
    let store_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(DISTINCT c.stored_len), 0)
         FROM chunks c
         JOIN file_chunks fc ON fc.chunk_hash = c.hash
         JOIN file_entries fe ON fe.id = fc.entry_id
         JOIN snapshots s ON s.id = fe.snapshot_id
         WHERE s.root_id = ?1",
        params![root.id],
        |r| r.get(0),
    )?;

    let (state, message) = if sample.permission_denied {
        (
            "permission_denied",
            "Permission denied reading watched folder (check macOS Full Disk Access)".to_string(),
        )
    } else if !Path::new(&root.path).exists() {
        ("disconnected", "Watched folder path does not exist".to_string())
    } else if sample.network_online
        && sample
            .heartbeat_age_sec
            .map(|age| age > root.disconnect_threshold_sec)
            .unwrap_or(false)
    {
        (
            "stale",
            format!(
                "Heartbeat stale for {}s (threshold {}s)",
                sample.heartbeat_age_sec.unwrap_or(0),
                root.disconnect_threshold_sec
            ),
        )
    } else if sample.network_online && !sample.process_alive && root.heartbeat_glob.is_some() {
        (
            "disconnected",
            format!(
                "Configured sync process '{}' is not running while online",
                sample.process_name.as_deref().unwrap_or("sync-client")
            ),
        )
    } else if open_alerts > 0 {
        ("burst", format!("{open_alerts} open alert(s)"))
    } else if open_conflicts > 0 {
        ("degraded", format!("{open_conflicts} unresolved conflict(s)"))
    } else if sample.dataless_count > 0 {
        (
            "degraded",
            format!("{} cloud placeholder/dataless file(s)", sample.dataless_count),
        )
    } else if !sample.network_online {
        ("healthy", "Offline (disconnect alerts suppressed)".to_string())
    } else {
        ("healthy", "All probes healthy".to_string())
    };

    let hb_ns = sample
        .heartbeat_mtime_sec
        .map(|s| s.saturating_mul(1_000_000_000));
    update_root_health(conn, &root.id, state, hb_ns)?;

    Ok((
        WatchHealth {
            root_id: root.id,
            path: root.path,
            profile: root.profile,
            health_state: state.to_string(),
            last_heartbeat_at: hb_ns.or(root.last_heartbeat_at),
            last_snapshot_at,
            snapshot_count,
            store_bytes,
            quota_bytes: root.quota_bytes,
            open_alerts,
            open_conflicts,
            dataless_count: sample.dataless_count,
            message,
        },
        sample,
    ))
}

pub fn get_all_health(conn: &Connection, env: &dyn HealthProbeEnv) -> Result<Vec<WatchHealth>> {
    let roots = list_watched_roots(conn)?;
    let mut out = Vec::with_capacity(roots.len());
    for root in roots {
        let (h, _) = evaluate_and_record_health(conn, &root.id, env)?;
        out.push(h);
    }
    let _ = now_ns();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_heartbeat_path_fast_path() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (none_hb, perm_denied) =
            latest_heartbeat_mtime_sec(root, Some(".obsidian/ssv-heartbeat.json"));
        assert_eq!(none_hb, None);
        assert!(!perm_denied);

        let hb_file = root.join(".obsidian/ssv-heartbeat.json");
        std::fs::create_dir_all(hb_file.parent().unwrap()).unwrap();
        std::fs::write(&hb_file, br#"{"ok":true}"#).unwrap();
        let (some_hb, perm_denied2) =
            latest_heartbeat_mtime_sec(root, Some(".obsidian/ssv-heartbeat.json"));
        assert!(some_hb.is_some());
        assert!(!perm_denied2);

        // Wildcard glob continues to work via WalkDir + GlobSet.
        let (glob_hb, perm_denied3) =
            latest_heartbeat_mtime_sec(root, Some(".obsidian/*.json"));
        assert_eq!(glob_hb, some_hb);
        assert!(!perm_denied3);
    }
}
