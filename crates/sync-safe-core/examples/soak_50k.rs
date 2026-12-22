use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use sync_safe_core::config::{atomic_write_bytes, StorePaths};
use sync_safe_core::db::{add_watched_root, open_store_db, quick_check, wal_passive_checkpoint};
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::watcher::{FsSignal, RootWatcher};
use sync_safe_core::ChunkStore;

#[derive(Debug, Clone)]
struct SoakArgs {
    files: usize,
    duration_secs: u64,
    burst_interval_secs: u64,
    burst_size: usize,
    report_json: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
struct SoakSample {
    elapsed_sec: u64,
    rss_mb: f64,
    cpu_pct_single_core: f64,
    events_seen: usize,
    wal_busy: i64,
}

#[derive(Debug, Serialize)]
struct SoakReport {
    os: String,
    arch: String,
    files_seeded: usize,
    roots_count: usize,
    duration_secs: u64,
    bursts_injected: usize,
    edits_injected: usize,
    events_observed_unique: usize,
    event_loss: usize,
    peak_rss_mb: f64,
    steady_rss_start_mb: f64,
    steady_rss_end_mb: f64,
    rss_drift_pct: f64,
    avg_cpu_pct_single_core: f64,
    db_quick_check: String,
    db_cache_size_pragma: i64,
    samples: Vec<SoakSample>,
}

fn parse_args() -> SoakArgs {
    let mut files = 50_000usize;
    let mut duration_secs = 86_400u64;
    let mut burst_interval_secs = 3_600u64;
    let mut burst_size = 50usize;
    let mut report_json = None;

    let args: Vec<String> = std::env::args().collect();
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--files" if i + 1 < args.len() => {
                files = args[i + 1].parse().expect("invalid --files");
                i += 2;
            }
            "--duration-secs" if i + 1 < args.len() => {
                duration_secs = args[i + 1].parse().expect("invalid --duration-secs");
                i += 2;
            }
            "--burst-interval-secs" if i + 1 < args.len() => {
                burst_interval_secs = args[i + 1]
                    .parse()
                    .expect("invalid --burst-interval-secs");
                i += 2;
            }
            "--burst-size" if i + 1 < args.len() => {
                burst_size = args[i + 1].parse().expect("invalid --burst-size");
                i += 2;
            }
            "--report-json" if i + 1 < args.len() => {
                report_json = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: soak_50k [--files 50000] [--duration-secs 86400] [--burst-interval-secs 3600] [--burst-size 50] [--report-json path]"
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    SoakArgs {
        files: files.max(5),
        duration_secs: duration_secs.max(1),
        burst_interval_secs: burst_interval_secs.max(1),
        burst_size: burst_size.max(1),
        report_json,
    }
}

fn current_rss_mb() -> f64 {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let pid = std::process::id().to_string();
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
        {
            if out.status.success() {
                if let Ok(kb) = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>() {
                    return kb / 1024.0;
                }
            }
        }
        0.0
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        0.0
    }
}

fn current_cpu_secs() -> f64 {
    #[cfg(unix)]
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
            let user = usage.ru_utime.tv_sec as f64 + (usage.ru_utime.tv_usec as f64 / 1_000_000.0);
            let sys = usage.ru_stime.tv_sec as f64 + (usage.ru_stime.tv_usec as f64 / 1_000_000.0);
            return user + sys;
        }
        0.0
    }
    #[cfg(not(unix))]
    {
        0.0
    }
}

