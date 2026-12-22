use ed25519_dalek::SigningKey;
use std::fs;
use std::path::Path;
use sync_safe_core::config::StorePaths;
use sync_safe_core::db::open_store_db;
use sync_safe_core::ipc_types::{RestorePreviewSpec, TrashQueryFilter};
use sync_safe_core::license::{
    free_status, sign_license_token, verify_license_token_with_key, LicensePayload,
};
use sync_safe_core::restore::{execute_restore_job, preview_restore};
use sync_safe_core::trash::{
    parse_windows_i_file, query_trash, scan_sources, unix_ns_to_filetime,
};
use sync_safe_core::ChunkStore;

fn build_win_i_v1(size: u64, unix_ns: i64, orig_path: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(544);
    buf.extend_from_slice(&1u64.to_le_bytes());
    buf.extend_from_slice(&size.to_le_bytes());
    buf.extend_from_slice(&unix_ns_to_filetime(unix_ns).to_le_bytes());
    let mut path_buf = [0u8; 520];
    let units: Vec<u16> = orig_path.encode_utf16().collect();
    for (i, u) in units.iter().enumerate().take(259) {
        let b = u.to_le_bytes();
        path_buf[i * 2] = b[0];
        path_buf[i * 2 + 1] = b[1];
    }
    buf.extend_from_slice(&path_buf);
    buf
}

fn build_win_i_v2(size: u64, unix_ns: i64, orig_path: &str) -> Vec<u8> {
    let mut units: Vec<u16> = orig_path.encode_utf16().collect();
    units.push(0); // null terminator
    let mut buf = Vec::with_capacity(28 + units.len() * 2);
    buf.extend_from_slice(&2u64.to_le_bytes());
    buf.extend_from_slice(&size.to_le_bytes());
    buf.extend_from_slice(&unix_ns_to_filetime(unix_ns).to_le_bytes());
    buf.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for u in units {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf
}

/// Tests:
/// - Windows `$I*` v1 (Vista/7/8) & v2 (Win 10/11) binary Recycle Bin fixture parser
///   including CJK UTF-16LE paths and orphaned missing `$R*` detection.
/// - macOS Trash-style folder restore.
/// - Offline Ed25519 license signing, verification, tamper rejection, and permanent read/restore.
/// - Zero outbound network calls / HTTP clients in `sync-safe-core`, `ssvd`, and `ssv` sources.
#[test]
fn windows_i_file_v1_v2_fixtures_and_trash_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let store_paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&store_paths).unwrap();
    let store = ChunkStore::new(store_paths.chunks_dir.clone());

    let recycle = tmp.path().join("recycle_bin");
    fs::create_dir_all(&recycle).unwrap();

    let ts_ns = 1_766_371_200_000_000_000i64; // 2025-12-22T02:40:00Z (exact multiple of 100ns)
    let v1_bytes = build_win_i_v1(42, ts_ns, r"C:\Users\Alice\Documents\legacy_v1.txt");
    let v1_parsed = parse_windows_i_file(&v1_bytes).unwrap();
    assert_eq!(v1_parsed.version, 1);
    assert_eq!(v1_parsed.file_size, 42);
    assert_eq!(v1_parsed.deleted_at_ns, ts_ns);
    assert_eq!(v1_parsed.orig_path, r"C:\Users\Alice\Documents\legacy_v1.txt");

    let v2_path = r"C:\Users\Alice\Obsidian\笔记\剪映草稿.json";
    let v2_payload = br#"{"draft":"capcut-v2"}"#;
    let v2_bytes = build_win_i_v2(v2_payload.len() as u64, ts_ns + 1_000_000_000, v2_path);
    let v2_parsed = parse_windows_i_file(&v2_bytes).unwrap();
    assert_eq!(v2_parsed.version, 2);
    assert_eq!(v2_parsed.orig_path, v2_path);

    // Write fixtures: v1 WITH sibling $R*, v2 WITH sibling $R*, v2 ORPHAN without $R*.
    fs::write(recycle.join("$IAAA111.txt"), &v1_bytes).unwrap();
    fs::write(recycle.join("$RAAA111.txt"), b"012345678901234567890123456789012345678901").unwrap();
    fs::write(recycle.join("$IBBB222.json"), &v2_bytes).unwrap();
    fs::write(recycle.join("$RBBB222.json"), v2_payload).unwrap();
    let orphan_bytes = build_win_i_v2(999, ts_ns + 2_000_000_000, r"C:\Lost\orphan.pdf");
    fs::write(recycle.join("$ICCC333.pdf"), &orphan_bytes).unwrap();

    let scan = scan_sources(&conn, &[format!("win_recycle:{}", recycle.display())]).unwrap();
    assert_eq!(scan.total_items, 3);
    assert_eq!(scan.missing_payloads, 1);

    let page = query_trash(&conn, &scan.scan_id, &TrashQueryFilter::default(), None, 50).unwrap();
    assert_eq!(page.items.len(), 3);
    assert_eq!(page.items[0].path_confidence, "missing");
    assert_eq!(page.items[1].orig_path.as_deref(), Some(v2_path));
    assert_eq!(page.items[1].path_confidence, "exact");

    // Restore valid fixtures into a recovery directory.
    let dest = tmp.path().join("win_restored");
    let preview = preview_restore(
        &conn,
        &RestorePreviewSpec {
            scan_id: scan.scan_id,
            dest_override: Some(dest.to_string_lossy().to_string()),
            conflict_policy: "rename".into(),
            filter: TrashQueryFilter::default(),
            workers: Some(2),
        },
    )
    .unwrap();
    assert_eq!(preview.total_items, 3);
    assert_eq!(preview.missing_payloads, 1);

    let st = execute_restore_job(&conn, &store, &preview.job_id, 2, None, None).unwrap();
    assert_eq!(st.done_items, 2);
    assert_eq!(st.failed_items, 1);
    assert_eq!(
        fs::read(dest.join("Users/Alice/Obsidian/笔记/剪映草稿.json")).unwrap(),
        v2_payload
    );
}

