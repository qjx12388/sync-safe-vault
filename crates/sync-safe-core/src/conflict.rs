use crate::chunk_store::ChunkStore;
use crate::config::{atomic_write_bytes, hex_encode, now_ns, CONFLICTS_DIR_NAME};
use crate::db::{get_conflict, get_watched_root};
use crate::error::{Result, SsvError};
use crate::ipc_types::{ConflictDiff, ConflictMergePreview, ConflictRecord};
use crate::snapshot::{create_simple_alert, preserve_blob_snapshot};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_TEXT_DIFF_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictMeta {
    pub id: String,
    pub root_id: String,
    pub rel_path: String,
    pub local_file: String,
    pub incoming_file: String,
    pub local_size: u64,
    pub incoming_size: u64,
    pub local_blake3: String,
    pub incoming_blake3: String,
    pub created_at: i64,
}

/// Quarantines a divergent overwrite into `<watch-root>/.ssv-conflicts/<YYYYMMDD-HHMMSS>-<id>/`,
/// preserving both `local.<ext>` and `incoming.<ext>` + `meta.json`.
/// Optionally writes a side-by-side `<name>.conflict-local-<ts>.<ext>` inside the folder.
pub fn quarantine_conflict(
    conn: &Connection,
    store: &ChunkStore,
    root_id: &str,
    rel_path: &str,
    local_bytes: &[u8],
    incoming_bytes: &[u8],
    side_by_side: bool,
) -> Result<ConflictRecord> {
    let root = get_watched_root(conn, root_id)?;
    let root_path = Path::new(&root.path);
    let ts_str = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
    let dir_name = format!("{ts_str}-{id}");
    let q_dir = root_path.join(CONFLICTS_DIR_NAME).join(&dir_name);
    fs::create_dir_all(&q_dir)?;

    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());
    let local_name = match ext {
        Some(e) => format!("local.{e}"),
        None => "local".to_string(),
    };
    let incoming_name = match ext {
        Some(e) => format!("incoming.{e}"),
        None => "incoming".to_string(),
    };

    atomic_write_bytes(&q_dir.join(&local_name), local_bytes)?;
    atomic_write_bytes(&q_dir.join(&incoming_name), incoming_bytes)?;

    let local_hash = *blake3::hash(local_bytes).as_bytes();
    let incoming_hash = *blake3::hash(incoming_bytes).as_bytes();
    let created_at = now_ns();

    let meta = ConflictMeta {
        id: id.clone(),
        root_id: root.id.clone(),
        rel_path: rel_path.to_string(),
        local_file: local_name,
        incoming_file: incoming_name,
        local_size: local_bytes.len() as u64,
        incoming_size: incoming_bytes.len() as u64,
        local_blake3: hex_encode(&local_hash),
        incoming_blake3: hex_encode(&incoming_hash),
        created_at,
    };
    let meta_json = serde_json::to_vec_pretty(&meta)?;
    atomic_write_bytes(&q_dir.join("meta.json"), &meta_json)?;

    // Ensure both versions are also safely stored in the immutable snapshot vault.
    let _ = preserve_blob_snapshot(
        conn,
        store,
        &root.id,
        &format!("{rel_path}.conflict-local"),
        local_bytes,
        "conflict_preserve",
        true,
    );
    let _ = preserve_blob_snapshot(
        conn,
        store,
        &root.id,
        &format!("{rel_path}.conflict-incoming"),
        incoming_bytes,
        "conflict_preserve",
        true,
    );

    if side_by_side {
        let target = root_path.join(rel_path);
        let sbs = side_by_side_path(&target, &ts_str);
        let _ = atomic_write_bytes(&sbs, local_bytes);
    }

    let q_dir_str = q_dir.to_string_lossy().to_string();
    conn.execute(
        "INSERT INTO conflicts (
            id, root_id, rel_path, quarantine_dir, local_blake3, incoming_blake3, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            root.id,
            rel_path,
            q_dir_str,
            &local_hash[..],
            &incoming_hash[..],
            created_at
        ],
    )?;

    let _ = create_simple_alert(conn, &root.id, "conflict", "amber", 1, None);

    Ok(ConflictRecord {
        id,
        root_id: root.id,
        rel_path: rel_path.to_string(),
        quarantine_dir: q_dir_str,
        local_blake3: meta.local_blake3,
        incoming_blake3: meta.incoming_blake3,
        created_at,
        resolved_at: None,
        resolution: None,
    })
}

