use crate::chaos_point;
use crate::chunk_store::ChunkStore;
use crate::config::{
    build_ignore_matcher, disk_space_for_path, hex_encode, is_ignored, now_ns, now_sec,
    set_background_io_priority, should_skip_heavy_media, sync_parent_dir, RetentionPolicy,
    EMERGENCY_FREE_DISK_FLOOR_BYTES,
};
use crate::db::{get_snapshot, get_watched_root, inc_error_counter};
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    GcReport, RootStorageUsage, SnapshotFileDiff, SnapshotRecord, SnapshotSummary,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct SnapshotOutcome {
    pub snapshot: SnapshotRecord,
    pub oversize_skipped: Vec<String>,
    pub truncated_paths: Vec<String>,
    pub new_chunks_written: usize,
}

type SnapshotFileRecord = (String, i64, i64, [u8; 32], Vec<[u8; 32]>);

#[derive(Debug, Clone)]
struct PrevEntry {
    size_bytes: i64,
    mtime_ns: i64,
    file_blake3: [u8; 32],
    chunk_hashes: Vec<[u8; 32]>,
}

pub fn create_snapshot(
    conn: &Connection,
    store: &ChunkStore,
    root_id: &str,
    reason: &str,
    pin: bool,
    extra_ignores: &[String],
) -> Result<SnapshotOutcome> {
    set_background_io_priority();
    let root = get_watched_root(conn, root_id)?;
    let root_path = Path::new(&root.path);

    let (free_bytes, _) = disk_space_for_path(store.chunks_dir());
    if free_bytes > 0 && free_bytes < EMERGENCY_FREE_DISK_FLOOR_BYTES {
        let _ = create_simple_alert(conn, &root.id, "low_disk", "red", 0, None);
        return Err(SsvError::LowDisk {
            free_bytes,
            floor_bytes: EMERGENCY_FREE_DISK_FLOOR_BYTES,
        });
    }

    if !root_path.exists() {
        return Err(SsvError::NotFound(format!(
            "watched root directory missing: {}",
            root.path
        )));
    }
    chaos_point!("snap_01");

    let matcher = build_ignore_matcher(root_path, extra_ignores)?;
    let canonical_root = root_path
        .canonicalize()
        .unwrap_or_else(|_| root_path.to_path_buf());

    // Load previous snapshot entries for fast unchanged-file reuse and truncation detection.
    let prev_map = load_latest_entries_map(conn, &root.id)?;
    chaos_point!("snap_02");

    let mut files_to_record: Vec<SnapshotFileRecord> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut chunk_exists_cache: HashMap<[u8; 32], bool> = HashMap::new();
    let mut oversize_skipped = Vec::new();
    let mut truncated_paths = Vec::new();
    let mut new_chunks_written = 0usize;
    let mut total_bytes: i64 = 0;

    let walker = WalkDir::new(&canonical_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_symlink() {
                return false;
            }
            if e.file_type().is_dir() {
                if let Ok(r) = e.path().strip_prefix(&canonical_root) {
                    let rel = r.to_string_lossy().replace('\\', "/");
                    if !rel.is_empty()
                        && (is_ignored(&matcher, &rel)
                            || is_ignored(&matcher, &format!("{rel}/")))
                    {
                        return false;
                    }
                }
            }
            true
        });

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if e.io_error()
                    .map(|ioe| ioe.kind() == std::io::ErrorKind::PermissionDenied)
                    .unwrap_or(false)
                {
                    let _ = inc_error_counter(conn, "permission_denied");
                    let _ = create_simple_alert(conn, &root.id, "permission", "red", 1, None);
                }
                continue;
            }
        };

        // Never follow symlinks outside the watched root (cycle prevention).
        if entry.file_type().is_symlink() {
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }

        let rel = match entry.path().strip_prefix(&canonical_root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        if rel.is_empty() || is_ignored(&matcher, &rel) {
            continue;
        }

        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let size_u64 = meta.len();
        if should_skip_heavy_media(&root.profile, root.include_large_media, &rel, size_u64) {
            oversize_skipped.push(rel);
            continue;
        }

        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);

        seen_paths.insert(rel.clone());

        // Fast reuse when size and mtime match the prior snapshot exactly and all chunks exist.
        if let Some(prev) = prev_map.get(&rel) {
            if size_u64 == 0 && prev.size_bytes > 1024 {
                truncated_paths.push(rel.clone());
            }
            if prev.size_bytes == size_u64 as i64 && prev.mtime_ns == mtime_ns {
                let chunks_present = prev.chunk_hashes.iter().all(|h| {
                    *chunk_exists_cache
                        .entry(*h)
                        .or_insert_with(|| store.chunk_path(h).exists())
                });
                if chunks_present {
                    total_bytes = total_bytes.saturating_add(prev.size_bytes);
                    files_to_record.push((
                        rel,
                        prev.size_bytes,
                        prev.mtime_ns,
                        prev.file_blake3,
                        prev.chunk_hashes.clone(),
                    ));
                    continue;
                }
            }
        }

        match store.put_file(conn, entry.path(), &rel, root.max_single_file_bytes) {
            Ok(Some(res)) => {
                total_bytes = total_bytes.saturating_add(res.size_bytes as i64);
                new_chunks_written += res.new_chunks_written;
                files_to_record.push((
                    rel,
                    res.size_bytes as i64,
                    mtime_ns,
                    res.file_blake3,
                    res.chunk_hashes,
                ));
            }
            Ok(None) => {
                oversize_skipped.push(rel);
            }
            Err(e) => {
                tracing::warn!(path = %rel, error = %e, "skipping unreadable file during snapshot");
                let _ = inc_error_counter(conn, "snapshot_file_read");
            }
        }
    }

    chaos_point!("snap_03");
    // Track deleted entries relative to previous snapshot.
    let mut deleted_entries: Vec<(String, i64, i64, [u8; 32])> = Vec::new();
    for (rel, prev) in &prev_map {
        if !seen_paths.contains(rel) {
            deleted_entries.push((rel.clone(), prev.size_bytes, prev.mtime_ns, prev.file_blake3));
        }
    }

    let snap_id = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
    let created_at = now_ns();
    let total_files = files_to_record.len() as i64;
    chaos_point!("snap_04");

    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO snapshots (id, root_id, created_at, reason, pinned, total_files, total_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            snap_id,
            root.id,
            created_at,
            reason,
            pin as i64,
            total_files,
            total_bytes
        ],
    )?;
    chaos_point!("snap_05");

    {
        let mut entry_stmt = tx.prepare(
            "INSERT INTO file_entries (snapshot_id, rel_path, size_bytes, mtime_ns, file_blake3, is_deleted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut fc_stmt = tx.prepare(
            "INSERT INTO file_chunks (entry_id, seq, chunk_hash) VALUES (?1, ?2, ?3)",
        )?;
        for (rel, sz, mtime, hash, chunks) in &files_to_record {
            entry_stmt.execute(params![snap_id, rel, sz, mtime, &hash[..], 0i64])?;
            let entry_id = tx.last_insert_rowid();
            chaos_point!("snap_06");
            for (seq, ch) in chunks.iter().enumerate() {
                fc_stmt.execute(params![entry_id, seq as i64, &ch[..]])?;
                chaos_point!("snap_07");
            }
        }
        for (rel, sz, mtime, hash) in &deleted_entries {
            entry_stmt.execute(params![snap_id, rel, sz, mtime, &hash[..], 1i64])?;
        }
    }
    chaos_point!("snap_08");
    tx.commit()?;
    chaos_point!("snap_09");
    recompute_chunk_ref_counts(conn)?;
    chaos_point!("snap_10");

    Ok(SnapshotOutcome {
        snapshot: SnapshotRecord {
            id: snap_id,
            root_id: root.id,
            created_at,
            reason: reason.to_string(),
            pinned: pin,
            total_files,
            total_bytes,
        },
        oversize_skipped,
        truncated_paths,
        new_chunks_written,
    })
}