#[test]
fn offline_ed25519_license_and_free_read_restore() {
    let seed = [7u8; 32];
    let sk = SigningKey::from_bytes(&seed);
    let vk = sk.verifying_key();

    let payload = LicensePayload {
        license_id: "lic-001".into(),
        holder: "Alice Local".into(),
        tier: "personal_lifetime".into(),
        issued_at: "2026-12-22".into(),
    };
    let token = sign_license_token(&payload, &sk).unwrap();
    let status = verify_license_token_with_key(&token, &vk).unwrap();
    assert!(status.active);
    assert_eq!(status.tier, "personal_lifetime");
    assert!(status.read_restore_unlocked);
    assert!(status.max_watched_roots.is_none());

    // Tampered token MUST fail verification.
    let tampered = format!("{token}x");
    assert!(verify_license_token_with_key(&tampered, &vk).is_err());

    // Free/downgraded tier keeps read & restore permanently unlocked.
    let free = free_status();
    assert!(!free.active);
    assert!(free.read_restore_unlocked);
    assert_eq!(free.max_watched_roots, Some(1));
}

#[test]
fn zero_outbound_network_code_invariant() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_dirs = [
        manifest_dir.join("src"),
        manifest_dir.join("../ssvd/src"),
        manifest_dir.join("../ssv/src"),
    ];
    let banned = ["TcpStream", "UdpSocket", "reqwest", "hyper::", "ureq"];
    for dir in src_dirs {
        for entry in walkdir::WalkDir::new(dir) {
            let e = entry.unwrap();
            if e.path().extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let text = fs::read_to_string(e.path()).unwrap();
            for pat in banned {
                assert!(
                    !text.contains(pat),
                    "outbound network API '{pat}' found in {}",
                    e.path().display()
                );
            }
        }
    }
}
