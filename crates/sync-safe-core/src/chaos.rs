//! Deterministic fault-injection hooks for the 50-point hard-kill chaos harness.
//!
//! Strictly compiled behind `#[cfg(feature = "chaos-test")]` (NOT in default features).
//! In default/release builds `chaos_point!` expands to an empty no-op `{}` so zero
//! `SSV_CHAOS_POINT` symbols or runtime overhead exist in shipped binaries.

#[cfg(feature = "chaos-test")]
#[inline(never)]
pub fn maybe_chaos_kill(name: &'static str) {
    if let Ok(target) = std::env::var("SSV_CHAOS_POINT") {
        if target == name {
            hard_kill_self();
        }
    }
}

#[cfg(feature = "chaos-test")]
#[inline(never)]
fn hard_kill_self() -> ! {
    #[cfg(unix)]
    unsafe {
        libc::raise(libc::SIGKILL);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), 137);
    }
    std::process::abort()
}

/// Triggers an immediate OS hard-kill (`SIGKILL` on Unix, `TerminateProcess` on Windows)
/// when compiled with `--features chaos-test` and `SSV_CHAOS_POINT` equals `$name`.
/// Compiles to nothing in default builds.
#[cfg(feature = "chaos-test")]
#[macro_export]
macro_rules! chaos_point {
    ($name:expr) => {
        $crate::chaos::maybe_chaos_kill($name);
    };
}

/// Triggers an immediate OS hard-kill (`SIGKILL` on Unix, `TerminateProcess` on Windows)
/// when compiled with `--features chaos-test` and `SSV_CHAOS_POINT` equals `$name`.
/// Compiles to nothing in default builds.
#[cfg(not(feature = "chaos-test"))]
#[macro_export]
macro_rules! chaos_point {
    ($name:expr) => {};
}