/// Saves a single file blob into the vault store as a snapshot entry (used when
/// resolving conflicts so the losing copy is always preserved permanently in snapshots).
pub fn preserve_blob_snapshot(
    conn: &Connection,
    store: &ChunkStore,
    root_id: &str,
    rel_path: &str,
    data: &[u8],
    reason: &str,
    pin: bool,
) -> Result<SnapshotRecord> {
    let streamed = store.put_bytes(conn, data, rel_path)?;
    let snap_id = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
    let created_at = now_ns();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO snapshots (id, root_id, created_at, reason, pinned, total_files, total_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
        params![
            snap_id,
            root_id,
            created_at,
            reason,
            pin as i64,
            streamed.size_bytes as i64
        ],
    )?;
    tx.execute(
        "INSERT INTO file_entries (snapshot_id, rel_path, size_bytes, mtime_ns, file_blake3, is_deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![
            snap_id,
            rel_path,
            streamed.size_bytes as i64,
            created_at,
            &streamed.file_blake3[..]
        ],
    )?;
    let entry_id = tx.last_insert_rowid();
    for (seq, ch) in streamed.chunk_hashes.iter().enumerate() {
        tx.execute(
            "INSERT INTO file_chunks (entry_id, seq, chunk_hash) VALUES (?1, ?2, ?3)",
            params![entry_id, seq as i64, &ch[..]],
        )?;
    }
    tx.commit()?;
    recompute_chunk_ref_counts(conn)?;
    Ok(SnapshotRecord {
        id: snap_id,
        root_id: root_id.to_string(),
        created_at,
        reason: reason.to_string(),
        pinned: pin,
        total_files: 1,
        total_bytes: streamed.size_bytes as i64,
    })
}

