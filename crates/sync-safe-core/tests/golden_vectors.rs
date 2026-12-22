use rusqlite::Connection;
use std::fs;
use std::path::PathBuf;
use sync_safe_core::config::{hex_decode_32, hex_encode};
use sync_safe_core::db::{get_meta, open_db, verify_quick_check, CURRENT_SCHEMA_VERSION};
use sync_safe_core::error::SsvError;
use sync_safe_core::replica::{
    decrypt_envelope, derive_master_key_from_passphrase, derive_remote_chunk_id, manifest_aad,
    ReplicaKeys,
};
use sync_safe_core::ChunkStore;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden_v1")
}

#[test]
fn golden_v1_vectors_round_trip_and_tamper_rejection() {
    let dir = fixtures_dir();
    let vectors: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("vectors.json")).unwrap()).unwrap();

    // Verify exact legacy KDF / AAD literals remain frozen.
    assert_eq!(vectors["kdf_context"], "sync-safe-vault/v0.2/replica-kdf-v1");
    assert_eq!(vectors["kdf_rounds"], 20_000);
    assert_eq!(vectors["subkey_chunk"], "ssv/v2/chunk-aead");
    assert_eq!(vectors["subkey_manifest"], "ssv/v2/manifest-aead");
    assert_eq!(vectors["subkey_id"], "ssv/v2/remote-id");
    assert_eq!(vectors["manifest_aad_domain"], "ssv-replica-manifest-v1");

    // Salt + passphrase -> master key -> replica_test.key byte-exact match.
    let salt_bytes = fs::read(dir.join("replica.salt")).unwrap();
    assert_eq!(salt_bytes.len(), 32);
    let mut salt = [0u8; 32];
    salt.copy_from_slice(&salt_bytes);
    assert_eq!(hex_encode(&salt), vectors["salt_hex"].as_str().unwrap());

    let pw = vectors["passphrase"].as_str().unwrap();
    let master_derived = derive_master_key_from_passphrase(pw, &salt);
    let master_file = hex_decode_32(fs::read_to_string(dir.join("replica_test.key")).unwrap().trim()).unwrap();
    assert_eq!(master_derived, master_file);
    assert_eq!(hex_encode(&master_derived), vectors["master_key_hex"].as_str().unwrap());

    let keys = ReplicaKeys::from_master_key(&master_derived);
    assert_eq!(hex_encode(&keys.chunk_key), vectors["chunk_key_hex"].as_str().unwrap());
    assert_eq!(hex_encode(&keys.manifest_key), vectors["manifest_key_hex"].as_str().unwrap());
    assert_eq!(hex_encode(&keys.id_key), vectors["id_key_hex"].as_str().unwrap());

    // SSVC v1 raw + zstd fixtures round-trip via ChunkStore.
    let tmp = tempfile::tempdir().unwrap();
    let conn = open_db(&tmp.path().join("test.sqlite")).unwrap();
    let store = ChunkStore::new(tmp.path().join("chunks"));

    let raw_bytes = fs::read(dir.join("ssvc_raw.chunk")).unwrap();
    let raw_hash = hex_decode_32(vectors["ssvc_raw"]["blake3_hex"].as_str().unwrap()).unwrap();
    let raw_meta = store.put_encoded_chunk(&conn, &raw_hash, &raw_bytes).unwrap();
    assert_eq!(raw_meta.codec, 0);
    assert_eq!(raw_meta.raw_len as usize, vectors["ssvc_raw"]["raw_len"].as_u64().unwrap() as usize);
    let raw_decoded = store.get_chunk(&raw_hash).unwrap();
    assert_eq!(raw_decoded.len(), raw_meta.raw_len as usize);
    assert_eq!(store.read_encoded_chunk(&raw_hash).unwrap(), raw_bytes);

    let zstd_bytes = fs::read(dir.join("ssvc_zstd.chunk")).unwrap();
    let zstd_hash = hex_decode_32(vectors["ssvc_zstd"]["blake3_hex"].as_str().unwrap()).unwrap();
    let zstd_meta = store.put_encoded_chunk(&conn, &zstd_hash, &zstd_bytes).unwrap();
    assert_eq!(zstd_meta.codec, 1);
    let zstd_decoded = store.get_chunk(&zstd_hash).unwrap();
    assert_eq!(zstd_decoded.len(), vectors["ssvc_zstd"]["raw_len"].as_u64().unwrap() as usize);
    assert_eq!(store.read_encoded_chunk(&zstd_hash).unwrap(), zstd_bytes);

    let expected_rid = vectors["ssvc_zstd"]["remote_id"].as_str().unwrap();
    assert_eq!(derive_remote_chunk_id(&keys.id_key, &zstd_hash), expected_rid);

    // SSVE v1 chunk fixture byte-exact decrypt.
    let ssve_chunk = fs::read(dir.join("ssve_chunk.ssve")).unwrap();
    assert_eq!(
        hex_encode(blake3::hash(&ssve_chunk).as_bytes()),
        vectors["ssve_chunk"]["envelope_blake3_hex"].as_str().unwrap()
    );
    let decrypted_ssvc = decrypt_envelope(&keys.chunk_key, &zstd_hash, &ssve_chunk).unwrap();
    assert_eq!(decrypted_ssvc, zstd_bytes);

    // SSVE v1 manifest fixture decrypt & checksum.
    let ssve_manifest = fs::read(dir.join("ssve_manifest.ssve")).unwrap();
    let m_aad = manifest_aad();
    let decrypted_manifest = decrypt_envelope(&keys.manifest_key, &m_aad, &ssve_manifest).unwrap();
    assert_eq!(
        hex_encode(blake3::hash(&decrypted_manifest).as_bytes()),
        vectors["ssve_manifest"]["plaintext_blake3_hex"].as_str().unwrap()
    );
    let m_json: serde_json::Value = serde_json::from_slice(&decrypted_manifest).unwrap();
    assert_eq!(m_json["version"], 1);
    assert_eq!(m_json["snapshots"][0]["id"], "snap-golden0001");

    // Loud rejection of unknown version = 2 headers.
    let mut ssvc_v2 = raw_bytes.clone();
    ssvc_v2[4] = 2;
    assert!(matches!(
        store.put_encoded_chunk(&conn, &raw_hash, &ssvc_v2),
        Err(SsvError::Corruption(_))
    ));
    let mut ssve_v2 = ssve_chunk.clone();
    ssve_v2[4] = 2;
    assert!(matches!(
        decrypt_envelope(&keys.chunk_key, &zstd_hash, &ssve_v2),
        Err(SsvError::Corruption(_))
    ));

    // Loud rejection of 1-bit flip tamper in SSVC payload and SSVE envelope.
    let mut ssvc_tampered = zstd_bytes.clone();
    let last_ssvc = ssvc_tampered.len() - 1;
    ssvc_tampered[last_ssvc] ^= 0x01;
    assert!(store.put_encoded_chunk(&conn, &zstd_hash, &ssvc_tampered).is_err());

    let mut ssve_tampered = ssve_chunk.clone();
    let last_ssve = ssve_tampered.len() - 1;
    ssve_tampered[last_ssve] ^= 0x01;
    assert!(decrypt_envelope(&keys.chunk_key, &zstd_hash, &ssve_tampered).is_err());

    // Wrong chunk-hash AAD must fail loudly.
    assert!(decrypt_envelope(&keys.chunk_key, &raw_hash, &ssve_chunk).is_err());
}

