use crate::error::{Result, SsvError};
use crate::ipc_types::default_store_dir;
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHUNK_MIN_BYTES: u32 = 64 * 1024;
pub const CHUNK_AVG_BYTES: u32 = 256 * 1024;
pub const CHUNK_MAX_BYTES: u32 = 1024 * 1024;
/// Bounded streaming working buffer (<= 4 MiB per worker thread; NOT a file size cap).
pub const STREAM_BUFFER_BYTES: usize = 2 * 1024 * 1024;
/// Emergency OS free disk floor below which new snapshots pause gracefully.
pub const EMERGENCY_FREE_DISK_FLOOR_BYTES: u64 = 1024 * 1024 * 1024;
/// Default quota floor (1 GiB) and cap (20 GiB).
pub const MIN_QUOTA_BYTES: i64 = 1024 * 1024 * 1024;
pub const DEFAULT_MAX_QUOTA_BYTES: i64 = 20 * 1024 * 1024 * 1024;
/// Large media opt-in threshold for `creative` profile (200 MiB).
pub const LARGE_MEDIA_THRESHOLD_BYTES: u64 = 200 * 1024 * 1024;
/// Default two-phase GC tombstone grace window (60s).
pub const DEFAULT_GC_GRACE_SEC: i64 = 60;
/// Conflict folder name excluded from watcher bursts.
pub const CONFLICTS_DIR_NAME: &str = ".ssv-conflicts";
/// Conservative threshold below macOS `SUN_LEN` (104 bytes including NUL terminator).
pub const MAX_DIRECT_IPC_SOCK_BYTES: usize = 96;

#[derive(Debug, Clone)]
pub struct StorePaths {
    pub root: PathBuf,
    pub config_file: PathBuf,
    pub db_file: PathBuf,
    pub chunks_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub ipc_dir: PathBuf,
    pub ipc_sock: PathBuf,
    pub ipc_sock_record: PathBuf,
    pub replica_key_file: PathBuf,
}

impl StorePaths {
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let ipc_dir = root.join("ipc");
        Self {
            config_file: root.join("config.toml"),
            db_file: root.join("manifest.sqlite"),
            chunks_dir: root.join("chunks"),
            logs_dir: root.join("logs"),
            ipc_sock: ipc_dir.join("ssvd.sock"),
            ipc_sock_record: ipc_dir.join("socket.path"),
            replica_key_file: root.join("replica.key"),
            ipc_dir,
            root,
        }
    }

    pub fn default_store() -> Self {
        Self::from_root(default_store_dir())
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [&self.root, &self.chunks_dir, &self.logs_dir, &self.ipc_dir] {
            fs::create_dir_all(dir)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.ipc_dir, fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }

    /// Resolves the Unix domain socket path while avoiding macOS `SUN_LEN` (104-byte) failures.
    /// When `<store>/ipc/ssvd.sock` exceeds 96 bytes, falls back to
    /// `<temp_dir>/ssvd-<blake3(canonical_store)[0..12]>.sock`.
    pub fn resolve_ipc_sock(&self) -> PathBuf {
        let direct_len = path_byte_len(&self.ipc_sock);
        let canonical_root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        let canonical_sock = canonical_root.join("ipc").join("ssvd.sock");
        if direct_len <= MAX_DIRECT_IPC_SOCK_BYTES
            && path_byte_len(&canonical_sock) <= MAX_DIRECT_IPC_SOCK_BYTES
        {
            return self.ipc_sock.clone();
        }
        let digest = blake3::hash(canonical_root.to_string_lossy().as_bytes());
        let short = &hex_encode(digest.as_bytes())[..12];
        std::env::temp_dir().join(format!("ssvd-{short}.sock"))
    }

    /// Atomically records the resolved socket path in `<store>/ipc/socket.path` (`0600`).
    pub fn record_ipc_sock(&self, sock: &Path) -> Result<()> {
        fs::create_dir_all(&self.ipc_dir)?;
        let content = format!("{}\n", sock.to_string_lossy());
        atomic_write_bytes(&self.ipc_sock_record, content.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.ipc_sock_record, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    /// Discovers the active daemon socket path from `<store>/ipc/socket.path`, falling back
    /// to `<store>/ipc/ssvd.sock` or `resolve_ipc_sock()`.
    pub fn discover_ipc_sock(&self) -> PathBuf {
        if let Ok(raw) = fs::read_to_string(&self.ipc_sock_record) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if self.ipc_sock.exists() {
            return self.ipc_sock.clone();
        }
        self.resolve_ipc_sock()
    }

    /// Cleans up `<store>/ipc/socket.path` on graceful shutdown if it points to `sock`.
    pub fn clear_ipc_sock_record(&self, sock: &Path) {
        if let Ok(raw) = fs::read_to_string(&self.ipc_sock_record) {
            if raw.trim() == sock.to_string_lossy() {
                let _ = fs::remove_file(&self.ipc_sock_record);
            }
        }
    }
}

fn path_byte_len(path: &Path) -> usize {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().len()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionPolicy {
    pub keep_all_hours: i64,
    pub keep_hourly_days: i64,
    pub keep_daily_days: i64,
    pub keep_weekly_days: i64,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            keep_all_hours: 24,
            keep_hourly_days: 7,
            keep_daily_days: 30,
            keep_weekly_days: 90,
        }
    }
}

fn default_install_channel() -> String {
    std::env::var("SSV_INSTALL_CHANNEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "direct".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsvConfig {
    pub locale: String,
    pub retention: RetentionPolicy,
    pub default_workers: usize,
    pub probe_interval_sec: u64,
    pub sleep_grace_sec: i64,
    pub debounce_idle_ms: u64,
    pub debounce_max_wait_ms: u64,
    pub gc_grace_sec: i64,
    pub side_by_side_conflicts: bool,
    pub onboarding_done: bool,
    pub license_key: Option<String>,
    #[serde(default = "default_install_channel")]
    pub install_channel: String,
    pub per_root_ignores: std::collections::BTreeMap<String, Vec<String>>,
}

impl Default for SsvConfig {
    fn default() -> Self {
        Self {
            locale: "en".to_string(),
            retention: RetentionPolicy::default(),
            default_workers: 4,
            probe_interval_sec: 30,
            sleep_grace_sec: 90,
            debounce_idle_ms: 2_000,
            debounce_max_wait_ms: 15_000,
            gc_grace_sec: DEFAULT_GC_GRACE_SEC,
            side_by_side_conflicts: false,
            onboarding_done: false,
            license_key: None,
            install_channel: default_install_channel(),
            per_root_ignores: std::collections::BTreeMap::new(),
        }
    }
}

impl SsvConfig {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = toml::to_string_pretty(self)?;
        atomic_write_bytes(path, encoded.as_bytes())
    }
}

pub fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

pub fn now_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| SsvError::InvalidInput("target path has no parent directory".into()))?;
    fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".tmp-{}-{}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file"),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(tmp_name);
    {
        let mut f = File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp_path, target)?;
    sync_parent_dir(parent);
    Ok(())
}

