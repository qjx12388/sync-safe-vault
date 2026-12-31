use crate::chaos_point;
use crate::chunk_store::ChunkStore;
use crate::config::{atomic_write_bytes, hex_decode_32, hex_encode, now_ns, sync_parent_dir, StorePaths};
use crate::db::{
    get_meta, list_snapshots_all_paginated, list_watched_roots, set_meta,
    REPLICA_LAST_VERIFIED_AT_META_KEY,
};
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    ReplicaConfig, ReplicaPullReport, ReplicaPushReport, ReplicaStatus, ReplicaVerifyReport,
    SnapshotRecord, StandaloneRecoverReport, WatchedRoot,
};
use crate::snapshot::{recompute_chunk_ref_counts, restore_file_from_entry};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

pub const SSVE_MAGIC: &[u8; 4] = b"SSVE";
pub const SSVE_VERSION: u8 = 1;
pub const SSVE_NONCE_LEN: usize = 24;
pub const SSVE_HEADER_LEN: usize = 4 + 1 + SSVE_NONCE_LEN;
pub const REPLICA_CONFIG_META_KEY: &str = "replica.config";
pub const REPLICA_MANIFEST_KEY: &str = "manifests/latest.ssve";
pub const REPLICA_SALT_KEY: &str = "replica.salt";
pub const KDF_ROUNDS: usize = 20_000;
/// S3-compatible minimum multipart upload threshold and part size (5 MiB).
pub const MULTIPART_THRESHOLD_BYTES: u64 = 5 * 1024 * 1024;
pub const MULTIPART_PART_SIZE_BYTES: u64 = 5 * 1024 * 1024;
pub const MANIFEST_EXPORT_PAGE_SIZE: usize = 1_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompletedPart {
    pub part_number: u32,
    pub etag: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplicaChunkEntry {
    hash_hex: String,
    remote_id: String,
    codec: u8,
    raw_len: u32,
    stored_len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplicaFileEntry {
    snapshot_id: String,
    rel_path: String,
    size_bytes: i64,
    mtime_ns: i64,
    file_blake3_hex: String,
    is_deleted: bool,
    chunk_hashes_hex: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplicaManifest {
    version: u32,
    exported_at_ns: i64,
    roots: Vec<WatchedRoot>,
    snapshots: Vec<SnapshotRecord>,
    chunks: Vec<ReplicaChunkEntry>,
    file_entries: Vec<ReplicaFileEntry>,
}

#[derive(Debug, Clone)]
pub struct ReplicaKeys {
    pub chunk_key: [u8; 32],
    pub manifest_key: [u8; 32],
    pub id_key: [u8; 32],
}

impl ReplicaKeys {
    pub fn from_master_key(master_key: &[u8; 32]) -> Self {
        Self {
            chunk_key: derive_subkey(master_key, "ssv/v2/chunk-aead"),
            manifest_key: derive_subkey(master_key, "ssv/v2/manifest-aead"),
            id_key: derive_subkey(master_key, "ssv/v2/remote-id"),
        }
    }

    pub fn from_passphrase(passphrase: &str, salt: &[u8; 32]) -> Self {
        let master = derive_master_key_from_passphrase(passphrase, salt);
        Self::from_master_key(&master)
    }
}

/// Derives a 32-byte master key from a user passphrase and 32-byte salt using
/// domain-separated iterated BLAKE3 stretching.
pub fn derive_master_key_from_passphrase(passphrase: &str, salt: &[u8; 32]) -> [u8; 32] {
    let base_key = blake3::derive_key("sync-safe-vault/v0.2/replica-kdf-v1", passphrase.as_bytes());
    let mut state = *blake3::keyed_hash(&base_key, salt).as_bytes();
    for round in 0..KDF_ROUNDS {
        let mut input = [0u8; 72];
        input[..32].copy_from_slice(&state);
        input[32..64].copy_from_slice(salt);
        input[64..72].copy_from_slice(&(round as u64).to_le_bytes());
        state = *blake3::keyed_hash(&base_key, &input).as_bytes();
    }
    state
}

/// Derives a domain-separated 32-byte subkey (HKDF-style keyed BLAKE3).
pub fn derive_subkey(master_key: &[u8; 32], context: &str) -> [u8; 32] {
    *blake3::keyed_hash(master_key, context.as_bytes()).as_bytes()
}

/// Computes an opaque keyed remote object identifier so no plaintext hash or
/// filename leaks onto the replica backend.
pub fn derive_remote_chunk_id(id_key: &[u8; 32], chunk_hash: &[u8; 32]) -> String {
    let mac = blake3::keyed_hash(id_key, chunk_hash);
    hex_encode(mac.as_bytes())
}

pub fn manifest_aad() -> [u8; 32] {
    *blake3::hash(b"ssv-replica-manifest-v1").as_bytes()
}

/// Encrypts `plaintext` into an `SSVE` v1 envelope:
/// `magic("SSVE", 4B) || version(1u8, 1B) || random_nonce(24B) || XChaCha20Poly1305 ciphertext+tag`.
pub fn encrypt_envelope(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; SSVE_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| SsvError::Corruption("XChaCha20-Poly1305 encryption failed".into()))?;
    let mut out = Vec::with_capacity(SSVE_HEADER_LEN + ct.len());
    out.extend_from_slice(SSVE_MAGIC);
    out.push(SSVE_VERSION);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypts and authenticates an `SSVE` v1 envelope. Fails loudly on any header,
/// nonce, AAD, ciphertext, or authentication-tag tampering.
pub fn decrypt_envelope(key: &[u8; 32], aad: &[u8], envelope: &[u8]) -> Result<Vec<u8>> {
    if envelope.len() < SSVE_HEADER_LEN + 16 {
        return Err(SsvError::Corruption("SSVE envelope truncated".into()));
    }
    if &envelope[0..4] != SSVE_MAGIC {
        return Err(SsvError::Corruption("SSVE bad magic header".into()));
    }
    let version = envelope[4];
    if version != SSVE_VERSION {
        return Err(SsvError::Corruption(format!(
            "unsupported SSVE version: {version}"
        )));
    }
    let nonce = XNonce::from_slice(&envelope[5..SSVE_HEADER_LEN]);
    let ct = &envelope[SSVE_HEADER_LEN..];
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt(nonce, Payload { msg: ct, aad })
        .map_err(|_| SsvError::Corruption("SSVE AEAD authentication failed (tampered data or wrong key)".into()))
}

pub fn remote_chunk_key(remote_id: &str) -> String {
    format!(
        "chunks/{}/{}/{remote_id}.ssve",
        &remote_id[0..2],
        &remote_id[2..4]
    )
}

/// Pluggable off-site/secondary replica storage backend (offline directory,
/// mounted SMB/NFS/NAS share, external USB drive, or opt-in BYO object store).
pub trait ReplicaBackend: Send + Sync {
    fn backend_kind(&self) -> &'static str;
    fn target_label(&self) -> String;
    fn put_object(&self, key: &str, data: &[u8]) -> Result<()>;
    fn get_object(&self, key: &str) -> Result<Vec<u8>>;
    fn exists(&self, key: &str) -> Result<bool>;
    fn list_objects(&self, prefix: &str) -> Result<Vec<String>>;
    fn delete_object(&self, key: &str) -> Result<()>;
}

/// Companion streaming/multipart trait for replica backends (zero 4 MiB ceiling).
/// Backends storing large `manifests/latest.ssve` objects stream 5 MiB parts with
/// resumable checkpoint state in SQLite (`replica_multipart_uploads`).
pub trait StreamingReplicaBackend: ReplicaBackend {
    fn put_stream(&self, key: &str, reader: &mut dyn Read, total_bytes: u64) -> Result<()> {
        let mut buf = Vec::with_capacity(total_bytes.min(1024 * 1024) as usize);
        reader.read_to_end(&mut buf)?;
        self.put_object(key, &buf)
    }

    fn get_stream(&self, key: &str, writer: &mut dyn Write) -> Result<u64> {
        let data = self.get_object(key)?;
        writer.write_all(&data)?;
        Ok(data.len() as u64)
    }

    fn put_multipart(
        &self,
        conn: Option<&Connection>,
        key: &str,
        file_path: &Path,
        total_bytes: u64,
        part_size: u64,
    ) -> Result<()> {
        let _ = (conn, part_size);
        let mut f = BufReader::new(File::open(file_path)?);
        self.put_stream(key, &mut f, total_bytes)
    }
}

struct LegacyStreamingAdapter<'a>(&'a dyn ReplicaBackend);

impl ReplicaBackend for LegacyStreamingAdapter<'_> {
    fn backend_kind(&self) -> &'static str {
        self.0.backend_kind()
    }
    fn target_label(&self) -> String {
        self.0.target_label()
    }
    fn put_object(&self, key: &str, data: &[u8]) -> Result<()> {
        self.0.put_object(key, data)
    }
    fn get_object(&self, key: &str) -> Result<Vec<u8>> {
        self.0.get_object(key)
    }
    fn exists(&self, key: &str) -> Result<bool> {
        self.0.exists(key)
    }
    fn list_objects(&self, prefix: &str) -> Result<Vec<String>> {
        self.0.list_objects(prefix)
    }
    fn delete_object(&self, key: &str) -> Result<()> {
        self.0.delete_object(key)
    }
}