fn build_mock_payload(idx: usize) -> (&'static str, String) {
    match idx % 4 {
        0 => (
            "md",
            format!("# Obsidian Note {idx}\n\nDaily soak note payload for verification.\n"),
        ),
        1 => (
            "wps",
            format!("WPS_MOCK_DOC_HEADER_V1 id={idx} section=draft body=soak\n"),
        ),
        2 => (
            "json",
            format!("{{\"app\":\"CapCut\",\"draft_id\":\"{idx}\",\"tracks\":[]}}\n"),
        ),
        _ => (
            "txt",
            format!("SyncSafeVault soak record #{idx}\n"),
        ),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args();
    let root_tmp = std::env::temp_dir().join(format!("ssv-soak-{}", std::process::id()));
    if root_tmp.exists() {
        let _ = fs::remove_dir_all(&root_tmp);
    }
    fs::create_dir_all(&root_tmp)?;

    let store_paths = StorePaths::from_root(root_tmp.join("store"));
    let conn = open_store_db(&store_paths)?;
    let store = ChunkStore::new(store_paths.chunks_dir.clone());
    let db_cache_size_pragma: i64 = conn.query_row("PRAGMA cache_size;", [], |r| r.get(0))?;

    let root_names = ["obsidian", "wps", "capcut", "docs", "archive"];
    let mut root_dirs = Vec::with_capacity(root_names.len());
    let mut root_ids = Vec::with_capacity(root_names.len());
    let mut watchers = Vec::with_capacity(root_names.len());
    let mut sample_targets: Vec<(usize, PathBuf)> = Vec::new();

    let per_root = args.files / root_names.len();
    let remainder = args.files % root_names.len();
    let mut seeded = 0usize;

    for (r_idx, name) in root_names.iter().enumerate() {
        let dir = root_tmp.join("watched").join(name);
        fs::create_dir_all(&dir)?;
        let count = per_root + usize::from(r_idx < remainder);
        for i in 0..count {
            let bucket = dir.join(format!("b{:02}", i % 20));
            if i < 20 {
                fs::create_dir_all(&bucket)?;
            }
            let (ext, content) = build_mock_payload(seeded);
            let fp = bucket.join(format!("item-{i:06}.{ext}"));
            fs::write(&fp, content.as_bytes())?;
            if i < 30 {
                sample_targets.push((r_idx, fp));
            }
            seeded += 1;
        }
        let profile = match *name {
            "obsidian" => "obsidian",
            "wps" => "office",
            "capcut" => "creative",
            _ => "generic",
        };
        let root = add_watched_root(
            &conn,
            &WatchAddRequest {
                path: dir.to_string_lossy().to_string(),
                profile: profile.to_string(),
                heartbeat_glob: None,
                ignore_globs: None,
                disconnect_threshold_sec: None,
                burst_delete_count: None,
                burst_window_sec: None,
                quota_bytes: None,
                max_single_file_bytes: Some(0),
                include_large_media: None,
            },
        )?;
        let _ = create_snapshot(&conn, &store, &root.id, "soak_init", false, &[])?;
        let watcher = RootWatcher::start(&dir, &[])?;
        root_dirs.push(dir);
        root_ids.push(root.id);
        watchers.push(watcher);
    }

    // Drain initial watcher noise caused by seeding.
    std::thread::sleep(Duration::from_millis(500));
    for w in &watchers {
        while w.rx.try_recv().is_ok() {}
    }
    let _ = wal_passive_checkpoint(&conn)?;

    let soak_start = Instant::now();
    let cpu_start = current_cpu_secs();
    let mut prev_sample_wall = soak_start;
    let mut prev_sample_cpu = cpu_start;
    let sample_interval = Duration::from_secs(if args.duration_secs <= 60 { 5 } else { 60 });
    let mut next_sample = soak_start + sample_interval;
    let mut next_burst = soak_start + Duration::from_secs(args.burst_interval_secs.min(args.duration_secs));

    let steady_rss_start_mb = current_rss_mb();
    let mut peak_rss_mb = steady_rss_start_mb;
    let mut samples = Vec::new();
    let mut bursts_injected = 0usize;
    let mut injected_paths: HashSet<PathBuf> = HashSet::new();
    let mut observed_paths: HashSet<PathBuf> = HashSet::new();
    let mut edits_injected = 0usize;

    let deadline = soak_start + Duration::from_secs(args.duration_secs);
    while Instant::now() < deadline {
        let now = Instant::now();
        if now >= next_burst {
            bursts_injected += 1;
            let count = args.burst_size.min(sample_targets.len());
            for j in 0..count {
                let target_idx = (bursts_injected * 7 + j) % sample_targets.len();
                let (_r_idx, ref target_path) = sample_targets[target_idx];
                let canonical = target_path
                    .canonicalize()
                    .unwrap_or_else(|_| target_path.clone());
                let body = format!("soak-burst-{bursts_injected}-edit-{j}-ts-{}\n", now.elapsed().as_millis());
                atomic_write_bytes(target_path, body.as_bytes())?;
                injected_paths.insert(canonical);
                edits_injected += 1;
            }
            next_burst = now + Duration::from_secs(args.burst_interval_secs);
        }

        for w in &watchers {
            while let Ok(sig) = w.rx.try_recv() {
                match sig {
                    FsSignal::Changed { paths } | FsSignal::Removed { paths } => {
                        for p in paths {
                            let canonical = p.canonicalize().unwrap_or(p);
                            observed_paths.insert(canonical);
                        }
                    }
                    FsSignal::RescanRequired => {}
                }
            }
        }

        if now >= next_sample {
            let (wal_busy, _, _) = wal_passive_checkpoint(&conn)?;
            let rss = current_rss_mb();
            peak_rss_mb = peak_rss_mb.max(rss);
            let cpu_now = current_cpu_secs();
            let d_wall = now.duration_since(prev_sample_wall).as_secs_f64().max(0.001);
            let d_cpu = (cpu_now - prev_sample_cpu).max(0.0);
            prev_sample_wall = now;
            prev_sample_cpu = cpu_now;
            samples.push(SoakSample {
                elapsed_sec: now.duration_since(soak_start).as_secs(),
                rss_mb: (rss * 100.0).round() / 100.0,
                cpu_pct_single_core: ((d_cpu / d_wall) * 10000.0).round() / 100.0,
                events_seen: observed_paths.len(),
                wal_busy,
            });
            next_sample = now + sample_interval;
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    // Final settle window to collect the last burst's OS watcher notifications.
    let settle_end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_end {
        for w in &watchers {
            while let Ok(sig) = w.rx.try_recv() {
                if let FsSignal::Changed { paths } | FsSignal::Removed { paths } = sig {
                    for p in paths {
                        observed_paths.insert(p.canonicalize().unwrap_or(p));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let _ = wal_passive_checkpoint(&conn)?;
    let steady_rss_end_mb = current_rss_mb();
    peak_rss_mb = peak_rss_mb.max(steady_rss_end_mb);
    let total_wall = soak_start.elapsed().as_secs_f64().max(0.001);
    let total_cpu = (current_cpu_secs() - cpu_start).max(0.0);
    let avg_cpu = (total_cpu / total_wall) * 100.0;
    let db_qc = quick_check(&conn)?;

    let matched = injected_paths
        .iter()
        .filter(|p| observed_paths.contains(*p))
        .count();
    let event_loss = injected_paths.len().saturating_sub(matched);
    let drift_pct = if steady_rss_start_mb > 0.0 {
        ((steady_rss_end_mb - steady_rss_start_mb) / steady_rss_start_mb) * 100.0
    } else {
        0.0
    };

    let report = SoakReport {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        files_seeded: seeded,
        roots_count: root_ids.len(),
        duration_secs: args.duration_secs,
        bursts_injected,
        edits_injected,
        events_observed_unique: observed_paths.len(),
        event_loss,
        peak_rss_mb: (peak_rss_mb * 100.0).round() / 100.0,
        steady_rss_start_mb: (steady_rss_start_mb * 100.0).round() / 100.0,
        steady_rss_end_mb: (steady_rss_end_mb * 100.0).round() / 100.0,
        rss_drift_pct: (drift_pct * 100.0).round() / 100.0,
        avg_cpu_pct_single_core: (avg_cpu * 100.0).round() / 100.0,
        db_quick_check: db_qc,
        db_cache_size_pragma,
        samples,
    };

    let json = serde_json::to_string_pretty(&report)?;
    if let Some(ref out_path) = args.report_json {
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(out_path, &json)?;
    }
    println!("{json}");

    // Cleanup temporary soak directory.
    drop(watchers);
    drop(conn);
    let _ = fs::remove_dir_all(&root_tmp);
    Ok(())
}