pub fn sync_parent_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

pub fn valid_profile(profile: &str) -> bool {
    matches!(
        profile,
        "obsidian" | "office" | "creative" | "cloud-sync" | "generic"
    )
}

pub fn default_ignore_globs() -> Vec<&'static str> {
    vec![
        ".git/objects",
        ".git/objects/**",
        "node_modules",
        "node_modules/**",
        "target",
        "target/**",
        "*.tmp",
        "*.part",
        "~$*",
        ".DS_Store",
        ".ssv-conflicts",
        ".ssv-conflicts/**",
        ".ssv-restore-*.tmp",
    ]
}

pub fn build_ignore_matcher(root: &Path, extra_globs: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pat in default_ignore_globs() {
        builder.add(Glob::new(pat)?);
    }
    for pat in extra_globs {
        let trimmed = pat.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            builder.add(Glob::new(trimmed)?);
        }
    }
    let ssvignore = root.join(".ssvignore");
    if let Ok(content) = fs::read_to_string(ssvignore) {
        for line in content.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                if let Ok(g) = Glob::new(trimmed) {
                    builder.add(g);
                }
            }
        }
    }
    Ok(builder.build()?)
}

pub fn is_ignored(matcher: &GlobSet, rel_path: &str) -> bool {
    let normalized = rel_path.replace('\\', "/");
    if matcher.is_match(&normalized) {
        return true;
    }
    if let Some(file_name) = Path::new(&normalized).file_name().and_then(|n| n.to_str()) {
        if matcher.is_match(file_name) {
            return true;
        }
    }
    for component in normalized.split('/') {
        if component == CONFLICTS_DIR_NAME
            || component == "node_modules"
            || component == "target"
            || component == ".DS_Store"
        {
            return true;
        }
    }
    false
}

pub fn should_skip_heavy_media(profile: &str, include_large_media: bool, rel_path: &str, size_bytes: u64) -> bool {
    if profile != "creative" || include_large_media || size_bytes <= LARGE_MEDIA_THRESHOLD_BYTES {
        return false;
    }
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "avi")
}

pub fn is_precompressed_ext(rel_path: &str) -> bool {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "mov" | "mkv" | "zip" | "gz" | "xz" | "bz2" | "zst" | "jpg" | "jpeg" | "png"
            | "webp" | "heic" | "7z" | "rar" | "mp3" | "aac" | "m4a"
    )
}

pub fn default_quota_for_path(path: &Path) -> i64 {
    let (free, _) = disk_space_for_path(path);
    let ten_pct = (free / 10) as i64;
    if ten_pct <= 0 {
        DEFAULT_MAX_QUOTA_BYTES
    } else {
        ten_pct.clamp(MIN_QUOTA_BYTES, DEFAULT_MAX_QUOTA_BYTES)
    }
}