fn load_latest_entries_map(conn: &Connection, root_id: &str) -> Result<HashMap<String, PrevEntry>> {
    let latest_id: Option<String> = conn
        .query_row(
            "SELECT id FROM snapshots WHERE root_id = ?1 AND reason != 'conflict_preserve'
             ORDER BY created_at DESC LIMIT 1",
            params![root_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(snap_id) = latest_id else {
        return Ok(HashMap::new());
    };
    let mut stmt = conn.prepare(
        "SELECT fe.id, fe.rel_path, fe.size_bytes, fe.mtime_ns, fe.file_blake3, fc.chunk_hash
         FROM file_entries fe
         LEFT JOIN file_chunks fc ON fc.entry_id = fe.id
         WHERE fe.snapshot_id = ?1 AND fe.is_deleted = 0
         ORDER BY fe.id ASC, fc.seq ASC",
    )?;
    let mut map = HashMap::new();
    let mut current: Option<(i64, String, PrevEntry)> = None;
    let rows = stmt.query_map(params![snap_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, Vec<u8>>(4)?,
            r.get::<_, Option<Vec<u8>>>(5)?,
        ))
    })?;
    for row in rows {
        let (entry_id, rel, size, mtime, blob, chunk_opt) = row?;
        let matches_current =
            matches!(current.as_ref(), Some((cur_id, _, _)) if *cur_id == entry_id);
        if !matches_current {
            if let Some((_, prev_rel, prev_entry)) = current.take() {
                map.insert(prev_rel, prev_entry);
            }
            if blob.len() != 32 {
                continue;
            }
            let mut h = [0u8; 32];
            h.copy_from_slice(&blob);
            current = Some((
                entry_id,
                rel,
                PrevEntry {
                    size_bytes: size,
                    mtime_ns: mtime,
                    file_blake3: h,
                    chunk_hashes: Vec::new(),
                },
            ));
        }
        if let (Some((_, _, entry)), Some(b)) = (current.as_mut(), chunk_opt) {
            if b.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&b);
                entry.chunk_hashes.push(arr);
            }
        }
    }
    if let Some((_, prev_rel, prev_entry)) = current {
        map.insert(prev_rel, prev_entry);
    }
    Ok(map)
}

