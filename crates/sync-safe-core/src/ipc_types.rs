use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchedRoot {
    pub id: String,
    pub path: String,
    pub profile: String,
    pub heartbeat_glob: Option<String>,
    pub disconnect_threshold_sec: i64,
    pub burst_delete_count: i64,
    pub burst_window_sec: i64,
    pub quota_bytes: i64,
    pub max_single_file_bytes: i64,
    pub include_large_media: bool,
    pub enabled: bool,
    pub last_health_state: String,
    pub last_heartbeat_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchAddRequest {
    pub path: String,
    #[serde(default = "default_profile")]
    pub profile: String,
    pub heartbeat_glob: Option<String>,
    pub ignore_globs: Option<Vec<String>>,
    pub disconnect_threshold_sec: Option<i64>,
    pub burst_delete_count: Option<i64>,
    pub burst_window_sec: Option<i64>,
    pub quota_bytes: Option<i64>,
    pub max_single_file_bytes: Option<i64>,
    pub include_large_media: Option<bool>,
}

fn default_profile() -> String {
    "generic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchHealth {
    pub root_id: String,
    pub path: String,
    pub profile: String,
    pub health_state: String,
    pub last_heartbeat_at: Option<i64>,
    pub last_snapshot_at: Option<i64>,
    pub snapshot_count: i64,
    pub store_bytes: i64,
    pub quota_bytes: i64,
    pub open_alerts: i64,
    pub open_conflicts: i64,
    pub dataless_count: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: String,
    pub root_id: String,
    pub created_at: i64,
    pub reason: String,
    pub pinned: bool,
    pub total_files: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotFileDiff {
    pub rel_path: String,
    pub change: String,
    pub old_size: Option<i64>,
    pub new_size: Option<i64>,
    pub old_blake3: Option<String>,
    pub new_blake3: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RootStorageUsage {
    pub root_id: String,
    pub path: String,
    pub profile: String,
    pub stored_bytes: i64,
    pub raw_bytes: i64,
    pub quota_bytes: i64,
    pub snapshot_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotSummary {
    pub root_count: i64,
    pub snapshot_count: i64,
    pub pinned_count: i64,
    pub chunk_count: i64,
    pub total_raw_bytes: i64,
    pub total_stored_bytes: i64,
    pub dedup_ratio: f64,
    pub orphan_tmp_cleaned: usize,
    #[serde(default)]
    pub per_root_bytes: Vec<RootStorageUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcReport {
    pub dry_run: bool,
    pub pruned_snapshots: usize,
    pub tombstoned_chunks: usize,
    pub deleted_chunks: usize,
    pub reclaimed_bytes: i64,
    pub remaining_stored_bytes: i64,
    pub pinned_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertRecord {
    pub id: String,
    pub root_id: String,
    pub kind: String,
    pub severity: String,
    pub affected_count: i64,
    pub pinned_snapshot_id: Option<String>,
    pub created_at: i64,
    pub acked_at: Option<i64>,
    pub snoozed_until: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: i64,
    pub scan_id: String,
    pub source_kind: String,
    pub orig_path: Option<String>,
    pub path_confidence: String,
    pub payload_ref: String,
    pub ext: Option<String>,
    pub size_bytes: i64,
    pub deleted_at_ns: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashCursor {
    pub deleted_at_ns: i64,
    pub id: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrashQueryFilter {
    pub since_ns: Option<i64>,
    pub until_ns: Option<i64>,
    pub glob: Option<String>,
    pub exts: Option<Vec<String>>,
    pub min_bytes: Option<i64>,
    pub max_bytes: Option<i64>,
    pub source_kind: Option<String>,
    pub missing_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashScanResult {
    pub scan_id: String,
    pub total_items: i64,
    pub total_bytes: i64,
    pub missing_payloads: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashQueryResponse {
    pub items: Vec<TrashItem>,
    pub next_cursor: Option<TrashCursor>,
    pub total_estimate: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePreviewSpec {
    pub scan_id: String,
    pub dest_override: Option<String>,
    #[serde(default = "default_conflict_policy")]
    pub conflict_policy: String,
    #[serde(default)]
    pub filter: TrashQueryFilter,
    pub workers: Option<usize>,
}

fn default_conflict_policy() -> String {
    "rename".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePreviewSummary {
    pub job_id: String,
    pub total_items: i64,
    pub total_bytes: i64,
    pub conflicts: i64,
    pub free_bytes: u64,
    pub missing_payloads: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreJobStatus {
    pub job_id: String,
    pub status: String,
    pub total_items: i64,
    pub done_items: i64,
    pub failed_items: i64,
    pub skipped_items: i64,
    pub conflict_policy: String,
    pub source: String,
    pub dest_override: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub id: String,
    pub root_id: String,
    pub rel_path: String,
    pub quarantine_dir: String,
    pub local_blake3: String,
    pub incoming_blake3: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictDiff {
    pub id: String,
    pub rel_path: String,
    pub is_binary: bool,
    pub too_large: bool,
    pub local_size: u64,
    pub incoming_size: u64,
    pub local_blake3: String,
    pub incoming_blake3: String,
    pub unified_diff: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictMergePreview {
    pub id: String,
    pub rel_path: String,
    pub base_snapshot_id: Option<String>,
    pub base_found: bool,
    pub is_binary: bool,
    pub too_large: bool,
    pub conflict_count: usize,
    pub clean_merge: bool,
    pub merged_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaConfig {
    pub backend: String,
    pub target_path: String,
    pub salt_hex: String,
    pub configured_at: i64,
    pub last_push_at: Option<i64>,
    pub last_verify_at: Option<i64>,
    pub last_verify_ok: Option<bool>,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub path_style: bool,
    /// Opaque lookup identifier in the OS keyring / 0600 credential file.
    /// NEVER stores raw access keys, secret keys, session tokens, or passwords.
    #[serde(default)]
    pub credential_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePreset {
    pub id: String,
    pub name: String,
    pub sources: Vec<String>,
    pub filter: TrashQueryFilter,
    pub dest_override: Option<String>,
    pub conflict_policy: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePresetInput {
    pub name: String,
    pub sources: Vec<String>,
    #[serde(default)]
    pub filter: TrashQueryFilter,
    pub dest_override: Option<String>,
    #[serde(default = "default_conflict_policy")]
    pub conflict_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaStatus {
    pub configured: bool,
    pub backend: Option<String>,
    pub target_path: Option<String>,
    pub key_present: bool,
    pub last_push_at: Option<i64>,
    pub last_verify_at: Option<i64>,
    #[serde(default)]
    pub last_verified_at: Option<i64>,
    pub last_verify_ok: Option<bool>,
    pub encryption: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub remote_feature_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaPushReport {
    pub backend: String,
    pub target_path: String,
    pub chunks_uploaded: usize,
    pub chunks_skipped: usize,
    pub bytes_uploaded: u64,
    pub snapshots_synced: usize,
    pub files_synced: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaPullReport {
    pub backend: String,
    pub target_path: String,
    pub chunks_downloaded: usize,
    pub chunks_verified: usize,
    pub snapshots_imported: usize,
    pub files_imported: usize,
    pub restored_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicaVerifyReport {
    pub ok: bool,
    pub backend: String,
    pub target_path: String,
    pub manifest_ok: bool,
    pub chunks_checked: usize,
    pub chunks_ok: usize,
    pub corrupted_chunks: Vec<String>,
    pub missing_chunks: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StandaloneRecoverReport {
    pub ok: bool,
    pub backend: String,
    pub target_path: String,
    pub dest: String,
    pub verify_all: bool,
    pub snapshots_selected: Vec<String>,
    pub snapshots_recovered: usize,
    pub files_recovered: usize,
    pub files_failed: usize,
    pub bytes_recovered: u64,
    pub chunks_verified: usize,
    pub chunks_ok: usize,
    pub corrupted_chunks: Vec<String>,
    pub missing_chunks: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRecipe {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub profile: String,
    pub heartbeat_glob: Option<String>,
    pub ignore_globs: Vec<String>,
    pub disconnect_threshold_sec: i64,
    pub include_large_media: bool,
    pub macos_candidate_paths: Vec<String>,
    pub windows_candidate_paths: Vec<String>,
    #[serde(default)]
    pub linux_candidate_paths: Vec<String>,
    #[serde(default)]
    pub macos_app_bundles: Vec<String>,
    #[serde(default)]
    pub windows_executables: Vec<String>,
    #[serde(default)]
    pub linux_binaries: Vec<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedRecipe {
    pub recipe_id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub profile: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub app_installed: bool,
    #[serde(default)]
    pub app_bundle_path: Option<String>,
    pub detected_paths: Vec<String>,
    #[serde(default)]
    pub enabled_root_ids: Vec<String>,
    #[serde(default)]
    pub enabled_paths: Vec<String>,
    #[serde(default)]
    pub disabled_root_ids: Vec<String>,
    #[serde(default)]
    pub disabled_paths: Vec<String>,
    pub heartbeat_glob: Option<String>,
    pub ignore_globs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorFinding {
    pub level: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub os: String,
    pub arch: String,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    pub trash_accessible: bool,
    pub fda_hint: Option<String>,
    pub db_quick_check: String,
    pub roots_checked: usize,
    #[serde(default)]
    pub ipc_transport: Option<String>,
    #[serde(default)]
    pub login_item_status: Option<String>,
    pub findings: Vec<DoctorFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicenseStatus {
    pub active: bool,
    pub tier: String,
    pub holder: Option<String>,
    pub license_id: Option<String>,
    pub issued_at: Option<String>,
    pub read_restore_unlocked: bool,
    pub max_watched_roots: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsBundle {
    pub version: String,
    pub generated_at: String,
    pub os: String,
    pub arch: String,
    #[serde(default)]
    pub os_version: String,
    #[serde(default)]
    pub ipc_transport: String,
    #[serde(default)]
    pub fda_granted: bool,
    #[serde(default)]
    pub install_channel: String,
    #[serde(default)]
    pub soak_uptime_sec: u64,
    pub db_quick_check: String,
    pub watched_count: i64,
    pub snapshot_count: i64,
    pub chunk_count: i64,
    pub total_stored_bytes: i64,
    pub open_alerts: i64,
    pub open_conflicts: i64,
    pub error_counters: serde_json::Value,
    pub license_tier: String,
    pub paths_included: bool,
    pub watched_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardState {
    pub health: Vec<WatchHealth>,
    pub open_alerts: i64,
    pub open_conflicts: i64,
    pub paused: bool,
    pub license: LicenseStatus,
    pub total_store_bytes: i64,
    pub total_quota_bytes: i64,
    pub store_dir: String,
    pub onboarding_done: bool,
    pub locale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    pub fn ok(id: serde_json::Value, result: serde_json::Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: serde_json::Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub fn default_store_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SSV_STORE_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    {
        home.join("Library")
            .join("Application Support")
            .join("SyncSafeVault")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or(home)
            .join("SyncSafeVault")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join("sync-safe-vault")
    }
}