pub fn disk_space_for_path(path: &Path) -> (u64, u64) {
    let probe = if path.exists() {
        path.to_path_buf()
    } else {
        path.ancestors()
            .find(|p| p.exists())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("/"))
    };
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if let Ok(c_path) = CString::new(probe.as_os_str().as_bytes()) {
            let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
            let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
            if rc == 0 {
                let bsize = stat.f_frsize as u64;
                let free = (stat.f_bavail as u64).saturating_mul(bsize);
                let total = (stat.f_blocks as u64).saturating_mul(bsize);
                return (free, total);
            }
        }
        (0, 0)
    }
    #[cfg(not(unix))]
    {
        let _ = probe;
        (0, 0)
    }
}

pub fn parse_size_bytes(input: &str) -> Result<i64> {
    let s = input.trim();
    if s.is_empty() {
        return Err(SsvError::InvalidInput("empty byte size".into()));
    }
    let lower = s.to_ascii_lowercase();
    let (num_str, mult): (&str, f64) = if let Some(v) = lower.strip_suffix("gib") {
        (v, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(v) = lower.strip_suffix("gb") {
        (v, 1000.0 * 1000.0 * 1000.0)
    } else if let Some(v) = lower.strip_suffix("mib") {
        (v, 1024.0 * 1024.0)
    } else if let Some(v) = lower.strip_suffix("mb") {
        (v, 1000.0 * 1000.0)
    } else if let Some(v) = lower.strip_suffix("kib") {
        (v, 1024.0)
    } else if let Some(v) = lower.strip_suffix("kb") {
        (v, 1000.0)
    } else if let Some(v) = lower.strip_suffix('b') {
        (v, 1.0)
    } else {
        (lower.as_str(), 1.0)
    };
    let val: f64 = num_str
        .trim()
        .parse()
        .map_err(|_| SsvError::InvalidInput(format!("invalid byte size: {input}")))?;
    if !val.is_finite() || val < 0.0 {
        return Err(SsvError::InvalidInput(format!("invalid byte size: {input}")));
    }
    Ok((val * mult).round() as i64)
}

pub fn parse_duration_secs(input: &str) -> Result<i64> {
    let s = input.trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix('s') {
        v.parse::<i64>()
            .map_err(|_| SsvError::InvalidInput(format!("invalid duration: {input}")))
    } else if let Some(v) = s.strip_suffix('m') {
        v.parse::<i64>()
            .map(|n| n * 60)
            .map_err(|_| SsvError::InvalidInput(format!("invalid duration: {input}")))
    } else if let Some(v) = s.strip_suffix('h') {
        v.parse::<i64>()
            .map(|n| n * 3600)
            .map_err(|_| SsvError::InvalidInput(format!("invalid duration: {input}")))
    } else if let Some(v) = s.strip_suffix('d') {
        v.parse::<i64>()
            .map(|n| n * 86_400)
            .map_err(|_| SsvError::InvalidInput(format!("invalid duration: {input}")))
    } else {
        s.parse::<i64>()
            .map_err(|_| SsvError::InvalidInput(format!("invalid duration: {input}")))
    }
}

pub fn parse_iso_to_ns(input: &str) -> Result<i64> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(input) {
        return dt
            .timestamp_nanos_opt()
            .ok_or_else(|| SsvError::InvalidInput(format!("timestamp out of range: {input}")));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(input, "%Y-%m-%dT%H:%M:%S") {
        let local = naive
            .and_local_timezone(chrono::Local)
            .single()
            .or_else(|| naive.and_local_timezone(chrono::Local).earliest());
        if let Some(dt) = local {
            return dt
                .timestamp_nanos_opt()
                .ok_or_else(|| SsvError::InvalidInput(format!("timestamp out of range: {input}")));
        }
        return naive
            .and_utc()
            .timestamp_nanos_opt()
            .ok_or_else(|| SsvError::InvalidInput(format!("timestamp out of range: {input}")));
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(input, "%Y-%m-%d") {
        if let Some(naive) = date.and_hms_opt(0, 0, 0) {
            return naive
                .and_utc()
                .timestamp_nanos_opt()
                .ok_or_else(|| SsvError::InvalidInput(format!("timestamp out of range: {input}")));
        }
    }
    Err(SsvError::InvalidInput(format!(
        "invalid timestamp (expected RFC3339 or YYYY-MM-DDTHH:MM:SS): {input}"
    )))
}

pub fn set_background_io_priority() {
    #[cfg(target_os = "macos")]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn hex_decode_32(hex: &str) -> Result<[u8; 32]> {
    let s = hex.trim();
    if s.len() != 64 {
        return Err(SsvError::InvalidInput(format!(
            "expected 64-char hex BLAKE3 digest, got len {}",
            s.len()
        )));
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| SsvError::InvalidInput("invalid hex byte".into()))?;
    }
    Ok(out)
}