pub fn restore_file_from_entry(
    conn: &Connection,
    store: &ChunkStore,
    entry_id: i64,
    dest_path: &Path,
) -> Result<(u64, [u8; 32])> {
    let expected_blob: Vec<u8> = conn.query_row(
        "SELECT file_blake3 FROM file_entries WHERE id = ?1",
        params![entry_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(
        "SELECT chunk_hash FROM file_chunks WHERE entry_id = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map(params![entry_id], |r| r.get::<_, Vec<u8>>(0))?;
    let mut hashes = Vec::new();
    for r in rows {
        let b = r?;
        if b.len() != 32 {
            return Err(SsvError::Corruption("invalid chunk hash length in DB".into()));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&b);
        hashes.push(arr);
    }
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = dest_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".ssv-restore-{}.tmp", uuid::Uuid::new_v4().simple()));
    let (bytes_written, actual_hash) = {
        let f = fs::File::create(&tmp_path)?;
        let mut writer = std::io::BufWriter::new(f);
        let res = store.restore_chunks_to_writer(&hashes, &mut writer)?;
        let f = writer.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        res
    };
    if expected_blob.len() == 32 && actual_hash[..] != expected_blob[..] {
        let _ = fs::remove_file(&tmp_path);
        return Err(SsvError::Corruption(format!(
            "restored file BLAKE3 mismatch for entry {entry_id}"
        )));
    }
    fs::rename(&tmp_path, dest_path)?;
    if let Some(parent) = dest_path.parent() {
        sync_parent_dir(parent);
    }
    Ok((bytes_written, actual_hash))
}

pub fn pin_snapshot(conn: &Connection, snap_id: &str, pinned: bool) -> Result<SnapshotRecord> {
    let changed = conn.execute(
        "UPDATE snapshots SET pinned = ?1 WHERE id = ?2",
        params![pinned as i64, snap_id],
    )?;
    if changed == 0 {
        return Err(SsvError::NotFound(format!("snapshot '{snap_id}'")));
    }
    get_snapshot(conn, snap_id)
}

pub fn diff_snapshots(
    conn: &Connection,
    snap_a: &str,
    snap_b: &str,
) -> Result<Vec<SnapshotFileDiff>> {
    let a = load_snapshot_entries_brief(conn, snap_a)?;
    let b = load_snapshot_entries_brief(conn, snap_b)?;
    let mut all_paths: BTreeSet<String> = BTreeSet::new();
    all_paths.extend(a.keys().cloned());
    all_paths.extend(b.keys().cloned());

    let mut diffs = Vec::new();
    for path in all_paths {
        match (a.get(&path), b.get(&path)) {
            (None, Some((sz, h))) => diffs.push(SnapshotFileDiff {
                rel_path: path,
                change: "added".into(),
                old_size: None,
                new_size: Some(*sz),
                old_blake3: None,
                new_blake3: Some(hex_encode(h)),
            }),
            (Some((sz, h)), None) => diffs.push(SnapshotFileDiff {
                rel_path: path,
                change: "deleted".into(),
                old_size: Some(*sz),
                new_size: None,
                old_blake3: Some(hex_encode(h)),
                new_blake3: None,
            }),
            (Some((sz_a, h_a)), Some((sz_b, h_b))) if h_a != h_b || sz_a != sz_b => {
                diffs.push(SnapshotFileDiff {
                    rel_path: path,
                    change: "modified".into(),
                    old_size: Some(*sz_a),
                    new_size: Some(*sz_b),
                    old_blake3: Some(hex_encode(h_a)),
                    new_blake3: Some(hex_encode(h_b)),
                });
            }
            _ => {}
        }
    }
    Ok(diffs)
}

fn load_snapshot_entries_brief(
    conn: &Connection,
    snap_id: &str,
) -> Result<BTreeMap<String, (i64, [u8; 32])>> {
    let _ = get_snapshot(conn, snap_id)?;
    let mut stmt = conn.prepare(
        "SELECT rel_path, size_bytes, file_blake3
         FROM file_entries WHERE snapshot_id = ?1 AND is_deleted = 0",
    )?;
    let rows = stmt.query_map(params![snap_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Vec<u8>>(2)?,
        ))
    })?;
    let mut map = BTreeMap::new();
    for row in rows {
        let (rel, sz, blob) = row?;
        if blob.len() == 32 {
            let mut h = [0u8; 32];
            h.copy_from_slice(&blob);
            map.insert(rel, (sz, h));
        }
    }
    Ok(map)
}

