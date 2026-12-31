use rusqlite::{params, Connection, OptionalExtension};
use std::cell::RefCell;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use sync_safe_core::config::StorePaths;
use sync_safe_core::db::{add_watched_root, get_watched_root, open_store_db};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::snapshot::{preserve_blob_snapshot, restore_file_from_entry};
use sync_safe_core::ChunkStore;

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn clear_last_error() {
    LAST_ERROR.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

fn set_last_error(msg: impl Into<String>) {
    let raw = msg.into().replace('\0', " ");
    let cs = CString::new(raw).unwrap_or_else(|_| CString::new("unknown error").unwrap());
    LAST_ERROR.with(|cell| {
        *cell.borrow_mut() = Some(cs);
    });
}

fn read_c_str(ptr: *const c_char, name: &str) -> Result<String, String> {
    if ptr.is_null() {
        return Err(format!("{name} is null"));
    }
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str()
        .map(|s| s.to_string())
        .map_err(|e| format!("{name} is not valid UTF-8: {e}"))
}

/// Opaque handle owning a SyncSafeVault store connection, chunk store, and root ID.
pub struct SsvStoreHandle {
    conn: Mutex<Connection>,
    store: ChunkStore,
    root_id: String,
}

/// Opens (or initializes) a local SyncSafeVault store at `store_dir` and binds it to
/// `root_path` (creating the directory if missing and reusing an existing watched root
/// entry if already registered).
///
/// Returns `NULL` on error; inspect `ssv_last_error()`.
/// Free the returned handle with `ssv_store_close()`.
///
/// # Safety
/// `store_dir` and `root_path` must be valid NUL-terminated C strings (or null, which returns `NULL`).
#[no_mangle]
pub unsafe extern "C" fn ssv_store_open(
    store_dir: *const c_char,
    root_path: *const c_char,
) -> *mut SsvStoreHandle {
    clear_last_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<SsvStoreHandle, String> {
        let store_str = read_c_str(store_dir, "store_dir")?;
        let root_str = read_c_str(root_path, "root_path")?;
        let root_pb = Path::new(&root_str);
        std::fs::create_dir_all(root_pb).map_err(|e| format!("create root_path failed: {e}"))?;
        let canonical_root = root_pb
            .canonicalize()
            .unwrap_or_else(|_| root_pb.to_path_buf())
            .to_string_lossy()
            .to_string();

        let paths = StorePaths::from_root(store_str);
        paths.ensure_dirs().map_err(|e| e.to_string())?;
        let conn = open_store_db(&paths).map_err(|e| e.to_string())?;
        let store = ChunkStore::new(paths.chunks_dir.clone());

        let root = match get_watched_root(&conn, &canonical_root) {
            Ok(existing) => existing,
            Err(_) => add_watched_root(
                &conn,
                &WatchAddRequest {
                    path: canonical_root,
                    profile: "generic".to_string(),
                    heartbeat_glob: None,
                    ignore_globs: None,
                    disconnect_threshold_sec: None,
                    burst_delete_count: None,
                    burst_window_sec: None,
                    quota_bytes: None,
                    max_single_file_bytes: Some(0),
                    include_large_media: Some(false),
                },
            )
            .map_err(|e| e.to_string())?,
        };

        Ok(SsvStoreHandle {
            conn: Mutex::new(conn),
            store,
            root_id: root.id,
        })
    }));

    match res {
        Ok(Ok(handle)) => Box::into_raw(Box::new(handle)),
        Ok(Err(msg)) => {
            set_last_error(msg);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_last_error("panic inside ssv_store_open");
            std::ptr::null_mut()
        }
    }
}

