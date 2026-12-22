use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginItemStatus {
    pub supported: bool,
    pub enabled: bool,
    pub requires_approval: bool,
    pub status: String,
    pub mechanism: String,
}

#[cfg(target_os = "macos")]
mod platform {
    use super::LoginItemStatus;
    use std::ffi::{c_char, c_void, CString};

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    #[link(name = "ServiceManagement", kind = "framework")]
    extern "C" {}

    type MsgSendId = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type MsgSendIsize = unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize;
    type MsgSendErr = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i8;

    fn main_app_service() -> Option<*mut c_void> {
        let cls_name = CString::new("SMAppService").ok()?;
        let sel_name = CString::new("mainAppService").ok()?;
        unsafe {
            let cls = objc_getClass(cls_name.as_ptr());
            if cls.is_null() {
                return None;
            }
            let sel = sel_registerName(sel_name.as_ptr());
            let f: MsgSendId = std::mem::transmute(objc_msgSend as *const ());
            let svc = f(cls, sel);
            if svc.is_null() {
                None
            } else {
                Some(svc)
            }
        }
    }

    pub fn get_status() -> LoginItemStatus {
        let Some(svc) = main_app_service() else {
            return LoginItemStatus {
                supported: false,
                enabled: false,
                requires_approval: false,
                status: "unsupported".to_string(),
                mechanism: "SMAppService".to_string(),
            };
        };
        let sel_name = CString::new("status").unwrap();
        let code: isize = unsafe {
            let sel = sel_registerName(sel_name.as_ptr());
            let f: MsgSendIsize = std::mem::transmute(objc_msgSend as *const ());
            f(svc, sel)
        };
        // SMAppServiceStatus: 0 = NotRegistered, 1 = Enabled, 2 = RequiresApproval, 3 = NotFound
        let (status, enabled, requires_approval) = match code {
            0 => ("not_registered", false, false),
            1 => ("enabled", true, false),
            2 => ("requires_approval", false, true),
            3 => ("not_found", false, false),
            _ => ("unknown", false, false),
        };
        LoginItemStatus {
            supported: true,
            enabled,
            requires_approval,
            status: status.to_string(),
            mechanism: "SMAppService".to_string(),
        }
    }

    pub fn set_enabled(enable: bool) -> Result<LoginItemStatus, String> {
        let svc = main_app_service()
            .ok_or_else(|| "SMAppService requires macOS 13.0 or newer".to_string())?;
        let sel_str = if enable {
            "registerAndReturnError:"
        } else {
            "unregisterAndReturnError:"
        };
        let sel_name = CString::new(sel_str).map_err(|e| e.to_string())?;
        let mut err_obj: *mut c_void = std::ptr::null_mut();
        let ok = unsafe {
            let sel = sel_registerName(sel_name.as_ptr());
            let f: MsgSendErr = std::mem::transmute(objc_msgSend as *const ());
            f(svc, sel, &mut err_obj)
        };
        if ok == 0 {
            let st = get_status();
            return Err(format!(
                "SMAppService {} returned false (status={})",
                if enable { "register" } else { "unregister" },
                st.status
            ));
        }
        Ok(get_status())
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::LoginItemStatus;

    pub fn get_status() -> LoginItemStatus {
        LoginItemStatus {
            supported: false,
            enabled: false,
            requires_approval: false,
            status: "unsupported".to_string(),
            mechanism: "none".to_string(),
        }
    }

    pub fn set_enabled(_enable: bool) -> Result<LoginItemStatus, String> {
        Ok(get_status())
    }
}

pub fn get_login_item_status() -> LoginItemStatus {
    platform::get_status()
}

pub fn set_login_item_enabled(enable: bool) -> Result<LoginItemStatus, String> {
    platform::set_enabled(enable)
}
