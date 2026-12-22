use crate::config::{SsvConfig, StorePaths};
use crate::db::{get_error_counters, list_watched_roots, quick_check};
use crate::error::Result;
use crate::ipc_transport::active_ipc_transport;
use crate::ipc_types::DiagnosticsBundle;
use crate::license::load_license_status;
use crate::trash::trash_accessible;
use rusqlite::Connection;

/// Produces a redacted OS version string with zero user identifiers or paths.
pub fn detect_os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
        {
            if out.status.success() {
                let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !ver.is_empty() {
                    return ver;
                }
            }
        }
        "unknown".to_string()
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = std::fs::read_to_string("/etc/os-release") {
            for line in raw.lines() {
                if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                    return val.trim_matches('"').to_string();
                }
            }
        }
        "unknown".to_string()
    }
    #[cfg(windows)]
    {
        if let Ok(out) = std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .output()
        {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !ver.is_empty() {
                return ver;
            }
        }
        "windows".to_string()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        "unknown".to_string()
    }
}

/// Produces a privacy-safe redacted JSON diagnostics bundle (`FR-09`).
/// NEVER includes file contents. Excludes filesystem paths unless `include_paths == true`.
pub fn export_diagnostics(
    conn: &Connection,
    cfg: &SsvConfig,
    include_paths: bool,
) -> Result<DiagnosticsBundle> {
    export_diagnostics_with_context(conn, cfg, &StorePaths::default_store(), 0, include_paths)
}

/// Extended redacted diagnostics bundle carrying IPC transport, FDA status,
/// install channel, OS version, and daemon soak uptime.
pub fn export_diagnostics_with_context(
    conn: &Connection,
    cfg: &SsvConfig,
    paths: &StorePaths,
    soak_uptime_sec: u64,
    include_paths: bool,
) -> Result<DiagnosticsBundle> {
    let db_qc = quick_check(conn).unwrap_or_else(|e| format!("error: {e}"));
    let roots = list_watched_roots(conn)?;
    let watched_count = roots.len() as i64;
    let snapshot_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
    let chunk_count: i64 = conn.query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))?;
    let total_stored_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(stored_len), 0) FROM chunks",
        [],
        |r| r.get(0),
    )?;
    let open_alerts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM alerts WHERE acked_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    let open_conflicts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM conflicts WHERE resolved_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    let error_counters = get_error_counters(conn)?;
    let license = load_license_status(cfg);

    let watched_paths = if include_paths {
        roots.into_iter().map(|r| r.path).collect()
    } else {
        Vec::new()
    };

    Ok(DiagnosticsBundle {
        version: env!("CARGO_PKG_VERSION").to_string(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        os_version: detect_os_version(),
        ipc_transport: active_ipc_transport(paths).to_string(),
        fda_granted: trash_accessible(),
        install_channel: cfg.install_channel.clone(),
        soak_uptime_sec,
        db_quick_check: db_qc,
        watched_count,
        snapshot_count,
        chunk_count,
        total_stored_bytes,
        open_alerts,
        open_conflicts,
        error_counters,
        license_tier: license.tier,
        paths_included: include_paths,
        watched_paths,
    })
}
