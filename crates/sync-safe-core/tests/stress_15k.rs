use std::collections::HashSet;
use std::fs;
use std::time::Instant;
use sync_safe_core::chunk_store::blake3_file;
use sync_safe_core::config::{now_ns, StorePaths};
use sync_safe_core::db::{add_watched_root, get_snapshot, open_store_db};
use sync_safe_core::ipc_types::{RestorePreviewSpec, TrashQueryFilter, WatchAddRequest};
use sync_safe_core::restore::{execute_restore_job, preview_restore};
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::trash::{query_trash, scan_sources};
use sync_safe_core::watchdog::WatchdogState;
use sync_safe_core::ChunkStore;

/// Stress test covering `FR-02`, `FR-05`, `FR-06` (`EN-RF-031`):
/// 15,000 nested files (with CJK names & long paths) -> snapshot -> burst delete alert + auto-pin
/// -> streaming Trash scan + keyset cursor pagination (zero OFFSET)
/// -> dry-run preview -> restore with mid-job interruption at 7,500 -> clean resume -> 100% BLAKE3 parity.
#[test]
fn stress_15k_bulk_delete_cursor_and_resumable_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    let trash_dir = tmp.path().join("mock_trash");
    let watch_dir = tmp.path().join("workspace");
    let restore_dir = tmp.path().join("restored");
    fs::create_dir_all(&trash_dir).unwrap();
    fs::create_dir_all(&watch_dir).unwrap();

    // Seed 15,000 synthetic deleted files directly inside mock_trash (nested subdirs + CJK names).
    // 100 subdirectories x 150 files = 15,000 files. Keep expected BLAKE3 hashes for parity sampling & full check.
    let total_files = 15_000usize;
    let mut expected_hashes = Vec::with_capacity(total_files);
    for d in 0..100usize {
        let sub = if d % 10 == 0 {
            trash_dir.join(format!("笔记目录_{d:03}"))
        } else {
            trash_dir.join(format!("dir_{d:03}"))
        };
        fs::create_dir_all(&sub).unwrap();
        for f in 0..150usize {
            let idx = d * 150 + f;
            let ext = if idx % 3 == 0 { "md" } else if idx % 3 == 1 { "pdf" } else { "txt" };
            let name = if idx % 25 == 0 {
                format!("文档_{idx:05}.{ext}")
            } else {
                format!("file_{idx:05}.{ext}")
            };
            let rel = sub
                .strip_prefix(&trash_dir)
                .unwrap()
                .join(&name)
                .to_string_lossy()
                .replace('\\', "/");
            let content = format!("payload-{idx}-sync-safe-vault\n");
            let hash = *blake3::hash(content.as_bytes()).as_bytes();
            fs::write(sub.join(&name), content.as_bytes()).unwrap();
            expected_hashes.push((rel, hash));
        }
    }

    // Register a watched root + clean snapshot, then simulate mass-delete burst (55 deletes in 2s).
    fs::write(watch_dir.join("seed.md"), "clean pre-incident state").unwrap();
    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: watch_dir.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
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
    assert!(!snap.pinned);

    let mut wd = WatchdogState::new();
    let base_ns = now_ns();
    let mut alert = None;
    for i in 0..55i64 {
        if let Some(a) = wd.record_delete(&conn, &root.id, base_ns + i * 20_000_000).unwrap() {
            alert = Some(a);
        }
    }
    let alert = alert.expect("mass_delete burst alert must fire after crossing 50 deletes");
    assert_eq!(alert.kind, "mass_delete");
    assert_eq!(alert.severity, "red");
    assert_eq!(alert.pinned_snapshot_id.as_deref(), Some(snap.id.as_str()));
    assert!(
        get_snapshot(&conn, &snap.id).unwrap().pinned,
        "pre-incident snapshot must be auto-pinned"
    );

    // Scan 15,000 Trash items into SQLite index cache.
    let scan_start = Instant::now();
    let scan = scan_sources(&conn, &[format!("mac_trash:{}", trash_dir.display())]).unwrap();
    assert_eq!(scan.total_items, total_files as i64);
    let _scan_elapsed = scan_start.elapsed();

    // Keyset cursor pagination check: page 1 must be fast (<200ms) and walk ALL 15,000 items with ZERO duplicates.
    let p1_start = Instant::now();
    let mut seen_ids = HashSet::new();
    let mut cursor = None;
    let mut pages = 0usize;
    loop {
        let resp = query_trash(&conn, &scan.scan_id, &TrashQueryFilter::default(), cursor.as_ref(), 200).unwrap();
        if pages == 0 {
            assert!(
                p1_start.elapsed().as_millis() < 200,
                "page 1 cursor query took {}ms (budget <200ms)",
                p1_start.elapsed().as_millis()
            );
            assert_eq!(resp.total_estimate, total_files as i64);
            assert_eq!(resp.items.len(), 200);
        }
        pages += 1;
        for it in &resp.items {
            assert!(seen_ids.insert(it.id), "duplicate row returned by keyset cursor!");
        }
        cursor = resp.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen_ids.len(), total_files);
    assert_eq!(pages, 75);

    // Dry-run preview for all 15,000 files (must NOT write any restored files yet).
    let preview = preview_restore(
        &conn,
        &RestorePreviewSpec {
            scan_id: scan.scan_id.clone(),
            dest_override: Some(restore_dir.to_string_lossy().to_string()),
            conflict_policy: "rename".into(),
            filter: TrashQueryFilter::default(),
            workers: Some(4),
        },
    )
    .unwrap();
    assert_eq!(preview.total_items, total_files as i64);
    assert_eq!(preview.missing_payloads, 0);
    assert!(!restore_dir.exists());

    // Simulate interruption mid-job at item 7,500.
    let mid = execute_restore_job(&conn, &store, &preview.job_id, 4, None, Some(7_500)).unwrap();
    assert_eq!(mid.status, "paused");
    assert_eq!(mid.done_items, 7_500);
    assert_eq!(mid.failed_items, 0);

    // Resume from item 7,500 to completion.
    let done = execute_restore_job(&conn, &store, &preview.job_id, 4, None, None).unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!(done.done_items, total_files as i64);
    assert_eq!(done.failed_items, 0);

    // Verify 100% BLAKE3 parity on EVERY single one of the 15,000 restored files.
    for (rel, expected_hash) in &expected_hashes {
        let p = restore_dir.join(rel);
        assert!(p.exists(), "missing restored file: {}", p.display());
        let (_sz, actual) = blake3_file(&p).unwrap();
        assert_eq!(&actual, expected_hash, "BLAKE3 mismatch for {rel}");
    }
}
