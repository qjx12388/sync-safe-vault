use std::fs;
use sync_safe_core::chunk_store::blake3_file;
use sync_safe_core::config::{RetentionPolicy, StorePaths};
use sync_safe_core::db::{add_watched_root, open_store_db, verify_quick_check};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::restore::sweep_orphan_restore_temps;
use sync_safe_core::snapshot::{create_snapshot, pin_snapshot, restore_file_from_entry, run_gc};
use sync_safe_core::ChunkStore;

/// Crash recovery & pinned-snapshot GC safety test (`FR-03`, `FR-04`):
/// - Orphan `.tmp-*` chunk and `.ssv-restore-*.tmp` files are cleaned cleanly.
/// - `PRAGMA quick_check == "ok"`.
/// - Prior committed snapshots stay 100% intact and restorable with BLAKE3 parity.
/// - Two-phase GC never deletes chunks referenced by pinned snapshots.
#[test]
fn crash_recovery_orphan_cleanup_and_pinned_gc_safety() {
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    let watch_dir = tmp.path().join("drafts");
    fs::create_dir_all(&watch_dir).unwrap();
    let doc = watch_dir.join("chapter1.md");
    fs::write(&doc, "Committed snapshot content — must survive crash and GC.").unwrap();
    let (_, orig_hash) = blake3_file(&doc).unwrap();

    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: watch_dir.to_string_lossy().to_string(),
            profile: "office".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: Some(1), // Intentionally tiny quota to pressure GC!
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();

    let snap1 = create_snapshot(&conn, &store, &root.id, "manual", false, &[])
        .unwrap()
        .snapshot;
    pin_snapshot(&conn, &snap1.id, true).unwrap();

    // Create a second unpinned snapshot with modified content.
    fs::write(&doc, "Second unpinned edit that GC should evict under tiny quota.").unwrap();
    let snap2 = create_snapshot(&conn, &store, &root.id, "manual", false, &[])
        .unwrap()
        .snapshot;

    // Simulate mid-write crash artifacts (orphan temp chunk & orphan restore temp).
    let orphan_chunk = store_paths.chunks_dir.join(".tmp-deadbeef1234");
    let orphan_restore = watch_dir.join(".ssv-restore-job99-42.tmp");
    fs::write(&orphan_chunk, b"partial crash bytes").unwrap();
    fs::write(&orphan_restore, b"partial restore bytes").unwrap();

    // Simulate restart integrity check & orphan sweeps.
    assert_eq!(verify_quick_check(&conn).unwrap(), "ok");
    let cleaned_chunks = store.sweep_orphan_tmp().unwrap();
    assert_eq!(cleaned_chunks, 1);
    assert!(!orphan_chunk.exists());
    let cleaned_restore = sweep_orphan_restore_temps(&watch_dir);
    assert_eq!(cleaned_restore, 1);
    assert!(!orphan_restore.exists());

    // Run two-phase GC with grace_sec=0 under tiny quota.
    let gc = run_gc(&conn, &store, &RetentionPolicy::default(), 0, false).unwrap();
    assert!(gc.pruned_snapshots >= 1, "unpinned snapshot must be pruned under quota pressure");
    assert!(gc.pinned_warning, "pinned snapshot exceeding quota must emit amber warning");
    assert!(
        sync_safe_core::db::get_snapshot(&conn, &snap2.id).is_err(),
        "unpinned snapshot should be gone"
    );

    // Pinned snapshot 1 must still exist and restore with 100% BLAKE3 equality!
    let entry_id: i64 = conn
        .query_row(
            "SELECT id FROM file_entries WHERE snapshot_id = ?1 AND rel_path = 'chapter1.md'",
            [&snap1.id],
            |r| r.get(0),
        )
        .unwrap();
    let out = tmp.path().join("recovered.md");
    let (_sz, restored_hash) = restore_file_from_entry(&conn, &store, entry_id, &out).unwrap();
    assert_eq!(restored_hash, orig_hash);
    assert_eq!(verify_quick_check(&conn).unwrap(), "ok");
}
