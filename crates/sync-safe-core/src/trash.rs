use crate::config::now_ns;
use crate::error::{Result, SsvError};
use crate::ipc_types::{
    TrashCursor, TrashItem, TrashQueryFilter, TrashQueryResponse, TrashScanResult,
};
use globset::{Glob, GlobSetBuilder};
use rusqlite::{params, Connection};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Windows FILETIME epoch offset (1601-01-01 to 1970-01-01) in 100-nanosecond ticks.
const WINDOWS_EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinRecycleMeta {
    pub version: u64,
    pub file_size: u64,
    pub deleted_at_ns: i64,
    pub orig_path: String,
}

/// Parses a Windows Recycle Bin `$I*` binary metadata file (Vista/7/8 v1 and Win 10/11 v2).
/// Works identically on macOS/Linux/Windows for fixture testing and cross-platform recovery.
pub fn parse_windows_i_file(bytes: &[u8]) -> Result<WinRecycleMeta> {
    if bytes.len() < 24 {
        return Err(SsvError::InvalidInput(format!(
            "Windows $I* header too short: {} bytes",
            bytes.len()
        )));
    }
    let version = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let file_size = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let filetime = i64::from_le_bytes(bytes[16..24].try_into().unwrap());
    let deleted_at_ns = filetime_to_unix_ns(filetime);

    let orig_path = match version {
        1 => {
            if bytes.len() < 24 + 520 {
                return Err(SsvError::InvalidInput(
                    "Windows $I* v1 header truncated (expected 544 bytes)".into(),
                ));
            }
            decode_utf16le_null_terminated(&bytes[24..544])?
        }
        2 => {
            if bytes.len() < 28 {
                return Err(SsvError::InvalidInput(
                    "Windows $I* v2 header missing path length".into(),
                ));
            }
            let char_count = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
            let byte_len = char_count
                .checked_mul(2)
                .ok_or_else(|| SsvError::InvalidInput("Windows $I* v2 path len overflow".into()))?;
            if bytes.len() < 28 + byte_len {
                return Err(SsvError::InvalidInput(format!(
                    "Windows $I* v2 path truncated: need {} bytes, have {}",
                    28 + byte_len,
                    bytes.len()
                )));
            }
            decode_utf16le_null_terminated(&bytes[28..28 + byte_len])?
        }
        other => {
            return Err(SsvError::InvalidInput(format!(
                "unsupported Windows $I* version: {other}"
            )))
        }
    };

    Ok(WinRecycleMeta {
        version,
        file_size,
        deleted_at_ns,
        orig_path,
    })
}

pub fn filetime_to_unix_ns(filetime: i64) -> i64 {
    filetime
        .saturating_sub(WINDOWS_EPOCH_DIFF_100NS)
        .saturating_mul(100)
}

pub fn unix_ns_to_filetime(unix_ns: i64) -> i64 {
    (unix_ns / 100).saturating_add(WINDOWS_EPOCH_DIFF_100NS)
}

fn decode_utf16le_null_terminated(slice: &[u8]) -> Result<String> {
    let mut units = Vec::with_capacity(slice.len() / 2);
    for chunk in slice.as_chunks::<2>().0 {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16(&units)
        .map_err(|_| SsvError::InvalidInput("invalid UTF-16LE path in $I* metadata".into()))
}

pub fn default_macos_trash_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home).join(".Trash");
        if p.exists() {
            dirs.push(p);
        }
    }
    dirs
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeDesktopTrashMeta {
    pub orig_path: String,
    pub deleted_at_ns: i64,
}

