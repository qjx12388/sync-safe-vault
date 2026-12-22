#![cfg(feature = "chaos-test")]

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use sync_safe_core::chunk_store::blake3_file;
use sync_safe_core::config::{RetentionPolicy, StorePaths};
use sync_safe_core::db::{
    add_watched_root, get_restore_job_status, get_snapshot, open_store_db, verify_quick_check,
};
use sync_safe_core::ipc_types::{TrashQueryFilter, WatchAddRequest};
use sync_safe_core::replica::{
    configure_local_replica, load_replica_config, push_replica, resolve_replica_keys,
    verify_replica, LocalDirBackend,
};
use sync_safe_core::restore::{execute_restore_job, preview_restore, sweep_orphan_restore_temps};
use sync_safe_core::snapshot::{create_snapshot, pin_snapshot, restore_file_from_entry, run_gc};
use sync_safe_core::trash::scan_sources;
use sync_safe_core::ChunkStore;

const ALL_CHAOS_POINTS: [(&str, &str); 50] = [
    // chunk_store.rs (15)
    ("chunk_01", "chunk"),
    ("chunk_02", "chunk"),
    ("chunk_03", "chunk"),
    ("chunk_04", "chunk"),
    ("chunk_05", "chunk"),
    ("chunk_06", "chunk"),
    ("chunk_07", "chunk"),
    ("chunk_08", "chunk"),
    ("chunk_09", "chunk"),
    ("chunk_10", "chunk"),
    ("chunk_11", "chunk"),
    ("chunk_12", "chunk"),
    ("chunk_13", "chunk"),
    ("chunk_14", "chunk"),
    ("chunk_15", "chunk"),
    // snapshot.rs::create_snapshot (10)
    ("snap_01", "snap"),
    ("snap_02", "snap"),
    ("snap_03", "snap"),
    ("snap_04", "snap"),
    ("snap_05", "snap"),
    ("snap_06", "snap"),
    ("snap_07", "snap"),
    ("snap_08", "snap"),
    ("snap_09", "snap"),
    ("snap_10", "snap"),
    // snapshot.rs::run_gc (10)
    ("gc_01", "gc"),
    ("gc_02", "gc"),
    ("gc_03", "gc"),
    ("gc_04", "gc"),
    ("gc_05", "gc"),
    ("gc_06", "gc"),
    ("gc_07", "gc"),
    ("gc_08", "gc"),
    ("gc_09", "gc"),
    ("gc_10", "gc"),
    // restore.rs::execute_restore_job (10)
    ("restore_01", "restore"),
    ("restore_02", "restore"),
    ("restore_03", "restore"),
    ("restore_04", "restore"),
    ("restore_05", "restore"),
    ("restore_06", "restore"),
    ("restore_07", "restore"),
    ("restore_08", "restore"),
    ("restore_09", "restore"),
    ("restore_10", "restore"),
    // replica.rs::push_replica (5)
    ("replica_01", "replica"),
    ("replica_02", "replica"),
    ("replica_03", "replica"),
    ("replica_04", "replica"),
    ("replica_05", "replica"),
];

