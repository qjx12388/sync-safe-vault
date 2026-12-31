use crate::config::{default_quota_for_path, now_ns, sync_parent_dir, valid_profile, StorePaths};
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    AlertRecord, ConflictRecord, RestoreJobStatus, RestorePreset, RestorePresetInput,
    SnapshotRecord, TrashQueryFilter, WatchAddRequest, WatchedRoot,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::fs;
use std::path::Path;

/// Current additive v1.x SQLite manifest schema version.
pub const CURRENT_SCHEMA_VERSION: i64 = 2;
/// Any schema_version >= 200 represents an incompatible future major format;
/// v1.x binaries MUST refuse to open or modify it non-destructively.
pub const MIN_UNSUPPORTED_MAJOR_SCHEMA_VERSION: i64 = 200;
/// `app_meta` key tracking the last replica scrub/verify timestamp (Unix ns).
pub const REPLICA_LAST_VERIFIED_AT_META_KEY: &str = "replica_last_verified_at";

pub const SCHEMA_SQL: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA cache_size = -4000;

CREATE TABLE IF NOT EXISTS watched_roots (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  profile TEXT NOT NULL,
  heartbeat_glob TEXT,
  disconnect_threshold_sec INTEGER NOT NULL DEFAULT 900,
  burst_delete_count INTEGER NOT NULL DEFAULT 50,
  burst_window_sec INTEGER NOT NULL DEFAULT 10,
  quota_bytes INTEGER NOT NULL,
  max_single_file_bytes INTEGER NOT NULL DEFAULT 0,
  include_large_media INTEGER NOT NULL DEFAULT 0,
  enabled INTEGER NOT NULL DEFAULT 1,
  last_health_state TEXT NOT NULL DEFAULT 'unknown',
  last_heartbeat_at INTEGER
);

