use std::fs;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use sync_safe_core::config::{SsvConfig, StorePaths};
#[cfg(unix)]
use sync_safe_core::config::MAX_DIRECT_IPC_SOCK_BYTES;
use sync_safe_core::conflict::{
    merge_three_way, preview_merge_conflict, quarantine_conflict, resolve_conflict,
};
use sync_safe_core::db::{add_watched_root, open_store_db};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::recipes::{apply_recipe_with_home, detect_recipes_with_home, list_recipes};
use sync_safe_core::replica::{
    configure_local_replica, decrypt_envelope, encrypt_envelope, load_replica_config,
    pull_replica, push_replica, resolve_replica_keys, verify_replica, LocalDirBackend,
    ReplicaBackend, REPLICA_MANIFEST_KEY, SSVE_MAGIC, SSVE_VERSION,
};
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::ChunkStore;

#[cfg(unix)]
#[test]
fn deep_store_path_exceeding_sun_len_binds_and_discovers_socket() {
    let tmp = tempfile::tempdir().unwrap();
    let deep_store = tmp
        .path()
        .join("a_very_deeply_nested_sync_safe_vault_directory_segment_one")
        .join("segment_two_padding_past_macos_sun_len_limit_104_bytes");
    let paths = StorePaths::from_root(&deep_store);
    paths.ensure_dirs().unwrap();

    let raw_sock_len = paths.ipc_sock.to_string_lossy().len();
    assert!(
        raw_sock_len > 110,
        "expected raw socket path > 110 bytes, got {raw_sock_len}: {}",
        paths.ipc_sock.display()
    );

    let resolved = paths.resolve_ipc_sock();
    let resolved_len = resolved.to_string_lossy().len();
    assert!(
        resolved_len <= MAX_DIRECT_IPC_SOCK_BYTES,
        "resolved socket path {resolved_len} bytes exceeds limit: {}",
        resolved.display()
    );
    let fname = resolved.file_name().unwrap().to_string_lossy();
    assert!(fname.starts_with("ssvd-") && fname.ends_with(".sock"));

    if resolved.exists() {
        let _ = fs::remove_file(&resolved);
    }
    let listener = UnixListener::bind(&resolved).unwrap();
    fs::set_permissions(&resolved, fs::Permissions::from_mode(0o600)).unwrap();
    paths.record_ipc_sock(&resolved).unwrap();

    let sock_mode = fs::metadata(&resolved).unwrap().permissions().mode() & 0o777;
    let rec_mode = fs::metadata(&paths.ipc_sock_record)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(sock_mode, 0o600);
    assert_eq!(rec_mode, 0o600);
    assert_eq!(paths.discover_ipc_sock(), resolved);

    // Confirm real Unix socket round-trip works over the discovered socket.
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4];
        stream.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");
        stream.write_all(b"pong").unwrap();
    });
    let mut client = UnixStream::connect(paths.discover_ipc_sock()).unwrap();
    client.write_all(b"ping").unwrap();
    let mut resp = [0u8; 4];
    client.read_exact(&mut resp).unwrap();
    assert_eq!(&resp, b"pong");
    server.join().unwrap();

    let _ = fs::remove_file(&resolved);
    paths.clear_ipc_sock_record(&resolved);
    assert!(!paths.ipc_sock_record.exists());
}

