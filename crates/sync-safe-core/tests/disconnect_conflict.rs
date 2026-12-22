use std::fs;
use sync_safe_core::config::StorePaths;
use sync_safe_core::conflict::{diff_conflict, quarantine_conflict, resolve_conflict};
use sync_safe_core::db::{add_watched_root, get_snapshot, list_alerts, open_store_db};
use sync_safe_core::health::{evaluate_and_record_health, HealthProbeEnv};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::watchdog::WatchdogState;
use sync_safe_core::ChunkStore;

struct FakeProbeEnv {
    obsidian_running: bool,
    network_online: bool,
    now_s: i64,
}

impl HealthProbeEnv for FakeProbeEnv {
    fn is_process_running(&self, name: &str) -> bool {
        name == "Obsidian" && self.obsidian_running
    }
    fn is_network_online(&self) -> bool {
        self.network_online
    }
    fn now_sec(&self) -> i64 {
        self.now_s
    }
}

/// Tests `FR-01`, `FR-02`, `FR-07` (`EN-RF-029`):
/// - Online silent disconnect emits alert (coalesced) & auto-pins pre-incident snapshot.
/// - Offline mode suppresses silent-disconnect alerts (zero false positives).
/// - Conflict quarantine preserves both copies in `.ssv-conflicts/`, renders unified diff,
///   and `local` / `incoming` / `both` resolutions retain losing copy inside snapshots.
#[test]
fn simulated_obsidian_disconnect_offline_suppression_and_conflict_quarantine() {
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    let vault_dir = tmp.path().join("obsidian_vault");
    fs::create_dir_all(vault_dir.join(".obsidian")).unwrap();
    let note_path = vault_dir.join("journal.md");
    let hb_path = vault_dir.join(".obsidian/sync.log");
    fs::write(&note_path, "# Day 1\nLocal line A\nLocal line B\n").unwrap();
    fs::write(&hb_path, "sync ok").unwrap();

    let hb_mtime = fs::metadata(&hb_path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: vault_dir.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: Some(".obsidian/*.log".into()),
            ignore_globs: None,
            disconnect_threshold_sec: Some(900),
            burst_delete_count: Some(50),
            burst_window_sec: Some(10),
            quota_bytes: None,
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();
    let snap = create_snapshot(&conn, &store, &root.id, "manual", false, &[])
        .unwrap()
        .snapshot;

    let mut wd = WatchdogState::new();

    // 1. Offline mode (airplane mode) with stale heartbeat (> 2000s old) -> MUST emit ZERO alerts.
    let offline_env = FakeProbeEnv {
        obsidian_running: false,
        network_online: false,
        now_s: hb_mtime + 2000,
    };
    let (_h_off, sample_off) = evaluate_and_record_health(&conn, &root.id, &offline_env).unwrap();
    let alert_off = wd.evaluate_disconnect(&conn, &sample_off, true, false).unwrap();
    assert!(alert_off.is_none(), "offline mode must suppress silent-disconnect alert");
    assert_eq!(list_alerts(&conn, true).unwrap().len(), 0);

    // 2. Online mode with stale heartbeat (> 2000s old) while user edits -> MUST emit alert and auto-pin snapshot.
    let online_env = FakeProbeEnv {
        obsidian_running: false,
        network_online: true,
        now_s: hb_mtime + 2000,
    };
    let (h_on, sample_on) = evaluate_and_record_health(&conn, &root.id, &online_env).unwrap();
    assert_eq!(h_on.health_state, "stale");
    let a1 = wd
        .evaluate_disconnect(&conn, &sample_on, true, false)
        .unwrap()
        .expect("online silent disconnect must alert");
    assert_eq!(a1.kind, "silent_disconnect");
    assert!(get_snapshot(&conn, &snap.id).unwrap().pinned);

    // Second probe 5s later coalesces into the SAME alert row.
    let a2 = wd
        .evaluate_disconnect(&conn, &sample_on, true, false)
        .unwrap()
        .unwrap();
    assert_eq!(a1.id, a2.id);
    assert_eq!(list_alerts(&conn, true).unwrap().len(), 1);

    // 3. Reconnect overwrite triggers conflict quarantine (both versions preserved in .ssv-conflicts/).
    let local_bytes = b"# Day 1\nLocal edited paragraph\nShared line\n";
    let incoming_bytes = b"# Day 1\nRemote overwritten paragraph\nShared line\n";
    let c1 = quarantine_conflict(
        &conn,
        &store,
        &root.id,
        "journal.md",
        local_bytes,
        incoming_bytes,
        false,
    )
    .unwrap();
    assert!(std::path::Path::new(&c1.quarantine_dir).join("meta.json").exists());
    assert!(std::path::Path::new(&c1.quarantine_dir).join("local.md").exists());
    assert!(std::path::Path::new(&c1.quarantine_dir).join("incoming.md").exists());

    // Diff renders accurate unified text diff.
    let diff = diff_conflict(&conn, &c1.id).unwrap();
    assert!(!diff.is_binary);
    assert!(!diff.too_large);
    let udiff = diff.unified_diff.expect("unified diff expected");
    assert!(udiff.contains("-Local edited paragraph"));
    assert!(udiff.contains("+Remote overwritten paragraph"));

    // Resolve keeping LOCAL -> live file matches local, losing incoming preserved in snapshots.
    let r1 = resolve_conflict(&conn, &store, &c1.id, "local").unwrap();
    assert_eq!(r1.resolution.as_deref(), Some("local"));
    assert_eq!(fs::read(&note_path).unwrap(), local_bytes);
    let losing_inc: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM file_entries WHERE rel_path = 'journal.md.losing-incoming'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(losing_inc >= 1);

    // Test Keep INCOMING preserves losing local copy in snapshots.
    let c2 = quarantine_conflict(
        &conn,
        &store,
        &root.id,
        "journal.md",
        local_bytes,
        incoming_bytes,
        false,
    )
    .unwrap();
    resolve_conflict(&conn, &store, &c2.id, "incoming").unwrap();
    assert_eq!(fs::read(&note_path).unwrap(), incoming_bytes);
    let losing_loc: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM file_entries WHERE rel_path = 'journal.md.losing-local'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(losing_loc >= 1);

    // Test Keep BOTH leaves incoming at primary path and local as side-by-side copy.
    let c3 = quarantine_conflict(
        &conn,
        &store,
        &root.id,
        "journal.md",
        local_bytes,
        incoming_bytes,
        false,
    )
    .unwrap();
    resolve_conflict(&conn, &store, &c3.id, "both").unwrap();
    let has_side_by_side = fs::read_dir(&vault_dir)
        .unwrap()
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("journal.conflict-local-")
        });
    assert!(has_side_by_side, "Keep Both must write side-by-side local copy");
}
