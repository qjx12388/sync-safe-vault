use crate::config::{disk_space_for_path, StorePaths, EMERGENCY_FREE_DISK_FLOOR_BYTES};
use crate::db::{list_watched_roots, quick_check};
use crate::error::Result;
use crate::health::{count_dataless_files, HealthProbeEnv, SystemProbeEnv};
use crate::ipc_transport::active_ipc_transport;
use crate::ipc_types::{DoctorFinding, DoctorReport};
use crate::trash::trash_accessible;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// Runs the free sync-health checker (`FR-08`, `ssv doctor`) against user-selected
/// paths plus already configured watched roots (never unprompted full-drive crawling).
pub fn run_doctor(conn: &Connection, store_root: &Path, extra_paths: &[String]) -> Result<DoctorReport> {
    let (disk_free_bytes, disk_total_bytes) = disk_space_for_path(store_root);
    let db_qc = quick_check(conn).unwrap_or_else(|e| format!("error: {e}"));
    let trash_ok = trash_accessible();
    let probe_env = SystemProbeEnv;
    let network_online = probe_env.is_network_online();

    let mut findings = Vec::new();
    let mut ok = true;

    if db_qc != "ok" {
        ok = false;
        findings.push(DoctorFinding {
            level: "red".into(),
            code: "db_integrity".into(),
            message: format!("SQLite quick_check failed: {db_qc}"),
        });
    } else {
        findings.push(DoctorFinding {
            level: "green".into(),
            code: "db_integrity".into(),
            message: "Manifest SQLite integrity check passed (WAL, synchronous=FULL)".into(),
        });
    }

    if disk_free_bytes > 0 && disk_free_bytes < EMERGENCY_FREE_DISK_FLOOR_BYTES {
        ok = false;
        findings.push(DoctorFinding {
            level: "red".into(),
            code: "low_disk".into(),
            message: format!(
                "Free disk space ({} MiB) is below 1 GiB emergency floor",
                disk_free_bytes / (1024 * 1024)
            ),
        });
    } else {
        findings.push(DoctorFinding {
            level: "green".into(),
            code: "disk_space".into(),
            message: format!(
                "Free disk space: {:.2} GiB available",
                disk_free_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
            ),
        });
    }

    let fda_hint = if cfg!(target_os = "macos") && !trash_ok {
        findings.push(DoctorFinding {
            level: "amber".into(),
            code: "trash_fda_required".into(),
            message: "Cannot read ~/.Trash. Grant Full Disk Access in System Settings -> Privacy & Security -> Full Disk Access.".into(),
        });
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles".to_string())
    } else {
        findings.push(DoctorFinding {
            level: "green".into(),
            code: "trash_access".into(),
            message: "OS Trash / Recycle Bin metadata accessible".into(),
        });
        None
    };

    findings.push(DoctorFinding {
        level: "green".into(),
        code: "network_state".into(),
        message: if network_online {
            "Local interface reports online (zero outbound connections made by v0.1)".into()
        } else {
            "Local interface reports offline (silent-disconnect alerts suppressed)".into()
        },
    });

    // Gather roots from DB + explicit user-supplied paths only (no unprompted drive crawl).
    let mut paths_to_check: Vec<PathBuf> = list_watched_roots(conn)?
        .into_iter()
        .map(|r| PathBuf::from(r.path))
        .collect();
    for p in extra_paths {
        let pb = PathBuf::from(p);
        if !paths_to_check.contains(&pb) {
            paths_to_check.push(pb);
        }
    }

    for p in &paths_to_check {
        if !p.exists() {
            findings.push(DoctorFinding {
                level: "amber".into(),
                code: "path_missing".into(),
                message: format!("Configured path does not exist: {}", p.display()),
            });
            continue;
        }
        let (dataless, perm_denied) = count_dataless_files(p, 2_000);
        if perm_denied {
            ok = false;
            findings.push(DoctorFinding {
                level: "red".into(),
                code: "permission_denied".into(),
                message: format!("Permission denied scanning {}", p.display()),
            });
        } else if dataless > 0 {
            findings.push(DoctorFinding {
                level: "amber".into(),
                code: "dataless_placeholders".into(),
                message: format!(
                    "Detected {dataless} cloud-evicted/dataless placeholder file(s) under {}",
                    p.display()
                ),
            });
        }
        if p.join(".obsidian").exists() {
            findings.push(DoctorFinding {
                level: "green".into(),
                code: "obsidian_vault_detected".into(),
                message: format!("Obsidian vault detected at {}", p.display()),
            });
        }
    }

    Ok(DoctorReport {
        ok,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        disk_free_bytes,
        disk_total_bytes,
        trash_accessible: trash_ok,
        fda_hint,
        db_quick_check: db_qc,
        roots_checked: paths_to_check.len(),
        ipc_transport: Some(active_ipc_transport(&StorePaths::from_root(store_root)).to_string()),
        login_item_status: None,
        findings,
    })
}