pub fn snapshot_status(conn: &Connection, store: &ChunkStore) -> Result<SnapshotSummary> {
    let root_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM watched_roots", [], |r| r.get(0))?;
    let snapshot_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
    let pinned_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM snapshots WHERE pinned = 1",
        [],
        |r| r.get(0),
    )?;
    let chunk_count: i64 = conn.query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))?;
    let total_raw_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(size_bytes), 0) FROM file_entries WHERE is_deleted = 0",
        [],
        |r| r.get(0),
    )?;
    let total_stored_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
        [],
        |r| r.get(0),
    )?;
    let dedup_ratio = if total_stored_bytes > 0 {
        total_raw_bytes as f64 / total_stored_bytes as f64
    } else {
        1.0
    };
    let orphan_tmp_cleaned = store.sweep_orphan_tmp().unwrap_or(0);
    let mut per_root_bytes = Vec::new();
    let mut root_stmt = conn.prepare(
        "SELECT id, path, profile, quota_bytes FROM watched_roots ORDER BY path ASC",
    )?;
    let root_rows: Vec<(String, String, String, i64)> = root_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for (root_id, path, profile, quota_bytes) in root_rows {
        let r_snaps: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshots WHERE root_id = ?1",
                params![&root_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let r_raw: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(fe.size_bytes), 0)
                 FROM file_entries fe
                 JOIN snapshots s ON s.id = fe.snapshot_id
                 WHERE s.root_id = ?1 AND fe.is_deleted = 0",
                params![&root_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let r_stored: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(stored_len), 0) FROM (
                     SELECT DISTINCT c.hash, c.stored_len
                     FROM chunks c
                     JOIN file_chunks fc ON fc.chunk_hash = c.hash
                     JOIN file_entries fe ON fe.id = fc.entry_id
                     JOIN snapshots s ON s.id = fe.snapshot_id
                     WHERE s.root_id = ?1
                 )",
                params![&root_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        per_root_bytes.push(RootStorageUsage {
            root_id,
            path,
            profile,
            stored_bytes: r_stored,
            raw_bytes: r_raw,
            quota_bytes,
            snapshot_count: r_snaps,
        });
    }
    Ok(SnapshotSummary {
        root_count,
        snapshot_count,
        pinned_count,
        chunk_count,
        total_raw_bytes,
        total_stored_bytes,
        dedup_ratio,
        orphan_tmp_cleaned,
        per_root_bytes,
    })
}

