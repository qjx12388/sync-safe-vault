use std::ffi::{CStr, CString};
use std::fs;
use sync_safe_ffi::{
    ssv_checkpoint_file, ssv_free_string, ssv_last_error, ssv_restore_latest, ssv_store_close,
    ssv_store_open,
};

unsafe fn last_err_string() -> String {
    let ptr = ssv_last_error();
    if ptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(ptr).to_string_lossy().to_string()
    }
}

#[test]
fn ffi_extern_c_checkpoint_restore_and_error_handling() {
    let tmp = tempfile::tempdir().unwrap();
    let store_dir = CString::new(tmp.path().join("store").to_string_lossy().as_ref()).unwrap();
    let root_dir = CString::new(tmp.path().join("app_drafts").to_string_lossy().as_ref()).unwrap();

    unsafe {
        // Null arguments fail safely with error message.
        assert!(ssv_store_open(std::ptr::null(), root_dir.as_ptr()).is_null());
        assert!(last_err_string().contains("null"));

        let handle = ssv_store_open(store_dir.as_ptr(), root_dir.as_ptr());
        assert!(!handle.is_null(), "open failed: {}", last_err_string());

        let rel = CString::new("pages/scan-001.pdf").unwrap();
        let v1 = b"%PDF-1.7 draft page 1";
        let snap1 = ssv_checkpoint_file(handle, rel.as_ptr(), v1.as_ptr(), v1.len());
        assert!(!snap1.is_null(), "checkpoint v1 failed: {}", last_err_string());
        let snap1_id = CStr::from_ptr(snap1).to_string_lossy().to_string();
        assert!(!snap1_id.is_empty());
        ssv_free_string(snap1);

        // Sleep briefly so created_at ordering strictly favors v2.
        std::thread::sleep(std::time::Duration::from_millis(5));

        let v2 = b"%PDF-1.7 draft page 1 + page 2 finalized";
        let snap2 = ssv_checkpoint_file(handle, rel.as_ptr(), v2.as_ptr(), v2.len());
        assert!(!snap2.is_null(), "checkpoint v2 failed: {}", last_err_string());
        let snap2_id = CStr::from_ptr(snap2).to_string_lossy().to_string();
        assert_ne!(snap1_id, snap2_id);
        ssv_free_string(snap2);

        // Empty checkpoint with null pointer and zero length is allowed.
        let empty_rel = CString::new("pages/empty.txt").unwrap();
        let empty_snap = ssv_checkpoint_file(handle, empty_rel.as_ptr(), std::ptr::null(), 0);
        assert!(!empty_snap.is_null(), "empty checkpoint failed: {}", last_err_string());
        ssv_free_string(empty_snap);

        // Restore latest returns v2 with exact byte parity.
        let dest = tmp.path().join("restored/scan-001.pdf");
        let dest_c = CString::new(dest.to_string_lossy().as_ref()).unwrap();
        let rc = ssv_restore_latest(handle, rel.as_ptr(), dest_c.as_ptr());
        assert_eq!(rc, 0, "restore failed: {}", last_err_string());
        assert_eq!(fs::read(&dest).unwrap(), v2);

        // Missing rel_path returns -1 and populates ssv_last_error().
        let missing = CString::new("pages/nope.pdf").unwrap();
        let rc_miss = ssv_restore_latest(handle, missing.as_ptr(), dest_c.as_ptr());
        assert_eq!(rc_miss, -1);
        assert!(last_err_string().contains("no checkpoint"));

        // Non-zero length with null data fails cleanly.
        assert!(ssv_checkpoint_file(handle, rel.as_ptr(), std::ptr::null(), 12).is_null());
        assert!(last_err_string().contains("null"));

        // Safe close + null-safety on free/close helpers.
        ssv_free_string(std::ptr::null_mut());
        ssv_store_close(handle);
        ssv_store_close(std::ptr::null_mut());
    }
}