CREATE TABLE IF NOT EXISTS snapshots (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  created_at INTEGER NOT NULL,
  reason TEXT NOT NULL,
  pinned INTEGER NOT NULL DEFAULT 0,
  total_files INTEGER NOT NULL,
  total_bytes INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_snapshots_root_time ON snapshots(root_id, created_at DESC);

CREATE TABLE IF NOT EXISTS chunks (
  hash BLOB PRIMARY KEY,
  codec INTEGER NOT NULL,
  raw_len INTEGER NOT NULL,
  stored_len INTEGER NOT NULL,
  ref_count INTEGER NOT NULL DEFAULT 0,
  tombstoned_at INTEGER
);

CREATE TABLE IF NOT EXISTS file_entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  mtime_ns INTEGER NOT NULL,
  file_blake3 BLOB NOT NULL,
  is_deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_entries_snap_path ON file_entries(snapshot_id, rel_path);

CREATE TABLE IF NOT EXISTS file_chunks (
  entry_id INTEGER NOT NULL REFERENCES file_entries(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  chunk_hash BLOB NOT NULL REFERENCES chunks(hash),
  PRIMARY KEY (entry_id, seq)
);
CREATE INDEX IF NOT EXISTS idx_file_chunks_hash ON file_chunks(chunk_hash);

CREATE TABLE IF NOT EXISTS alerts (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  kind TEXT NOT NULL,
  severity TEXT NOT NULL,
  affected_count INTEGER NOT NULL DEFAULT 0,
  pinned_snapshot_id TEXT REFERENCES snapshots(id),
  created_at INTEGER NOT NULL,
  acked_at INTEGER,
  snoozed_until INTEGER
);

CREATE TABLE IF NOT EXISTS conflicts (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  rel_path TEXT NOT NULL,
  quarantine_dir TEXT NOT NULL,
  local_blake3 BLOB NOT NULL,
  incoming_blake3 BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  resolved_at INTEGER,
  resolution TEXT
);

CREATE TABLE IF NOT EXISTS trash_index_cache (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan_id TEXT NOT NULL,
  source_kind TEXT NOT NULL,
  orig_path TEXT,
  path_confidence TEXT NOT NULL,
  payload_ref TEXT NOT NULL,
  ext TEXT,
  size_bytes INTEGER NOT NULL,
  deleted_at_ns INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_trash_cursor ON trash_index_cache(scan_id, deleted_at_ns DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_trash_ext ON trash_index_cache(scan_id, ext, deleted_at_ns DESC);

CREATE TABLE IF NOT EXISTS restore_jobs (
  id TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  dest_override TEXT,
  conflict_policy TEXT NOT NULL,
  status TEXT NOT NULL,
  total_items INTEGER NOT NULL,
  done_items INTEGER NOT NULL DEFAULT 0,
  failed_items INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS restore_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL REFERENCES restore_jobs(id) ON DELETE CASCADE,
  source_ref TEXT NOT NULL,
  target_path TEXT NOT NULL,
  expected_blake3 BLOB,
  status TEXT NOT NULL,
  error_msg TEXT
);
CREATE INDEX IF NOT EXISTS idx_restore_pending ON restore_items(job_id, status, id);

CREATE TABLE IF NOT EXISTS app_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS replica_multipart_uploads (
  object_key TEXT PRIMARY KEY,
  upload_id TEXT NOT NULL,
  part_size INTEGER NOT NULL,
  total_bytes INTEGER NOT NULL,
  completed_parts_json TEXT NOT NULL DEFAULT '[]',
  content_hash_hex TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS restore_presets (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  sources_json TEXT NOT NULL,
  filter_json TEXT NOT NULL,
  dest_override TEXT,
  conflict_policy TEXT NOT NULL DEFAULT 'rename',
  created_at INTEGER NOT NULL
);
"#;

fn probe_existing_schema_version(db_path: &Path) -> Result<Option<i64>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let len = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Ok(None);
    }
    // Open strictly read-only first so refusing an incompatible future major schema
    // never modifies database bytes, WAL/SHM sidecars, or metadata.
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let has_meta: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'app_meta')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        != 0;
    if !has_meta {
        return Ok(None);
    }
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match raw {
        Some(v) => {
            let parsed = v.trim().parse::<i64>().map_err(|_| {
                SsvError::IntegrityCheckFailed(format!("non-integer schema_version '{v}'"))
            })?;
            Ok(Some(parsed))
        }
        None => Ok(None),
    }
}

fn create_pre_migration_backup(db_path: &Path, old_version: i64) -> Result<std::path::PathBuf> {
    let parent = db_path
        .parent()
        .ok_or_else(|| SsvError::InvalidInput("manifest.sqlite has no parent directory".into()))?;
    let file_name = db_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("manifest.sqlite");
    let bak_path = parent.join(format!("{file_name}.bak-v{old_version}"));
    let tmp_path = parent.join(format!(
        ".tmp-{file_name}.bak-v{old_version}-{}",
        uuid::Uuid::new_v4().simple()
    ));

    // Use VACUUM INTO on a read-only open when possible so even uncheckpointed WAL frames
    // are captured consistently into a single self-contained backup file.
    let vacuum_res = (|| -> Result<()> {
        let ro = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let escaped = tmp_path.to_string_lossy().replace('\'', "''");
        ro.execute_batch(&format!("VACUUM INTO '{escaped}';"))?;
        Ok(())
    })();

    if vacuum_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
        fs::copy(db_path, &tmp_path)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
    }
    if let Ok(f) = fs::File::open(&tmp_path) {
        let _ = f.sync_all();
    }
    fs::rename(&tmp_path, &bak_path)?;
    sync_parent_dir(parent);
    Ok(bak_path)
}

pub fn open_db(db_path: &Path) -> Result<Connection> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let existing_version = probe_existing_schema_version(db_path)?;
    if let Some(v) = existing_version {
        if v >= MIN_UNSUPPORTED_MAJOR_SCHEMA_VERSION {
            return Err(SsvError::UnsupportedSchemaVersion {
                found: v,
                max_supported: CURRENT_SCHEMA_VERSION,
            });
        }
        if v > 0 && v < CURRENT_SCHEMA_VERSION {
            create_pre_migration_backup(db_path, v)?;
        }
    }

    let conn = Connection::open(db_path)?;
    if let Some(v) = existing_version {
        if v > 0 && v < CURRENT_SCHEMA_VERSION {
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA cache_size = -4000;",
            )?;
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS replica_multipart_uploads (
                   object_key TEXT PRIMARY KEY,
                   upload_id TEXT NOT NULL,
                   part_size INTEGER NOT NULL,
                   total_bytes INTEGER NOT NULL,
                   completed_parts_json TEXT NOT NULL DEFAULT '[]',
                   content_hash_hex TEXT NOT NULL,
                   updated_at INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS restore_presets (
                   id TEXT PRIMARY KEY,
                   name TEXT NOT NULL,
                   sources_json TEXT NOT NULL,
                   filter_json TEXT NOT NULL,
                   dest_override TEXT,
                   conflict_policy TEXT NOT NULL DEFAULT 'rename',
                   created_at INTEGER NOT NULL
                 );",
            )?;
            tx.execute(
                "INSERT INTO app_meta (key, value) VALUES ('schema_version', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![CURRENT_SCHEMA_VERSION.to_string()],
            )?;
            tx.commit()?;
            conn.execute_batch(SCHEMA_SQL)?;
            return Ok(conn);
        }
    }

    conn.execute_batch(SCHEMA_SQL)?;
    conn.execute(
        "INSERT OR IGNORE INTO app_meta (key, value) VALUES ('schema_version', ?1)",
        params![CURRENT_SCHEMA_VERSION.to_string()],
    )?;
    Ok(conn)
}