/// Decodes RFC 3986 percent-encoded UTF-8 bytes used in FreeDesktop `.trashinfo` `Path=` entries.
pub fn percent_decode_utf8(input: &str) -> Result<String> {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            if i + 2 >= raw.len() {
                return Err(SsvError::InvalidInput(format!(
                    "truncated percent-escape in .trashinfo Path=: {input}"
                )));
            }
            let hi = hex_nibble(raw[i + 1]).ok_or_else(|| {
                SsvError::InvalidInput(format!("invalid percent-escape in .trashinfo: {input}"))
            })?;
            let lo = hex_nibble(raw[i + 2]).ok_or_else(|| {
                SsvError::InvalidInput(format!("invalid percent-escape in .trashinfo: {input}"))
            })?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        SsvError::InvalidInput("invalid UTF-8 sequence in .trashinfo Path=".into())
    })
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses a FreeDesktop Trash Spec 1.0 `.trashinfo` file (`~/.local/share/Trash/info/*.trashinfo`).
/// Works identically across macOS, Linux, and Windows for fixture testing and cross-platform recovery.
pub fn parse_trashinfo(text: &str) -> Result<FreeDesktopTrashMeta> {
    let mut in_section = false;
    let mut path_raw: Option<String> = None;
    let mut deleted_raw: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "[Trash Info]" {
            in_section = true;
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = false;
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("Path=") {
            path_raw = Some(val.to_string());
        } else if let Some(val) = trimmed.strip_prefix("DeletionDate=") {
            deleted_raw = Some(val.to_string());
        }
    }

    let orig_path = percent_decode_utf8(
        path_raw
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SsvError::InvalidInput("missing Path= in .trashinfo".into()))?,
    )?;
    let deleted_at_ns = match deleted_raw.as_deref().filter(|s| !s.is_empty()) {
        Some(ts) => crate::config::parse_iso_to_ns(ts)?,
        None => now_ns(),
    };
    Ok(FreeDesktopTrashMeta {
        orig_path,
        deleted_at_ns,
    })
}

/// Returns default Linux FreeDesktop Trash directories (`$XDG_DATA_HOME/Trash` or `~/.local/share/Trash`).
pub fn default_linux_trash_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")));
    if let Some(b) = base {
        let trash = b.join("Trash");
        if trash.exists() {
            dirs.push(trash);
        }
    }
    dirs
}

/// Pure cross-platform helper converting Windows paths of length >= 248 chars
/// (UTF-16 code units or Unicode chars) to extended-length `\\?\` syntax.
pub fn normalize_windows_long_path(path: &str) -> String {
    if path.starts_with(r"\\?\") {
        return path.to_string();
    }
    let long_enough = path.chars().count() >= 248 || path.encode_utf16().count() >= 248;
    if !long_enough {
        return path.to_string();
    }
    let win_sep = path.replace('/', r"\");
    if let Some(unc_tail) = win_sep.strip_prefix(r"\\") {
        if !unc_tail.starts_with('?') && !unc_tail.starts_with('.') {
            return format!(r"\\?\UNC\{unc_tail}");
        }
        return path.to_string();
    }
    let bytes = win_sep.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
    {
        return format!(r"\\?\{win_sep}");
    }
    path.to_string()
}

/// Enumerates readable Windows fixed-drive `$Recycle.Bin\<SID>` directories.
#[cfg(windows)]
pub fn default_windows_recycle_dirs() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;

    let mut dirs = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    let current_sid = crate::ipc_transport::current_user_sid_string().ok();

    for idx in 0..26u8 {
        if (mask & (1u32 << idx)) == 0 {
            continue;
        }
        let letter = (b'A' + idx) as char;
        let root_str = format!("{letter}:\\");
        let root_wide: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();
        let dtype = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
        if dtype != DRIVE_FIXED {
            continue;
        }
        let rb_root = PathBuf::from(format!("{letter}:\\$Recycle.Bin"));
        if !rb_root.is_dir() {
            continue;
        }
        if let Some(ref sid) = current_sid {
            let own = rb_root.join(sid);
            if own.is_dir() && fs::read_dir(&own).is_ok() {
                dirs.push(PathBuf::from(normalize_windows_long_path(
                    &own.to_string_lossy(),
                )));
            }
        }
        if let Ok(entries) = fs::read_dir(&rb_root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let norm = PathBuf::from(normalize_windows_long_path(&p.to_string_lossy()));
                if !dirs.contains(&norm) && fs::read_dir(&norm).is_ok() {
                    dirs.push(norm);
                }
            }
        }
    }
    dirs
}

pub fn trash_accessible() -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let p = PathBuf::from(home).join(".Trash");
            return fs::read_dir(p).is_ok();
        }
        false
    }
    #[cfg(windows)]
    {
        !default_windows_recycle_dirs().is_empty()
    }
    #[cfg(target_os = "linux")]
    {
        let dirs = default_linux_trash_dirs();
        if dirs.is_empty() {
            return true;
        }
        return dirs.iter().all(|d| {
            let info = d.join("info");
            if info.exists() {
                fs::read_dir(info).is_ok()
            } else {
                fs::read_dir(d).is_ok()
            }
        });
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        true
    }
}

