use crate::chunk_store::ChunkStore;
use crate::config::{atomic_write_bytes, hex_decode_32, hex_encode, now_ns, StorePaths};
use crate::db::{get_meta, list_snapshots, list_watched_roots, set_meta};
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    ReplicaConfig, ReplicaPullReport, ReplicaPushReport, ReplicaStatus, ReplicaVerifyReport,
    SnapshotRecord, WatchedRoot,
};
use crate::snapshot::{recompute_chunk_ref_counts, restore_file_from_entry};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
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
/// mounted SMB/NFS/NAS share, external USB drive, or future BYO object store).
pub trait ReplicaBackend: Send + Sync {
    fn backend_kind(&self) -> &'static str;
    fn target_label(&self) -> String;
    fn put_object(&self, key: &str, data: &[u8]) -> Result<()>;
    fn get_object(&self, key: &str) -> Result<Vec<u8>>;
    fn exists(&self, key: &str) -> Result<bool>;
    fn list_objects(&self, prefix: &str) -> Result<Vec<String>>;
    fn delete_object(&self, key: &str) -> Result<()>;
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
    if normalized_kind != "local_dir" {
        return Err(SsvError::InvalidInput(format!(
            "unsupported replica backend '{backend_kind}': expected local-dir"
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
    match load_replica_config(conn)? {
        Some(cfg) => Ok(ReplicaStatus {
            configured: true,
            backend: Some(cfg.backend),
            target_path: Some(cfg.target_path),
            key_present,
            last_push_at: cfg.last_push_at,
            last_verify_at: cfg.last_verify_at,
            last_verify_ok: cfg.last_verify_ok,
            encryption: "XChaCha20-Poly1305 (SSVE v1, BLAKE3 KDF, chunk-hash AAD)".to_string(),
        }),
        None => Ok(ReplicaStatus {
            configured: false,
            backend: None,
            target_path: None,
            key_present,
            last_push_at: None,
            last_verify_at: None,
            last_verify_ok: None,
            encryption: "XChaCha20-Poly1305 (SSVE v1, BLAKE3 KDF, chunk-hash AAD)".to_string(),
        }),
    }
}

/// Pushes all snapshots, file metadata, and chunks encrypted client-side into `backend`.
/// Incremental: skips chunks whose keyed encrypted object already exists remotely.
pub fn push_replica(
    conn: &Connection,
    store: &ChunkStore,
    backend: &dyn ReplicaBackend,
    keys: &ReplicaKeys,
) -> Result<ReplicaPushReport> {
    let roots = list_watched_roots(conn)?;
    let snapshots = list_snapshots(conn, None, 100_000)?;

    let mut chunk_stmt = conn.prepare(
        "SELECT hash, codec, raw_len, stored_len FROM chunks ORDER BY hash ASC",
    )?;
    let chunk_rows = chunk_stmt.query_map([], |r| {
        Ok((
            r.get::<_, Vec<u8>>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;

    let mut manifest_chunks = Vec::new();
    let mut chunks_uploaded = 0usize;
    let mut chunks_skipped = 0usize;
    let mut bytes_uploaded = 0u64;

    for row in chunk_rows {
        let (hash_vec, codec, raw_len, stored_len) = row?;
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
            backend.put_object(&rkey, &envelope)?;
            chunks_uploaded += 1;
        }

        manifest_chunks.push(ReplicaChunkEntry {
            hash_hex: hex_encode(&hash),
            remote_id,
            codec: codec as u8,
            raw_len: raw_len as u32,
            stored_len: stored_len as u64,
        });
    }

    let mut entry_stmt = conn.prepare(
        "SELECT id, snapshot_id, rel_path, size_bytes, mtime_ns, file_blake3, is_deleted
         FROM file_entries ORDER BY snapshot_id ASC, rel_path ASC",
    )?;
    let mut fc_stmt = conn.prepare(
        "SELECT chunk_hash FROM file_chunks WHERE entry_id = ?1 ORDER BY seq ASC",
    )?;
    let entry_rows = entry_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Vec<u8>>(5)?,
            r.get::<_, i64>(6)? != 0,
        ))
    })?;
    let mut manifest_entries = Vec::new();
    for row in entry_rows {
        let (entry_id, snapshot_id, rel_path, size_bytes, mtime_ns, fhash, is_deleted) = row?;
        let ch_rows = fc_stmt.query_map(params![entry_id], |r| r.get::<_, Vec<u8>>(0))?;
        let mut chunk_hashes_hex = Vec::new();
        for ch in ch_rows {
            chunk_hashes_hex.push(hex_encode(&ch?));
        }
        manifest_entries.push(ReplicaFileEntry {
            snapshot_id,
            rel_path,
            size_bytes,
            mtime_ns,
            file_blake3_hex: hex_encode(&fhash),
            is_deleted,
            chunk_hashes_hex,
        });
    }

    let manifest = ReplicaManifest {
        version: 1,
        exported_at_ns: now_ns(),
        roots,
        snapshots,
        chunks: manifest_chunks,
        file_entries: manifest_entries,
    };
    let manifest_plain = serde_json::to_vec(&manifest)?;
    let m_aad = manifest_aad();
    let manifest_env = encrypt_envelope(&keys.manifest_key, &m_aad, &manifest_plain)?;
    bytes_uploaded = bytes_uploaded.saturating_add(manifest_env.len() as u64);
    backend.put_object(REPLICA_MANIFEST_KEY, &manifest_env)?;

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
        snapshots_synced: manifest.snapshots.len(),
        files_synced: manifest.file_entries.len(),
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
    let m_env = backend.get_object(REPLICA_MANIFEST_KEY)?;
    let m_aad = manifest_aad();
    let m_plain = decrypt_envelope(&keys.manifest_key, &m_aad, &m_env)?;
    let manifest: ReplicaManifest = serde_json::from_slice(&m_plain)?;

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
    let m_env = match backend.get_object(REPLICA_MANIFEST_KEY) {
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
        if let Ok(Some(mut cfg)) = load_replica_config(c) {
            cfg.last_verify_at = Some(now_ns());
            cfg.last_verify_ok = Some(ok);
            let _ = save_replica_config(c, &cfg);
        }
    }
}

fn verify_ssvc_blake3(expected_hash: &[u8; 32], encoded: &[u8]) -> Result<()> {
    use crate::chunk_store::{CODEC_RAW, CODEC_ZSTD, SSVC_HEADER_LEN, SSVC_MAGIC, SSVC_VERSION};
    use crate::config::CHUNK_MAX_BYTES;
    if encoded.len() < SSVC_HEADER_LEN || &encoded[0..4] != SSVC_MAGIC || encoded[4] != SSVC_VERSION {
        return Err(SsvError::Corruption("invalid SSVC envelope".into()));
    }
    let codec = encoded[5];
    let raw_len = u32::from_le_bytes([encoded[6], encoded[7], encoded[8], encoded[9]]) as usize;
    let payload = &encoded[SSVC_HEADER_LEN..];
    let raw = match codec {
        CODEC_RAW => payload.to_vec(),
        CODEC_ZSTD => zstd::bulk::decompress(payload, raw_len.max(CHUNK_MAX_BYTES as usize))
            .map_err(|e| SsvError::Corruption(format!("zstd decode failed: {e}")))?,
        _ => return Err(SsvError::Corruption("unknown SSVC codec".into())),
    };
    if raw.len() != raw_len || blake3::hash(&raw).as_bytes() != expected_hash {
        return Err(SsvError::Corruption("BLAKE3 mismatch".into()));
    }
    Ok(())
}