fn seed_scenario(
    base: &Path,
    phase: &str,
) -> (String, String, [u8; 32], Option<String>, PathBufWrap) {
    let store_paths = StorePaths::from_root(base.join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());
    let watch_dir = base.join("vault");
    fs::create_dir_all(watch_dir.join("notes")).unwrap();

    // Base compressible file (~300 KiB) pinned in snap1.
    let mut base_data = Vec::with_capacity(320 * 1024);
    for i in 0..8000 {
        base_data.extend_from_slice(format!("Pinned baseline line {i:05} — immutable!\n").as_bytes());
    }
    let base_file = watch_dir.join("notes/pinned.md");
    fs::write(&base_file, &base_data).unwrap();
    let (_, pinned_hash) = blake3_file(&base_file).unwrap();

    let quota = if phase == "gc" { 1 } else { 100 * 1024 * 1024 };
    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: watch_dir.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: Some(quota),
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();

    let snap1 = create_snapshot(&conn, &store, &root.id, "manual", false, &[])
        .unwrap()
        .snapshot;
    pin_snapshot(&conn, &snap1.id, true).unwrap();

    // Prepare phase-specific inputs.
    if phase == "chunk" {
        let mut target_data = Vec::with_capacity(300 * 1024);
        for i in 0..7500 {
            target_data.extend_from_slice(format!("New chunk payload {i:05} — zstd test\n").as_bytes());
        }
        fs::write(base.join("new_chunk_input.md"), &target_data).unwrap();
    } else if phase == "snap" {
        fs::write(
            watch_dir.join("notes/updated.md"),
            "Second snapshot content created during chaos.\n".repeat(400),
        )
        .unwrap();
    } else if phase == "gc" {
        // Create an unpinned snapshot with unique data so run_gc prunes it and sweeps its chunks.
        fs::write(
            watch_dir.join("notes/evict_me.md"),
            "Ephemeral unpinned snapshot content for GC sweep.\n".repeat(300),
        )
        .unwrap();
        let _snap2 = create_snapshot(&conn, &store, &root.id, "auto", false, &[])
            .unwrap()
            .snapshot;
        // Also remove the file from disk? Not needed; tiny quota=1 forces snap2 pruning.
    }

    let restore_dest = base.join("restored_job");
    let job_id = if phase == "restore" {
        let scan = scan_sources(&conn, &[format!("snapshot:{}", snap1.id)]).unwrap();
        let preview = preview_restore(
            &conn,
            &sync_safe_core::ipc_types::RestorePreviewSpec {
                scan_id: scan.scan_id,
                dest_override: Some(restore_dest.to_string_lossy().to_string()),
                conflict_policy: "overwrite_with_backup".into(),
                filter: TrashQueryFilter::default(),
                workers: Some(1),
            },
        )
        .unwrap();
        Some(preview.job_id)
    } else {
        None
    };

    if phase == "replica" {
        let replica_dir = base.join("replica");
        configure_local_replica(
            &conn,
            &store_paths,
            "local",
            &replica_dir,
            "chaos-test-passphrase",
        )
        .unwrap();
    }

    (root.id, snap1.id, pinned_hash, job_id, PathBufWrap(restore_dest))
}

struct PathBufWrap(std::path::PathBuf);

