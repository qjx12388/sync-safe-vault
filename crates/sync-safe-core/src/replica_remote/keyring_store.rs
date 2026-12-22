use crate::config::{atomic_write_bytes, StorePaths};
use crate::error::{Result, SsvError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub const KEYRING_SERVICE_NAME: &str = "dev.syncsafevault.replica";

/// Remote replica credentials held strictly in memory / OS keyring / `0600` fallback file.
/// Custom `Debug` implementation guarantees secrets NEVER leak into logs or diagnostics.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteCredentials {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_access_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl std::fmt::Debug for RemoteCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteCredentials")
            .field(
                "access_key_id",
                &self.access_key_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "secret_access_key",
                &self.secret_access_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "session_token",
                &self.session_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("username", &self.username.as_ref().map(|_| "[REDACTED]"))
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl RemoteCredentials {
    pub fn is_empty(&self) -> bool {
        self.access_key_id.is_none()
            && self.secret_access_key.is_none()
            && self.session_token.is_none()
            && self.username.is_none()
            && self.password.is_none()
    }

    pub fn from_env() -> Self {
        let env_opt = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Self {
            access_key_id: env_opt("SSV_S3_ACCESS_KEY_ID"),
            secret_access_key: env_opt("SSV_S3_SECRET_ACCESS_KEY"),
            session_token: env_opt("SSV_S3_SESSION_TOKEN"),
            username: env_opt("SSV_WEBDAV_USER"),
            password: env_opt("SSV_WEBDAV_PASSWORD"),
        }
    }

    pub fn merged_with_fallback(&self, fallback: &Self) -> Self {
        Self {
            access_key_id: self
                .access_key_id
                .clone()
                .or_else(|| fallback.access_key_id.clone()),
            secret_access_key: self
                .secret_access_key
                .clone()
                .or_else(|| fallback.secret_access_key.clone()),
            session_token: self
                .session_token
                .clone()
                .or_else(|| fallback.session_token.clone()),
            username: self.username.clone().or_else(|| fallback.username.clone()),
            password: self.password.clone().or_else(|| fallback.password.clone()),
        }
    }
}

pub trait SecretStore: Send + Sync {
    fn store_name(&self) -> &'static str;
    fn set_secret(&self, account: &str, value: &str) -> Result<()>;
    fn get_secret(&self, account: &str) -> Result<Option<String>>;
    fn delete_secret(&self, account: &str) -> Result<()>;
}

/// Thread-safe in-memory secret store for tests (zero Keychain or disk side effects).
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    inner: Mutex<BTreeMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    fn store_name(&self) -> &'static str {
        "memory"
    }

    fn set_secret(&self, account: &str, value: &str) -> Result<()> {
        self.inner
            .lock()
            .unwrap()
            .insert(account.to_string(), value.to_string());
        Ok(())
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        Ok(self.inner.lock().unwrap().get(account).cloned())
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        self.inner.lock().unwrap().remove(account);
        Ok(())
    }
}

/// Owner-only `0600` JSON file fallback (never stored in `manifest.sqlite` or `config.toml`).
#[derive(Debug, Clone)]
pub struct FileSecretStore {
    path: PathBuf,
}