pub fn open_store_db(paths: &StorePaths) -> Result<Connection> {
    paths.ensure_dirs()?;
    open_db(&paths.db_file)
}

pub fn quick_check(conn: &Connection) -> Result<String> {
    let result: String = conn.query_row("PRAGMA quick_check;", [], |r| r.get(0))?;
    Ok(result)
}

pub fn verify_quick_check(conn: &Connection) -> Result<String> {
    let res = quick_check(conn)?;
    if res != "ok" {
        return Err(SsvError::IntegrityCheckFailed(res));
    }
    Ok(res)
}

/// Runs a non-blocking `PASSIVE` WAL checkpoint during idle ticks to bound
/// WAL file growth and prevent 24-hour RSS creep.
/// Returns `(busy, log_frames, checkpointed_frames)`.
pub fn wal_passive_checkpoint(conn: &Connection) -> Result<(i64, i64, i64)> {
    let res = conn.query_row("PRAGMA wal_checkpoint(PASSIVE);", [], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })?;
    Ok(res)
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn inc_error_counter(conn: &Connection, name: &str) -> Result<()> {
    let key = format!("err_count:{name}");
    let cur: i64 = get_meta(conn, &key)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    set_meta(conn, &key, &(cur + 1).to_string())
}

pub fn get_error_counters(conn: &Connection) -> Result<serde_json::Value> {
    let mut stmt = conn.prepare("SELECT key, value FROM app_meta WHERE key LIKE 'err_count:%'")?;
    let mut map = serde_json::Map::new();
    let rows = stmt.query_map([], |r| {
        let k: String = r.get(0)?;
        let v: String = r.get(1)?;
        Ok((k, v))
    })?;
    for row in rows {
        let (k, v) = row?;
        let short = k.trim_start_matches("err_count:").to_string();
        let n: i64 = v.parse().unwrap_or(0);
        map.insert(short, serde_json::Value::Number(n.into()));
    }
    Ok(serde_json::Value::Object(map))
}