#[test]
fn replica_xchacha20_encrypt_push_pull_and_tamper_rejection() {
    let tmp = tempfile::tempdir().unwrap();
    let src_paths = StorePaths::from_root(tmp.path().join("src_store"));
    let src_conn = open_store_db(&src_paths).unwrap();
    let src_store = ChunkStore::new(src_paths.chunks_dir.clone());

    let vault = tmp.path().join("secret_vault");
    fs::create_dir_all(&vault).unwrap();
    let secret_name = "SUPER_SECRET_PROJECT_NOTE_XYZ.md";
    let secret_body = b"TOP_SECRET_PLAINTEXT_TOKEN_987654321\nConfidential roadmap data.\n";
    fs::write(vault.join(secret_name), secret_body).unwrap();

    let root = add_watched_root(
        &src_conn,
        &WatchAddRequest {
            path: vault.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: None,
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();
    create_snapshot(&src_conn, &src_store, &root.id, "manual", true, &[]).unwrap();

    let remote_dir = tmp.path().join("nas_replica");
    let passphrase = "correct-horse-battery-staple";
    let rcfg = configure_local_replica(&src_conn, &src_paths, "local-dir", &remote_dir, passphrase)
        .unwrap();
    let keys = resolve_replica_keys(&src_paths, &rcfg, None).unwrap();
    let backend = LocalDirBackend::new(&remote_dir);

    let push1 = push_replica(&src_conn, &src_store, &backend, &keys).unwrap();
    assert!(push1.chunks_uploaded >= 1);
    assert_eq!(push1.chunks_skipped, 0);

    // Second push is incremental (0 new uploads).
    let push2 = push_replica(&src_conn, &src_store, &backend, &keys).unwrap();
    assert_eq!(push2.chunks_uploaded, 0);
    assert_eq!(push2.chunks_skipped, push1.chunks_uploaded);

    // Verify ZERO plaintext filenames or payload bytes exist anywhere in remote directory.
    let remote_objects = backend.list_objects("").unwrap();
    assert!(remote_objects.iter().any(|k| k == REPLICA_MANIFEST_KEY));
    for rel in &remote_objects {
        assert!(!rel.contains(secret_name), "plaintext filename leaked: {rel}");
        assert!(!rel.contains("secret_vault"), "vault name leaked: {rel}");
        let raw = backend.get_object(rel).unwrap();
        let needle = b"TOP_SECRET_PLAINTEXT_TOKEN";
        assert!(
            !raw.windows(needle.len()).any(|w| w == needle),
            "plaintext data leaked in {rel}"
        );
        if rel.ends_with(".ssve") {
            assert_eq!(&raw[0..4], SSVE_MAGIC);
            assert_eq!(raw[4], SSVE_VERSION);
        }
    }

    // Verify clean replica passes AEAD + BLAKE3 checks.
    let v_ok = verify_replica(Some(&src_conn), &backend, &keys).unwrap();
    assert!(v_ok.ok);
    assert!(v_ok.manifest_ok);
    assert_eq!(v_ok.chunks_ok, v_ok.chunks_checked);

    // Pull & restore onto a brand-new empty store using only passphrase + remote_dir.
    let dst_paths = StorePaths::from_root(tmp.path().join("dst_store"));
    let dst_conn = open_store_db(&dst_paths).unwrap();
    let dst_store = ChunkStore::new(dst_paths.chunks_dir.clone());
    let dst_cfg =
        configure_local_replica(&dst_conn, &dst_paths, "local-dir", &remote_dir, passphrase)
            .unwrap();
    let dst_keys = resolve_replica_keys(&dst_paths, &dst_cfg, Some(passphrase)).unwrap();
    let restored_dir = tmp.path().join("restored_vault");
    let pull = pull_replica(
        &dst_conn,
        &dst_store,
        &backend,
        &dst_keys,
        Some(&restored_dir),
    )
    .unwrap();
    assert!(pull.chunks_verified >= 1);
    assert_eq!(pull.restored_files, 1);
    assert_eq!(fs::read(restored_dir.join(secret_name)).unwrap(), secret_body);

    // Direct envelope AAD binding check: decrypting with wrong AAD fails loudly.
    let key = [42u8; 32];
    let env = encrypt_envelope(&key, b"aad-good", b"hello").unwrap();
    assert_eq!(decrypt_envelope(&key, b"aad-good", &env).unwrap(), b"hello");
    assert!(decrypt_envelope(&key, b"aad-bad!", &env).is_err());

    // Tamper a single byte inside a remote chunk ciphertext -> verify AND pull MUST fail loudly!
    let chunk_key = remote_objects
        .iter()
        .find(|k| k.starts_with("chunks/") && k.ends_with(".ssve"))
        .unwrap()
        .clone();
    let mut tampered = backend.get_object(&chunk_key).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    backend.put_object(&chunk_key, &tampered).unwrap();

    let v_bad = verify_replica(Some(&src_conn), &backend, &keys).unwrap();
    assert!(!v_bad.ok);
    assert_eq!(v_bad.corrupted_chunks.len(), 1);
    assert!(pull_replica(&dst_conn, &dst_store, &backend, &dst_keys, None).is_err());
}

#[test]
fn three_way_markdown_merge_clean_and_collision_markers() {
    // 1. Direct unit checks: clean non-overlapping merge + true same-line collision.
    let base = "# Note\nLine 1\nLine 2\nLine 3\nLine 4\n";
    let local_clean = "# Note (Local Title)\nLine 1\nLine 2\nLine 3\nLine 4\n";
    let inc_clean = "# Note\nLine 1\nLine 2\nLine 3\nLine 4 (Remote Tail)\n";
    let (merged_clean, c_count) = merge_three_way(base, local_clean, inc_clean);
    assert_eq!(c_count, 0);
    assert_eq!(
        merged_clean,
        "# Note (Local Title)\nLine 1\nLine 2\nLine 3\nLine 4 (Remote Tail)\n"
    );

    let local_col = "# Note\nLine 1\nLOCAL EDIT\nLine 3\nLine 4\n";
    let inc_col = "# Note\nLine 1\nREMOTE EDIT\nLine 3\nLine 4\n";
    let (merged_col, col_count) = merge_three_way(base, local_col, inc_col);
    assert_eq!(col_count, 1);
    assert!(merged_col.contains("<<<<<<< local\nLOCAL EDIT\n=======\nREMOTE EDIT\n>>>>>>> incoming"));

    // 2. End-to-end conflict quarantine -> preview_merge_conflict -> resolve("merged")
    //    keeping base + local + incoming all recoverable in snapshots.
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());
    let vault = tmp.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    let note = vault.join("roadmap.md");
    fs::write(&note, base).unwrap();

    let root = add_watched_root(
        &conn,
        &WatchAddRequest {
            path: vault.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: None,
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();
    let base_snap = create_snapshot(&conn, &store, &root.id, "manual", false, &[])
        .unwrap()
        .snapshot;

    std::thread::sleep(std::time::Duration::from_millis(5));
    let c_clean = quarantine_conflict(
        &conn,
        &store,
        &root.id,
        "roadmap.md",
        local_clean.as_bytes(),
        inc_clean.as_bytes(),
        false,
    )
    .unwrap();
    let p_clean = preview_merge_conflict(&conn, &store, &c_clean.id).unwrap();
    assert!(p_clean.base_found);
    assert_eq!(p_clean.base_snapshot_id.as_deref(), Some(base_snap.id.as_str()));
    assert!(p_clean.clean_merge);
    assert_eq!(p_clean.conflict_count, 0);
    assert_eq!(p_clean.merged_text.as_deref(), Some(merged_clean.as_str()));

    let resolved = resolve_conflict(&conn, &store, &c_clean.id, "merged").unwrap();
    assert_eq!(resolved.resolution.as_deref(), Some("merged"));
    assert_eq!(fs::read_to_string(&note).unwrap(), merged_clean);

    // All 3 versions (base, local, incoming) preserved in snapshots.
    for suffix in ["merge-base", "merge-local", "merge-incoming"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM file_entries WHERE rel_path = ?1",
                [format!("roadmap.md.{suffix}")],
                |r| r.get(0),
            )
            .unwrap();
        assert!(count >= 1, "missing preserved snapshot version: {suffix}");
    }

    // Collision conflict writes markers cleanly too.
    let c_col = quarantine_conflict(
        &conn,
        &store,
        &root.id,
        "roadmap.md",
        local_col.as_bytes(),
        inc_col.as_bytes(),
        false,
    )
    .unwrap();
    let p_col = preview_merge_conflict(&conn, &store, &c_col.id).unwrap();
    assert!(!p_col.clean_merge);
    assert_eq!(p_col.conflict_count, 1);
    resolve_conflict(&conn, &store, &c_col.id, "merged").unwrap();
    let disk_col = fs::read_to_string(&note).unwrap();
    assert!(disk_col.contains("<<<<<<< local"));
    assert!(disk_col.contains("======="));
    assert!(disk_col.contains(">>>>>>> incoming"));
}

#[test]
fn curated_recipes_detect_and_apply_macos_and_windows() {
    let recipes = list_recipes();
    let ids: Vec<&str> = recipes.iter().map(|r| r.id.as_str()).collect();
    let core_v02 = ["obsidian", "capcut-cn", "wps-office", "scan-folder"];
    assert!(ids.len() >= core_v02.len());
    for req in &core_v02 {
        assert!(ids.contains(req), "missing legacy recipe {req}");
    }

    let tmp = tempfile::tempdir().unwrap();
    let fake_mac_home = tmp.path().join("mac_home");
    let obs_vault = fake_mac_home.join("Library/Mobile Documents/iCloud~md~obsidian/Documents/MainVault");
    let capcut_dir = fake_mac_home.join("Movies/JianyingPro/User Data/Projects/com.lveditor.draft");
    let wps_dir = fake_mac_home.join("Documents/WPS");
    let scan_dir = fake_mac_home.join("Documents/Scans");
    fs::create_dir_all(obs_vault.join(".obsidian")).unwrap();
    fs::create_dir_all(&capcut_dir).unwrap();
    fs::create_dir_all(&wps_dir).unwrap();
    fs::create_dir_all(&scan_dir).unwrap();

    let detected_mac = detect_recipes_with_home(&fake_mac_home, "macos");
    for d in &detected_mac {
        if core_v02.contains(&d.recipe_id.as_str()) {
            assert_eq!(
                d.detected_paths.len(),
                1,
                "expected 1 macOS detected path for {}, got {:?}",
                d.recipe_id,
                d.detected_paths
            );
        }
    }
    let obs_det = detected_mac.iter().find(|d| d.recipe_id == "obsidian").unwrap();
    assert_eq!(std::path::PathBuf::from(&obs_det.detected_paths[0]), obs_vault);
    assert_eq!(obs_det.heartbeat_glob.as_deref(), Some(".obsidian/ssv-heartbeat.json"));

    let fake_win_home = tmp.path().join("win_home");
    let win_capcut = fake_win_home.join("AppData/Local/JianyingPro/User Data/Projects/com.lveditor.draft");
    let win_wps = fake_win_home.join("AppData/Roaming/kingsoft/office6/backup");
    fs::create_dir_all(&win_capcut).unwrap();
    fs::create_dir_all(&win_wps).unwrap();
    let detected_win = detect_recipes_with_home(&fake_win_home, "windows");
    assert_eq!(
        detected_win
            .iter()
            .find(|d| d.recipe_id == "capcut-cn")
            .unwrap()
            .detected_paths
            .len(),
        1
    );
    assert_eq!(
        detected_win
            .iter()
            .find(|d| d.recipe_id == "wps-office")
            .unwrap()
            .detected_paths
            .len(),
        1
    );

    // Apply recipe auto-detects path and stores ignore presets in config.toml.
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let mut cfg = SsvConfig::default();
    let added = apply_recipe_with_home(
        &conn,
        &mut cfg,
        &store_paths.config_file,
        "obsidian",
        None,
        &fake_mac_home,
        "macos",
    )
    .unwrap();
    assert_eq!(added.profile, "obsidian");
    assert_eq!(added.heartbeat_glob.as_deref(), Some(".obsidian/ssv-heartbeat.json"));
    assert!(cfg.per_root_ignores.contains_key(&added.id));
    assert!(load_replica_config(&conn).unwrap().is_none());
}
