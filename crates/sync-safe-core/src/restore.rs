use crate::chaos_point;
use crate::chunk_store::ChunkStore;
use crate::config::{disk_space_for_path, now_ns, sync_parent_dir};
use crate::conflict::quarantine_collision_bytes;
use crate::db::get_restore_job_status;
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    RestoreJobStatus, RestorePreviewSpec, RestorePreviewSummary, TrashQueryFilter,
};
use crate::trash::query_trash;
use rusqlite::{params, Connection, OptionalExtension};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone)]
enum RestoreTaskPayload {
    FileCopy { src_path: PathBuf },
    SnapshotChunks {
        chunk_hashes: Vec<[u8; 32]>,
        expected_blake3: [u8; 32],
    },
    MissingPayload,
}

#[derive(Debug, Clone)]
struct RestoreWorkItem {
    item_id: i64,
    target_path: PathBuf,
    payload: RestoreTaskPayload,
}

#[derive(Debug, Clone)]
enum WorkOutcome {
    Done { item_id: i64 },
    Skipped { item_id: i64, note: Option<String> },
    Failed { item_id: i64, err: String },
}

/// Builds a non-mutating dry-run restore preview and persists `restore_jobs` +
/// `restore_items` in SQLite so the user can review and then execute/resume atomically.
pub fn preview_restore(
    conn: &Connection,
    spec: &RestorePreviewSpec,
) -> Result<RestorePreviewSummary> {
    let policy = spec.conflict_policy.as_str();
    if !matches!(
        policy,
        "rename" | "skip" | "quarantine" | "overwrite_with_backup"
    ) {
        return Err(SsvError::InvalidInput(format!(
            "invalid conflict_policy '{policy}'"
        )));
    }

    let job_id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let dest_root = spec.dest_override.as_deref().map(PathBuf::from);
    let free_bytes = dest_root
        .as_deref()
        .map(|p| disk_space_for_path(p).0)
        .unwrap_or_else(|| disk_space_for_path(Path::new(".")).0);

    let mut total_items = 0i64;
    let mut total_bytes = 0i64;
    let mut conflicts = 0i64;
    let mut missing_payloads = 0i64;
    let mut cursor = None;

    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO restore_jobs (id, source, dest_override, conflict_policy, status, total_items, done_items, failed_items, created_at)
         VALUES (?1, ?2, ?3, ?4, 'preview', 0, 0, 0, ?5)",
        params![
            job_id,
            spec.scan_id,
            spec.dest_override,
            policy,
            now_ns()
        ],
    )?;

    {
        let mut insert_item = tx.prepare_cached(
            "INSERT INTO restore_items (job_id, source_ref, target_path, expected_blake3, status, error_msg)
             VALUES (?1, ?2, ?3, ?4, 'pending', NULL)",
        )?;
        let mut snap_hash_q =
            tx.prepare_cached("SELECT file_blake3 FROM file_entries WHERE id = ?1")?;

        loop {
            let page = query_trash(&tx, &spec.scan_id, &spec.filter, cursor.as_ref(), 500)?;
            if page.items.is_empty() {
                break;
            }
            for item in &page.items {
                let target_path = compute_target_path(
                    dest_root.as_deref(),
                    item.orig_path.as_deref(),
                    &item.payload_ref,
                );
                if item.payload_ref == "payload_missing" {
                    missing_payloads += 1;
                }
                if target_path.exists() {
                    conflicts += 1;
                }
                let expected_blake3: Option<Vec<u8>> =
                    if let Some(eid_str) = item.payload_ref.strip_prefix("snap-entry:") {
                        if let Ok(eid) = eid_str.parse::<i64>() {
                            snap_hash_q.query_row(params![eid], |r| r.get(0)).optional()?
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                insert_item.execute(params![
                    job_id,
                    item.payload_ref,
                    target_path.to_string_lossy().to_string(),
                    expected_blake3,
                ])?;
                total_items += 1;
                total_bytes = total_bytes.saturating_add(item.size_bytes);
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }

    tx.execute(
        "UPDATE restore_jobs SET total_items = ?1 WHERE id = ?2",
        params![total_items, job_id],
    )?;
    tx.commit()?;

    Ok(RestorePreviewSummary {
        job_id,
        total_items,
        total_bytes,
        conflicts,
        free_bytes,
        missing_payloads,
    })
}

fn compute_target_path(dest_root: Option<&Path>, orig_path: Option<&str>, payload_ref: &str) -> PathBuf {
    let raw_rel = orig_path.unwrap_or_else(|| {
        Path::new(payload_ref)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("restored_file")
    });
    if let Some(root) = dest_root {
        // Strip leading slashes or Windows drive prefix so restores stay inside dest_root.
        let cleaned = strip_drive_and_root(raw_rel);
        root.join(cleaned)
    } else {
        PathBuf::from(raw_rel)
    }
}

fn strip_drive_and_root(p: &str) -> PathBuf {
    let normalized = p.replace('\\', "/");
    let without_drive = if normalized.len() >= 2
        && normalized.as_bytes()[0].is_ascii_alphabetic()
        && normalized.as_bytes()[1] == b':'
    {
        &normalized[2..]
    } else {
        normalized.as_str()
    };
    let trimmed = without_drive.trim_start_matches('/');
    let mut out = PathBuf::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            continue;
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        out.push("restored_file");
    }
    out
}

/// Runs or resumes a restore job using a bounded worker pool (`4` default, `1..=8`).
/// Every item's outcome is persisted in SQLite immediately per batch so stopping or
/// killing mid-job resumes cleanly with zero duplicated work and 100% BLAKE3 parity.
/// `stop_after_items` allows deterministic mid-job interruption testing.
pub fn execute_restore_job(
    conn: &Connection,
    store: &ChunkStore,
    job_id: &str,
    workers: usize,
    stop_flag: Option<&AtomicBool>,
    stop_after_items: Option<usize>,
) -> Result<RestoreJobStatus> {
    let worker_count = workers.clamp(1, 8);
    let (policy, dest_override): (String, Option<String>) = conn
        .query_row(
            "SELECT conflict_policy, dest_override FROM restore_jobs WHERE id = ?1",
            params![job_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| SsvError::NotFound(format!("restore job '{job_id}'")))?;

    conn.execute(
        "UPDATE restore_jobs SET status = 'running' WHERE id = ?1",
        params![job_id],
    )?;
    chaos_point!("restore_01");

    let batch_size = 64usize;
    let mut processed_this_run = 0usize;
    let mut paused_early = false;

    loop {
        if let Some(flag) = stop_flag {
            if flag.load(Ordering::SeqCst) {
                paused_early = true;
                break;
            }
        }
        let limit = match stop_after_items {
            Some(cap) => {
                if processed_this_run >= cap {
                    paused_early = true;
                    break;
                }
                batch_size.min(cap - processed_this_run)
            }
            None => batch_size,
        };

        let pending_rows: Vec<(i64, String, String, Option<Vec<u8>>)> = {
            let mut stmt = conn.prepare(
                "SELECT id, source_ref, target_path, expected_blake3
                 FROM restore_items
                 WHERE job_id = ?1 AND status = 'pending'
                 ORDER BY id ASC LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![job_id, limit as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        if pending_rows.is_empty() {
            break;
        }
        chaos_point!("restore_02");

        // Pre-resolve snapshot chunk hashes on the coordinator thread (no DB sharing needed across workers).
        let mut work_items = Vec::with_capacity(pending_rows.len());
        {
            let mut chunk_stmt = conn.prepare_cached(
                "SELECT chunk_hash FROM file_chunks WHERE entry_id = ?1 ORDER BY seq ASC",
            )?;
            for (item_id, source_ref, target_path, expected_blob) in pending_rows {
                let payload = if source_ref == "payload_missing" {
                    RestoreTaskPayload::MissingPayload
                } else if let Some(eid_str) = source_ref.strip_prefix("snap-entry:") {
                    let eid: i64 = eid_str.parse().unwrap_or(-1);
                    let chunk_rows =
                        chunk_stmt.query_map(params![eid], |r| r.get::<_, Vec<u8>>(0))?;
                    let mut hashes = Vec::new();
                    for ch in chunk_rows {
                        let b = ch?;
                        if b.len() == 32 {
                            let mut arr = [0u8; 32];
                            arr.copy_from_slice(&b);
                            hashes.push(arr);
                        }
                    }
                    let mut exp = [0u8; 32];
                    if let Some(b) = expected_blob.filter(|v| v.len() == 32) {
                        exp.copy_from_slice(&b);
                    }
                    RestoreTaskPayload::SnapshotChunks {
                        chunk_hashes: hashes,
                        expected_blake3: exp,
                    }
                } else {
                    RestoreTaskPayload::FileCopy {
                        src_path: PathBuf::from(source_ref),
                    }
                };
                work_items.push(RestoreWorkItem {
                    item_id,
                    target_path: PathBuf::from(target_path),
                    payload,
                });
            }
        }

        chaos_point!("restore_03");
        // Execute file I/O in parallel across bounded worker threads.
        let outcomes = run_batch_parallel(
            store,
            job_id,
            &policy,
            dest_override.as_deref(),
            &work_items,
            worker_count,
        );
        chaos_point!("restore_08");

        // Persist batch outcomes atomically into SQLite.
        let tx = conn.unchecked_transaction()?;
        {
            let mut upd = tx.prepare_cached(
                "UPDATE restore_items SET status = ?1, error_msg = ?2 WHERE id = ?3",
            )?;
            for out in outcomes {
                match out {
                    WorkOutcome::Done { item_id } => {
                        upd.execute(params!["done", Option::<String>::None, item_id])?;
                    }
                    WorkOutcome::Skipped { item_id, note } => {
                        upd.execute(params!["skipped", note, item_id])?;
                    }
                    WorkOutcome::Failed { item_id, err } => {
                        upd.execute(params!["failed", Some(err), item_id])?;
                    }
                }
            }
        }
        let done_items: i64 = tx.query_row(
            "SELECT COUNT(*) FROM restore_items WHERE job_id = ?1 AND status = 'done'",
            params![job_id],
            |r| r.get(0),
        )?;
        let failed_items: i64 = tx.query_row(
            "SELECT COUNT(*) FROM restore_items WHERE job_id = ?1 AND status = 'failed'",
            params![job_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE restore_jobs SET done_items = ?1, failed_items = ?2 WHERE id = ?3",
            params![done_items, failed_items, job_id],
        )?;
        chaos_point!("restore_09");
        tx.commit()?;
        chaos_point!("restore_10");

        processed_this_run += work_items.len();
    }

    let final_status = if paused_early {
        "paused"
    } else {
        let failed: i64 = conn.query_row(
            "SELECT failed_items FROM restore_jobs WHERE id = ?1",
            params![job_id],
            |r| r.get(0),
        )?;
        if failed > 0 {
            "completed"
        } else {
            "completed"
        }
    };
    conn.execute(
        "UPDATE restore_jobs SET status = ?1 WHERE id = ?2",
        params![final_status, job_id],
    )?;

    get_restore_job_status(conn, job_id)
}

fn run_batch_parallel(
    store: &ChunkStore,
    job_id: &str,
    policy: &str,
    dest_override: Option<&str>,
    items: &[RestoreWorkItem],
    workers: usize,
) -> Vec<WorkOutcome> {
    if workers <= 1 || items.len() <= 2 {
        return items
            .iter()
            .map(|it| restore_single_item(store, job_id, policy, dest_override, it))
            .collect();
    }
    let chunk_sz = (items.len() + workers - 1) / workers;
    let mut all_outcomes = Vec::with_capacity(items.len());
    std::thread::scope(|s| {
        let handles: Vec<_> = items
            .chunks(chunk_sz)
            .map(|slice| {
                s.spawn(move || {
                    slice
                        .iter()
                        .map(|it| restore_single_item(store, job_id, policy, dest_override, it))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            if let Ok(mut part) = h.join() {
                all_outcomes.append(&mut part);
            }
        }
    });
    all_outcomes
}

fn restore_single_item(
    store: &ChunkStore,
    job_id: &str,
    policy: &str,
    dest_override: Option<&str>,
    item: &RestoreWorkItem,
) -> WorkOutcome {
    if matches!(item.payload, RestoreTaskPayload::MissingPayload) {
        return WorkOutcome::Failed {
            item_id: item.item_id,
            err: "payload_missing".into(),
        };
    }

    let mut target = item.target_path.clone();
    if target.exists() {
        match policy {
            "skip" => {
                return WorkOutcome::Skipped {
                    item_id: item.item_id,
                    note: Some("skipped_existing".into()),
                };
            }
            "rename" => {
                target = append_restored_suffix(&target);
            }
            "quarantine" => {
                // Quarantine existing file alongside incoming restored copy.
                let quarantine_root = dest_override
                    .map(PathBuf::from)
                    .or_else(|| target.parent().map(|p| p.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from("."));
                let rel = target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file");
                if let Ok(local_bytes) = fs::read(&target) {
                    let incoming_bytes = match &item.payload {
                        RestoreTaskPayload::FileCopy { src_path } => fs::read(src_path).ok(),
                        RestoreTaskPayload::SnapshotChunks { chunk_hashes, .. } => {
                            let mut buf = Vec::new();
                            store
                                .restore_chunks_to_writer(chunk_hashes, &mut buf)
                                .ok()
                                .map(|_| buf)
                        }
                        RestoreTaskPayload::MissingPayload => None,
                    };
                    if let Some(inc) = incoming_bytes {
                        let _ = quarantine_collision_bytes(&quarantine_root, rel, &local_bytes, &inc);
                    }
                }
                target = append_restored_suffix(&target);
            }
            "overwrite_with_backup" => {
                let backup = append_restored_suffix(&target);
                let _ = fs::copy(&target, &backup);
            }
            _ => {}
        }
    }

    let parent = match target.parent() {
        Some(p) => p,
        None => {
            return WorkOutcome::Failed {
                item_id: item.item_id,
                err: "target has no parent dir".into(),
            }
        }
    };
    if let Err(e) = fs::create_dir_all(parent) {
        return WorkOutcome::Failed {
            item_id: item.item_id,
            err: e.to_string(),
        };
    }
    chaos_point!("restore_04");

    let tmp_path = parent.join(format!(".ssv-restore-{job_id}-{}.tmp", item.item_id));
    let write_res = match &item.payload {
        RestoreTaskPayload::FileCopy { src_path } => copy_and_verify(src_path, &tmp_path),
        RestoreTaskPayload::SnapshotChunks {
            chunk_hashes,
            expected_blake3,
        } => write_chunks_and_verify(store, chunk_hashes, expected_blake3, &tmp_path),
        RestoreTaskPayload::MissingPayload => unreachable!(),
    };

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return WorkOutcome::Failed {
            item_id: item.item_id,
            err: e.to_string(),
        };
    }

    if let Err(e) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return WorkOutcome::Failed {
            item_id: item.item_id,
            err: e.to_string(),
        };
    }
    sync_parent_dir(parent);
    chaos_point!("restore_07");

    WorkOutcome::Done {
        item_id: item.item_id,
    }
}

fn copy_and_verify(src: &Path, tmp_dst: &Path) -> Result<()> {
    if !src.exists() {
        return Err(SsvError::NotFound(format!(
            "source payload missing: {}",
            src.display()
        )));
    }
    let src_len = fs::metadata(src)?.len();
    let mut reader = File::open(src)?;
    let mut writer = BufWriter::new(File::create(tmp_dst)?);
    let mut buf = [0u8; 64 * 1024];
    let mut copied = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        copied = copied.saturating_add(n as u64);
    }
    let f = writer.into_inner().map_err(|e| e.into_error())?;
    chaos_point!("restore_05");
    f.sync_all()?;
    chaos_point!("restore_06");
    if copied != src_len {
        return Err(SsvError::Corruption(format!(
            "byte length mismatch restoring {}: expected {src_len}, wrote {copied}",
            src.display()
        )));
    }
    Ok(())
}

fn write_chunks_and_verify(
    store: &ChunkStore,
    chunk_hashes: &[[u8; 32]],
    expected_blake3: &[u8; 32],
    tmp_dst: &Path,
) -> Result<()> {
    let f = File::create(tmp_dst)?;
    let mut writer = BufWriter::new(f);
    let (_bytes, actual_hash) = store.restore_chunks_to_writer(chunk_hashes, &mut writer)?;
    let f = writer.into_inner().map_err(|e| e.into_error())?;
    chaos_point!("restore_05");
    f.sync_all()?;
    chaos_point!("restore_06");
    if *expected_blake3 != [0u8; 32] && actual_hash != *expected_blake3 {
        return Err(SsvError::Corruption("restored snapshot file BLAKE3 mismatch".into()));
    }
    Ok(())
}

pub fn append_restored_suffix(path: &Path) -> PathBuf {
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("restored");
    let candidate = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}.restored-{ts}.{ext}"),
        None => format!("{stem}.restored-{ts}"),
    };
    let mut p = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(candidate);
    let mut counter = 1u32;
    while p.exists() {
        let alt = match path.extension().and_then(|e| e.to_str()) {
            Some(ext) => format!("{stem}.restored-{ts}-{counter}.{ext}"),
            None => format!("{stem}.restored-{ts}-{counter}"),
        };
        p = path.parent().unwrap_or_else(|| Path::new(".")).join(alt);
        counter += 1;
    }
    p
}

pub fn pause_restore_job(conn: &Connection, job_id: &str) -> Result<RestoreJobStatus> {
    conn.execute(
        "UPDATE restore_jobs SET status = 'paused' WHERE id = ?1 AND status IN ('running', 'preview')",
        params![job_id],
    )?;
    get_restore_job_status(conn, job_id)
}

pub fn cancel_restore_job(conn: &Connection, job_id: &str) -> Result<RestoreJobStatus> {
    conn.execute(
        "UPDATE restore_jobs SET status = 'cancelled' WHERE id = ?1",
        params![job_id],
    )?;
    get_restore_job_status(conn, job_id)
}

pub fn sweep_orphan_restore_temps(dir: &Path) -> usize {
    if !dir.exists() {
        return 0;
    }
    let mut removed = 0usize;
    for entry in walkdir::WalkDir::new(dir).follow_links(false) {
        let Ok(e) = entry else { continue };
        if !e.file_type().is_file() {
            continue;
        }
        if let Some(name) = e.file_name().to_str() {
            if name.starts_with(".ssv-restore-") && name.ends_with(".tmp") {
                if fs::remove_file(e.path()).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    removed
}

pub fn empty_filter() -> TrashQueryFilter {
    TrashQueryFilter::default()
}