pub fn add_watched_root(conn: &Connection, req: &WatchAddRequest) -> Result<WatchedRoot> {
    if !valid_profile(&req.profile) {
        return Err(SsvError::InvalidInput(format!(
            "invalid profile '{}': expected obsidian|office|creative|cloud-sync|generic",
            req.profile
        )));
    }
    let raw_path = Path::new(&req.path);
    let canonical = raw_path
        .canonicalize()
        .unwrap_or_else(|_| raw_path.to_path_buf());
    let path_str = canonical.to_string_lossy().to_string();
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let quota_bytes = req
        .quota_bytes
        .unwrap_or_else(|| default_quota_for_path(&canonical));
    let disconnect_threshold_sec = req.disconnect_threshold_sec.unwrap_or(900);
    let burst_delete_count = req.burst_delete_count.unwrap_or(50);
    let burst_window_sec = req.burst_window_sec.unwrap_or(10);
    let max_single_file_bytes = req.max_single_file_bytes.unwrap_or(0); // 0 = unlimited!
    let include_large_media = req.include_large_media.unwrap_or(false) as i64;

    if max_single_file_bytes < 0 {
        return Err(SsvError::InvalidInput(
            "max_single_file_bytes must be >= 0 (0 = unlimited)".into(),
        ));
    }

    conn.execute(
        "INSERT INTO watched_roots (
            id, path, profile, heartbeat_glob, disconnect_threshold_sec,
            burst_delete_count, burst_window_sec, quota_bytes,
            max_single_file_bytes, include_large_media, enabled, last_health_state
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, 'healthy')",
        params![
            id,
            path_str,
            req.profile,
            req.heartbeat_glob,
            disconnect_threshold_sec,
            burst_delete_count,
            burst_window_sec,
            quota_bytes,
            max_single_file_bytes,
            include_large_media,
        ],
    )?;
    get_watched_root(conn, &id)
}

pub fn get_watched_root(conn: &Connection, id: &str) -> Result<WatchedRoot> {
    conn.query_row(
        "SELECT id, path, profile, heartbeat_glob, disconnect_threshold_sec,
                burst_delete_count, burst_window_sec, quota_bytes,
                max_single_file_bytes, include_large_media, enabled,
                last_health_state, last_heartbeat_at
         FROM watched_roots WHERE id = ?1 OR path = ?1",
        params![id],
        row_to_watched_root,
    )
    .optional()?
    .ok_or_else(|| SsvError::NotFound(format!("watched root '{id}'")))
}