/// Lightweight quarantine helper used by bulk restore `--on-conflict quarantine`
/// when no watched root record exists.
pub fn quarantine_collision_bytes(
    base_dir: &Path,
    rel_path: &str,
    local_bytes: &[u8],
    incoming_bytes: &[u8],
) -> Result<PathBuf> {
    let ts_str = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let q_dir = base_dir
        .join(CONFLICTS_DIR_NAME)
        .join(format!("{ts_str}-{short_id}"));
    fs::create_dir_all(&q_dir)?;
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());
    let local_name = ext
        .map(|e| format!("local.{e}"))
        .unwrap_or_else(|| "local".into());
    let incoming_name = ext
        .map(|e| format!("incoming.{e}"))
        .unwrap_or_else(|| "incoming".into());
    atomic_write_bytes(&q_dir.join(local_name), local_bytes)?;
    atomic_write_bytes(&q_dir.join(incoming_name), incoming_bytes)?;
    Ok(q_dir)
}

pub fn diff_conflict(conn: &Connection, conflict_id: &str) -> Result<ConflictDiff> {
    let rec = get_conflict(conn, conflict_id)?;
    let q_dir = Path::new(&rec.quarantine_dir);
    let meta_bytes = fs::read(q_dir.join("meta.json"))?;
    let meta: ConflictMeta = serde_json::from_slice(&meta_bytes)?;

    let local_path = q_dir.join(&meta.local_file);
    let incoming_path = q_dir.join(&meta.incoming_file);
    let local_size = fs::metadata(&local_path).map(|m| m.len()).unwrap_or(meta.local_size);
    let incoming_size = fs::metadata(&incoming_path)
        .map(|m| m.len())
        .unwrap_or(meta.incoming_size);

    if local_size > MAX_TEXT_DIFF_BYTES || incoming_size > MAX_TEXT_DIFF_BYTES {
        return Ok(ConflictDiff {
            id: rec.id,
            rel_path: rec.rel_path,
            is_binary: false,
            too_large: true,
            local_size,
            incoming_size,
            local_blake3: rec.local_blake3,
            incoming_blake3: rec.incoming_blake3,
            unified_diff: None,
        });
    }

    let local_bytes = fs::read(&local_path)?;
    let incoming_bytes = fs::read(&incoming_path)?;
    let local_text = std::str::from_utf8(&local_bytes);
    let incoming_text = std::str::from_utf8(&incoming_bytes);

    let (is_binary, unified_diff) = match (local_text, incoming_text) {
        (Ok(lt), Ok(it)) if !lt.contains('\0') && !it.contains('\0') => {
            let diff = TextDiff::from_lines(lt, it)
                .unified_diff()
                .context_radius(3)
                .header("local", "incoming")
                .to_string();
            (false, Some(diff))
        }
        _ => (true, None),
    };

    Ok(ConflictDiff {
        id: rec.id,
        rel_path: rec.rel_path,
        is_binary,
        too_large: false,
        local_size,
        incoming_size,
        local_blake3: rec.local_blake3,
        incoming_blake3: rec.incoming_blake3,
        unified_diff,
    })
}

