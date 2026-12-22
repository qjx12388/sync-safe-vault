use std::fs::File;
use std::io::{BufWriter, Write};
use sync_safe_core::chunk_store::blake3_file;
use sync_safe_core::config::StorePaths;
use sync_safe_core::db::{add_watched_root, open_store_db};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::snapshot::{create_snapshot, restore_file_from_entry, snapshot_status};
use sync_safe_core::ChunkStore;

/// Large-file / zero 4 MiB ceiling test (`FR-03`, `CN-PL-035`):
/// Snapshots and restores a 50 MiB YAML file through FastCDC + BLAKE3 + zstd,
/// verifies zero 4 MiB ceiling, strong compression/deduplication, and 100% BLAKE3 equality.
#[test]
fn large_file_50mib_zero_4mib_ceiling_and_dedup() {
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    let watch_dir = tmp.path().join("configs");
    std::fs::create_dir_all(&watch_dir).unwrap();
    let yaml_path = watch_dir.join("clash-large.yaml");

    // Generate a 50 MiB realistic YAML config (deterministic, semi-varied rules so FastCDC creates multiple chunks).
    let target_bytes: usize = 50 * 1024 * 1024;
    let mut written = 0usize;
    let mut line_idx = 0usize;
    {
        let mut w = BufWriter::new(File::create(&yaml_path).unwrap());
        w.write_all(b"proxies:\n").unwrap();
        written += 9;
        while written < target_bytes {
            let line = format!("  - {{ name: node-{line_idx:07}, server: s{}.example.local, port: {} }}\n", line_idx % 97, 1000 + (line_idx % 5000));
            w.write_all(line.as_bytes()).unwrap();
            written += line.len();
            line_idx += 1;
        }
        w.flush().unwrap();
    }
    let (orig_size, orig_hash) = blake3_file(&yaml_path).unwrap();
    assert!(orig_size >= 50 * 1024 * 1024);

    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: watch_dir.to_string_lossy().to_string(),
            profile: "generic".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: None,
            max_single_file_bytes: Some(0), // 0 = unlimited
            include_large_media: None,
        },
    )
    .unwrap();
    assert_eq!(root.max_single_file_bytes, 0);

    let out1 = create_snapshot(&conn, &store, &root.id, "manual", false, &[]).unwrap();
    assert!(out1.oversize_skipped.is_empty(), "50 MiB file must NEVER be skipped");
    assert_eq!(out1.snapshot.total_files, 1);
    assert_eq!(out1.snapshot.total_bytes as u64, orig_size);
    assert!(out1.new_chunks_written > 10, "FastCDC must slice 50 MiB into multiple chunks");

    let status1 = snapshot_status(&conn, &store).unwrap();
    assert!(status1.total_stored_bytes < orig_size as i64, "zstd should compress YAML");

    // Duplicate snapshot of unchanged 50 MiB file writes zero new chunks.
    let out2 = create_snapshot(&conn, &store, &root.id, "manual", false, &[]).unwrap();
    assert_eq!(out2.new_chunks_written, 0);
    let status2 = snapshot_status(&conn, &store).unwrap();
    assert_eq!(status2.total_stored_bytes, status1.total_stored_bytes);

    // Restore from snapshot 1 and assert 100% BLAKE3 parity.
    let entry_id: i64 = conn
        .query_row(
            "SELECT id FROM file_entries WHERE snapshot_id = ?1 AND rel_path = 'clash-large.yaml'",
            [&out1.snapshot.id],
            |r| r.get(0),
        )
        .unwrap();
    let restored_path = tmp.path().join("restored-clash-large.yaml");
    let (restored_size, restored_hash) =
        restore_file_from_entry(&conn, &store, entry_id, &restored_path).unwrap();
    assert_eq!(restored_size, orig_size);
    assert_eq!(restored_hash, orig_hash);

    let (disk_size, disk_hash) = blake3_file(&restored_path).unwrap();
    assert_eq!(disk_size, orig_size);
    assert_eq!(disk_hash, orig_hash);
}
