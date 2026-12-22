#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use sync_safe_core::config::{now_ns, SsvConfig, StorePaths};
use sync_safe_core::conflict::{diff_conflict, preview_merge_conflict, resolve_conflict};
use sync_safe_core::db::{get_restore_job_status, open_store_db};
use sync_safe_core::doctor::run_doctor;
use sync_safe_core::health::{get_all_health, SystemProbeEnv};
use sync_safe_core::ipc_types::{
    AlertRecord, ConflictDiff, ConflictMergePreview, ConflictRecord, DashboardState, DoctorReport,
    LicenseStatus, RestoreJobStatus, RestorePreviewSpec, RestorePreviewSummary, SnapshotRecord,
    TrashCursor, TrashQueryFilter, TrashQueryResponse, TrashScanResult, WatchAddRequest,
    WatchHealth, WatchedRoot,
};
use sync_safe_core::license::{activate_license, load_license_status};
use sync_safe_core::restore::{
    cancel_restore_job, execute_restore_job, pause_restore_job, preview_restore,
};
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
}

impl AppState {
    fn new() -> Self {
        let paths = StorePaths::default_store();
        let _ = paths.ensure_dirs();
        let cfg = SsvConfig::load(&paths.config_file).unwrap_or_default();
        let store = ChunkStore::new(paths.chunks_dir.clone());
        Self {
            paths,
            store,
            cfg: Mutex::new(cfg),
            paused: AtomicBool::new(false),
        }
    }
}

#[tauri::command]
fn get_dashboard_state(state: State<'_, Arc<AppState>>) -> Result<DashboardState, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let probe = SystemProbeEnv;
    let health = get_all_health(&conn, &probe).map_err(|e| e.to_string())?;
    let open_alerts = sync_safe_core::db::list_alerts(&conn, true).map_err(|e| e.to_string())?.len() as i64;
    let open_conflicts = sync_safe_core::db::list_conflicts(&conn, true).map_err(|e| e.to_string())?.len() as i64;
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
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::add_watched_root(
        &conn,
        &WatchAddRequest {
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
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_watch_root(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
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
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::list_alerts(&conn, open_only).map_err(|e| e.to_string())
}

#[tauri::command]
fn ack_alert(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::ack_alert(&conn, &id, now_ns()).map_err(|e| e.to_string())
}

#[tauri::command]
fn snooze_root(state: State<'_, Arc<AppState>>, root_id: String, seconds: i64) -> Result<bool, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::snooze_root(&conn, &root_id, now_ns() + seconds.saturating_mul(1_000_000_000))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn trash_scan_start(
    state: State<'_, Arc<AppState>>,
    sources: Vec<String>,
) -> Result<TrashScanResult, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let eff_sources = if sources.is_empty() {
        vec!["trash".to_string()]
    } else {
        sources
    };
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
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    query_trash(&conn, &scan_id, &filters, cursor.as_ref(), limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_preview(
    state: State<'_, Arc<AppState>>,
    spec: RestorePreviewSpec,
) -> Result<RestorePreviewSummary, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    preview_restore(&conn, &spec).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_start(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let workers = state.cfg.lock().unwrap().default_workers;
    execute_restore_job(&conn, &state.store, &job_id, workers, None, None).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_pause(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    pause_restore_job(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_resume(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    let workers = state.cfg.lock().unwrap().default_workers;
    execute_restore_job(&conn, &state.store, &job_id, workers, None, None).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_cancel(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    cancel_restore_job(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_status(state: State<'_, Arc<AppState>>, job_id: String) -> Result<RestoreJobStatus, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    get_restore_job_status(&conn, &job_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_list(
    state: State<'_, Arc<AppState>>,
    open_only: bool,
) -> Result<Vec<ConflictRecord>, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    sync_safe_core::db::list_conflicts(&conn, open_only).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_diff(state: State<'_, Arc<AppState>>, id: String) -> Result<ConflictDiff, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    diff_conflict(&conn, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn conflicts_merge_preview(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<ConflictMergePreview, String> {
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
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    resolve_conflict(&conn, &state.store, &id, &policy).map_err(|e| e.to_string())
}

#[tauri::command]
fn doctor_run(state: State<'_, Arc<AppState>>, paths: Vec<String>) -> Result<DoctorReport, String> {
    let conn = open_store_db(&state.paths).map_err(|e| e.to_string())?;
    run_doctor(&conn, &state.paths.root, &paths).map_err(|e| e.to_string())
}

#[tauri::command]
fn license_status(state: State<'_, Arc<AppState>>) -> Result<LicenseStatus, String> {
    let cfg = state.cfg.lock().unwrap().clone();
    Ok(load_license_status(&cfg))
}

#[tauri::command]
fn license_activate(state: State<'_, Arc<AppState>>, key: String) -> Result<LicenseStatus, String> {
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
    Ok(paused)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn main() {
    let shared_state = Arc::new(AppState::new());

    tauri::Builder::default()
        .manage(shared_state)
        .setup(|app| {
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
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            if win.is_visible().unwrap_or(false) {
                                let _ = win.hide();
                            } else {
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                        }
                    }
                });

            if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-icon.png")) {
                builder = builder.icon(icon);
            } else if let Some(icon) = app.default_window_icon() {
                builder = builder.icon(icon.clone());
            }
            let _ = builder.build(app)?;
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
            license_status,
            license_activate,
            set_locale,
            set_onboarding_done,
            set_paused,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SyncSafeVault Tauri app");
}