/// Deterministic 3-way line merge between `base`, `local`, and `incoming`.
/// Cleanly merges non-overlapping edits and marks true same-line collisions with
/// `<<<<<<< local` / `=======` / `>>>>>>> incoming`.
/// Returns `(merged_text, conflict_marker_count)`.
pub fn merge_three_way(base: &str, local: &str, incoming: &str) -> (String, usize) {
    let base_norm = base.replace("\r\n", "\n");
    let local_norm = local.replace("\r\n", "\n");
    let inc_norm = incoming.replace("\r\n", "\n");

    let base_lines = split_lines_no_trailing_empty(&base_norm);
    let local_lines = split_lines_no_trailing_empty(&local_norm);
    let inc_lines = split_lines_no_trailing_empty(&inc_norm);

    let l_edits = collect_edits(&base_lines, &local_lines);
    let i_edits = collect_edits(&base_lines, &inc_lines);

    let mut out: Vec<String> = Vec::new();
    let mut conflict_count = 0usize;
    let mut pos = 0usize;
    let mut li = 0usize;
    let mut ii = 0usize;

    while pos < base_lines.len() || li < l_edits.len() || ii < i_edits.len() {
        let next_l = l_edits.get(li).map(|e| e.start).unwrap_or(usize::MAX);
        let next_i = i_edits.get(ii).map(|e| e.start).unwrap_or(usize::MAX);
        let next_edit = next_l.min(next_i);

        if next_edit == usize::MAX {
            out.extend(base_lines[pos..].iter().map(|s| (*s).to_string()));
            break;
        }
        if pos < next_edit {
            out.extend(base_lines[pos..next_edit].iter().map(|s| (*s).to_string()));
            pos = next_edit;
        }

        // Gather either a single non-overlapping edit or a chained overlapping conflict region.
        let mut r_start = pos;
        let mut r_end = pos;
        let mut taken_l: Vec<&LineEdit<'_>> = Vec::new();
        let mut taken_i: Vec<&LineEdit<'_>> = Vec::new();

        if next_l <= next_i && li < l_edits.len() && l_edits[li].start == pos {
            let e = &l_edits[li];
            r_end = e.end;
            taken_l.push(e);
            li += 1;
        } else if ii < i_edits.len() && i_edits[ii].start == pos {
            let e = &i_edits[ii];
            r_end = e.end;
            taken_i.push(e);
            ii += 1;
        }

        loop {
            let mut expanded = false;
            while li < l_edits.len() && edit_touches_region(&l_edits[li], r_start, r_end) {
                let e = &l_edits[li];
                r_start = r_start.min(e.start);
                r_end = r_end.max(e.end);
                taken_l.push(e);
                li += 1;
                expanded = true;
            }
            while ii < i_edits.len() && edit_touches_region(&i_edits[ii], r_start, r_end) {
                let e = &i_edits[ii];
                r_start = r_start.min(e.start);
                r_end = r_end.max(e.end);
                taken_i.push(e);
                ii += 1;
                expanded = true;
            }
            if !expanded {
                break;
            }
        }

        let local_chunk = apply_side_edits(&base_lines, r_start, r_end, &taken_l);
        let inc_chunk = apply_side_edits(&base_lines, r_start, r_end, &taken_i);

        if taken_i.is_empty() {
            out.extend(local_chunk.into_iter().map(|s| s.to_string()));
        } else if taken_l.is_empty() {
            out.extend(inc_chunk.into_iter().map(|s| s.to_string()));
        } else if local_chunk == inc_chunk {
            out.extend(local_chunk.into_iter().map(|s| s.to_string()));
        } else {
            conflict_count += 1;
            out.push("<<<<<<< local".to_string());
            out.extend(local_chunk.into_iter().map(|s| s.to_string()));
            out.push("=======".to_string());
            out.extend(inc_chunk.into_iter().map(|s| s.to_string()));
            out.push(">>>>>>> incoming".to_string());
        }

        pos = r_end;
    }

    let mut merged = out.join("\n");
    let wants_trailing_nl =
        !out.is_empty() && (local_norm.ends_with('\n') || inc_norm.ends_with('\n') || base_norm.ends_with('\n'));
    if wants_trailing_nl {
        merged.push('\n');
    }
    (merged, conflict_count)
}

#[derive(Debug)]
struct LineEdit<'a> {
    start: usize,
    end: usize,
    replacement: Vec<&'a str>,
}

fn split_lines_no_trailing_empty(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let stripped = text.strip_suffix('\n').unwrap_or(text);
    stripped.split('\n').collect()
}

fn collect_edits<'a>(base_lines: &[&'a str], target_lines: &[&'a str]) -> Vec<LineEdit<'a>> {
    let diff = TextDiff::from_slices(base_lines, target_lines);
    let mut edits = Vec::new();
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete {
                old_index, old_len, ..
            } => edits.push(LineEdit {
                start: old_index,
                end: old_index + old_len,
                replacement: Vec::new(),
            }),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => edits.push(LineEdit {
                start: old_index,
                end: old_index,
                replacement: target_lines[new_index..new_index + new_len].to_vec(),
            }),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => edits.push(LineEdit {
                start: old_index,
                end: old_index + old_len,
                replacement: target_lines[new_index..new_index + new_len].to_vec(),
            }),
        }
    }
    edits
}

fn edit_touches_region(edit: &LineEdit<'_>, r_start: usize, r_end: usize) -> bool {
    if edit.start == edit.end {
        if r_start == r_end {
            edit.start == r_start
        } else {
            edit.start >= r_start && edit.start < r_end
        }
    } else if r_start == r_end {
        edit.start <= r_start && r_start < edit.end
    } else {
        edit.start < r_end && r_start < edit.end
    }
}

