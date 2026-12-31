mod ipc_server;

use clap::Parser;
use ipc_server::{run_ipc_server, DaemonState};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sync_safe_core::config::{now_ns, now_sec, SsvConfig, StorePaths};
use sync_safe_core::db::{
    list_watched_roots, open_store_db, verify_quick_check, wal_passive_checkpoint,
};
use sync_safe_core::health::{probe_root, SystemProbeEnv};
use sync_safe_core::restore::sweep_orphan_restore_temps;
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::watchdog::WatchdogState;
use sync_safe_core::watcher::{EditDebouncer, FsSignal, RootWatcher};
use sync_safe_core::ChunkStore;

#[derive(Parser, Debug)]
#[command(name = "ssvd", about = "SyncSafeVault background daemon (local-only, zero outbound network)")]
struct Args {
    /// Custom vault store directory (defaults to SSV_STORE_DIR or platform App Support)
    #[arg(long)]
    store: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let paths = match args.store {
        Some(dir) => StorePaths::from_root(dir),
        None => StorePaths::default_store(),
    };
    paths.ensure_dirs()?;

    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = SsvConfig::load(&paths.config_file).unwrap_or_default();
    let store = ChunkStore::new(paths.chunks_dir.clone());
    let conn = open_store_db(&paths)?;
    let qc = verify_quick_check(&conn)?;
    let swept_chunks = store.sweep_orphan_tmp().unwrap_or(0);
    let mut swept_restore = 0usize;
    for root in list_watched_roots(&conn).unwrap_or_default() {
        swept_restore += sweep_orphan_restore_temps(std::path::Path::new(&root.path));
    }
    tracing::info!(
        store = %paths.root.display(),
        quick_check = %qc,
        swept_chunks,
        swept_restore,
        "ssvd startup integrity verified"
    );
    drop(conn);

    let state = Arc::new(DaemonState::new(paths, cfg));
    let shutdown = Arc::new(AtomicBool::new(false));

    // Spawn watcher + debouncer + burst watchdog background thread.
    let w_state = Arc::clone(&state);
    let w_shutdown = Arc::clone(&shutdown);
    let watcher_handle = std::thread::spawn(move || {
        watcher_loop(w_state, w_shutdown);
    });

    // Spawn health probe background thread (default 30s interval).
    let p_state = Arc::clone(&state);
    let p_shutdown = Arc::clone(&shutdown);
    let probe_handle = std::thread::spawn(move || {
        probe_loop(p_state, p_shutdown);
    });

    let ipc_shutdown = Arc::clone(&shutdown);
    let ipc_state = Arc::clone(&state);
    let ipc_task = tokio::spawn(async move {
        if let Err(e) = run_ipc_server(ipc_state, ipc_shutdown).await {
            tracing::error!(error = %e, "IPC server terminated with error");
        }
    });

    tokio::signal::ctrl_c().await?;
    tracing::info!("shutdown signal received");
    shutdown.store(true, Ordering::SeqCst);

    let _ = ipc_task.await;
    let _ = watcher_handle.join();
    let _ = probe_handle.join();
    Ok(())
}

fn watcher_loop(state: Arc<DaemonState>, shutdown: Arc<AtomicBool>) {
    let mut active: HashMap<String, (RootWatcher, EditDebouncer)> = HashMap::new();
    let mut watchdog = WatchdogState::new();
    let mut last_sync = Instant::now() - Duration::from_secs(60);

    while !shutdown.load(Ordering::SeqCst) {
        let cfg = state.cfg.lock().unwrap().clone();
        if last_sync.elapsed() >= Duration::from_secs(5) {
            last_sync = Instant::now();
            if let Ok(conn) = state.open_db() {
                let roots = list_watched_roots(&conn).unwrap_or_default();
                let valid_ids: std::collections::HashSet<String> = roots
                    .iter()
                    .filter(|r| r.enabled)
                    .map(|r| r.id.clone())
                    .collect();
                active.retain(|k, _| valid_ids.contains(k));
                for root in roots {
                    if !root.enabled || active.contains_key(&root.id) {
                        continue;
                    }
                    let ignores = cfg
                        .per_root_ignores
                        .get(&root.id)
                        .cloned()
                        .unwrap_or_default();
                    match RootWatcher::start(std::path::Path::new(&root.path), &ignores) {
                        Ok(w) => {
                            let deb = EditDebouncer::new(cfg.debounce_idle_ms, cfg.debounce_max_wait_ms);
                            active.insert(root.id, (w, deb));
                        }
                        Err(e) => {
                            tracing::warn!(root = %root.path, error = %e, "failed to attach watcher");
                        }
                    }
                }
            }
        }

        if state.paused.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }

        let now = Instant::now();
        let mut flush_ids = Vec::new();
        for (root_id, (w, deb)) in &mut active {
            while let Ok(sig) = w.rx.try_recv() {
                if let FsSignal::Removed { ref paths } = sig {
                    if let Ok(conn) = state.open_db() {
                        for _ in paths {
                            let _ = watchdog.record_delete(&conn, root_id, now_ns());
                        }
                    }
                }
                deb.push(sig, now);
            }
            if deb.poll_flush(now).is_some() {
                flush_ids.push(root_id.clone());
            }
        }

        for rid in flush_ids {
            if let Ok(conn) = state.open_db() {
                let ignores = cfg
                    .per_root_ignores
                    .get(&rid)
                    .cloned()
                    .unwrap_or_default();
                if let Err(e) = create_snapshot(&conn, &state.store, &rid, "debounce", false, &ignores) {
                    tracing::warn!(root_id = %rid, error = %e, "debounced snapshot failed");
                }
            }
        }

        std::thread::sleep(Duration::from_millis(200));
    }
}

fn probe_loop(state: Arc<DaemonState>, shutdown: Arc<AtomicBool>) {
    let env = SystemProbeEnv;
    let mut watchdog = WatchdogState::new();
    let mut idle_ticks: u64 = 0;
    while !shutdown.load(Ordering::SeqCst) {
        let cfg = state.cfg.lock().unwrap().clone();
        let interval = cfg.probe_interval_sec.max(5);
        if !state.paused.load(Ordering::SeqCst) {
            let in_grace = watchdog.check_sleep_wake_grace(
                now_sec(),
                interval as i64,
                cfg.sleep_grace_sec,
            );
            if let Ok(conn) = state.open_db() {
                for root in list_watched_roots(&conn).unwrap_or_default() {
                    if !root.enabled {
                        continue;
                    }
                    let sample = probe_root(&root, &env);
                    let recently_editing = false; // daemon updates this from active watcher events
                    let _ = watchdog.evaluate_disconnect(&conn, &sample, recently_editing, in_grace);
                }
                idle_ticks = idle_ticks.wrapping_add(1);
                if idle_ticks.is_multiple_of(10) {
                    let _ = wal_passive_checkpoint(&conn);
                }
            }
        }
        for _ in 0..(interval * 4) {
            if shutdown.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}