impl StreamingReplicaBackend for LegacyStreamingAdapter<'_> {}

impl StreamingReplicaBackend for LocalDirBackend {
    fn put_stream(&self, key: &str, reader: &mut dyn Read, _total_bytes: u64) -> Result<()> {
        let target = self.resolve_key(key)?;
        let parent = target
            .parent()
            .ok_or_else(|| SsvError::InvalidInput("target path has no parent directory".into()))?;
        fs::create_dir_all(parent)?;
        let tmp_path = parent.join(format!(
            ".tmp-{}-{}",
            target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("obj"),
            uuid::Uuid::new_v4().simple()
        ));
        {
            let f = File::create(&tmp_path)?;
            let mut writer = BufWriter::new(f);
            std::io::copy(reader, &mut writer)?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
        }
        fs::rename(&tmp_path, &target)?;
        sync_parent_dir(parent);
        Ok(())
    }

    fn get_stream(&self, key: &str, writer: &mut dyn Write) -> Result<u64> {
        let path = self.resolve_key(key)?;
        if !path.exists() {
            return Err(SsvError::NotFound(format!("replica object '{key}'")));
        }
        let mut reader = BufReader::new(File::open(&path)?);
        Ok(std::io::copy(&mut reader, writer)?)
    }
}

/// Local / NAS / External-Drive directory backend with atomic write (`tmp + fsync + rename`)
/// and strict relative-key traversal rejection. Zero network dependencies.
#[derive(Debug, Clone)]
pub struct LocalDirBackend {
    root: PathBuf,
}

impl LocalDirBackend {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_key(&self, key: &str) -> Result<PathBuf> {
        let normalized = key.replace('\\', "/");
        if normalized.is_empty() || normalized.starts_with('/') {
            return Err(SsvError::InvalidInput(format!("invalid replica key: {key}")));
        }
        let rel = Path::new(&normalized);
        for c in rel.components() {
            match c {
                Component::Normal(_) => {}
                _ => {
                    return Err(SsvError::InvalidInput(format!(
                        "unsafe path component in replica key: {key}"
                    )))
                }
            }
        }
        Ok(self.root.join(rel))
    }
}