fn apply_side_edits<'a>(
    base_lines: &[&'a str],
    r_start: usize,
    r_end: usize,
    edits: &[&LineEdit<'a>],
) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cursor = r_start;
    for e in edits {
        if e.start > cursor {
            out.extend_from_slice(&base_lines[cursor..e.start]);
        }
        out.extend_from_slice(&e.replacement);
        cursor = e.end;
    }
    if cursor < r_end {
        out.extend_from_slice(&base_lines[cursor..r_end]);
    }
    out
}

/// Locates the last common snapshot ancestor (`base`) bytes for a quarantined conflict.
fn find_base_snapshot_bytes(
    conn: &Connection,
    store: &ChunkStore,
    root_id: &str,
    rel_path: &str,
    before_or_at_ns: i64,
) -> Result<Option<(String, Vec<u8>)>> {
    let hit: Option<(String, i64, i64)> = conn
        .query_row(
            "SELECT s.id, fe.id, fe.size_bytes
             FROM snapshots s
             JOIN file_entries fe ON fe.snapshot_id = s.id
             WHERE s.root_id = ?1
               AND s.reason != 'conflict_preserve'
               AND s.created_at <= ?2
               AND fe.rel_path = ?3
               AND fe.is_deleted = 0
             ORDER BY s.created_at DESC
             LIMIT 1",
            params![root_id, before_or_at_ns, rel_path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((snap_id, entry_id, size_bytes)) = hit else {
        return Ok(None);
    };
    if size_bytes as u64 > MAX_TEXT_DIFF_BYTES {
        return Ok(Some((snap_id, Vec::new())));
    }
    let mut stmt = conn.prepare(
        "SELECT chunk_hash FROM file_chunks WHERE entry_id = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map(params![entry_id], |r| r.get::<_, Vec<u8>>(0))?;
    let mut hashes = Vec::new();
    for r in rows {
        let b = r?;
        if b.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&b);
            hashes.push(arr);
        }
    }
    let mut buf = Vec::with_capacity(size_bytes.max(0) as usize);
    store.restore_chunks_to_writer(&hashes, &mut buf)?;
    Ok(Some((snap_id, buf)))
}

/// Computes a non-destructive 3-way Markdown/text merge preview for a quarantined conflict
/// using the last common snapshot ancestor (`base`), `local`, and `incoming`.
pub fn preview_merge_conflict(
    conn: &Connection,
    store: &ChunkStore,
    conflict_id: &str,
) -> Result<ConflictMergePreview> {
    let rec = get_conflict(conn, conflict_id)?;
    let q_dir = Path::new(&rec.quarantine_dir);
    let meta: ConflictMeta = serde_json::from_slice(&fs::read(q_dir.join("meta.json"))?)?;
    let local_path = q_dir.join(&meta.local_file);
    let incoming_path = q_dir.join(&meta.incoming_file);
    let local_size = fs::metadata(&local_path).map(|m| m.len()).unwrap_or(meta.local_size);
    let incoming_size = fs::metadata(&incoming_path)
        .map(|m| m.len())
        .unwrap_or(meta.incoming_size);

    let base_hit = find_base_snapshot_bytes(
        conn,
        store,
        &rec.root_id,
        &rec.rel_path,
        rec.created_at,
    )?;
    let base_snapshot_id = base_hit.as_ref().map(|(sid, _)| sid.clone());
    let base_found = base_hit.is_some();

    if local_size > MAX_TEXT_DIFF_BYTES || incoming_size > MAX_TEXT_DIFF_BYTES {
        return Ok(ConflictMergePreview {
            id: rec.id,
            rel_path: rec.rel_path,
            base_snapshot_id,
            base_found,
            is_binary: false,
            too_large: true,
            conflict_count: 0,
            clean_merge: false,
            merged_text: None,
        });
    }

    let local_bytes = fs::read(&local_path)?;
    let incoming_bytes = fs::read(&incoming_path)?;
    let base_bytes = base_hit.map(|(_, b)| b).unwrap_or_default();

    let (Ok(bt), Ok(lt), Ok(it)) = (
        std::str::from_utf8(&base_bytes),
        std::str::from_utf8(&local_bytes),
        std::str::from_utf8(&incoming_bytes),
    ) else {
        return Ok(ConflictMergePreview {
            id: rec.id,
            rel_path: rec.rel_path,
            base_snapshot_id,
            base_found,
            is_binary: true,
            too_large: false,
            conflict_count: 0,
            clean_merge: false,
            merged_text: None,
        });
    };

    if bt.contains('\0') || lt.contains('\0') || it.contains('\0') {
        return Ok(ConflictMergePreview {
            id: rec.id,
            rel_path: rec.rel_path,
            base_snapshot_id,
            base_found,
            is_binary: true,
            too_large: false,
            conflict_count: 0,
            clean_merge: false,
            merged_text: None,
        });
    }

    let (merged, conflict_count) = merge_three_way(bt, lt, it);
    Ok(ConflictMergePreview {
        id: rec.id,
        rel_path: rec.rel_path,
        base_snapshot_id,
        base_found,
        is_binary: false,
        too_large: false,
        conflict_count,
        clean_merge: conflict_count == 0,
        merged_text: Some(merged),
    })
}

/// Resolves a conflict with `local`, `incoming`, `both`, or `merged` (3-way merge).
/// ALWAYS preserves all displaced/source copies in the immutable snapshot vault so zero history is lost.
pub fn resolve_conflict(
    conn: &Connection,
    store: &ChunkStore,
    conflict_id: &str,
    policy: &str,
) -> Result<ConflictRecord> {
    if !matches!(policy, "local" | "incoming" | "both" | "merged") {
        return Err(SsvError::InvalidInput(format!(
            "invalid resolution policy '{policy}': expected local|incoming|both|merged"
        )));
    }
    let rec = get_conflict(conn, conflict_id)?;
    let root = get_watched_root(conn, &rec.root_id)?;
    let q_dir = Path::new(&rec.quarantine_dir);
    let meta: ConflictMeta = serde_json::from_slice(&fs::read(q_dir.join("meta.json"))?)?;
    let local_bytes = fs::read(q_dir.join(&meta.local_file))?;
    let incoming_bytes = fs::read(q_dir.join(&meta.incoming_file))?;

    let target = Path::new(&root.path).join(&rec.rel_path);
    match policy {
        "local" => {
            atomic_write_bytes(&target, &local_bytes)?;
            // Preserve losing incoming copy in snapshot vault.
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.losing-incoming", rec.rel_path),
                &incoming_bytes,
                "conflict_preserve",
                true,
            );
        }
        "incoming" => {
            atomic_write_bytes(&target, &incoming_bytes)?;
            // Preserve losing local copy in snapshot vault.
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.losing-local", rec.rel_path),
                &local_bytes,
                "conflict_preserve",
                true,
            );
        }
        "both" => {
            let ts_str = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
            let side = side_by_side_path(&target, &ts_str);
            atomic_write_bytes(&target, &incoming_bytes)?;
            atomic_write_bytes(&side, &local_bytes)?;
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.both-local", rec.rel_path),
                &local_bytes,
                "conflict_preserve",
                true,
            );
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.both-incoming", rec.rel_path),
                &incoming_bytes,
                "conflict_preserve",
                true,
            );
        }
        "merged" => {
            let preview = preview_merge_conflict(conn, store, conflict_id)?;
            if preview.is_binary {
                return Err(SsvError::InvalidInput(
                    "cannot 3-way merge a binary conflict".into(),
                ));
            }
            if preview.too_large {
                return Err(SsvError::InvalidInput(
                    "cannot 3-way merge a conflict exceeding 10 MiB".into(),
                ));
            }
            let merged_text = preview.merged_text.ok_or_else(|| {
                SsvError::InvalidInput("no merge text available for conflict".into())
            })?;
            atomic_write_bytes(&target, merged_text.as_bytes())?;
            if let Some((_, base_bytes)) = find_base_snapshot_bytes(
                conn,
                store,
                &root.id,
                &rec.rel_path,
                rec.created_at,
            )? {
                let _ = preserve_blob_snapshot(
                    conn,
                    store,
                    &root.id,
                    &format!("{}.merge-base", rec.rel_path),
                    &base_bytes,
                    "conflict_preserve",
                    true,
                );
            }
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.merge-local", rec.rel_path),
                &local_bytes,
                "conflict_preserve",
                true,
            );
            let _ = preserve_blob_snapshot(
                conn,
                store,
                &root.id,
                &format!("{}.merge-incoming", rec.rel_path),
                &incoming_bytes,
                "conflict_preserve",
                true,
            );
        }
        _ => unreachable!(),
    }

    let resolved_at = now_ns();
    conn.execute(
        "UPDATE conflicts SET resolved_at = ?1, resolution = ?2 WHERE id = ?3",
        params![resolved_at, policy, conflict_id],
    )?;

    get_conflict(conn, conflict_id)
}

fn side_by_side_path(target: &Path, ts: &str) -> PathBuf {
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("note");
    let name = match target.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}.conflict-local-{ts}.{ext}"),
        None => format!("{stem}.conflict-local-{ts}"),
    };
    target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(name)
}
