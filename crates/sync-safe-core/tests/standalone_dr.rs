use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use sync_safe_core::chunk_store::blake3_file;
use sync_safe_core::config::StorePaths;
use sync_safe_core::db::{add_watched_root, open_store_db};
use sync_safe_core::ipc_types::{StandaloneRecoverReport, WatchAddRequest};
use sync_safe_core::replica::{
    configure_local_replica, load_replica_config, push_replica, resolve_replica_keys,
    LocalDirBackend,
};
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::ChunkStore;

fn locate_ssv_binary() -> PathBuf {
    // Prefer workspace target/debug/ssv (built automatically if missing).
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ws_root = manifest_dir.parent().unwrap().parent().unwrap();
    let bin_name = if cfg!(windows) { "ssv.exe" } else { "ssv" };
    let candidate = ws_root.join("target/debug").join(bin_name);
    if !candidate.exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "ssv"])
            .current_dir(ws_root)
            .status()
            .expect("build ssv");
        assert!(status.success(), "cargo build -p ssv failed");
    }
    candidate
}

#[test]
fn standalone_dr_recovers_50mib_and_cjk_notes_and_fails_on_tamper() {
    let tmp = tempfile::tempdir().unwrap();
    let src_store_dir = tmp.path().join("original_store");
    let src_vault = tmp.path().join("original_vault");
    let replica_dir = tmp.path().join("offsite_replica");
    let key_backup = tmp.path().join("replica.key");

    fs::create_dir_all(&src_vault).unwrap();

    // 1. Deterministic 50 MiB mixed/incompressible file (proves zero 4 MiB ceiling!).
    let big_path = src_vault.join("archive_50mib.bin");
    {
        let mut f = fs::File::create(&big_path).unwrap();
        let mut state: u64 = 0x55aa_1234_9876_fedc;
        let mut buf = vec![0u8; 1024 * 1024];
        for _mb in 0..50 {
            for chunk in buf.as_chunks_mut::<8>().0 {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                chunk.copy_from_slice(&state.to_le_bytes());
            }
            f.write_all(&buf).unwrap();
        }
        f.sync_all().unwrap();
    }
    let (_, big_hash) = blake3_file(&big_path).unwrap();

    // 2. Nested CJK & long-path notes.
    let nested_rel = "笔记/会议纪要/2026年深度架构回顾/level_one_archive_folder/level_two_research_notes/深入理解本地优先同步与长期灾备验证方案.md";
    let nested_path = src_vault.join(nested_rel);
    fs::create_dir_all(nested_path.parent().unwrap()).unwrap();
    fs::write(
        &nested_path,
        "# 灾备测试笔记\n\n即使没有 manifest.sqlite、没有守护进程、没有许可证，也必须完整恢复！\n",
    )
    .unwrap();
    let (_, nested_hash) = blake3_file(&nested_path).unwrap();

    // Snapshot & push to SSVE v1 local replica.
    let store_paths = StorePaths::from_root(&src_store_dir);
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());
    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: src_vault.to_string_lossy().to_string(),
            profile: "generic".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: Some(500 * 1024 * 1024),
            max_single_file_bytes: Some(0),
            include_large_media: Some(true),
        },
    )
    .unwrap();
    create_snapshot(&conn, &store, &root.id, "manual", true, &[]).unwrap();

    let rcfg = configure_local_replica(
        &conn,
        &store_paths,
        "local",
        &replica_dir,
        "dr-drill-passphrase",
    )
    .unwrap();
    let keys = resolve_replica_keys(&store_paths, &rcfg, None).unwrap();
    let backend = LocalDirBackend::new(&replica_dir);
    push_replica(&conn, &store, &backend, &keys).unwrap();
    let _ = load_replica_config(&conn).unwrap().unwrap();
    fs::copy(&store_paths.replica_key_file, &key_backup).unwrap();
    drop(conn);

    // Obliterate the original store & vault completely! Zero manifest.sqlite survives.
    fs::remove_dir_all(&src_store_dir).unwrap();
    fs::remove_dir_all(&src_vault).unwrap();

    // 3. Recover via standalone CLI binary with zero store, daemon, GUI, or license.
    let ssv = locate_ssv_binary();
    let dest = tmp.path().join("recovered");
    let report_path = tmp.path().join("report.json");
    let status = Command::new(&ssv)
        .args([
            "recover-standalone",
            "--replica",
            replica_dir.to_str().unwrap(),
            "--key-file",
            key_backup.to_str().unwrap(),
            "--verify-all",
            "--dest",
            dest.to_str().unwrap(),
            "--snapshot",
            "latest",
            "--report-out",
            report_path.to_str().unwrap(),
        ])
        .env("SSV_STORE_DIR", tmp.path().join("must_not_exist_store"))
        .status()
        .expect("run ssv recover-standalone");
    assert!(status.success(), "recover-standalone must exit 0 on clean replica");
    assert!(
        !tmp.path().join("must_not_exist_store").exists(),
        "recover-standalone MUST NOT create any store dir or manifest.sqlite"
    );

    let report: StandaloneRecoverReport =
        serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    assert!(report.ok);
    assert_eq!(report.files_recovered, 2);
    assert_eq!(report.files_failed, 0);
    assert!(report.corrupted_chunks.is_empty());
    assert!(report.missing_chunks.is_empty());

    let (_, rec_big_hash) = blake3_file(&dest.join("archive_50mib.bin")).unwrap();
    let (_, rec_nested_hash) = blake3_file(&dest.join(nested_rel)).unwrap();
    assert_eq!(rec_big_hash, big_hash, "50 MiB file BLAKE3 must match 100%");
    assert_eq!(rec_nested_hash, nested_hash, "CJK nested file BLAKE3 must match 100%");

    // 4. Flip 1 bit in an encrypted .ssve chunk and assert non-zero failure!
    let mut victim_chunk = None;
    for entry in walkdir::WalkDir::new(replica_dir.join("chunks")) {
        let e = entry.unwrap();
        if e.file_type().is_file() && e.path().extension().and_then(|s| s.to_str()) == Some("ssve") {
            victim_chunk = Some(e.path().to_path_buf());
            break;
        }
    }
    let victim = victim_chunk.expect("at least one .ssve chunk");
    let mut bytes = fs::read(&victim).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&victim, &bytes).unwrap();

    let dest_bad = tmp.path().join("recovered_bad");
    let report_bad_path = tmp.path().join("report_bad.json");
    let status_bad = Command::new(&ssv)
        .args([
            "recover-standalone",
            "--replica",
            replica_dir.to_str().unwrap(),
            "--key-file",
            key_backup.to_str().unwrap(),
            "--verify-all",
            "--dest",
            dest_bad.to_str().unwrap(),
            "--snapshot",
            "latest",
            "--report-out",
            report_bad_path.to_str().unwrap(),
        ])
        .status()
        .expect("run tampered recover-standalone");
    assert!(
        !status_bad.success(),
        "recover-standalone MUST exit non-zero on 1-bit tampered chunk"
    );
    let report_bad: StandaloneRecoverReport =
        serde_json::from_slice(&fs::read(&report_bad_path).unwrap()).unwrap();
    assert!(!report_bad.ok);
    assert!(!report_bad.corrupted_chunks.is_empty());
}