/// Scans one or more source descriptors into `trash_index_cache` inside a single
/// batched transaction for fast streaming cursor queries.
/// Source descriptor forms:
/// - `"trash"` / `"mac_trash"` -> default OS Trash directories
/// - `"mac_trash:<dir>"` -> explicit directory (great for tests/custom volumes)
/// - `"win_recycle:<dir>"` -> directory containing `$I*` / `$R*` Recycle Bin fixtures
/// - `"linux_trash"` / `"freedesktop_trash"` -> default FreeDesktop Trash directories
/// - `"linux_trash:<dir>"` / `"freedesktop_trash:<dir>"` -> explicit FreeDesktop Trash root (`info/` + `files/`)
/// - `"snapshot:<snap_id>"` -> files present in a snapshot (or deleted since)
pub fn scan_sources(conn: &Connection, sources: &[String]) -> Result<TrashScanResult> {
    let scan_id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let mut total_items = 0i64;
    let mut total_bytes = 0i64;
    let mut missing_payloads = 0i64;

    let tx = conn.unchecked_transaction()?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO trash_index_cache (
                scan_id, source_kind, orig_path, path_confidence,
                payload_ref, ext, size_bytes, deleted_at_ns
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;

        for src in sources {
            if src == "trash" || src == "mac_trash" {
                #[cfg(windows)]
                {
                    if src == "trash" {
                        for dir in default_windows_recycle_dirs() {
                            let (n, b, m) = index_win_recycle_dir(&mut stmt, &scan_id, &dir)?;
                            total_items += n;
                            total_bytes += b;
                            missing_payloads += m;
                        }
                    } else {
                        for dir in default_macos_trash_dirs() {
                            let (n, b, m) = index_mac_trash_dir(&mut stmt, &scan_id, &dir)?;
                            total_items += n;
                            total_bytes += b;
                            missing_payloads += m;
                        }
                    }
                }
                #[cfg(target_os = "linux")]
                {
                    if src == "trash" {
                        for dir in default_linux_trash_dirs() {
                            let (n, b, m) = index_freedesktop_trash_dir(&mut stmt, &scan_id, &dir)?;
                            total_items += n;
                            total_bytes += b;
                            missing_payloads += m;
                        }
                    } else {
                        for dir in default_macos_trash_dirs() {
                            let (n, b, m) = index_mac_trash_dir(&mut stmt, &scan_id, &dir)?;
                            total_items += n;
                            total_bytes += b;
                            missing_payloads += m;
                        }
                    }
                }
                #[cfg(not(any(windows, target_os = "linux")))]
                {
                    for dir in default_macos_trash_dirs() {
                        let (n, b, m) = index_mac_trash_dir(&mut stmt, &scan_id, &dir)?;
                        total_items += n;
                        total_bytes += b;
                        missing_payloads += m;
                    }
                }
            } else if src == "linux_trash" || src == "freedesktop_trash" {
                for dir in default_linux_trash_dirs() {
                    let (n, b, m) = index_freedesktop_trash_dir(&mut stmt, &scan_id, &dir)?;
                    total_items += n;
                    total_bytes += b;
                    missing_payloads += m;
                }
            } else if src == "win_recycle" {
                #[cfg(windows)]
                {
                    for dir in default_windows_recycle_dirs() {
                        let (n, b, m) = index_win_recycle_dir(&mut stmt, &scan_id, &dir)?;
                        total_items += n;
                        total_bytes += b;
                        missing_payloads += m;
                    }
                }
            } else if let Some(dir_str) = src.strip_prefix("mac_trash:") {
                let (n, b, m) = index_mac_trash_dir(&mut stmt, &scan_id, Path::new(dir_str))?;
                total_items += n;
                total_bytes += b;
                missing_payloads += m;
            } else if let Some(dir_str) = src.strip_prefix("win_recycle:") {
                let (n, b, m) = index_win_recycle_dir(&mut stmt, &scan_id, Path::new(dir_str))?;
                total_items += n;
                total_bytes += b;
                missing_payloads += m;
            } else if let Some(dir_str) = src
                .strip_prefix("linux_trash:")
                .or_else(|| src.strip_prefix("freedesktop_trash:"))
            {
                let (n, b, m) =
                    index_freedesktop_trash_dir(&mut stmt, &scan_id, Path::new(dir_str))?;
                total_items += n;
                total_bytes += b;
                missing_payloads += m;
            } else if let Some(snap_id) = src.strip_prefix("snapshot:") {
                let (n, b) = index_snapshot_entries(&tx, &mut stmt, &scan_id, snap_id)?;
                total_items += n;
                total_bytes += b;
            } else {
                let path = Path::new(src);
                if path.is_dir() {
                    let (n, b, m) = index_mac_trash_dir(&mut stmt, &scan_id, path)?;
                    total_items += n;
                    total_bytes += b;
                    missing_payloads += m;
                }
            }
        }
    }
    tx.commit()?;

    Ok(TrashScanResult {
        scan_id,
        total_items,
        total_bytes,
        missing_payloads,
    })
}