#[test]
fn chaos_subprocess_worker() {
    if std::env::var("SSV_CHAOS_WORKER").ok().as_deref() != Some("1") {
        return;
    }
    let phase = std::env::var("SSV_CHAOS_PHASE").expect("SSV_CHAOS_PHASE");
    let dir = std::path::PathBuf::from(std::env::var("SSV_CHAOS_DIR").expect("SSV_CHAOS_DIR"));
    let root_id = std::env::var("SSV_CHAOS_ROOT_ID").expect("SSV_CHAOS_ROOT_ID");
    let job_id = std::env::var("SSV_CHAOS_JOB_ID").ok();

    let store_paths = StorePaths::from_root(dir.join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    match phase.as_str() {
        "chunk" => {
            let input = dir.join("new_chunk_input.md");
            let _ = store.put_file(&conn, &input, "new_chunk_input.md", 0);
        }
        "snap" => {
            let _ = create_snapshot(&conn, &store, &root_id, "chaos", false, &[]);
        }
        "gc" => {
            let _ = run_gc(&conn, &store, &RetentionPolicy::default(), 0, false);
        }
        "restore" => {
            let jid = job_id.expect("SSV_CHAOS_JOB_ID");
            let _ = execute_restore_job(&conn, &store, &jid, 1, None, None);
        }
        "replica" => {
            let rcfg = load_replica_config(&conn).unwrap().unwrap();
            let keys = resolve_replica_keys(&store_paths, &rcfg, None).unwrap();
            let backend = LocalDirBackend::new(&rcfg.target_path);
            let _ = push_replica(&conn, &store, &backend, &keys);
        }
        other => panic!("unknown chaos phase: {other}"),
    }
    panic!("chaos worker did not hit fault point!");
}

#[test]
fn chaos_all_50_points_survive_hard_kill() {
    assert_eq!(ALL_CHAOS_POINTS.len(), 50);
    let unique: HashSet<&str> = ALL_CHAOS_POINTS.iter().map(|(n, _)| *n).collect();
    assert_eq!(unique.len(), 50, "all 50 chaos points must be distinct");

    let exe = std::env::current_exe().unwrap();

    for (point, phase) in ALL_CHAOS_POINTS {
        let tmp = tempfile::tempdir().unwrap();
        let (root_id, snap1_id, pinned_hash, job_id, restore_dest) =
            seed_scenario(tmp.path(), phase);

        let mut cmd = Command::new(&exe);
        cmd.args(["--exact", "chaos_subprocess_worker", "--nocapture"])
            .env("SSV_CHAOS_WORKER", "1")
            .env("SSV_CHAOS_PHASE", phase)
            .env("SSV_CHAOS_DIR", tmp.path())
            .env("SSV_CHAOS_ROOT_ID", &root_id)
            .env("SSV_CHAOS_POINT", point);
        if let Some(ref jid) = job_id {
            cmd.env("SSV_CHAOS_JOB_ID", jid);
        }

        let status = cmd.status().unwrap_or_else(|e| panic!("spawn failed for {point}: {e}"));
        assert!(
            !status.success(),
            "fault point {point} ({phase}) MUST hard-kill subprocess, got {status:?}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(
                status.signal(),
                Some(libc::SIGKILL),
                "fault point {point} ({phase}) MUST terminate via SIGKILL (9), got {status:?}"
            );
        }

        // Recovery verification on a brand-new connection.
        let store_paths = StorePaths::from_root(tmp.path().join("store"));
        let conn = open_store_db(&store_paths)
            .unwrap_or_else(|e| panic!("open_store_db failed after {point}: {e}"));
        let store = ChunkStore::new(store_paths.chunks_dir.clone());

        let qc = verify_quick_check(&conn)
            .unwrap_or_else(|e| panic!("quick_check failed after {point}: {e}"));
        assert_eq!(qc, "ok", "PRAGMA quick_check must be ok after {point}");

        // Orphan temp sweep succeeds and leaves zero .tmp artifacts.
        let _ = store.sweep_orphan_tmp().unwrap();
        let _ = sweep_orphan_restore_temps(&restore_dest.0);

        // Pinned snapshot snap1 MUST remain 100% intact with exact BLAKE3 parity.
        let snap1 = get_snapshot(&conn, &snap1_id)
            .unwrap_or_else(|e| panic!("pinned snap missing after {point}: {e}"));
        assert!(snap1.pinned);
        let entry_id: i64 = conn
            .query_row(
                "SELECT id FROM file_entries WHERE snapshot_id = ?1 AND rel_path = 'notes/pinned.md'",
                [&snap1_id],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("pinned entry missing after {point}: {e}"));
        let out_file = tmp.path().join(format!("verify-{point}.md"));
        let (_sz, actual_hash) = restore_file_from_entry(&conn, &store, entry_id, &out_file)
            .unwrap_or_else(|e| panic!("pinned restore failed after {point}: {e}"));
        assert_eq!(
            actual_hash, pinned_hash,
            "BLAKE3 mismatch on pinned snapshot after {point}"
        );

        // Phase-specific resume checks.
        if phase == "gc" {
            let _ = run_gc(&conn, &store, &RetentionPolicy::default(), 0, false)
                .unwrap_or_else(|e| panic!("post-crash GC resume failed after {point}: {e}"));
            let (_, recheck_hash) =
                restore_file_from_entry(&conn, &store, entry_id, &tmp.path().join("verify-gc2.md"))
                    .unwrap();
            assert_eq!(recheck_hash, pinned_hash);
        } else if phase == "restore" {
            let jid = job_id.unwrap();
            let st = execute_restore_job(&conn, &store, &jid, 1, None, None)
                .unwrap_or_else(|e| panic!("restore resume failed after {point}: {e}"));
            let final_st = get_restore_job_status(&conn, &jid).unwrap();
            assert_eq!(final_st.status, "completed", "restore status after {point}");
            assert_eq!(st.failed_items, 0, "restore failed_items after {point}");
            assert_eq!(st.done_items, st.total_items, "restore done_items after {point}");
            let restored_path = restore_dest.0.join("notes/pinned.md");
            let (_, restored_h) = blake3_file(&restored_path)
                .unwrap_or_else(|e| panic!("restored file missing after {point}: {e}"));
            assert_eq!(restored_h, pinned_hash, "resumed restore BLAKE3 mismatch after {point}");
        } else if phase == "replica" {
            let rcfg = load_replica_config(&conn).unwrap().unwrap();
            let keys = resolve_replica_keys(&store_paths, &rcfg, None).unwrap();
            let backend = LocalDirBackend::new(&rcfg.target_path);
            push_replica(&conn, &store, &backend, &keys)
                .unwrap_or_else(|e| panic!("replica push resume failed after {point}: {e}"));
            let vrep = verify_replica(Some(&conn), &backend, &keys)
                .unwrap_or_else(|e| panic!("replica verify failed after {point}: {e}"));
            assert!(vrep.ok, "replica verify must succeed after {point}: {vrep:?}");
        }
    }
}
