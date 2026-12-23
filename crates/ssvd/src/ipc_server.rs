use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use sync_safe_core::config::{now_ns, SsvConfig, StorePaths};
use sync_safe_core::conflict::{diff_conflict, preview_merge_conflict, resolve_conflict};
use sync_safe_core::db::{
    ack_alert, add_watched_root, delete_restore_preset, get_restore_job_status, list_alerts,
    list_conflicts, list_restore_presets, list_snapshots, list_watched_roots, remove_watched_root,
    save_restore_preset, set_watched_root_enabled, snooze_root, update_root_quota,
};
use sync_safe_core::diagnostics::export_diagnostics_with_context;
use sync_safe_core::doctor::run_doctor;
use sync_safe_core::health::{get_all_health, SystemProbeEnv};
use sync_safe_core::ipc_transport::{
    read_frame_async, write_frame_async, IpcListener, IpcStream,
};
use sync_safe_core::ipc_types::{
    DashboardState, RestorePresetInput, RestorePreviewSpec, RpcRequest, RpcResponse, TrashCursor,
    TrashQueryFilter, WatchAddRequest,
};
use sync_safe_core::license::{activate_license, load_license_status};
use sync_safe_core::recipes::{apply_recipe, detect_recipes_with_watched, list_recipes};
use sync_safe_core::replica::{
    get_replica_status, load_replica_config, push_replica, resolve_replica_keys, verify_replica,
    LocalDirBackend,
};
use sync_safe_core::restore::{
    cancel_restore_job, execute_restore_job, pause_restore_job, preview_restore,
};
use sync_safe_core::snapshot::{
    create_snapshot, diff_snapshots, pin_snapshot, run_gc, snapshot_status,
};
use sync_safe_core::trash::{query_trash, scan_sources};
use sync_safe_core::ChunkStore;

pub struct DaemonState {
    pub paths: StorePaths,
    pub store: ChunkStore,
    pub cfg: Mutex<SsvConfig>,
    pub paused: AtomicBool,
    pub restore_stop_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub started_at: Instant,
}

impl DaemonState {
    pub fn new(paths: StorePaths, cfg: SsvConfig) -> Self {
        let store = ChunkStore::new(paths.chunks_dir.clone());
        Self {
            paths,
            store,
            cfg: Mutex::new(cfg),
            paused: AtomicBool::new(false),
            restore_stop_flags: Mutex::new(HashMap::new()),
            started_at: Instant::now(),
        }
    }

    pub fn open_db(&self) -> anyhow::Result<rusqlite::Connection> {
        Ok(sync_safe_core::db::open_store_db(&self.paths)?)
    }
}