pub fn recompute_chunk_ref_counts(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE chunks SET ref_count = COALESCE((
            SELECT COUNT(*) FROM file_chunks WHERE file_chunks.chunk_hash = chunks.hash
        ), 0)",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies GFS retention, hard quota eviction, and two-phase mark-and-sweep GC.
/// Pinned snapshots are strictly exempt from eviction.
pub fn run_gc(
    conn: &Connection,
    store: &ChunkStore,
    policy: &RetentionPolicy,
    grace_sec: i64,
    dry_run: bool,
) -> Result<GcReport> {
    let now_s = now_sec();
    let mut to_prune: Vec<String> = Vec::new();
    let mut pinned_warning = false;

    let mut roots_stmt = conn.prepare("SELECT id, quota_bytes FROM watched_roots")?;
    let roots: Vec<(String, i64)> = roots_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    chaos_point!("gc_01");

    for (root_id, _quota) in &roots {
        let mut stmt = conn.prepare(
            "SELECT id, created_at, pinned FROM snapshots
             WHERE root_id = ?1 ORDER BY created_at DESC",
        )?;
        let snaps: Vec<(String, i64, bool)> = stmt
            .query_map(params![root_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut keep_hourly = HashSet::new();
        let mut keep_daily = HashSet::new();
        let mut keep_weekly = HashSet::new();

        for (idx, (sid, created_ns, pinned)) in snaps.iter().enumerate() {
            if *pinned || idx == 0 {
                continue;
            }
            let age_s = (now_s - (*created_ns / 1_000_000_000)).max(0);
            if age_s <= policy.keep_all_hours * 3600 {
                continue;
            }
            if age_s <= policy.keep_hourly_days * 86_400 {
                let bucket = (*created_ns / 1_000_000_000) / 3600;
                if keep_hourly.insert(bucket) {
                    continue;
                }
            } else if age_s <= policy.keep_daily_days * 86_400 {
                let bucket = (*created_ns / 1_000_000_000) / 86_400;
                if keep_daily.insert(bucket) {
                    continue;
                }
            } else if age_s <= policy.keep_weekly_days * 86_400 {
                let bucket = (*created_ns / 1_000_000_000) / (7 * 86_400);
                if keep_weekly.insert(bucket) {
                    continue;
                }
            }
            to_prune.push(sid.clone());
        }
    }

    // Enforce hard quota: if total stored bytes exceed aggregate quota, evict oldest unpinned snapshots.
    let total_quota: i64 = roots.iter().map(|(_, q)| *q).sum();
    if total_quota > 0 {
        let current_stored: i64 = conn.query_row(
            "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
            [],
            |r| r.get(0),
        )?;
        let pinned_bytes: i64 = conn.query_row(
            "SELECT COALESCE(SUM(DISTINCT c.stored_len), 0)
             FROM chunks c
             JOIN file_chunks fc ON fc.chunk_hash = c.hash
             JOIN file_entries fe ON fe.id = fc.entry_id
             JOIN snapshots s ON s.id = fe.snapshot_id
             WHERE s.pinned = 1",
            [],
            |r| r.get(0),
        )?;
        if pinned_bytes * 10 >= total_quota * 9 {
            pinned_warning = true;
            if !dry_run {
                if let Some((first_root, _)) = roots.first() {
                    let _ = create_simple_alert(conn, first_root, "pinned_quota_high", "amber", 1, None);
                }
            }
        }
        if current_stored > total_quota {
            let mut stmt = conn.prepare(
                "SELECT id FROM snapshots WHERE pinned = 0 ORDER BY created_at ASC",
            )?;
            let unpinned: Vec<String> = stmt
                .query_map([], |r| r.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            for sid in unpinned {
                if !to_prune.contains(&sid) {
                    to_prune.push(sid);
                }
            }
        }
    }

    if dry_run {
        let unref_count: usize = conn.query_row(
            "SELECT COUNT(*) FROM chunks WHERE ref_count = 0",
            [],
            |r| r.get::<_, i64>(0),
        )? as usize;
        let remaining_stored_bytes: i64 = conn.query_row(
            "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
            [],
            |r| r.get(0),
        )?;
        return Ok(GcReport {
            dry_run: true,
            pruned_snapshots: to_prune.len(),
            tombstoned_chunks: unref_count,
            deleted_chunks: 0,
            reclaimed_bytes: 0,
            remaining_stored_bytes,
            pinned_warning,
        });
    }

    let pruned_snapshots = to_prune.len();
    chaos_point!("gc_02");
    if !to_prune.is_empty() {
        chaos_point!("gc_03");
        let tx = conn.unchecked_transaction()?;
        for sid in &to_prune {
            // Never delete a snapshot referenced by an alert.
            tx.execute(
                "UPDATE alerts SET pinned_snapshot_id = NULL WHERE pinned_snapshot_id = ?1",
                params![sid],
            )?;
            tx.execute("DELETE FROM snapshots WHERE id = ?1 AND pinned = 0", params![sid])?;
        }
        chaos_point!("gc_04");
        tx.commit()?;
    }
    chaos_point!("gc_05");

    // Phase 1: Recompute reachability (mark) and tombstone unreferenced chunks.
    recompute_chunk_ref_counts(conn)?;
    chaos_point!("gc_06");
    let tombstoned_chunks = conn.execute(
        "UPDATE chunks SET tombstoned_at = ?1 WHERE ref_count = 0 AND tombstoned_at IS NULL",
        params![now_s],
    )?;
    // Un-tombstone any chunk that regained references.
    conn.execute(
        "UPDATE chunks SET tombstoned_at = NULL WHERE ref_count > 0 AND tombstoned_at IS NOT NULL",
        [],
    )?;
    chaos_point!("gc_07");

    // Phase 2: Sweep tombstoned chunks older than grace window.
    let cutoff = now_s - grace_sec;
    let mut stmt = conn.prepare(
        "SELECT hash, stored_len FROM chunks
         WHERE ref_count = 0 AND tombstoned_at IS NOT NULL AND tombstoned_at <= ?1",
    )?;
    let doomed: Vec<(Vec<u8>, i64)> = stmt
        .query_map(params![cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    let mut deleted_chunks = 0usize;
    let mut reclaimed_bytes = 0i64;
    for (blob, slen) in doomed {
        if blob.len() != 32 {
            continue;
        }
        let mut h = [0u8; 32];
        h.copy_from_slice(&blob);
        chaos_point!("gc_08");
        let _ = store.delete_chunk_file(&h);
        chaos_point!("gc_09");
        conn.execute("DELETE FROM chunks WHERE hash = ?1 AND ref_count = 0", params![&h[..]])?;
        deleted_chunks += 1;
        reclaimed_bytes += slen;
    }

    let remaining_stored_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
        [],
        |r| r.get(0),
    )?;
    chaos_point!("gc_10");
    let _ = store.sweep_orphan_tmp();

    Ok(GcReport {
        dry_run: false,
        pruned_snapshots,
        tombstoned_chunks,
        deleted_chunks,
        reclaimed_bytes,
        remaining_stored_bytes,
        pinned_warning,
    })
}

pub fn create_simple_alert(
    conn: &Connection,
    root_id: &str,
    kind: &str,
    severity: &str,
    affected_count: i64,
    pinned_snapshot_id: Option<&str>,
) -> Result<String> {
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    conn.execute(
        "INSERT INTO alerts (id, root_id, kind, severity, affected_count, pinned_snapshot_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            root_id,
            kind,
            severity,
            affected_count,
            pinned_snapshot_id,
            now_ns()
        ],
    )?;
    Ok(id)
}

#[cfg(test)]
mod optimization_tests {
    use super::*;
    use crate::config::StorePaths;
    use crate::db::{add_watched_root, list_alerts, open_store_db};
    use crate::ipc_types::WatchAddRequest;

    fn setup_store(tmp: &tempfile::TempDir) -> (Connection, ChunkStore, std::path::PathBuf, String) {
        let paths = StorePaths::from_root(tmp.path().join("store"));
        paths.ensure_dirs().unwrap();
        let conn = open_store_db(&paths).unwrap();
        let cs = ChunkStore::new(paths.chunks_dir.clone());
        let root_dir = tmp.path().join("vault");
        fs::create_dir_all(&root_dir).unwrap();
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
        (conn, cs, root_dir, added.id)
    }

    #[test]
    fn ignored_directories_are_pruned_before_descending() {
        let tmp = tempfile::tempdir().unwrap();
        let (conn, cs, root_dir, root_id) = setup_store(&tmp);
        fs::write(root_dir.join("note.md"), b"keep me").unwrap();
        let nm = root_dir.join("node_modules/pkg");
        fs::create_dir_all(&nm).unwrap();
        fs::write(nm.join("ignored.js"), b"skip me").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = root_dir.join("node_modules/locked");
            fs::create_dir_all(&locked).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        }

        let outcome = create_snapshot(&conn, &cs, &root_id, "prune_test", false, &[]).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = root_dir.join("node_modules/locked");
            let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
        }

        assert_eq!(outcome.snapshot.total_files, 1);
        assert!(list_alerts(&conn, true).unwrap().is_empty());
        let prev = load_latest_entries_map(&conn, &root_id).unwrap();
        assert!(prev.contains_key("note.md"));
        assert!(!prev.keys().any(|k| k.contains("node_modules")));
    }

    #[test]
    fn single_join_latest_entries_reuses_empty_and_multichunk_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (conn, cs, root_dir, root_id) = setup_store(&tmp);
        fs::write(root_dir.join("empty.txt"), b"").unwrap();
        let big_data: Vec<u8> = (0usize..(1500 * 1024))
            .map(|i| ((i.wrapping_mul(31) ^ (i >> 7)) & 0xff) as u8)
            .collect();
        fs::write(root_dir.join("multi.bin"), &big_data).unwrap();

        let s1 = create_snapshot(&conn, &cs, &root_id, "first", false, &[]).unwrap();
        assert_eq!(s1.snapshot.total_files, 2);
        let prev = load_latest_entries_map(&conn, &root_id).unwrap();
        assert_eq!(prev.len(), 2);
        assert!(prev["empty.txt"].chunk_hashes.is_empty());
        assert!(!prev["multi.bin"].chunk_hashes.is_empty());

        let s2 = create_snapshot(&conn, &cs, &root_id, "second", false, &[]).unwrap();
        assert_eq!(s2.new_chunks_written, 0);
        assert_eq!(s2.snapshot.total_files, 2);
        assert_eq!(s2.snapshot.total_bytes, big_data.len() as i64);
        assert!(diff_snapshots(&conn, &s1.snapshot.id, &s2.snapshot.id).unwrap().is_empty());
    }
}