fn index_mac_trash_dir(
    stmt: &mut rusqlite::CachedStatement<'_>,
    scan_id: &str,
    dir: &Path,
) -> Result<(i64, i64, i64)> {
    if !dir.exists() {
        return Ok((0, 0, 0));
    }
    let mut items = 0i64;
    let mut bytes = 0i64;
    let missing = 0i64;

    for entry in WalkDir::new(dir).follow_links(false) {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name == ".DS_Store" {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let size = meta.len() as i64;
        let deleted_at_ns = meta
            .created()
            .or_else(|_| meta.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or_else(now_ns);
        let rel = entry
            .path()
            .strip_prefix(dir)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| name.to_string());
        let ext = extract_ext(&rel);
        let payload_ref = entry.path().to_string_lossy().to_string();

        // macOS Trash without parsed Finder `putb` metadata explicitly tags confidence = "inferred".
        stmt.execute(params![
            scan_id,
            "mac_trash",
            rel,
            "inferred",
            payload_ref,
            ext,
            size,
            deleted_at_ns,
        ])?;
        items += 1;
        bytes = bytes.saturating_add(size);
    }

    Ok((items, bytes, missing))
}

fn index_freedesktop_trash_dir(
    stmt: &mut rusqlite::CachedStatement<'_>,
    scan_id: &str,
    trash_root: &Path,
) -> Result<(i64, i64, i64)> {
    let info_dir = trash_root.join("info");
    let files_dir = trash_root.join("files");
    if !info_dir.is_dir() {
        return Ok((0, 0, 0));
    }

    let mut items = 0i64;
    let mut bytes = 0i64;
    let mut missing = 0i64;

    let mut entries: Vec<_> = fs::read_dir(&info_dir)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let fname = entry.file_name().to_string_lossy().to_string();
        let Some(item_name) = fname.strip_suffix(".trashinfo") else {
            continue;
        };
        let raw = match fs::read_to_string(entry.path()) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let meta = match parse_trashinfo(&raw) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let payload_path = files_dir.join(item_name);
        let (payload_ref, confidence, size_bytes) = if payload_path.exists() {
            let sz = fs::symlink_metadata(&payload_path)
                .map(|m| {
                    if m.is_file() {
                        m.len() as i64
                    } else if m.is_dir() {
                        WalkDir::new(&payload_path)
                            .follow_links(false)
                            .into_iter()
                            .flatten()
                            .filter(|e| e.file_type().is_file())
                            .filter_map(|e| e.metadata().ok())
                            .map(|mm| mm.len() as i64)
                            .sum()
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            (
                payload_path.to_string_lossy().to_string(),
                "exact",
                sz,
            )
        } else {
            missing += 1;
            ("payload_missing".to_string(), "missing", 0)
        };
        let ext = extract_ext(&meta.orig_path);

        stmt.execute(params![
            scan_id,
            "linux_trash",
            meta.orig_path,
            confidence,
            payload_ref,
            ext,
            size_bytes,
            meta.deleted_at_ns,
        ])?;
        items += 1;
        bytes = bytes.saturating_add(size_bytes);
    }

    Ok((items, bytes, missing))
}

fn index_win_recycle_dir(
    stmt: &mut rusqlite::CachedStatement<'_>,
    scan_id: &str,
    dir: &Path,
) -> Result<(i64, i64, i64)> {
    #[cfg(windows)]
    let eff_dir = PathBuf::from(normalize_windows_long_path(&dir.to_string_lossy()));
    #[cfg(not(windows))]
    let eff_dir = dir.to_path_buf();

    if !eff_dir.exists() {
        return Ok((0, 0, 0));
    }
    let mut items = 0i64;
    let mut bytes = 0i64;
    let mut missing = 0i64;

    let entries = fs::read_dir(&eff_dir)?;
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.starts_with("$I") {
            continue;
        }
        let suffix = &fname[2..];
        let raw = match fs::read(entry.path()) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let meta = match parse_windows_i_file(&raw) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let r_path = eff_dir.join(format!("$R{suffix}"));
        let r_path_norm = {
            #[cfg(windows)]
            {
                PathBuf::from(normalize_windows_long_path(&r_path.to_string_lossy()))
            }
            #[cfg(not(windows))]
            {
                r_path
            }
        };
        let (payload_ref, confidence) = if r_path_norm.exists() {
            (r_path_norm.to_string_lossy().to_string(), "exact")
        } else {
            missing += 1;
            ("payload_missing".to_string(), "missing")
        };
        let ext = extract_ext(&meta.orig_path);

        stmt.execute(params![
            scan_id,
            "win_recycle",
            meta.orig_path,
            confidence,
            payload_ref,
            ext,
            meta.file_size as i64,
            meta.deleted_at_ns,
        ])?;
        items += 1;
        bytes = bytes.saturating_add(meta.file_size as i64);
    }
    Ok((items, bytes, missing))
}

fn index_snapshot_entries(
    tx: &Connection,
    stmt: &mut rusqlite::CachedStatement<'_>,
    scan_id: &str,
    snap_id: &str,
) -> Result<(i64, i64)> {
    let snap_created: i64 = tx.query_row(
        "SELECT created_at FROM snapshots WHERE id = ?1",
        params![snap_id],
        |r| r.get(0),
    )?;
    let mut q = tx.prepare(
        "SELECT id, rel_path, size_bytes, mtime_ns FROM file_entries
         WHERE snapshot_id = ?1 AND is_deleted = 0",
    )?;
    let rows = q.query_map(params![snap_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut items = 0i64;
    let mut bytes = 0i64;
    for row in rows {
        let (entry_id, rel_path, size_bytes, mtime_ns) = row?;
        let ext = extract_ext(&rel_path);
        let ts = if mtime_ns > 0 { mtime_ns } else { snap_created };
        stmt.execute(params![
            scan_id,
            "snapshot",
            rel_path,
            "exact",
            format!("snap-entry:{entry_id}"),
            ext,
            size_bytes,
            ts,
        ])?;
        items += 1;
        bytes = bytes.saturating_add(size_bytes);
    }
    Ok((items, bytes))
}

/// Strict keyset cursor pagination over `(deleted_at_ns DESC, id DESC)` — ZERO `OFFSET`!
pub fn query_trash(
    conn: &Connection,
    scan_id: &str,
    filter: &TrashQueryFilter,
    cursor: Option<&TrashCursor>,
    limit: usize,
) -> Result<TrashQueryResponse> {
    let page_limit = limit.clamp(1, 2000);
    let glob_matcher = match filter.glob.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(pat) => {
            let mut b = GlobSetBuilder::new();
            b.add(Glob::new(pat)?);
            Some(b.build()?)
        }
        None => None,
    };

    let norm_exts: Option<Vec<String>> = filter.exts.as_ref().map(|list| {
        list.iter()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    });

    // Build parameterized SQL with keyset cursor (NO OFFSET anywhere).
    let mut sql = String::from(
        "SELECT id, scan_id, source_kind, orig_path, path_confidence,
                payload_ref, ext, size_bytes, deleted_at_ns
         FROM trash_index_cache
         WHERE scan_id = ?1",
    );
    let mut param_values: Vec<rusqlite::types::Value> = vec![scan_id.to_string().into()];

    if let Some(since) = filter.since_ns {
        sql.push_str(" AND deleted_at_ns >= ?");
        sql.push_str(&(param_values.len() + 1).to_string());
        param_values.push(since.into());
    }
    if let Some(until) = filter.until_ns {
        sql.push_str(" AND deleted_at_ns <= ?");
        sql.push_str(&(param_values.len() + 1).to_string());
        param_values.push(until.into());
    }
    if let Some(min_b) = filter.min_bytes {
        sql.push_str(" AND size_bytes >= ?");
        sql.push_str(&(param_values.len() + 1).to_string());
        param_values.push(min_b.into());
    }
    if let Some(max_b) = filter.max_bytes {
        sql.push_str(" AND size_bytes <= ?");
        sql.push_str(&(param_values.len() + 1).to_string());
        param_values.push(max_b.into());
    }
    if let Some(ref sk) = filter.source_kind.as_deref().filter(|s| !s.is_empty() && *s != "all") {
        sql.push_str(" AND source_kind = ?");
        sql.push_str(&(param_values.len() + 1).to_string());
        param_values.push(sk.to_string().into());
    }
    if filter.missing_only.unwrap_or(false) {
        sql.push_str(" AND payload_ref = 'payload_missing'");
    }
    if let Some(ref exts) = norm_exts {
        if !exts.is_empty() {
            let placeholders: Vec<String> = exts
                .iter()
                .map(|e| {
                    let idx = param_values.len() + 1;
                    param_values.push(e.clone().into());
                    format!("?{idx}")
                })
                .collect();
            sql.push_str(&format!(" AND ext IN ({})", placeholders.join(", ")));
        }
    }

    let total_estimate: i64 = {
        let count_sql = sql.replacen(
            "SELECT id, scan_id, source_kind, orig_path, path_confidence,\n                payload_ref, ext, size_bytes, deleted_at_ns",
            "SELECT COUNT(*)",
            1,
        );
        conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(param_values.iter()),
            |r| r.get(0),
        )?
    };

    if let Some(c) = cursor {
        let p_ts = param_values.len() + 1;
        let p_id = param_values.len() + 2;
        sql.push_str(&format!(
            " AND (deleted_at_ns < ?{p_ts} OR (deleted_at_ns = ?{p_ts} AND id < ?{p_id}))"
        ));
        param_values.push(c.deleted_at_ns.into());
        param_values.push(c.id.into());
    }

    sql.push_str(" ORDER BY deleted_at_ns DESC, id DESC");

    let fetch_chunk = if glob_matcher.is_some() {
        (page_limit * 4).min(4000)
    } else {
        page_limit + 1
    };

    let mut items = Vec::with_capacity(page_limit);
    let mut last_cursor = cursor.cloned();
    let mut has_more = false;

    loop {
        let mut iter_sql = sql.clone();
        let mut iter_params = param_values.clone();
        if glob_matcher.is_some() && last_cursor.as_ref() != cursor {
            if let Some(ref lc) = last_cursor {
                let p_ts = iter_params.len() + 1;
                let p_id = iter_params.len() + 2;
                let order_pos = iter_sql.find(" ORDER BY").unwrap();
                iter_sql.insert_str(
                    order_pos,
                    &format!(
                        " AND (deleted_at_ns < ?{p_ts} OR (deleted_at_ns = ?{p_ts} AND id < ?{p_id}))"
                    ),
                );
                iter_params.push(lc.deleted_at_ns.into());
                iter_params.push(lc.id.into());
            }
        }
        iter_sql.push_str(&format!(" LIMIT {fetch_chunk}"));

        let mut stmt = conn.prepare(&iter_sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(iter_params.iter()), |r| {
            Ok(TrashItem {
                id: r.get(0)?,
                scan_id: r.get(1)?,
                source_kind: r.get(2)?,
                orig_path: r.get(3)?,
                path_confidence: r.get(4)?,
                payload_ref: r.get(5)?,
                ext: r.get(6)?,
                size_bytes: r.get(7)?,
                deleted_at_ns: r.get(8)?,
            })
        })?;

        let mut batch_count = 0usize;
        let mut filled = false;
        for r in rows {
            let item = r?;
            batch_count += 1;
            last_cursor = Some(TrashCursor {
                deleted_at_ns: item.deleted_at_ns,
                id: item.id,
            });
            if let Some(ref gm) = glob_matcher {
                let candidate = item.orig_path.as_deref().unwrap_or("").replace('\\', "/");
                if !gm.is_match(&candidate) {
                    continue;
                }
            }
            if items.len() < page_limit {
                items.push(item);
            } else {
                has_more = true;
                filled = true;
                break;
            }
        }
        if filled || glob_matcher.is_none() || batch_count < fetch_chunk {
            break;
        }
    }

    let next_cursor = if has_more {
        items.last().map(|it| TrashCursor {
            deleted_at_ns: it.deleted_at_ns,
            id: it.id,
        })
    } else {
        None
    };

    Ok(TrashQueryResponse {
        items,
        next_cursor,
        total_estimate,
    })
}

pub fn extract_ext(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_long_path_normalization() {
        let short = r"C:\Users\Alice\note.md";
        assert_eq!(normalize_windows_long_path(short), short);

        let long_drive = format!(r"C:\Users\Alice\{}\note.md", "segment_".repeat(35));
        assert!(long_drive.chars().count() >= 248);
        assert_eq!(
            normalize_windows_long_path(&long_drive),
            format!(r"\\?\{long_drive}")
        );

        let already = format!(r"\\?\{long_drive}");
        assert_eq!(normalize_windows_long_path(&already), already);

        let long_unc = format!(r"\\fileserver\share\{}\draft.json", "nested_".repeat(38));
        assert_eq!(
            normalize_windows_long_path(&long_unc),
            format!(r"\\?\UNC\{}", &long_unc[2..])
        );

        let long_fwd = format!("C:/Users/Alice/{}/note.md", "folder_".repeat(38));
        assert!(normalize_windows_long_path(&long_fwd).starts_with(r"\\?\C:\Users\Alice\"));
    }

    #[test]
    fn freedesktop_trashinfo_parsing_and_scan_with_missing_payload() {
        let info = "[Trash Info]\n\
Path=/home/alice/Obsidian/%E7%AC%94%E8%AE%B0/Meeting%20Notes%202026.md\n\
DeletionDate=2026-12-22T07:15:30Z\n";
        let meta = parse_trashinfo(info).unwrap();
        assert_eq!(
            meta.orig_path,
            "/home/alice/Obsidian/笔记/Meeting Notes 2026.md"
        );
        assert_eq!(meta.deleted_at_ns, 1_797_923_730_000_000_000);

        // Missing header fails cleanly.
        assert!(parse_trashinfo("Path=/tmp/foo.txt\n").is_err());

        // Scan full FreeDesktop Trash layout: one valid file + one missing payload.
        let tmp = tempfile::tempdir().unwrap();
        let trash_root = tmp.path().join("Trash");
        fs::create_dir_all(trash_root.join("info")).unwrap();
        fs::create_dir_all(trash_root.join("files")).unwrap();
        let payload = b"hello freedesktop trash";
        fs::write(trash_root.join("files/note.md"), payload).unwrap();
        fs::write(
            trash_root.join("info/note.md.trashinfo"),
            "[Trash Info]\nPath=/home/alice/Docs/%E6%96%87%E6%A1%A3%201.md\nDeletionDate=2026-12-22T08:00:00\n",
        )
        .unwrap();
        fs::write(
            trash_root.join("info/orphan.pdf.trashinfo"),
            "[Trash Info]\nPath=/home/alice/Docs/orphan.pdf\nDeletionDate=2026-12-22T08:05:00Z\n",
        )
        .unwrap();

        let store_paths = crate::config::StorePaths::from_root(tmp.path().join("store"));
        let conn = crate::db::open_store_db(&store_paths).unwrap();
        let scan = scan_sources(
            &conn,
            &[format!("linux_trash:{}", trash_root.display())],
        )
        .unwrap();
        assert_eq!(scan.total_items, 2);
        assert_eq!(scan.missing_payloads, 1);
        assert_eq!(scan.total_bytes, payload.len() as i64);

        let page = query_trash(&conn, &scan.scan_id, &TrashQueryFilter::default(), None, 20).unwrap();
        assert_eq!(page.items.len(), 2);
        let orphan = page.items.iter().find(|i| i.payload_ref == "payload_missing").unwrap();
        assert_eq!(orphan.path_confidence, "missing");
        assert_eq!(orphan.source_kind, "linux_trash");
        let note = page.items.iter().find(|i| i.payload_ref != "payload_missing").unwrap();
        assert_eq!(note.path_confidence, "exact");
        assert_eq!(note.orig_path.as_deref(), Some("/home/alice/Docs/文档 1.md"));
        assert_eq!(note.ext.as_deref(), Some("md"));
    }
}