/// Durably checkpoints `data[0..len]` under `rel_path` as an immutable FastCDC + BLAKE3
/// snapshot entry (zero 4 MiB ceiling).
///
/// Returns a heap-allocated NUL-terminated snapshot ID string that MUST be released
/// via `ssv_free_string()`, or `NULL` on error (see `ssv_last_error()`).
///
/// # Safety
/// `handle` must be a valid pointer returned by `ssv_store_open()`, `rel_path` a valid C string,
/// and `data` valid for `len` bytes when `len > 0` (null pointers return `NULL`).
#[no_mangle]
pub unsafe extern "C" fn ssv_checkpoint_file(
    handle: *mut SsvStoreHandle,
    rel_path: *const c_char,
    data: *const u8,
    len: usize,
) -> *mut c_char {
    clear_last_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<CString, String> {
        if handle.is_null() {
            return Err("handle is null".to_string());
        }
        let h = unsafe { &*handle };
        let rel = read_c_str(rel_path, "rel_path")?;
        if rel.is_empty() {
            return Err("rel_path is empty".to_string());
        }
        if len > 0 && data.is_null() {
            return Err("data pointer is null with non-zero length".to_string());
        }
        let bytes: &[u8] = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };

        let conn = h
            .conn
            .lock()
            .map_err(|_| "store mutex poisoned".to_string())?;
        let snap = preserve_blob_snapshot(&conn, &h.store, &h.root_id, &rel, bytes, "ffi_autosave", false)
            .map_err(|e| e.to_string())?;
        CString::new(snap.id).map_err(|e| e.to_string())
    }));

    match res {
        Ok(Ok(cs)) => cs.into_raw(),
        Ok(Err(msg)) => {
            set_last_error(msg);
            std::ptr::null_mut()
        }
        Err(_) => {
            set_last_error("panic inside ssv_checkpoint_file");
            std::ptr::null_mut()
        }
    }
}

/// Atomically restores the latest checkpointed version of `rel_path` to `dest_path`,
/// verifying full BLAKE3 integrity before renaming into place.
///
/// Returns `0` on success, or `-1` on error (inspect `ssv_last_error()`).
///
/// # Safety
/// `handle` must be a valid pointer returned by `ssv_store_open()`, and `rel_path`/`dest_path`
/// must be valid NUL-terminated C strings (null pointers return `-1`).
#[no_mangle]
pub unsafe extern "C" fn ssv_restore_latest(
    handle: *mut SsvStoreHandle,
    rel_path: *const c_char,
    dest_path: *const c_char,
) -> i32 {
    clear_last_error();
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        if handle.is_null() {
            return Err("handle is null".to_string());
        }
        let h = unsafe { &*handle };
        let rel = read_c_str(rel_path, "rel_path")?;
        let dest = read_c_str(dest_path, "dest_path")?;
        if rel.is_empty() || dest.is_empty() {
            return Err("rel_path and dest_path must be non-empty".to_string());
        }

        let conn = h
            .conn
            .lock()
            .map_err(|_| "store mutex poisoned".to_string())?;
        let entry_id: Option<i64> = conn
            .query_row(
                "SELECT fe.id
                 FROM file_entries fe
                 JOIN snapshots s ON s.id = fe.snapshot_id
                 WHERE s.root_id = ?1
                   AND fe.rel_path = ?2
                   AND fe.is_deleted = 0
                 ORDER BY s.created_at DESC, fe.id DESC
                 LIMIT 1",
                params![h.root_id, rel],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let eid = entry_id.ok_or_else(|| format!("no checkpoint found for '{rel}'"))?;
        restore_file_from_entry(&conn, &h.store, eid, Path::new(&dest))
            .map_err(|e| e.to_string())?;
        Ok(())
    }));

    match res {
        Ok(Ok(())) => 0,
        Ok(Err(msg)) => {
            set_last_error(msg);
            -1
        }
        Err(_) => {
            set_last_error("panic inside ssv_restore_latest");
            -1
        }
    }
}

/// Returns a thread-local NUL-terminated error string from the last failed FFI call
/// on the current thread, or `NULL` if the last call succeeded.
///
/// The returned pointer is BORROWED and valid only until the next FFI call on the same
/// thread. Do NOT pass it to `ssv_free_string()`.
#[no_mangle]
pub extern "C" fn ssv_last_error() -> *const c_char {
    LAST_ERROR.with(|cell| match cell.borrow().as_ref() {
        Some(cs) => cs.as_ptr(),
        None => std::ptr::null(),
    })
}

/// Releases a string previously returned by `ssv_checkpoint_file()`. Safe on `NULL`.
///
/// # Safety
/// `ptr` must be null or a pointer previously returned by `ssv_checkpoint_file()` and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn ssv_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

/// Closes and frees a handle returned by `ssv_store_open()`. Safe on `NULL`.
///
/// # Safety
/// `handle` must be null or a pointer previously returned by `ssv_store_open()` and not yet closed.
#[no_mangle]
pub unsafe extern "C" fn ssv_store_close(handle: *mut SsvStoreHandle) {
    if !handle.is_null() {
        unsafe {
            let _ = Box::from_raw(handle);
        }
    }
}