impl ReplicaBackend for LocalDirBackend {
    fn backend_kind(&self) -> &'static str {
        "local_dir"
    }

    fn target_label(&self) -> String {
        self.root.to_string_lossy().to_string()
    }

    fn put_object(&self, key: &str, data: &[u8]) -> Result<()> {
        let path = self.resolve_key(key)?;
        atomic_write_bytes(&path, data)
    }

    fn get_object(&self, key: &str) -> Result<Vec<u8>> {
        let path = self.resolve_key(key)?;
        if !path.exists() {
            return Err(SsvError::NotFound(format!("replica object '{key}'")));
        }
        Ok(fs::read(&path)?)
    }

    fn exists(&self, key: &str) -> Result<bool> {
        Ok(self.resolve_key(key)?.is_file())
    }

    fn list_objects(&self, prefix: &str) -> Result<Vec<String>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let norm_prefix = prefix.replace('\\', "/");
        let mut out = Vec::new();
        for entry in WalkDir::new(&self.root).follow_links(false) {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().is_file() {
                continue;
            }
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with(".tmp-") {
                    continue;
                }
            }
            if let Ok(rel) = entry.path().strip_prefix(&self.root) {
                let s = rel.to_string_lossy().replace('\\', "/");
                if norm_prefix.is_empty() || s.starts_with(&norm_prefix) {
                    out.push(s);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    fn delete_object(&self, key: &str) -> Result<()> {
        let path = self.resolve_key(key)?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

pub fn save_replica_config(conn: &Connection, cfg: &ReplicaConfig) -> Result<()> {
    let encoded = serde_json::to_string(cfg)?;
    set_meta(conn, REPLICA_CONFIG_META_KEY, &encoded)
}

pub fn load_replica_config(conn: &Connection) -> Result<Option<ReplicaConfig>> {
    match get_meta(conn, REPLICA_CONFIG_META_KEY)? {
        Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
        None => Ok(None),
    }
}

pub fn write_master_key_file(paths: &StorePaths, master_key: &[u8; 32]) -> Result<()> {
    paths.ensure_dirs()?;
    let hex = format!("{}\n", hex_encode(master_key));
    atomic_write_bytes(&paths.replica_key_file, hex.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&paths.replica_key_file, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_master_key_file(paths: &StorePaths) -> Result<Option<[u8; 32]>> {
    if !paths.replica_key_file.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&paths.replica_key_file)?;
    Ok(Some(hex_decode_32(raw.trim())?))
}

/// Configures a local/NAS/external-drive encrypted replica.
/// Reads an existing `replica.salt` from the target directory if present so a second
/// machine with the same passphrase derives identical keys; otherwise generates a fresh
/// random 32-byte salt. Stores only the derived master key (`0600`), never the passphrase.
pub fn configure_local_replica(
    conn: &Connection,
    paths: &StorePaths,
    backend_kind: &str,
    target_path: &Path,
    passphrase: &str,
) -> Result<ReplicaConfig> {
    let normalized_kind = backend_kind.replace('-', "_");
    if matches!(normalized_kind.as_str(), "s3" | "r2" | "webdav") {
        return Err(SsvError::FeatureRequired(format!(
            "remote replica backend '{backend_kind}' requires building with --features s3-replica (default build is zero-network)"
        )));
    }
    if normalized_kind != "local_dir" && normalized_kind != "local" {
        return Err(SsvError::InvalidInput(format!(
            "unsupported replica backend '{backend_kind}': expected local|local-dir|s3|r2|webdav"
        )));
    }
    if passphrase.is_empty() {
        return Err(SsvError::InvalidInput(
            "replica passphrase cannot be empty".into(),
        ));
    }

    fs::create_dir_all(target_path)?;
    let backend = LocalDirBackend::new(target_path);

    let salt: [u8; 32] = if backend.exists(REPLICA_SALT_KEY)? {
        let bytes = backend.get_object(REPLICA_SALT_KEY)?;
        if bytes.len() != 32 {
            return Err(SsvError::Corruption("remote replica.salt must be 32 bytes".into()));
        }
        let mut s = [0u8; 32];
        s.copy_from_slice(&bytes);
        s
    } else {
        let mut s = [0u8; 32];
        OsRng.fill_bytes(&mut s);
        backend.put_object(REPLICA_SALT_KEY, &s)?;
        s
    };

    let master_key = derive_master_key_from_passphrase(passphrase, &salt);
    write_master_key_file(paths, &master_key)?;

    let canonical_target = target_path
        .canonicalize()
        .unwrap_or_else(|_| target_path.to_path_buf());
    let cfg = ReplicaConfig {
        backend: "local_dir".to_string(),
        target_path: canonical_target.to_string_lossy().to_string(),
        salt_hex: hex_encode(&salt),
        configured_at: now_ns(),
        last_push_at: None,
        last_verify_at: None,
        last_verify_ok: None,
        endpoint: None,
        bucket: None,
        region: None,
        prefix: None,
        path_style: false,
        credential_ref: None,
    };
    save_replica_config(conn, &cfg)?;
    Ok(cfg)
}

pub fn resolve_replica_keys(
    paths: &StorePaths,
    cfg: &ReplicaConfig,
    passphrase_override: Option<&str>,
) -> Result<ReplicaKeys> {
    if let Some(pw) = passphrase_override
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("SSV_REPLICA_PASSPHRASE").ok().filter(|s| !s.is_empty()))
    {
        let salt = hex_decode_32(&cfg.salt_hex)?;
        return Ok(ReplicaKeys::from_passphrase(&pw, &salt));
    }
    if let Some(master) = load_master_key_file(paths)? {
        return Ok(ReplicaKeys::from_master_key(&master));
    }
    Err(SsvError::InvalidInput(
        "no replica key found: configure replica or pass --passphrase / SSV_REPLICA_PASSPHRASE".into(),
    ))
}

pub fn get_replica_status(conn: &Connection, paths: &StorePaths) -> Result<ReplicaStatus> {
    let key_present = paths.replica_key_file.exists();
    let remote_feature_enabled = cfg!(feature = "s3-replica");
    let meta_last_verified = get_meta(conn, REPLICA_LAST_VERIFIED_AT_META_KEY)?
        .and_then(|v| v.parse::<i64>().ok());
    match load_replica_config(conn)? {
        Some(cfg) => {
            let last_verify_at = cfg.last_verify_at.or(meta_last_verified);
            Ok(ReplicaStatus {
                configured: true,
                backend: Some(cfg.backend),
                target_path: Some(cfg.target_path),
                key_present,
                last_push_at: cfg.last_push_at,
                last_verify_at,
                last_verified_at: last_verify_at,
                last_verify_ok: cfg.last_verify_ok,
                encryption: "XChaCha20-Poly1305 (SSVE v1, BLAKE3 KDF, chunk-hash AAD)".to_string(),
                endpoint: cfg.endpoint,
                bucket: cfg.bucket,
                region: cfg.region,
                prefix: cfg.prefix,
                remote_feature_enabled,
            })
        }
        None => Ok(ReplicaStatus {
            configured: false,
            backend: None,
            target_path: None,
            key_present,
            last_push_at: None,
            last_verify_at: meta_last_verified,
            last_verified_at: meta_last_verified,
            last_verify_ok: None,
            encryption: "XChaCha20-Poly1305 (SSVE v1, BLAKE3 KDF, chunk-hash AAD)".to_string(),
            endpoint: None,
            bucket: None,
            region: None,
            prefix: None,
            remote_feature_enabled,
        }),
    }
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn new_temp_replica_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "ssv-replica-{label}-{}.tmp",
        uuid::Uuid::new_v4().simple()
    ))
}

/// Pushes all snapshots, file metadata, and chunks encrypted client-side into `backend`.
/// Incremental: skips chunks whose keyed encrypted object already exists remotely.
/// Uses paginated keyset export (fixing the former 100,000 snapshot cap).
pub fn push_replica(
    conn: &Connection,
    store: &ChunkStore,
    backend: &dyn ReplicaBackend,
    keys: &ReplicaKeys,
) -> Result<ReplicaPushReport> {
    let adapter = LegacyStreamingAdapter(backend);
    push_replica_streaming(conn, store, &adapter, keys)
}

/// Streaming/multipart variant of `push_replica()` with paginated manifest export
/// (zero 100,000 snapshot cap) and S3-compliant 5 MiB multipart upload for manifests
/// larger than `MULTIPART_THRESHOLD_BYTES`.
pub fn push_replica_streaming(
    conn: &Connection,
    store: &ChunkStore,
    backend: &dyn StreamingReplicaBackend,
    keys: &ReplicaKeys,
) -> Result<ReplicaPushReport> {
    let roots = list_watched_roots(conn)?;
    let snapshots = list_snapshots_all_paginated(conn, MANIFEST_EXPORT_PAGE_SIZE)?;

    // Write manifest JSON incrementally to a temp file so chunk & file-entry scans
    // are strictly paginated without holding unbounded vectors in RAM.
    let manifest_plain_path = new_temp_replica_path("manifest-plain");
    let _plain_guard = TempFileGuard(manifest_plain_path.clone());
    let mut writer = BufWriter::new(File::create(&manifest_plain_path)?);

    let exported_at_ns = now_ns();
    writer.write_all(b"{\"version\":1,\"exported_at_ns\":")?;
    writer.write_all(exported_at_ns.to_string().as_bytes())?;
    writer.write_all(b",\"roots\":")?;
    serde_json::to_writer(&mut writer, &roots)?;
    writer.write_all(b",\"snapshots\":")?;
    serde_json::to_writer(&mut writer, &snapshots)?;
    writer.write_all(b",\"chunks\":[")?;
    chaos_point!("replica_01");

    let mut chunks_uploaded = 0usize;
    let mut chunks_skipped = 0usize;
    let mut bytes_uploaded = 0u64;
    let mut first_chunk = true;
    let mut last_chunk_hash: Option<Vec<u8>> = None;

    loop {
        let batch: Vec<(Vec<u8>, i64, i64, i64)> = match last_chunk_hash {
            None => {
                let mut stmt = conn.prepare_cached(
                    "SELECT hash, codec, raw_len, stored_len FROM chunks
                     ORDER BY hash ASC LIMIT ?1",
                )?;
                let rows = stmt.query_map(params![MANIFEST_EXPORT_PAGE_SIZE as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
            Some(ref prev) => {
                let mut stmt = conn.prepare_cached(
                    "SELECT hash, codec, raw_len, stored_len FROM chunks
                     WHERE hash > ?1 ORDER BY hash ASC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![prev, MANIFEST_EXPORT_PAGE_SIZE as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
        };
        let fetched = batch.len();
        if let Some((last_h, _, _, _)) = batch.last() {
            last_chunk_hash = Some(last_h.clone());
        }

        for (hash_vec, codec, raw_len, stored_len) in batch {
            if hash_vec.len() != 32 {
                continue;
            }
            let mut hash = [0u8; 32];
            hash.copy_from_slice(&hash_vec);
            let remote_id = derive_remote_chunk_id(&keys.id_key, &hash);
            let rkey = remote_chunk_key(&remote_id);

            if backend.exists(&rkey)? {
                chunks_skipped += 1;
            } else {
                let ssvc_bytes = store.read_encoded_chunk(&hash)?;
                let envelope = encrypt_envelope(&keys.chunk_key, &hash, &ssvc_bytes)?;
                bytes_uploaded = bytes_uploaded.saturating_add(envelope.len() as u64);
                chaos_point!("replica_02");
                backend.put_object(&rkey, &envelope)?;
                chaos_point!("replica_03");
                chunks_uploaded += 1;
            }

            let entry = ReplicaChunkEntry {
                hash_hex: hex_encode(&hash),
                remote_id,
                codec: codec as u8,
                raw_len: raw_len as u32,
                stored_len: stored_len as u64,
            };
            if !first_chunk {
                writer.write_all(b",")?;
            }
            first_chunk = false;
            serde_json::to_writer(&mut writer, &entry)?;
        }

        if fetched < MANIFEST_EXPORT_PAGE_SIZE {
            break;
        }
    }

    writer.write_all(b"],\"file_entries\":[")?;

    let mut files_synced = 0usize;
    let mut first_entry = true;
    let mut last_entry_id: i64 = 0;
    let mut fc_stmt = conn.prepare_cached(
        "SELECT chunk_hash FROM file_chunks WHERE entry_id = ?1 ORDER BY seq ASC",
    )?;

    loop {
        let mut entry_stmt = conn.prepare_cached(
            "SELECT id, snapshot_id, rel_path, size_bytes, mtime_ns, file_blake3, is_deleted
             FROM file_entries WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
        )?;
        type ReplicaEntryRow = (i64, String, String, i64, i64, Vec<u8>, bool);
        let batch: Vec<ReplicaEntryRow> = entry_stmt
            .query_map(params![last_entry_id, MANIFEST_EXPORT_PAGE_SIZE as i64], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get::<_, i64>(6)? != 0,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let fetched = batch.len();
        if let Some((lid, _, _, _, _, _, _)) = batch.last() {
            last_entry_id = *lid;
        }

        for (entry_id, snapshot_id, rel_path, size_bytes, mtime_ns, fhash, is_deleted) in batch {
            let ch_rows = fc_stmt.query_map(params![entry_id], |r| r.get::<_, Vec<u8>>(0))?;
            let mut chunk_hashes_hex = Vec::new();
            for ch in ch_rows {
                chunk_hashes_hex.push(hex_encode(&ch?));
            }
            let entry = ReplicaFileEntry {
                snapshot_id,
                rel_path,
                size_bytes,
                mtime_ns,
                file_blake3_hex: hex_encode(&fhash),
                is_deleted,
                chunk_hashes_hex,
            };
            if !first_entry {
                writer.write_all(b",")?;
            }
            first_entry = false;
            serde_json::to_writer(&mut writer, &entry)?;
            files_synced += 1;
        }

        if fetched < MANIFEST_EXPORT_PAGE_SIZE {
            break;
        }
    }

    writer.write_all(b"]}")?;
    writer.flush()?;
    drop(writer);
    drop(fc_stmt);

    let manifest_plain = fs::read(&manifest_plain_path)?;
    let m_aad = manifest_aad();
    let manifest_env = encrypt_envelope(&keys.manifest_key, &m_aad, &manifest_plain)?;
    drop(manifest_plain);

    let env_len = manifest_env.len() as u64;
    bytes_uploaded = bytes_uploaded.saturating_add(env_len);
    chaos_point!("replica_04");
    if env_len > MULTIPART_THRESHOLD_BYTES {
        let env_path = new_temp_replica_path("manifest-ssve");
        let _env_guard = TempFileGuard(env_path.clone());
        fs::write(&env_path, &manifest_env)?;
        drop(manifest_env);
        backend.put_multipart(
            Some(conn),
            REPLICA_MANIFEST_KEY,
            &env_path,
            env_len,
            MULTIPART_PART_SIZE_BYTES,
        )?;
    } else {
        let mut cursor = std::io::Cursor::new(&manifest_env);
        backend.put_stream(REPLICA_MANIFEST_KEY, &mut cursor, env_len)?;
    }
    chaos_point!("replica_05");

    if let Some(mut cfg) = load_replica_config(conn)? {
        cfg.last_push_at = Some(now_ns());
        let _ = save_replica_config(conn, &cfg);
    }

    Ok(ReplicaPushReport {
        backend: backend.backend_kind().to_string(),
        target_path: backend.target_label(),
        chunks_uploaded,
        chunks_skipped,
        bytes_uploaded,
        snapshots_synced: snapshots.len(),
        files_synced,
    })
}

/// Pulls the encrypted manifest and chunks from `backend`, failing loudly on any AEAD
/// authentication error or BLAKE3 mismatch. Imports metadata into `conn` and optionally
/// restores the latest snapshot's files to `restore_to`.
pub fn pull_replica(
    conn: &Connection,
    store: &ChunkStore,
    backend: &dyn ReplicaBackend,
    keys: &ReplicaKeys,
    restore_to: Option<&Path>,
) -> Result<ReplicaPullReport> {
    let adapter = LegacyStreamingAdapter(backend);
    pull_replica_streaming(conn, store, &adapter, keys, restore_to)
}

/// Streaming variant of `pull_replica()` downloading the manifest via `get_stream`.
pub fn pull_replica_streaming(
    conn: &Connection,
    store: &ChunkStore,
    backend: &dyn StreamingReplicaBackend,
    keys: &ReplicaKeys,
    restore_to: Option<&Path>,
) -> Result<ReplicaPullReport> {
    let env_path = new_temp_replica_path("pull-manifest");
    let _env_guard = TempFileGuard(env_path.clone());
    {
        let mut out = BufWriter::new(File::create(&env_path)?);
        backend.get_stream(REPLICA_MANIFEST_KEY, &mut out)?;
        out.flush()?;
    }
    let m_env = fs::read(&env_path)?;
    let m_aad = manifest_aad();
    let m_plain = decrypt_envelope(&keys.manifest_key, &m_aad, &m_env)?;
    drop(m_env);
    let manifest: ReplicaManifest = serde_json::from_slice(&m_plain)?;
    drop(m_plain);

    let mut chunks_downloaded = 0usize;
    let mut chunks_verified = 0usize;
    for ch in &manifest.chunks {
        let hash = hex_decode_32(&ch.hash_hex)?;
        let rkey = remote_chunk_key(&ch.remote_id);
        let env = backend.get_object(&rkey)?;
        // AEAD authentication with exact chunk hash as AAD.
        let ssvc_bytes = decrypt_envelope(&keys.chunk_key, &hash, &env)?;
        let meta = store.put_encoded_chunk(conn, &hash, &ssvc_bytes)?;
        if meta.newly_written {
            chunks_downloaded += 1;
        }
        chunks_verified += 1;
    }

    // Import watched roots, snapshots, file_entries, and file_chunks idempotently.
    let tx = conn.unchecked_transaction()?;
    for root in &manifest.roots {
        tx.execute(
            "INSERT OR IGNORE INTO watched_roots (
                id, path, profile, heartbeat_glob, disconnect_threshold_sec,
                burst_delete_count, burst_window_sec, quota_bytes,
                max_single_file_bytes, include_large_media, enabled,
                last_health_state, last_heartbeat_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                root.id,
                root.path,
                root.profile,
                root.heartbeat_glob,
                root.disconnect_threshold_sec,
                root.burst_delete_count,
                root.burst_window_sec,
                root.quota_bytes,
                root.max_single_file_bytes,
                root.include_large_media as i64,
                root.enabled as i64,
                root.last_health_state,
                root.last_heartbeat_at,
            ],
        )?;
    }

    let mut existing_snaps: HashSet<String> = HashSet::new();
    {
        let mut s = tx.prepare("SELECT id FROM snapshots")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?;
        for r in rows {
            existing_snaps.insert(r?);
        }
    }

    let mut imported_snap_ids: HashSet<String> = HashSet::new();
    for snap in &manifest.snapshots {
        if existing_snaps.contains(&snap.id) {
            continue;
        }
        // Remap root_id if another watched root already claimed the same path.
        let target_root_id: String = tx
            .query_row(
                "SELECT id FROM watched_roots WHERE id = ?1",
                params![snap.root_id],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| {
                manifest
                    .roots
                    .iter()
                    .find(|mr| mr.id == snap.root_id)
                    .and_then(|mr| {
                        tx.query_row(
                            "SELECT id FROM watched_roots WHERE path = ?1",
                            params![mr.path],
                            |r| r.get(0),
                        )
                        .ok()
                    })
                    .unwrap_or_else(|| snap.root_id.clone())
            });
        tx.execute(
            "INSERT INTO snapshots (id, root_id, created_at, reason, pinned, total_files, total_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                snap.id,
                target_root_id,
                snap.created_at,
                snap.reason,
                snap.pinned as i64,
                snap.total_files,
                snap.total_bytes
            ],
        )?;
        imported_snap_ids.insert(snap.id.clone());
    }

    let mut files_imported = 0usize;
    for fe in &manifest.file_entries {
        if !imported_snap_ids.contains(&fe.snapshot_id) {
            continue;
        }
        let fhash = hex_decode_32(&fe.file_blake3_hex)?;
        tx.execute(
            "INSERT INTO file_entries (snapshot_id, rel_path, size_bytes, mtime_ns, file_blake3, is_deleted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                fe.snapshot_id,
                fe.rel_path,
                fe.size_bytes,
                fe.mtime_ns,
                &fhash[..],
                fe.is_deleted as i64
            ],
        )?;
        let entry_id = tx.last_insert_rowid();
        for (seq, ch_hex) in fe.chunk_hashes_hex.iter().enumerate() {
            let ch = hex_decode_32(ch_hex)?;
            tx.execute(
                "INSERT INTO file_chunks (entry_id, seq, chunk_hash) VALUES (?1, ?2, ?3)",
                params![entry_id, seq as i64, &ch[..]],
            )?;
        }
        files_imported += 1;
    }
    tx.commit()?;
    recompute_chunk_ref_counts(conn)?;

    let mut restored_files = 0usize;
    if let Some(dest_root) = restore_to {
        fs::create_dir_all(dest_root)?;
        let mut latest_by_root: HashMap<String, &SnapshotRecord> = HashMap::new();
        for s in &manifest.snapshots {
            if s.reason == "conflict_preserve" {
                continue;
            }
            latest_by_root
                .entry(s.root_id.clone())
                .and_modify(|cur| {
                    if s.created_at > cur.created_at {
                        *cur = s;
                    }
                })
                .or_insert(s);
        }
        for snap in latest_by_root.values() {
            let mut stmt = conn.prepare(
                "SELECT id, rel_path FROM file_entries WHERE snapshot_id = ?1 AND is_deleted = 0",
            )?;
            let rows = stmt.query_map(params![snap.id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (eid, rel) = row?;
                let dest = dest_root.join(rel);
                restore_file_from_entry(conn, store, eid, &dest)?;
                restored_files += 1;
            }
        }
    }

    Ok(ReplicaPullReport {
        backend: backend.backend_kind().to_string(),
        target_path: backend.target_label(),
        chunks_downloaded,
        chunks_verified,
        snapshots_imported: imported_snap_ids.len(),
        files_imported,
        restored_files,
    })
}

/// Verifies the encrypted replica manifest and every referenced `SSVE` chunk envelope
/// (AEAD tag, chunk-hash AAD, and BLAKE3 integrity).
pub fn verify_replica(
    conn: Option<&Connection>,
    backend: &dyn ReplicaBackend,
    keys: &ReplicaKeys,
) -> Result<ReplicaVerifyReport> {
    let adapter = LegacyStreamingAdapter(backend);
    verify_replica_streaming(conn, &adapter, keys)
}

/// Streaming variant of `verify_replica()` downloading the manifest via `get_stream`.
pub fn verify_replica_streaming(
    conn: Option<&Connection>,
    backend: &dyn StreamingReplicaBackend,
    keys: &ReplicaKeys,
) -> Result<ReplicaVerifyReport> {
    let env_path = new_temp_replica_path("verify-manifest");
    let _env_guard = TempFileGuard(env_path.clone());
    let fetch_res = (|| -> Result<Vec<u8>> {
        let mut out = BufWriter::new(File::create(&env_path)?);
        backend.get_stream(REPLICA_MANIFEST_KEY, &mut out)?;
        out.flush()?;
        Ok(fs::read(&env_path)?)
    })();
    let m_env = match fetch_res {
        Ok(b) => b,
        Err(e) => {
            let rep = ReplicaVerifyReport {
                ok: false,
                backend: backend.backend_kind().to_string(),
                target_path: backend.target_label(),
                manifest_ok: false,
                chunks_checked: 0,
                chunks_ok: 0,
                corrupted_chunks: Vec::new(),
                missing_chunks: vec![REPLICA_MANIFEST_KEY.to_string()],
                error: Some(e.to_string()),
            };
            record_verify(conn, false);
            return Ok(rep);
        }
    };

    let m_aad = manifest_aad();
    let m_plain = match decrypt_envelope(&keys.manifest_key, &m_aad, &m_env) {
        Ok(p) => p,
        Err(e) => {
            let rep = ReplicaVerifyReport {
                ok: false,
                backend: backend.backend_kind().to_string(),
                target_path: backend.target_label(),
                manifest_ok: false,
                chunks_checked: 0,
                chunks_ok: 0,
                corrupted_chunks: vec![REPLICA_MANIFEST_KEY.to_string()],
                missing_chunks: Vec::new(),
                error: Some(e.to_string()),
            };
            record_verify(conn, false);
            return Ok(rep);
        }
    };

    let manifest: ReplicaManifest = serde_json::from_slice(&m_plain)?;
    let mut chunks_ok = 0usize;
    let mut corrupted_chunks = Vec::new();
    let mut missing_chunks = Vec::new();

    for ch in &manifest.chunks {
        let hash = match hex_decode_32(&ch.hash_hex) {
            Ok(h) => h,
            Err(_) => {
                corrupted_chunks.push(ch.remote_id.clone());
                continue;
            }
        };
        let rkey = remote_chunk_key(&ch.remote_id);
        match backend.get_object(&rkey) {
            Err(_) => missing_chunks.push(ch.remote_id.clone()),
            Ok(env) => match decrypt_envelope(&keys.chunk_key, &hash, &env) {
                Ok(ssvc_bytes) => {
                    if verify_ssvc_blake3(&hash, &ssvc_bytes).is_ok() {
                        chunks_ok += 1;
                    } else {
                        corrupted_chunks.push(ch.remote_id.clone());
                    }
                }
                Err(_) => corrupted_chunks.push(ch.remote_id.clone()),
            },
        }
    }

    let ok = corrupted_chunks.is_empty() && missing_chunks.is_empty();
    let error = if ok {
        None
    } else {
        Some(format!(
            "replica integrity failure: {} corrupted, {} missing",
            corrupted_chunks.len(),
            missing_chunks.len()
        ))
    };
    record_verify(conn, ok);
    Ok(ReplicaVerifyReport {
        ok,
        backend: backend.backend_kind().to_string(),
        target_path: backend.target_label(),
        manifest_ok: true,
        chunks_checked: manifest.chunks.len(),
        chunks_ok,
        corrupted_chunks,
        missing_chunks,
        error,
    })
}

fn record_verify(conn: Option<&Connection>, ok: bool) {
    if let Some(c) = conn {
        let ts = now_ns();
        let _ = set_meta(c, REPLICA_LAST_VERIFIED_AT_META_KEY, &ts.to_string());
        if let Ok(Some(mut cfg)) = load_replica_config(c) {
            cfg.last_verify_at = Some(ts);
            cfg.last_verify_ok = Some(ok);
            let _ = save_replica_config(c, &cfg);
        }
    }
}

fn decode_ssvc_verified(expected_hash: &[u8; 32], encoded: &[u8]) -> Result<Vec<u8>> {
    use crate::chunk_store::{CODEC_RAW, CODEC_ZSTD, SSVC_HEADER_LEN, SSVC_MAGIC, SSVC_VERSION};
    use crate::config::CHUNK_MAX_BYTES;
    if encoded.len() < SSVC_HEADER_LEN {
        return Err(SsvError::Corruption("truncated SSVC header".into()));
    }
    if &encoded[0..4] != SSVC_MAGIC {
        return Err(SsvError::Corruption("bad SSVC magic".into()));
    }
    if encoded[4] != SSVC_VERSION {
        return Err(SsvError::Corruption(format!(
            "unsupported SSVC version: {}",
            encoded[4]
        )));
    }
    let codec = encoded[5];
    let raw_len = u32::from_le_bytes([encoded[6], encoded[7], encoded[8], encoded[9]]) as usize;
    let payload = &encoded[SSVC_HEADER_LEN..];
    let raw = match codec {
        CODEC_RAW => payload.to_vec(),
        CODEC_ZSTD => zstd::bulk::decompress(payload, raw_len.max(CHUNK_MAX_BYTES as usize))
            .map_err(|e| SsvError::Corruption(format!("zstd decode failed: {e}")))?,
        other => {
            return Err(SsvError::Corruption(format!(
                "unknown SSVC codec: {other}"
            )))
        }
    };
    if raw.len() != raw_len {
        return Err(SsvError::Corruption(format!(
            "SSVC raw_len mismatch: expected {raw_len}, got {}",
            raw.len()
        )));
    }
    if blake3::hash(&raw).as_bytes() != expected_hash {
        return Err(SsvError::Corruption("SSVC BLAKE3 mismatch".into()));
    }
    Ok(raw)
}

fn verify_ssvc_blake3(expected_hash: &[u8; 32], encoded: &[u8]) -> Result<()> {
    decode_ssvc_verified(expected_hash, encoded).map(|_| ())
}

fn sanitize_recover_rel_path(raw: &str) -> Result<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let without_drive = if normalized.len() >= 2
        && normalized.as_bytes()[0].is_ascii_alphabetic()
        && normalized.as_bytes()[1] == b':'
    {
        &normalized[2..]
    } else {
        normalized.as_str()
    };
    let mut out = PathBuf::new();
    for seg in without_drive.trim_start_matches('/').split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(SsvError::InvalidInput(format!(
                "unsafe path traversal in manifest entry '{raw}'"
            )));
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        return Err(SsvError::InvalidInput(format!(
            "empty relative path in manifest entry '{raw}'"
        )));
    }
    Ok(out)
}

/// Standalone disaster recovery directly from an `SSVE` v1 replica.
/// Requires ZERO prior `manifest.sqlite`, ZERO daemon, ZERO GUI, and ZERO license key.
/// Streams `SSVE -> AEAD -> SSVC -> BLAKE3 -> fsync -> atomic rename` into `dest`.
pub fn recover_standalone(
    backend: &dyn StreamingReplicaBackend,
    keys: &ReplicaKeys,
    dest: &Path,
    snapshot_selector: &str,
    all_snapshots: bool,
    verify_all: bool,
) -> Result<StandaloneRecoverReport> {
    let env_path = new_temp_replica_path("dr-manifest");
    let _env_guard = TempFileGuard(env_path.clone());
    let fetch_res = (|| -> Result<Vec<u8>> {
        let mut out = BufWriter::new(File::create(&env_path)?);
        backend.get_stream(REPLICA_MANIFEST_KEY, &mut out)?;
        out.flush()?;
        Ok(fs::read(&env_path)?)
    })();

    let m_env = match fetch_res {
        Ok(b) => b,
        Err(e) => {
            return Ok(StandaloneRecoverReport {
                ok: false,
                backend: backend.backend_kind().to_string(),
                target_path: backend.target_label(),
                dest: dest.to_string_lossy().to_string(),
                verify_all,
                snapshots_selected: Vec::new(),
                snapshots_recovered: 0,
                files_recovered: 0,
                files_failed: 0,
                bytes_recovered: 0,
                chunks_verified: 0,
                chunks_ok: 0,
                corrupted_chunks: Vec::new(),
                missing_chunks: vec![REPLICA_MANIFEST_KEY.to_string()],
                error: Some(format!("failed to fetch manifest: {e}")),
            });
        }
    };

    let m_aad = manifest_aad();
    let m_plain = match decrypt_envelope(&keys.manifest_key, &m_aad, &m_env) {
        Ok(p) => p,
        Err(e) => {
            return Ok(StandaloneRecoverReport {
                ok: false,
                backend: backend.backend_kind().to_string(),
                target_path: backend.target_label(),
                dest: dest.to_string_lossy().to_string(),
                verify_all,
                snapshots_selected: Vec::new(),
                snapshots_recovered: 0,
                files_recovered: 0,
                files_failed: 0,
                bytes_recovered: 0,
                chunks_verified: 0,
                chunks_ok: 0,
                corrupted_chunks: vec![REPLICA_MANIFEST_KEY.to_string()],
                missing_chunks: Vec::new(),
                error: Some(format!("manifest decrypt/auth failed: {e}")),
            });
        }
    };
    drop(m_env);
    let manifest: ReplicaManifest = serde_json::from_slice(&m_plain)?;
    drop(m_plain);

    let mut chunk_index: HashMap<&str, &str> = HashMap::with_capacity(manifest.chunks.len());
    for ch in &manifest.chunks {
        chunk_index.insert(ch.hash_hex.as_str(), ch.remote_id.as_str());
    }

    let mut chunks_verified = 0usize;
    let mut chunks_ok = 0usize;
    let mut corrupted_set: HashSet<String> = HashSet::new();
    let mut missing_set: HashSet<String> = HashSet::new();
    let mut verified_chunks_cache: HashSet<String> = HashSet::new();

    if verify_all {
        for ch in &manifest.chunks {
            chunks_verified += 1;
            let hash = match hex_decode_32(&ch.hash_hex) {
                Ok(h) => h,
                Err(_) => {
                    corrupted_set.insert(ch.remote_id.clone());
                    continue;
                }
            };
            let rkey = remote_chunk_key(&ch.remote_id);
            match backend.get_object(&rkey) {
                Err(_) => {
                    missing_set.insert(ch.remote_id.clone());
                }
                Ok(env) => match decrypt_envelope(&keys.chunk_key, &hash, &env)
                    .and_then(|ssvc| verify_ssvc_blake3(&hash, &ssvc))
                {
                    Ok(()) => {
                        chunks_ok += 1;
                        verified_chunks_cache.insert(ch.hash_hex.clone());
                    }
                    Err(_) => {
                        corrupted_set.insert(ch.remote_id.clone());
                    }
                },
            }
        }
    }

    // Select target snapshot(s).
    let selected: Vec<&SnapshotRecord> = if all_snapshots {
        manifest.snapshots.iter().collect()
    } else if snapshot_selector.eq_ignore_ascii_case("latest") {
        let mut latest_by_root: HashMap<&str, &SnapshotRecord> = HashMap::new();
        for s in &manifest.snapshots {
            if s.reason == "conflict_preserve" {
                continue;
            }
            latest_by_root
                .entry(s.root_id.as_str())
                .and_modify(|cur| {
                    if s.created_at > cur.created_at {
                        *cur = s;
                    }
                })
                .or_insert(s);
        }
        let mut vals: Vec<&SnapshotRecord> = latest_by_root.into_values().collect();
        vals.sort_by(|a, b| a.id.cmp(&b.id));
        vals
    } else {
        match manifest.snapshots.iter().find(|s| s.id == snapshot_selector) {
            Some(s) => vec![s],
            None => {
                return Ok(StandaloneRecoverReport {
                    ok: false,
                    backend: backend.backend_kind().to_string(),
                    target_path: backend.target_label(),
                    dest: dest.to_string_lossy().to_string(),
                    verify_all,
                    snapshots_selected: Vec::new(),
                    snapshots_recovered: 0,
                    files_recovered: 0,
                    files_failed: 0,
                    bytes_recovered: 0,
                    chunks_verified,
                    chunks_ok,
                    corrupted_chunks: corrupted_set.into_iter().collect(),
                    missing_chunks: missing_set.into_iter().collect(),
                    error: Some(format!("snapshot '{snapshot_selector}' not found in replica manifest")),
                });
            }
        }
    };

    fs::create_dir_all(dest)?;
    let multi_root_latest = !all_snapshots && snapshot_selector.eq_ignore_ascii_case("latest") && selected.len() > 1;
    let selected_ids: Vec<String> = selected.iter().map(|s| s.id.clone()).collect();
    let mut entries_by_snap: HashMap<&str, Vec<&ReplicaFileEntry>> = HashMap::new();
    for fe in &manifest.file_entries {
        if !fe.is_deleted {
            entries_by_snap.entry(fe.snapshot_id.as_str()).or_default().push(fe);
        }
    }

    let mut files_recovered = 0usize;
    let mut files_failed = 0usize;
    let mut bytes_recovered = 0u64;
    let mut snapshots_recovered = 0usize;
    let mut first_error: Option<String> = None;

    for snap in &selected {
        let snap_base = if all_snapshots {
            dest.join(&snap.id)
        } else if multi_root_latest {
            dest.join(&snap.root_id)
        } else {
            dest.to_path_buf()
        };
        let mut snap_ok = true;

        if let Some(entries) = entries_by_snap.get(snap.id.as_str()) {
            for fe in entries {
                let rel = match sanitize_recover_rel_path(&fe.rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        files_failed += 1;
                        snap_ok = false;
                        if first_error.is_none() {
                            first_error = Some(e.to_string());
                        }
                        continue;
                    }
                };
                let target_path = snap_base.join(rel);
                let parent = match target_path.parent() {
                    Some(p) => p,
                    None => {
                        files_failed += 1;
                        snap_ok = false;
                        continue;
                    }
                };
                if let Err(e) = fs::create_dir_all(parent) {
                    files_failed += 1;
                    snap_ok = false;
                    if first_error.is_none() {
                        first_error = Some(e.to_string());
                    }
                    continue;
                }
                let expected_file_hash = match hex_decode_32(&fe.file_blake3_hex) {
                    Ok(h) => h,
                    Err(e) => {
                        files_failed += 1;
                        snap_ok = false;
                        if first_error.is_none() {
                            first_error = Some(e.to_string());
                        }
                        continue;
                    }
                };

                let tmp_path = parent.join(format!(".ssv-dr-{}.tmp", uuid::Uuid::new_v4().simple()));
                let write_res: Result<u64> = (|| {
                    let f = File::create(&tmp_path)?;
                    let mut writer = BufWriter::new(f);
                    let mut file_hasher = blake3::Hasher::new();
                    let mut written = 0u64;

                    for ch_hex in &fe.chunk_hashes_hex {
                        let ch_hash = hex_decode_32(ch_hex)?;
                        let remote_id = match chunk_index.get(ch_hex.as_str()) {
                            Some(id) => (*id).to_string(),
                            None => derive_remote_chunk_id(&keys.id_key, &ch_hash),
                        };
                        let rkey = remote_chunk_key(&remote_id);
                        let env = match backend.get_object(&rkey) {
                            Ok(bytes) => bytes,
                            Err(e) => {
                                missing_set.insert(remote_id.clone());
                                return Err(e);
                            }
                        };
                        let raw = match decrypt_envelope(&keys.chunk_key, &ch_hash, &env)
                            .and_then(|ssvc| decode_ssvc_verified(&ch_hash, &ssvc))
                        {
                            Ok(r) => r,
                            Err(e) => {
                                corrupted_set.insert(remote_id.clone());
                                return Err(e);
                            }
                        };
                        if !verified_chunks_cache.contains(ch_hex) {
                            chunks_verified += 1;
                            chunks_ok += 1;
                            verified_chunks_cache.insert(ch_hex.clone());
                        }
                        file_hasher.update(&raw);
                        writer.write_all(&raw)?;
                        written = written.saturating_add(raw.len() as u64);
                    }

                    let inner = writer.into_inner().map_err(|e| e.into_error())?;
                    inner.sync_all()?;

                    let actual_file_hash = *file_hasher.finalize().as_bytes();
                    if actual_file_hash != expected_file_hash {
                        return Err(SsvError::Corruption(format!(
                            "file BLAKE3 mismatch for '{}'",
                            fe.rel_path
                        )));
                    }
                    if written != fe.size_bytes.max(0) as u64 {
                        return Err(SsvError::Corruption(format!(
                            "file size mismatch for '{}': expected {}, got {}",
                            fe.rel_path, fe.size_bytes, written
                        )));
                    }
                    Ok(written)
                })();

                match write_res {
                    Ok(written) => {
                        if let Err(e) = fs::rename(&tmp_path, &target_path) {
                            let _ = fs::remove_file(&tmp_path);
                            files_failed += 1;
                            snap_ok = false;
                            if first_error.is_none() {
                                first_error = Some(e.to_string());
                            }
                        } else {
                            sync_parent_dir(parent);
                            files_recovered += 1;
                            bytes_recovered = bytes_recovered.saturating_add(written);
                        }
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&tmp_path);
                        files_failed += 1;
                        snap_ok = false;
                        if first_error.is_none() {
                            first_error = Some(e.to_string());
                        }
                    }
                }
            }
        }
        if snap_ok {
            snapshots_recovered += 1;
        }
    }

    let mut corrupted_chunks: Vec<String> = corrupted_set.into_iter().collect();
    corrupted_chunks.sort();
    let mut missing_chunks: Vec<String> = missing_set.into_iter().collect();
    missing_chunks.sort();
    let ok = files_failed == 0 && corrupted_chunks.is_empty() && missing_chunks.is_empty();
    let error = if ok {
        None
    } else {
        first_error.or_else(|| {
            Some(format!(
                "disaster recovery integrity failure: {} files failed, {} corrupted chunks, {} missing chunks",
                files_failed,
                corrupted_chunks.len(),
                missing_chunks.len()
            ))
        })
    };

    Ok(StandaloneRecoverReport {
        ok,
        backend: backend.backend_kind().to_string(),
        target_path: backend.target_label(),
        dest: dest.to_string_lossy().to_string(),
        verify_all,
        snapshots_selected: selected_ids,
        snapshots_recovered,
        files_recovered,
        files_failed,
        bytes_recovered,
        chunks_verified,
        chunks_ok,
        corrupted_chunks,
        missing_chunks,
        error,
    })
}
