#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod login_item;

use login_item::LoginItemStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use sync_safe_core::config::{now_ns, SsvConfig, StorePaths};
use sync_safe_core::conflict::{diff_conflict, preview_merge_conflict, resolve_conflict};
use sync_safe_core::db::{
    delete_restore_preset, get_restore_job_status, list_restore_presets, open_store_db,
    save_restore_preset,
};
use sync_safe_core::doctor::run_doctor;
use sync_safe_core::health::{get_all_health, SystemProbeEnv};
use sync_safe_core::ipc_transport::{active_ipc_transport, send_rpc_request};
use sync_safe_core::ipc_types::{
    AlertRecord, ConflictDiff, ConflictMergePreview, ConflictRecord, DashboardState, DoctorReport,
    LicenseStatus, ReplicaStatus, ReplicaVerifyReport, RestoreJobStatus, RestorePreset,
    RestorePresetInput, RestorePreviewSpec, RestorePreviewSummary, SnapshotRecord,
    SnapshotSummary, TrashCursor, TrashQueryFilter, TrashQueryResponse, TrashScanResult,
    WatchAddRequest, WatchHealth, WatchedRoot,
};
use sync_safe_core::license::{activate_license, load_license_status};
use sync_safe_core::replica::{
    get_replica_status, load_replica_config, resolve_replica_keys, verify_replica, LocalDirBackend,
};
use sync_safe_core::restore::{
    cancel_restore_job, execute_restore_job, pause_restore_job, preview_restore,
};
use sync_safe_core::snapshot::snapshot_status as core_snapshot_status;
use sync_safe_core::trash::{query_trash, scan_sources};
use sync_safe_core::ChunkStore;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State};

struct AppState {
    paths: StorePaths,
    store: ChunkStore,
    cfg: Mutex<SsvConfig>,
    paused: AtomicBool,
    initial_deep_link: Mutex<Option<String>>,
}

impl AppState {
    fn new(initial_deep_link: Option<String>) -> Self {
        let paths = StorePaths::default_store();
        let _ = paths.ensure_dirs();
        let cfg = SsvConfig::load(&paths.config_file).unwrap_or_default();
        let store = ChunkStore::new(paths.chunks_dir.clone());
        Self {
            paths,
            store,
            cfg: Mutex::new(cfg),
            paused: AtomicBool::new(false),
            initial_deep_link: Mutex::new(initial_deep_link),
        }
    }
}

/// Attempts to delegate a command to the running `ssvd` daemon over the
/// owner-only IPC transport (Unix 0600 socket or Windows Named Pipe).
/// Returns `None` when `ssvd` is unreachable so callers fall back seamlessly
/// to embedded `sync-safe-core`.
fn try_daemon_rpc<T: serde::de::DeserializeOwned>(
    paths: &StorePaths,
    method: &str,
    params: serde_json::Value,
) -> Option<Result<T, String>> {
    let resp = match send_rpc_request(paths, method, params)? {
        Ok(r) => r,
        Err(_) => return None,
    };
    if let Some(err) = resp.error {
        return Some(Err(format!("ssvd RPC error {}: {}", err.code, err.message)));
    }
    let val = resp.result.unwrap_or(serde_json::Value::Null);
    match serde_json::from_value(val) {
        Ok(parsed) => Some(Ok(parsed)),
        Err(e) => Some(Err(format!("ssvd RPC decode error: {e}"))),
    }
}