impl FileSecretStore {
    pub fn for_store(paths: &StorePaths) -> Self {
        Self {
            path: paths.root.join("replica.creds"),
        }
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn read_map(&self) -> Result<BTreeMap<String, String>> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = fs::read_to_string(&self.path)?;
        let map: BTreeMap<String, String> = serde_json::from_str(&raw)?;
        Ok(map)
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> Result<()> {
        let encoded = serde_json::to_vec(map)?;
        atomic_write_bytes(&self.path, &encoded)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

impl SecretStore for FileSecretStore {
    fn store_name(&self) -> &'static str {
        "file_0600"
    }

    fn set_secret(&self, account: &str, value: &str) -> Result<()> {
        let mut map = self.read_map()?;
        map.insert(account.to_string(), value.to_string());
        self.write_map(&map)
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        Ok(self.read_map()?.get(account).cloned())
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        let mut map = self.read_map()?;
        map.remove(account);
        if map.is_empty() && self.path.exists() {
            let _ = fs::remove_file(&self.path);
            Ok(())
        } else {
            self.write_map(&map)
        }
    }
}

/// OS Keyring abstraction:
/// - macOS: Keychain via `/usr/bin/security -i` (stdin mode avoids exposing secrets on argv),
///   falling back to `0600` file store on locked/headless Keychain environments.
/// - Linux: libsecret (`secret-tool`), falling back to `0600` file store when unavailable.
/// - Windows: `0600` owner-local fallback store unless platform Credential Manager hook is added.
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    fallback: FileSecretStore,
    prefer_file_only: bool,
}

impl OsKeyringStore {
    pub fn for_store(paths: &StorePaths) -> Self {
        let prefer_file_only = std::env::var("SSV_CREDENTIAL_STORE")
            .ok()
            .map(|v| v.eq_ignore_ascii_case("file"))
            .unwrap_or(false);
        Self {
            fallback: FileSecretStore::for_store(paths),
            prefer_file_only,
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_set(account: &str, value: &str) -> std::io::Result<bool> {
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let cmd = format!(
                "add-generic-password -U -s \"{}\" -a \"{}\" -w \"{}\"\n",
                escape_security_arg(KEYRING_SERVICE_NAME),
                escape_security_arg(account),
                escape_security_arg(value),
            );
            stdin.write_all(cmd.as_bytes())?;
        }
        Ok(child.wait()?.success())
    }

    #[cfg(target_os = "macos")]
    fn macos_get(account: &str) -> Option<String> {
        let out = Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                KEYRING_SERVICE_NAME,
                "-a",
                account,
                "-w",
            ])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8(out.stdout).ok()?.trim_end_matches('\n').to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    #[cfg(target_os = "macos")]
    fn macos_delete(account: &str) {
        let _ = Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-s",
                KEYRING_SERVICE_NAME,
                "-a",
                account,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    #[cfg(target_os = "linux")]
    fn linux_set(account: &str, value: &str) -> std::io::Result<bool> {
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label=SyncSafeVault Replica Credentials",
                "service",
                KEYRING_SERVICE_NAME,
                "account",
                account,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(value.as_bytes())?;
        }
        Ok(child.wait()?.success())
    }

    #[cfg(target_os = "linux")]
    fn linux_get(account: &str) -> Option<String> {
        let out = Command::new("secret-tool")
            .args(["lookup", "service", KEYRING_SERVICE_NAME, "account", account])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8(out.stdout).ok()?.trim_end_matches('\n').to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    #[cfg(target_os = "linux")]
    fn linux_delete(account: &str) {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", KEYRING_SERVICE_NAME, "account", account])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(target_os = "macos")]
fn escape_security_arg(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

impl SecretStore for OsKeyringStore {
    fn store_name(&self) -> &'static str {
        if self.prefer_file_only {
            "file_0600"
        } else if cfg!(target_os = "macos") {
            "macos_keychain_with_0600_fallback"
        } else if cfg!(target_os = "linux") {
            "linux_secret_tool_with_0600_fallback"
        } else {
            "file_0600"
        }
    }

    fn set_secret(&self, account: &str, value: &str) -> Result<()> {
        if !self.prefer_file_only {
            #[cfg(target_os = "macos")]
            if matches!(Self::macos_set(account, value), Ok(true)) {
                return Ok(());
            }
            #[cfg(target_os = "linux")]
            if matches!(Self::linux_set(account, value), Ok(true)) {
                return Ok(());
            }
        }
        self.fallback.set_secret(account, value)
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        if !self.prefer_file_only {
            #[cfg(target_os = "macos")]
            if let Some(v) = Self::macos_get(account) {
                return Ok(Some(v));
            }
            #[cfg(target_os = "linux")]
            if let Some(v) = Self::linux_get(account) {
                return Ok(Some(v));
            }
        }
        self.fallback.get_secret(account)
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        if !self.prefer_file_only {
            #[cfg(target_os = "macos")]
            Self::macos_delete(account);
            #[cfg(target_os = "linux")]
            Self::linux_delete(account);
        }
        self.fallback.delete_secret(account)
    }
}

pub fn save_remote_credentials(
    store: &dyn SecretStore,
    credential_ref: &str,
    creds: &RemoteCredentials,
) -> Result<()> {
    let encoded = serde_json::to_string(creds)
        .map_err(|e| SsvError::Remote(format!("failed to encode credentials: {e}")))?;
    store.set_secret(credential_ref, &encoded)
}

pub fn load_remote_credentials(
    store: &dyn SecretStore,
    credential_ref: &str,
) -> Result<Option<RemoteCredentials>> {
    match store.get_secret(credential_ref)? {
        Some(raw) => {
            let parsed: RemoteCredentials = serde_json::from_str(&raw)
                .map_err(|e| SsvError::Remote(format!("failed to decode stored credentials: {e}")))?;
            Ok(Some(parsed))
        }
        None => Ok(None),
    }
}