pub async fn run_ipc_server(state: Arc<DaemonState>, shutdown: Arc<AtomicBool>) -> anyhow::Result<()> {
    let listener = IpcListener::bind(&state.paths)?;
    tracing::info!(
        endpoint = %listener.endpoint_display(),
        record = %listener.record_display(),
        "ssvd IPC server listening (owner-only)"
    );

    loop {
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        tokio::select! {
            accept_res = listener.accept() => {
                match accept_res {
                    Ok(stream) => {
                        let st = Arc::clone(&state);
                        tokio::spawn(async move {
                            if let Err(e) = handle_client(stream, st).await {
                                tracing::warn!(error = %e, "IPC client error");
                            }
                        });
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "IPC accept error");
                    }
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
        }
    }

    listener.cleanup();
    Ok(())
}

async fn handle_client(mut stream: IpcStream, state: Arc<DaemonState>) -> anyhow::Result<()> {
    loop {
        let payload = match read_frame_async(&mut stream).await {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                let err = RpcResponse::err(serde_json::Value::Null, -32600, e.to_string());
                write_frame_async(&mut stream, &err).await?;
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };

        let req: RpcRequest = match serde_json::from_slice(&payload) {
            Ok(r) => r,
            Err(e) => {
                let err = RpcResponse::err(serde_json::Value::Null, -32700, format!("parse error: {e}"));
                write_frame_async(&mut stream, &err).await?;
                continue;
            }
        };

        let st = Arc::clone(&state);
        let resp = tokio::task::spawn_blocking(move || dispatch_rpc(&st, req))
            .await
            .unwrap_or_else(|e| RpcResponse::err(serde_json::Value::Null, -32603, e.to_string()));
        write_frame_async(&mut stream, &resp).await?;
    }
}

fn dispatch_rpc(state: &DaemonState, req: RpcRequest) -> RpcResponse {
    let id = req.id.clone();
    match dispatch_inner(state, &req.method, &req.params) {
        Ok(val) => RpcResponse::ok(id, val),
        Err(e) => RpcResponse::err(id, -32000, e.to_string()),
    }
}

fn dispatch_inner(
    state: &DaemonState,
    method: &str,
    params: &serde_json::Value,
) -> anyhow::Result<serde_json::Value> {
    let conn = state.open_db()?;
    let probe = SystemProbeEnv;

    match method {
        "daemon.ping" => Ok(serde_json::json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })),
        "daemon.pause" => {
            let paused = params.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
            state.paused.store(paused, Ordering::SeqCst);
            Ok(serde_json::json!({ "paused": paused }))
        }
        "dashboard.state" => {
            let health = get_all_health(&conn, &probe)?;
            let open_alerts = list_alerts(&conn, true)?.len() as i64;
            let open_conflicts = list_conflicts(&conn, true)?.len() as i64;
            let total_store_bytes: i64 = conn.query_row(
                "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
                [],
                |r| r.get(0),
            )?;
            let total_quota_bytes: i64 = health.iter().map(|h| h.quota_bytes).sum();
            let cfg = state.cfg.lock().unwrap().clone();
            let license = load_license_status(&cfg);
            Ok(serde_json::to_value(DashboardState {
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
            })?)
        }
        "health.get_all" => Ok(serde_json::to_value(get_all_health(&conn, &probe)?)?),
        "watch.list" => Ok(serde_json::to_value(list_watched_roots(&conn)?)?),
        "watch.add" => {
            let req: WatchAddRequest = serde_json::from_value(params.clone())?;
            let added = add_watched_root(&conn, &req)?;
            if let Some(ignores) = req.ignore_globs {
                let mut cfg = state.cfg.lock().unwrap();
                cfg.per_root_ignores.insert(added.id.clone(), ignores);
                let _ = cfg.save(&state.paths.config_file);
            }
            Ok(serde_json::to_value(added)?)
        }
        "watch.remove" => {
            let rid = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            Ok(serde_json::to_value(remove_watched_root(&conn, rid)?)?)
        }
        "watch.set_enabled" => {
            let id_or_path = params
                .get("id_or_path")
                .or_else(|| params.get("id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id_or_path"))?;
            let enabled = params
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| anyhow::anyhow!("missing enabled boolean"))?;
            Ok(serde_json::to_value(set_watched_root_enabled(
                &conn,
                id_or_path,
                enabled,
            )?)?)
        }
        "recipe.list" => Ok(serde_json::to_value(list_recipes())?),
        "recipe.detect" => {
            let watched = list_watched_roots(&conn)?;
            Ok(serde_json::to_value(detect_recipes_with_watched(&watched))?)
        }
        "recipe.apply" => {
            let recipe_id = params
                .get("recipe_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing recipe_id"))?;
            let path = params
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let mut cfg = state.cfg.lock().unwrap();
            let added = apply_recipe(
                &conn,
                &mut cfg,
                &state.paths.config_file,
                recipe_id,
                path,
            )?;
            Ok(serde_json::to_value(added)?)
        }
        "config.quota" => {
            let rid = params
                .get("root_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing root_id"))?;
            let bytes = params
                .get("quota_bytes")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| anyhow::anyhow!("missing quota_bytes"))?;
            update_root_quota(&conn, rid, bytes)?;
            Ok(serde_json::json!({ "ok": true }))
        }
        "snapshot.create" => {
            let rid = params
                .get("root_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing root_id"))?;
            let reason = params.get("reason").and_then(|v| v.as_str()).unwrap_or("manual");
            let pin = params.get("pin").and_then(|v| v.as_bool()).unwrap_or(false);
            let ignores = state
                .cfg
                .lock()
                .unwrap()
                .per_root_ignores
                .get(rid)
                .cloned()
                .unwrap_or_default();
            let outcome = create_snapshot(&conn, &state.store, rid, reason, pin, &ignores)?;
            Ok(serde_json::to_value(outcome.snapshot)?)
        }
        "snapshot.list" => {
            let rid = params.get("root_id").and_then(|v| v.as_str());
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            Ok(serde_json::to_value(list_snapshots(&conn, rid, limit)?)?)
        }
        "snapshot.diff" => {
            let a = params
                .get("snap_a")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing snap_a"))?;
            let b = params
                .get("snap_b")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing snap_b"))?;
            Ok(serde_json::to_value(diff_snapshots(&conn, a, b)?)?)
        }
        "snapshot.pin" => {
            let id = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            let pinned = params.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true);
            Ok(serde_json::to_value(pin_snapshot(&conn, id, pinned)?)?)
        }
        "snapshot.gc" => {
            let dry_run = params.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);
            let cfg = state.cfg.lock().unwrap().clone();
            let grace = params
                .get("grace_sec")
                .and_then(|v| v.as_i64())
                .unwrap_or(cfg.gc_grace_sec);
            Ok(serde_json::to_value(run_gc(
                &conn,
                &state.store,
                &cfg.retention,
                grace,
                dry_run,
            )?)?)
        }
        "snapshot.status" => Ok(serde_json::to_value(snapshot_status(&conn, &state.store)?)?),
        "alerts.list" => {
            let open_only = params
                .get("open_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(serde_json::to_value(list_alerts(&conn, open_only)?)?)
        }
        "alerts.ack" => {
            let id = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            Ok(serde_json::to_value(ack_alert(&conn, id, now_ns())?)?)
        }
        "alerts.snooze" => {
            let rid = params
                .get("root_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing root_id"))?;
            let seconds = params.get("seconds").and_then(|v| v.as_i64()).unwrap_or(1800);
            let until = now_ns() + seconds.saturating_mul(1_000_000_000);
            Ok(serde_json::to_value(snooze_root(&conn, rid, until)?)?)
        }
        "trash.scan_start" => {
            let sources: Vec<String> = params
                .get("sources")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_else(|| vec!["trash".to_string()]);
            Ok(serde_json::to_value(scan_sources(&conn, &sources)?)?)
        }
        "trash.query" => {
            let scan_id = params
                .get("scan_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing scan_id"))?;
            let filters: TrashQueryFilter = params
                .get("filters")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let cursor: Option<TrashCursor> = params
                .get("cursor")
                .and_then(|v| {
                    if v.is_null() {
                        None
                    } else {
                        serde_json::from_value(v.clone()).ok()
                    }
                });
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(200) as usize;
            Ok(serde_json::to_value(query_trash(
                &conn,
                scan_id,
                &filters,
                cursor.as_ref(),
                limit,
            )?)?)
        }
        "restore.preview" => {
            let spec: RestorePreviewSpec = serde_json::from_value(params.clone())?;
            Ok(serde_json::to_value(preview_restore(&conn, &spec)?)?)
        }
        "restore.start" | "restore.resume" => {
            let job_id = params
                .get("job_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing job_id"))?;
            let workers = params
                .get("workers")
                .and_then(|v| v.as_u64())
                .map(|w| w as usize)
                .unwrap_or_else(|| state.cfg.lock().unwrap().default_workers);
            let stop_flag = Arc::new(AtomicBool::new(false));
            state
                .restore_stop_flags
                .lock()
                .unwrap()
                .insert(job_id.to_string(), Arc::clone(&stop_flag));
            let res = execute_restore_job(&conn, &state.store, job_id, workers, Some(&stop_flag), None)?;
            state.restore_stop_flags.lock().unwrap().remove(job_id);
            Ok(serde_json::to_value(res)?)
        }
        "restore.pause" => {
            let job_id = params
                .get("job_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing job_id"))?;
            if let Some(flag) = state.restore_stop_flags.lock().unwrap().get(job_id) {
                flag.store(true, Ordering::SeqCst);
            }
            Ok(serde_json::to_value(pause_restore_job(&conn, job_id)?)?)
        }
        "restore.cancel" => {
            let job_id = params
                .get("job_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing job_id"))?;
            if let Some(flag) = state.restore_stop_flags.lock().unwrap().get(job_id) {
                flag.store(true, Ordering::SeqCst);
            }
            Ok(serde_json::to_value(cancel_restore_job(&conn, job_id)?)?)
        }
        "restore.status" => {
            let job_id = params
                .get("job_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing job_id"))?;
            Ok(serde_json::to_value(get_restore_job_status(&conn, job_id)?)?)
        }
        "restore.presets_list" => Ok(serde_json::to_value(list_restore_presets(&conn)?)?),
        "restore.preset_save" => {
            let input: RestorePresetInput = serde_json::from_value(params.clone())?;
            Ok(serde_json::to_value(save_restore_preset(&conn, &input)?)?)
        }
        "restore.preset_delete" => {
            let id_or_name = params
                .get("id_or_name")
                .or_else(|| params.get("id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id_or_name"))?;
            Ok(serde_json::to_value(delete_restore_preset(
                &conn,
                id_or_name,
            )?)?)
        }
        "conflicts.list" => {
            let open_only = params
                .get("open_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(serde_json::to_value(list_conflicts(&conn, open_only)?)?)
        }
        "conflicts.diff" => {
            let id = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            Ok(serde_json::to_value(diff_conflict(&conn, id)?)?)
        }
        "conflicts.merge_preview" => {
            let id = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            Ok(serde_json::to_value(preview_merge_conflict(
                &conn,
                &state.store,
                id,
            )?)?)
        }
        "conflicts.resolve" => {
            let id = params
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing id"))?;
            let policy = params
                .get("policy")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing policy"))?;
            Ok(serde_json::to_value(resolve_conflict(
                &conn,
                &state.store,
                id,
                policy,
            )?)?)
        }
        "replica.status" => Ok(serde_json::to_value(get_replica_status(&conn, &state.paths)?)?),
        "replica.push" => {
            let cfg = load_replica_config(&conn)?
                .ok_or_else(|| anyhow::anyhow!("replica not configured"))?;
            let pw = params.get("passphrase").and_then(|v| v.as_str());
            let keys = resolve_replica_keys(&state.paths, &cfg, pw)?;
            if cfg.backend == "local_dir" {
                let backend = LocalDirBackend::new(&cfg.target_path);
                Ok(serde_json::to_value(push_replica(
                    &conn,
                    &state.store,
                    &backend,
                    &keys,
                )?)?)
            } else {
                #[cfg(feature = "s3-replica")]
                {
                    let creds = sync_safe_core::replica_remote::resolve_remote_credentials(
                        &state.paths,
                        &cfg,
                        None,
                    )?;
                    let backend =
                        sync_safe_core::replica_remote::open_remote_backend(&cfg, &creds)?;
                    Ok(serde_json::to_value(
                        sync_safe_core::replica::push_replica_streaming(
                            &conn,
                            &state.store,
                            backend.as_ref(),
                            &keys,
                        )?,
                    )?)
                }
                #[cfg(not(feature = "s3-replica"))]
                {
                    Err(anyhow::anyhow!(
                        "remote replica backend '{}' requires building ssvd with --features s3-replica",
                        cfg.backend
                    ))
                }
            }
        }
        "replica.verify" => {
            let cfg = load_replica_config(&conn)?
                .ok_or_else(|| anyhow::anyhow!("replica not configured"))?;
            let pw = params.get("passphrase").and_then(|v| v.as_str());
            let keys = resolve_replica_keys(&state.paths, &cfg, pw)?;
            if cfg.backend == "local_dir" {
                let backend = LocalDirBackend::new(&cfg.target_path);
                Ok(serde_json::to_value(verify_replica(
                    Some(&conn),
                    &backend,
                    &keys,
                )?)?)
            } else {
                #[cfg(feature = "s3-replica")]
                {
                    let creds = sync_safe_core::replica_remote::resolve_remote_credentials(
                        &state.paths,
                        &cfg,
                        None,
                    )?;
                    let backend =
                        sync_safe_core::replica_remote::open_remote_backend(&cfg, &creds)?;
                    Ok(serde_json::to_value(
                        sync_safe_core::replica::verify_replica_streaming(
                            Some(&conn),
                            backend.as_ref(),
                            &keys,
                        )?,
                    )?)
                }
                #[cfg(not(feature = "s3-replica"))]
                {
                    Err(anyhow::anyhow!(
                        "remote replica backend '{}' requires building ssvd with --features s3-replica",
                        cfg.backend
                    ))
                }
            }
        }
        "doctor.run" => {
            let paths: Vec<String> = params
                .get("paths")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            Ok(serde_json::to_value(run_doctor(
                &conn,
                &state.paths.root,
                &paths,
            )?)?)
        }
        "license.status" => {
            let cfg = state.cfg.lock().unwrap().clone();
            Ok(serde_json::to_value(load_license_status(&cfg))?)
        }
        "license.activate" => {
            let key = params
                .get("key")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("missing key"))?;
            let mut cfg = state.cfg.lock().unwrap();
            let status = activate_license(&mut cfg, &state.paths.config_file, key)?;
            Ok(serde_json::to_value(status)?)
        }
        "diagnostics.export" => {
            let include_paths = params
                .get("include_paths")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let cfg = state.cfg.lock().unwrap().clone();
            Ok(serde_json::to_value(export_diagnostics_with_context(
                &conn,
                &cfg,
                &state.paths,
                state.started_at.elapsed().as_secs(),
                include_paths,
            )?)?)
        }
        other => Err(anyhow::anyhow!("unknown RPC method: {other}")),
    }
}