#[tauri::command]
fn get_dashboard_state(state: State<'_, Arc<AppState>>) -> Result<DashboardState, String> {
    if let Some(res) = try_daemon_rpc::<DashboardState>(
        &state.paths,
        "dashboard.state",
        serde_json::json!({}),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let probe = SystemProbeEnv;
    let health = get_all_health(&conn, &probe).map_err(|e| e.to_string())?;
    let open_alerts = sync_safe_core::db::list_alerts(&conn, true)
        .map_err(|e| e.to_string())?
        .len() as i64;
    let open_conflicts = sync_safe_core::db::list_conflicts(&conn, true)
        .map_err(|e| e.to_string())?
        .len() as i64;
    let total_store_bytes: i64 = conn
        .query_row("SELECT COALESCE(SUM(stored_len), 0) FROM chunks", [], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    let total_quota_bytes: i64 = health.iter().map(|h| h.quota_bytes).sum();
    let cfg = state.cfg.lock().unwrap().clone();
    let license = load_license_status(&cfg);

    Ok(DashboardState {
        health,
        open_alerts,
        open_conflicts,
        paused: state.paused.load(Ordering::SeqCst),
        license,
        total_store_bytes,
        total_quota_bytes,
        store_dir: state.paths.root.to_string_lossy().to_string(),
        onboarding_done: cfg.onboarding_done,
        locale: cfg.locale,
    })
}

#[tauri::command]
fn get_health_all(state: State<'_, Arc<AppState>>) -> Result<Vec<WatchHealth>, String> {
    if let Some(res) =
        try_daemon_rpc::<Vec<WatchHealth>>(&state.paths, "health.get_all", serde_json::json!({}))
    {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    get_all_health(&conn, &SystemProbeEnv).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_watch_root(
    state: State<'_, Arc<AppState>>,
    path: String,
    profile: String,
    heartbeat_glob: Option<String>,
) -> Result<WatchedRoot, String> {
    let req = WatchAddRequest {
        path,
        profile,
        heartbeat_glob,
        ignore_globs: None,
        disconnect_threshold_sec: None,
        burst_delete_count: None,
        burst_window_sec: None,
        quota_bytes: None,
        max_single_file_bytes: Some(0),
        include_large_media: None,
    };
    if let Ok(params) = serde_json::to_value(&req) {
        if let Some(res) = try_daemon_rpc::<WatchedRoot>(&state.paths, "watch.add", params) {
            return res;
        }
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::add_watched_root(&conn, &req).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_watch_root(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    if let Some(res) = try_daemon_rpc::<bool>(
        &state.paths,
        "watch.remove",
        serde_json::json!({ "id": id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::remove_watched_root(&conn, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_snapshot(
    state: State<'_, Arc<AppState>>,
    root_id: String,
    reason: Option<String>,
    pin: Option<bool>,
) -> Result<SnapshotRecord, String> {
    if let Some(res) = try_daemon_rpc::<SnapshotRecord>(
        &state.paths,
        "snapshot.create",
        serde_json::json!({
            "root_id": root_id,
            "reason": reason.as_deref().unwrap_or("manual"),
            "pin": pin.unwrap_or(false),
        }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let ignores = state
        .cfg
        .lock()
        .unwrap()
        .per_root_ignores
        .get(&root_id)
        .cloned()
        .unwrap_or_default();
    let out = sync_safe_core::snapshot::create_snapshot(
        &conn,
        &state.store,
        &root_id,
        reason.as_deref().unwrap_or("manual"),
        pin.unwrap_or(false),
        &ignores,
    )
    .map_err(|e| e.to_string())?;
    Ok(out.snapshot)
}

#[tauri::command]
fn list_alerts(state: State<'_, Arc<AppState>>, open_only: bool) -> Result<Vec<AlertRecord>, String> {
    if let Some(res) = try_daemon_rpc::<Vec<AlertRecord>>(
        &state.paths,
        "alerts.list",
        serde_json::json!({ "open_only": open_only }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::list_alerts(&conn, open_only).map_err(|e| e.to_string())
}

#[tauri::command]
fn ack_alert(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    if let Some(res) = try_daemon_rpc::<bool>(
        &state.paths,
        "alerts.ack",
        serde_json::json!({ "id": id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::ack_alert(&conn, &id, now_ns()).map_err(|e| e.to_string())
}

#[tauri::command]
fn snooze_root(
    state: State<'_, Arc<AppState>>,
    root_id: String,
    seconds: i64,
) -> Result<bool, String> {
    if let Some(res) = try_daemon_rpc::<bool>(
        &state.paths,
        "alerts.snooze",
        serde_json::json!({ "root_id": root_id, "seconds": seconds }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::snooze_root(&conn, &root_id, now_ns() + seconds.saturating_mul(1_000_000_000))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn trash_scan_start(
    state: State<'_, Arc<AppState>>,
    sources: Vec<String>,
) -> Result<TrashScanResult, String> {
    let eff_sources = if sources.is_empty() {
        vec!["trash".to_string()]
    } else {
        sources
    };
    if let Some(res) = try_daemon_rpc::<TrashScanResult>(
        &state.paths,
        "trash.scan_start",
        serde_json::json!({ "sources": eff_sources }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    scan_sources(&conn, &eff_sources).map_err(|e| e.to_string())
}

#[tauri::command]
fn trash_query(
    state: State<'_, Arc<AppState>>,
    scan_id: String,
    filters: TrashQueryFilter,
    cursor: Option<TrashCursor>,
    limit: usize,
) -> Result<TrashQueryResponse, String> {
    if let Some(res) = try_daemon_rpc::<TrashQueryResponse>(
        &state.paths,
        "trash.query",
        serde_json::json!({
            "scan_id": scan_id,
            "filters": filters,
            "cursor": cursor,
            "limit": limit,
        }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    query_trash(&conn, &scan_id, &filters, cursor.as_ref(), limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_preview(
    state: State<'_, Arc<AppState>>,
    spec: RestorePreviewSpec,
) -> Result<RestorePreviewSummary, String> {
    if let Ok(params) = serde_json::to_value(&spec) {
        if let Some(res) =
            try_daemon_rpc::<RestorePreviewSummary>(&state.paths, "restore.preview", params)
        {
            return res;
        }
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    preview_restore(&conn, &spec).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_start(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    if let Some(res) = try_daemon_rpc::<RestoreJobStatus>(
        &state.paths,
        "restore.start",
        serde_json::json!({ "job_id": job_id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let workers = state.cfg.lock().unwrap().default_workers;
    execute_restore_job(&conn, &state.store, &job_id, workers, None, None).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_pause(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    if let Some(res) = try_daemon_rpc::<RestoreJobStatus>(
        &state.paths,
        "restore.pause",
        serde_json::json!({ "job_id": job_id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    pause_restore_job(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_resume(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    if let Some(res) = try_daemon_rpc::<RestoreJobStatus>(
        &state.paths,
        "restore.resume",
        serde_json::json!({ "job_id": job_id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let workers = state.cfg.lock().unwrap().default_workers;
    execute_restore_job(&conn, &state.store, &job_id, workers, None, None).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_cancel(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    if let Some(res) = try_daemon_rpc::<RestoreJobStatus>(
        &state.paths,
        "restore.cancel",
        serde_json::json!({ "job_id": job_id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    cancel_restore_job(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_status(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    if let Some(res) = try_daemon_rpc::<RestoreJobStatus>(
        &state.paths,
        "restore.status",
        serde_json::json!({ "job_id": job_id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    get_restore_job_status(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_list(
    state: State<'_, Arc<AppState>>,
    open_only: bool,
) -> Result<Vec<ConflictRecord>, String> {
    if let Some(res) = try_daemon_rpc::<Vec<ConflictRecord>>(
        &state.paths,
        "conflicts.list",
        serde_json::json!({ "open_only": open_only }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::list_conflicts(&conn, open_only).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_diff(state: State<'_, Arc<AppState>>, id: String) -> Result<ConflictDiff, String> {
    if let Some(res) = try_daemon_rpc::<ConflictDiff>(
        &state.paths,
        "conflicts.diff",
        serde_json::json!({ "id": id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    diff_conflict(&conn, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_merge_preview(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<ConflictMergePreview, String> {
    if let Some(res) = try_daemon_rpc::<ConflictMergePreview>(
        &state.paths,
        "conflicts.merge_preview",
        serde_json::json!({ "id": id }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    preview_merge_conflict(&conn, &state.store, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_ipc_socket_path(state: State<'_, Arc<AppState>>) -> String {
    state.paths.discover_ipc_sock().to_string_lossy().to_string()
}

#[tauri::command]
fn conflicts_resolve(
    state: State<'_, Arc<AppState>>,
    id: String,
    policy: String,
) -> Result<ConflictRecord, String> {
    if let Some(res) = try_daemon_rpc::<ConflictRecord>(
        &state.paths,
        "conflicts.resolve",
        serde_json::json!({ "id": id, "policy": policy }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    resolve_conflict(&conn, &state.store, &id, &policy).map_err(|e| e.to_string())
}

#[tauri::command]
fn doctor_run(state: State<'_, Arc<AppState>>, paths: Vec<String>) -> Result<DoctorReport, String> {
    let mut report = match try_daemon_rpc::<DoctorReport>(
        &state.paths,
        "doctor.run",
        serde_json::json!({ "paths": paths }),
    ) {
        Some(Ok(r)) => r,
        Some(Err(e)) => return Err(e),
        None => {
            let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
            run_doctor(&conn, &state.paths.root, &paths).map_err(|e| e.to_string())?
        }
    };
    let li = login_item::get_login_item_status();
    report.login_item_status = Some(li.status);
    if report.ipc_transport.is_none() {
        report.ipc_transport = Some(active_ipc_transport(&state.paths).to_string());
    }
    Ok(report)
}

#[tauri::command]
fn get_login_item_status() -> LoginItemStatus {
    login_item::get_login_item_status()
}

#[tauri::command]
fn set_login_item_enabled(enabled: bool) -> Result<LoginItemStatus, String> {
    login_item::set_login_item_enabled(enabled)
}

#[tauri::command]
fn open_fda_settings() -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .status()
            .map_err(|e| e.to_string())?;
        Ok(status.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(false)
    }
}

#[tauri::command]
fn replica_status(state: State<'_, Arc<AppState>>) -> Result<ReplicaStatus, String> {
    if let Some(res) =
        try_daemon_rpc::<ReplicaStatus>(&state.paths, "replica.status", serde_json::json!({}))
    {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    get_replica_status(&conn, &state.paths).map_err(|e| e.to_string())
}

#[tauri::command]
fn replica_verify(state: State<'_, Arc<AppState>>) -> Result<ReplicaVerifyReport, String> {
    if let Some(res) = try_daemon_rpc::<ReplicaVerifyReport>(
        &state.paths,
        "replica.verify",
        serde_json::json!({}),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let cfg = load_replica_config(&conn)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "replica not configured".to_string())?;
    if cfg.backend != "local_dir" {
        return Err(format!(
            "remote replica backend '{}' requires running ssvd built with --features s3-replica",
            cfg.backend
        ));
    }
    let keys = resolve_replica_keys(&state.paths, &cfg, None).map_err(|e| e.to_string())?;
    let backend = LocalDirBackend::new(&cfg.target_path);
    verify_replica(Some(&conn), &backend, &keys).map_err(|e| e.to_string())
}

#[tauri::command]
fn snapshot_status(state: State<'_, Arc<AppState>>) -> Result<SnapshotSummary, String> {
    if let Some(res) =
        try_daemon_rpc::<SnapshotSummary>(&state.paths, "snapshot.status", serde_json::json!({}))
    {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    core_snapshot_status(&conn, &state.store).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_presets_list(state: State<'_, Arc<AppState>>) -> Result<Vec<RestorePreset>, String> {
    if let Some(res) = try_daemon_rpc::<Vec<RestorePreset>>(
        &state.paths,
        "restore.presets_list",
        serde_json::json!({}),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    list_restore_presets(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_preset_save(
    state: State<'_, Arc<AppState>>,
    input: RestorePresetInput,
) -> Result<RestorePreset, String> {
    if let Ok(params) = serde_json::to_value(&input) {
        if let Some(res) =
            try_daemon_rpc::<RestorePreset>(&state.paths, "restore.preset_save", params)
        {
            return res;
        }
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    save_restore_preset(&conn, &input).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_preset_delete(
    state: State<'_, Arc<AppState>>,
    id_or_name: String,
) -> Result<bool, String> {
    if let Some(res) = try_daemon_rpc::<bool>(
        &state.paths,
        "restore.preset_delete",
        serde_json::json!({ "id_or_name": id_or_name }),
    ) {
        return res;
    }
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    delete_restore_preset(&conn, &id_or_name).map_err(|e| e.to_string())
}

#[tauri::command]
fn consume_initial_deep_link(state: State<'_, Arc<AppState>>) -> Option<String> {
    state.initial_deep_link.lock().unwrap().take()
}

#[tauri::command]
fn license_status(state: State<'_, Arc<AppState>>) -> Result<LicenseStatus, String> {
    if let Some(res) =
        try_daemon_rpc::<LicenseStatus>(&state.paths, "license.status", serde_json::json!({}))
    {
        return res;
    }
    let cfg = state.cfg.lock().unwrap().clone();
    Ok(load_license_status(&cfg))
}

#[tauri::command]
fn license_activate(state: State<'_, Arc<AppState>>, key: String) -> Result<LicenseStatus, String> {
    if let Some(res) = try_daemon_rpc::<LicenseStatus>(
        &state.paths,
        "license.activate",
        serde_json::json!({ "key": key }),
    ) {
        return res;
    }
    let mut cfg = state.cfg.lock().unwrap();
    activate_license(&mut cfg, &state.paths.config_file, &key).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_locale(state: State<'_, Arc<AppState>>, locale: String) -> Result<bool, String> {
    let mut cfg = state.cfg.lock().unwrap();
    cfg.locale = if locale == "zh-CN" {
        "zh-CN".to_string()
    } else {
        "en".to_string()
    };
    cfg.save(&state.paths.config_file)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
fn set_onboarding_done(state: State<'_, Arc<AppState>>, done: bool) -> Result<bool, String> {
    let mut cfg = state.cfg.lock().unwrap();
    cfg.onboarding_done = done;
    cfg.save(&state.paths.config_file)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
fn set_paused(state: State<'_, Arc<AppState>>, paused: bool) -> Result<bool, String> {
    state.paused.store(paused, Ordering::SeqCst);
    let _ = try_daemon_rpc::<serde_json::Value>(
        &state.paths,
        "daemon.pause",
        serde_json::json!({ "paused": paused }),
    );
    Ok(paused)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn toggle_popover_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

fn main() {
    let initial_deep_link = std::env::args().find(|a| a.starts_with("sync-safe-vault://"));
    let shared_state = Arc::new(AppState::new(initial_deep_link));
    let launched_autostart = std::env::args().any(|a| a == "--autostart");

    tauri::Builder::default()
        .manage(shared_state)
        .setup(move |app| {
            let show_item = MenuItem::with_id(app, "show", "Open SyncSafeVault", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            let mut builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("SyncSafeVault — Local Zero-Data-Loss Vault")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_popover_window(tray.app_handle());
                    }
                });

            if let Ok(icon) =
                tauri::image::Image::from_bytes(include_bytes!("../icons/tray-icon.png"))
            {
                builder = builder.icon(icon);
            } else if let Some(icon) = app.default_window_icon() {
                builder = builder.icon(icon.clone());
            }
            let _ = builder.build(app)?;

            // Remain hidden in menu bar when launched via SMAppService / --autostart.
            if let Some(win) = app.get_webview_window("main") {
                if launched_autostart {
                    let _ = win.hide();
                } else {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_state,
            get_health_all,
            add_watch_root,
            remove_watch_root,
            create_snapshot,
            list_alerts,
            ack_alert,
            snooze_root,
            trash_scan_start,
            trash_query,
            restore_preview,
            restore_start,
            restore_pause,
            restore_resume,
            restore_cancel,
            restore_status,
            conflicts_list,
            conflicts_diff,
            conflicts_merge_preview,
            conflicts_resolve,
            get_ipc_socket_path,
            doctor_run,
            get_login_item_status,
            set_login_item_enabled,
            open_fda_settings,
            license_status,
            license_activate,
            replica_status,
            replica_verify,
            snapshot_status,
            restore_presets_list,
            restore_preset_save,
            restore_preset_delete,
            consume_initial_deep_link,
            set_locale,
            set_onboarding_done,
            set_paused,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SyncSafeVault Tauri app");
}