pub fn list_watched_roots(conn: &Connection) -> Result<Vec<WatchedRoot>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, profile, heartbeat_glob, disconnect_threshold_sec,
                burst_delete_count, burst_window_sec, quota_bytes,
                max_single_file_bytes, include_large_media, enabled,
                last_health_state, last_heartbeat_at
         FROM watched_roots ORDER BY path ASC",
    )?;
    let rows = stmt.query_map([], row_to_watched_root)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn remove_watched_root(conn: &Connection, id: &str) -> Result<bool> {
    let root = match get_watched_root(conn, id) {
        Ok(r) => r,
        Err(SsvError::NotFound(_)) => return Ok(false),
        Err(e) => return Err(e),
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM alerts WHERE root_id = ?1", params![root.id])?;
    tx.execute("DELETE FROM conflicts WHERE root_id = ?1", params![root.id])?;
    tx.execute("DELETE FROM snapshots WHERE root_id = ?1", params![root.id])?;
    let changed = tx.execute("DELETE FROM watched_roots WHERE id = ?1", params![root.id])?;
    tx.commit()?;
    Ok(changed > 0)
}

pub fn update_root_quota(conn: &Connection, root_id: &str, quota_bytes: i64) -> Result<()> {
    if quota_bytes <= 0 {
        return Err(SsvError::InvalidInput("quota_bytes must be > 0".into()));
    }
    let root = get_watched_root(conn, root_id)?;
    conn.execute(
        "UPDATE watched_roots SET quota_bytes = ?1 WHERE id = ?2",
        params![quota_bytes, root.id],
    )?;
    Ok(())
}

/// Pauses or resumes monitoring for a watched root without deleting snapshots, chunks, or alerts.
pub fn set_watched_root_enabled(
    conn: &Connection,
    id_or_path: &str,
    enabled: bool,
) -> Result<WatchedRoot> {
    let root = get_watched_root(conn, id_or_path)?;
    conn.execute(
        "UPDATE watched_roots SET enabled = ?1 WHERE id = ?2",
        params![enabled as i64, root.id],
    )?;
    get_watched_root(conn, &root.id)
}

pub fn update_root_health(
    conn: &Connection,
    root_id: &str,
    state: &str,
    heartbeat_at: Option<i64>,
) -> Result<()> {
    if let Some(hb) = heartbeat_at {
        conn.execute(
            "UPDATE watched_roots SET last_health_state = ?1, last_heartbeat_at = ?2 WHERE id = ?3",
            params![state, hb, root_id],
        )?;
    } else {
        conn.execute(
            "UPDATE watched_roots SET last_health_state = ?1 WHERE id = ?2",
            params![state, root_id],
        )?;
    }
    Ok(())
}

fn row_to_watched_root(r: &rusqlite::Row<'_>) -> rusqlite::Result<WatchedRoot> {
    Ok(WatchedRoot {
        id: r.get(0)?,
        path: r.get(1)?,
        profile: r.get(2)?,
        heartbeat_glob: r.get(3)?,
        disconnect_threshold_sec: r.get(4)?,
        burst_delete_count: r.get(5)?,
        burst_window_sec: r.get(6)?,
        quota_bytes: r.get(7)?,
        max_single_file_bytes: r.get(8)?,
        include_large_media: r.get::<_, i64>(9)? != 0,
        enabled: r.get::<_, i64>(10)? != 0,
        last_health_state: r.get(11)?,
        last_heartbeat_at: r.get(12)?,
    })
}

pub fn list_snapshots(
    conn: &Connection,
    root_id: Option<&str>,
    limit: usize,
) -> Result<Vec<SnapshotRecord>> {
    let mut out = Vec::new();
    if let Some(rid) = root_id {
        let mut stmt = conn.prepare(
            "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
             FROM snapshots WHERE root_id = ?1
             ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![rid, limit as i64], row_to_snapshot)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
             FROM snapshots ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_snapshot)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

/// Paginates through ALL snapshots using a strict keyset cursor `(created_at DESC, id DESC)`
/// with zero `OFFSET` and zero hard cap (fixes the former 100,000 snapshot limit).
pub fn list_snapshots_all_paginated(
    conn: &Connection,
    page_size: usize,
) -> Result<Vec<SnapshotRecord>> {
    let limit = page_size.clamp(1, 5000) as i64;
    let mut out = Vec::new();
    let mut cursor: Option<(i64, String)> = None;
    loop {
        let batch: Vec<SnapshotRecord> = match cursor {
            None => {
                let mut stmt = conn.prepare_cached(
                    "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
                     FROM snapshots
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?1",
                )?;
                let rows = stmt.query_map(params![limit], row_to_snapshot)?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
            Some((last_ts, ref last_id)) => {
                let mut stmt = conn.prepare_cached(
                    "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
                     FROM snapshots
                     WHERE created_at < ?1 OR (created_at = ?1 AND id < ?2)
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![last_ts, last_id, limit], row_to_snapshot)?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
        };
        let fetched = batch.len();
        if let Some(last) = batch.last() {
            cursor = Some((last.created_at, last.id.clone()));
        }
        out.extend(batch);
        if (fetched as i64) < limit {
            break;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MultipartUploadCheckpoint {
    pub object_key: String,
    pub upload_id: String,
    pub part_size: u64,
    pub total_bytes: u64,
    pub completed_parts_json: String,
    pub content_hash_hex: String,
    pub updated_at: i64,
}

pub fn load_multipart_checkpoint(
    conn: &Connection,
    object_key: &str,
) -> Result<Option<MultipartUploadCheckpoint>> {
    Ok(conn
        .query_row(
            "SELECT object_key, upload_id, part_size, total_bytes,
                    completed_parts_json, content_hash_hex, updated_at
             FROM replica_multipart_uploads WHERE object_key = ?1",
            params![object_key],
            |r| {
                Ok(MultipartUploadCheckpoint {
                    object_key: r.get(0)?,
                    upload_id: r.get(1)?,
                    part_size: r.get::<_, i64>(2)? as u64,
                    total_bytes: r.get::<_, i64>(3)? as u64,
                    completed_parts_json: r.get(4)?,
                    content_hash_hex: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            },
        )
        .optional()?)
}

pub fn save_multipart_checkpoint(
    conn: &Connection,
    cp: &MultipartUploadCheckpoint,
) -> Result<()> {
    conn.execute(
        "INSERT INTO replica_multipart_uploads (
            object_key, upload_id, part_size, total_bytes,
            completed_parts_json, content_hash_hex, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(object_key) DO UPDATE SET
            upload_id = excluded.upload_id,
            part_size = excluded.part_size,
            total_bytes = excluded.total_bytes,
            completed_parts_json = excluded.completed_parts_json,
            content_hash_hex = excluded.content_hash_hex,
            updated_at = excluded.updated_at",
        params![
            cp.object_key,
            cp.upload_id,
            cp.part_size as i64,
            cp.total_bytes as i64,
            cp.completed_parts_json,
            cp.content_hash_hex,
            cp.updated_at,
        ],
    )?;
    Ok(())
}

pub fn delete_multipart_checkpoint(conn: &Connection, object_key: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM replica_multipart_uploads WHERE object_key = ?1",
        params![object_key],
    )?;
    Ok(())
}

pub fn get_snapshot(conn: &Connection, snap_id: &str) -> Result<SnapshotRecord> {
    conn.query_row(
        "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
         FROM snapshots WHERE id = ?1",
        params![snap_id],
        row_to_snapshot,
    )
    .optional()?
    .ok_or_else(|| SsvError::NotFound(format!("snapshot '{snap_id}'")))
}

pub fn latest_snapshot(conn: &Connection, root_id: &str) -> Result<Option<SnapshotRecord>> {
    Ok(conn
        .query_row(
            "SELECT id, root_id, created_at, reason, pinned, total_files, total_bytes
             FROM snapshots WHERE root_id = ?1 ORDER BY created_at DESC LIMIT 1",
            params![root_id],
            row_to_snapshot,
        )
        .optional()?)
}

fn row_to_snapshot(r: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRecord> {
    Ok(SnapshotRecord {
        id: r.get(0)?,
        root_id: r.get(1)?,
        created_at: r.get(2)?,
        reason: r.get(3)?,
        pinned: r.get::<_, i64>(4)? != 0,
        total_files: r.get(5)?,
        total_bytes: r.get(6)?,
    })
}

pub fn list_alerts(conn: &Connection, open_only: bool) -> Result<Vec<AlertRecord>> {
    let sql = if open_only {
        "SELECT id, root_id, kind, severity, affected_count, pinned_snapshot_id,
                created_at, acked_at, snoozed_until
         FROM alerts WHERE acked_at IS NULL ORDER BY created_at DESC"
    } else {
        "SELECT id, root_id, kind, severity, affected_count, pinned_snapshot_id,
                created_at, acked_at, snoozed_until
         FROM alerts ORDER BY created_at DESC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(AlertRecord {
            id: r.get(0)?,
            root_id: r.get(1)?,
            kind: r.get(2)?,
            severity: r.get(3)?,
            affected_count: r.get(4)?,
            pinned_snapshot_id: r.get(5)?,
            created_at: r.get(6)?,
            acked_at: r.get(7)?,
            snoozed_until: r.get(8)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn ack_alert(conn: &Connection, id: &str, acked_at_ns: i64) -> Result<bool> {
    let n = conn.execute(
        "UPDATE alerts SET acked_at = ?1 WHERE id = ?2",
        params![acked_at_ns, id],
    )?;
    Ok(n > 0)
}

pub fn snooze_root(conn: &Connection, root_id: &str, until_ns: i64) -> Result<bool> {
    set_meta(conn, &format!("snooze:{root_id}"), &until_ns.to_string())?;
    conn.execute(
        "UPDATE alerts SET snoozed_until = ?1 WHERE root_id = ?2 AND acked_at IS NULL",
        params![until_ns, root_id],
    )?;
    Ok(true)
}

pub fn is_root_snoozed(conn: &Connection, root_id: &str, now_ns: i64) -> Result<bool> {
    if let Some(v) = get_meta(conn, &format!("snooze:{root_id}"))? {
        if let Ok(until) = v.parse::<i64>() {
            return Ok(now_ns < until);
        }
    }
    Ok(false)
}

pub fn list_conflicts(conn: &Connection, open_only: bool) -> Result<Vec<ConflictRecord>> {
    let sql = if open_only {
        "SELECT id, root_id, rel_path, quarantine_dir, local_blake3, incoming_blake3,
                created_at, resolved_at, resolution
         FROM conflicts WHERE resolved_at IS NULL ORDER BY created_at DESC"
    } else {
        "SELECT id, root_id, rel_path, quarantine_dir, local_blake3, incoming_blake3,
                created_at, resolved_at, resolution
         FROM conflicts ORDER BY created_at DESC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], row_to_conflict)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_conflict(conn: &Connection, id: &str) -> Result<ConflictRecord> {
    conn.query_row(
        "SELECT id, root_id, rel_path, quarantine_dir, local_blake3, incoming_blake3,
                created_at, resolved_at, resolution
         FROM conflicts WHERE id = ?1",
        params![id],
        row_to_conflict,
    )
    .optional()?
    .ok_or_else(|| SsvError::NotFound(format!("conflict '{id}'")))
}

fn row_to_conflict(r: &rusqlite::Row<'_>) -> rusqlite::Result<ConflictRecord> {
    let local_blob: Vec<u8> = r.get(4)?;
    let inc_blob: Vec<u8> = r.get(5)?;
    Ok(ConflictRecord {
        id: r.get(0)?,
        root_id: r.get(1)?,
        rel_path: r.get(2)?,
        quarantine_dir: r.get(3)?,
        local_blake3: crate::config::hex_encode(&local_blob),
        incoming_blake3: crate::config::hex_encode(&inc_blob),
        created_at: r.get(6)?,
        resolved_at: r.get(7)?,
        resolution: r.get(8)?,
    })
}

pub fn get_restore_job_status(conn: &Connection, job_id: &str) -> Result<RestoreJobStatus> {
    let row = conn
        .query_row(
            "SELECT id, source, dest_override, conflict_policy, status,
                    total_items, done_items, failed_items, created_at
             FROM restore_jobs WHERE id = ?1",
            params![job_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| SsvError::NotFound(format!("restore job '{job_id}'")))?;
    let skipped_items: i64 = conn.query_row(
        "SELECT COUNT(*) FROM restore_items WHERE job_id = ?1 AND status = 'skipped'",
        params![job_id],
        |r| r.get(0),
    )?;
    Ok(RestoreJobStatus {
        job_id: row.0,
        source: row.1,
        dest_override: row.2,
        conflict_policy: row.3,
        status: row.4,
        total_items: row.5,
        done_items: row.6,
        failed_items: row.7,
        skipped_items,
        created_at: row.8,
    })
}

pub fn save_restore_preset(conn: &Connection, input: &RestorePresetInput) -> Result<RestorePreset> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(SsvError::InvalidInput("preset name cannot be empty".into()));
    }
    let policy = input.conflict_policy.replace('-', "_");
    if !matches!(
        policy.as_str(),
        "rename" | "skip" | "quarantine" | "overwrite_with_backup"
    ) {
        return Err(SsvError::InvalidInput(format!(
            "invalid conflict_policy '{policy}'"
        )));
    }
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let created_at = now_ns();
    let sources_json = serde_json::to_string(&input.sources)?;
    let filter_json = serde_json::to_string(&input.filter)?;
    let dest_override = input
        .dest_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    conn.execute(
        "INSERT INTO restore_presets (id, name, sources_json, filter_json, dest_override, conflict_policy, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            name,
            sources_json,
            filter_json,
            dest_override,
            policy,
            created_at
        ],
    )?;
    get_restore_preset(conn, &id)
}

pub fn list_restore_presets(conn: &Connection) -> Result<Vec<RestorePreset>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, sources_json, filter_json, dest_override, conflict_policy, created_at
         FROM restore_presets ORDER BY created_at DESC, name ASC",
    )?;
    let rows = stmt.query_map([], row_to_restore_preset)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_restore_preset(conn: &Connection, id_or_name: &str) -> Result<RestorePreset> {
    conn.query_row(
        "SELECT id, name, sources_json, filter_json, dest_override, conflict_policy, created_at
         FROM restore_presets WHERE id = ?1 OR name = ?1 ORDER BY created_at DESC LIMIT 1",
        params![id_or_name],
        row_to_restore_preset,
    )
    .optional()?
    .ok_or_else(|| SsvError::NotFound(format!("restore preset '{id_or_name}'")))
}

pub fn delete_restore_preset(conn: &Connection, id_or_name: &str) -> Result<bool> {
    let changed = conn.execute(
        "DELETE FROM restore_presets WHERE id = ?1 OR name = ?1",
        params![id_or_name],
    )?;
    Ok(changed > 0)
}

fn row_to_restore_preset(r: &rusqlite::Row<'_>) -> rusqlite::Result<RestorePreset> {
    let sources_json: String = r.get(2)?;
    let filter_json: String = r.get(3)?;
    let sources: Vec<String> = serde_json::from_str(&sources_json).unwrap_or_default();
    let filter: TrashQueryFilter = serde_json::from_str(&filter_json).unwrap_or_default();
    Ok(RestorePreset {
        id: r.get(0)?,
        name: r.get(1)?,
        sources,
        filter,
        dest_override: r.get(4)?,
        conflict_policy: r.get(5)?,
        created_at: r.get(6)?,
    })
}

#[cfg(test)]
mod enable_toggle_tests {
    use super::*;
    use crate::config::StorePaths;
    use crate::snapshot::create_snapshot;
    use crate::ChunkStore;

    #[test]
    fn disable_and_enable_watched_root_preserves_snapshots() {
        let tmp = tempfile::tempdir().unwrap();
        let store_dir = tmp.path().join("vault");
        let root_dir = tmp.path().join("docs");
        fs::create_dir_all(&root_dir).unwrap();
        fs::write(root_dir.join("hello.md"), b"hello archival vault").unwrap();

        let paths = StorePaths::from_root(&store_dir);
        paths.ensure_dirs().unwrap();
        let conn = open_store_db(&paths).unwrap();
        let cs = ChunkStore::new(paths.chunks_dir.clone());

        let added = add_watched_root(
            &conn,
            &WatchAddRequest {
                path: root_dir.to_string_lossy().to_string(),
                profile: "generic".to_string(),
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
        create_snapshot(&conn, &cs, &added.id, "manual", false, &[]).unwrap();

        let disabled = set_watched_root_enabled(&conn, &added.id, false).unwrap();
        assert!(!disabled.enabled);
        assert_eq!(list_snapshots(&conn, Some(&added.id), 10).unwrap().len(), 1);

        let reenabled = set_watched_root_enabled(&conn, &added.path, true).unwrap();
        assert!(reenabled.enabled);
        assert_eq!(list_snapshots(&conn, Some(&added.id), 10).unwrap().len(), 1);
    }
}