#[test]
fn manifest_v1_migrates_additively_with_0600_backup() {
    let dir = fixtures_dir();
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("manifest.sqlite");
    fs::copy(dir.join("manifest_v1.sqlite"), &db_path).unwrap();

    // Open triggers pre-migration backup + additive v1 -> v2 transaction.
    let conn = open_db(&db_path).unwrap();
    assert_eq!(verify_quick_check(&conn).unwrap(), "ok");
    assert_eq!(
        get_meta(&conn, "schema_version").unwrap().as_deref(),
        Some("2")
    );
    assert_eq!(CURRENT_SCHEMA_VERSION, 2);

    // Backup manifest.sqlite.bak-v1 must exist with 0600 permissions and original v1 schema.
    let bak_path = tmp.path().join("manifest.sqlite.bak-v1");
    assert!(bak_path.exists(), "manifest.sqlite.bak-v1 must be created");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&bak_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "backup must have 0600 permissions");
    }
    let bak_conn = Connection::open(&bak_path).unwrap();
    let bak_ver: String = bak_conn
        .query_row("SELECT value FROM app_meta WHERE key = 'schema_version'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bak_ver, "1");

    // restore_presets table exists after additive upgrade.
    let preset_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM restore_presets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(preset_count, 0);

    // All original v1 rows survive untouched.
    let snap_id: String = conn
        .query_row("SELECT id FROM snapshots WHERE id = 'snap-golden0001'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(snap_id, "snap-golden0001");
    let rel_path: String = conn
        .query_row("SELECT rel_path FROM file_entries WHERE snapshot_id = 'snap-golden0001'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rel_path, "note.md");
}

#[test]
fn unsupported_future_schema_version_200_refused_non_destructively() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("manifest.sqlite");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE app_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO app_meta (key, value) VALUES ('schema_version', '200');",
        )
        .unwrap();
    }
    let before_bytes = fs::read(&db_path).unwrap();
    let err = open_db(&db_path).unwrap_err();
    assert!(
        matches!(err, SsvError::UnsupportedSchemaVersion { found: 200, .. }),
        "expected UnsupportedSchemaVersion(200), got {err:?}"
    );
    let after_bytes = fs::read(&db_path).unwrap();
    assert_eq!(before_bytes, after_bytes, "refusal MUST be 100% non-destructive");
    assert!(!tmp.path().join("manifest.sqlite.bak-v200").exists());
}
