use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use sync_safe_core::config::{
    hex_decode_32, now_ns, parse_duration_secs, parse_iso_to_ns, parse_size_bytes, SsvConfig,
    StorePaths,
};
use sync_safe_core::conflict::{diff_conflict, preview_merge_conflict, resolve_conflict};
use sync_safe_core::db::{
    ack_alert, add_watched_root, delete_restore_preset, get_restore_preset, list_alerts,
    list_conflicts, list_restore_presets, list_snapshots, list_watched_roots, open_store_db,
    remove_watched_root, save_restore_preset, set_watched_root_enabled, snooze_root,
    update_root_quota,
};
use sync_safe_core::diagnostics::export_diagnostics_with_context;
use sync_safe_core::doctor::run_doctor;
use sync_safe_core::health::{get_all_health, SystemProbeEnv};
use sync_safe_core::ipc_transport::send_rpc_request;
use sync_safe_core::ipc_types::{
    RestorePresetInput, RestorePreviewSpec, TrashCursor, TrashQueryFilter, WatchAddRequest,
};
use sync_safe_core::license::{activate_license, load_license_status};
use sync_safe_core::recipes::{apply_recipe, detect_recipes_with_watched, list_recipes};
use sync_safe_core::replica::{
    configure_local_replica, get_replica_status, load_replica_config, pull_replica, push_replica,
    recover_standalone, resolve_replica_keys, verify_replica, LocalDirBackend, ReplicaKeys,
    StreamingReplicaBackend, REPLICA_SALT_KEY,
};
use sync_safe_core::restore::{execute_restore_job, preview_restore};
use sync_safe_core::snapshot::{
    create_snapshot, diff_snapshots, pin_snapshot, run_gc, snapshot_status,
};
use sync_safe_core::trash::{query_trash, scan_sources};
use sync_safe_core::ChunkStore;

#[derive(Parser, Debug)]
#[command(
    name = "ssv",
    version,
    about = "SyncSafeVault CLI — local-first sync health, snapshots, bulk Trash restore & conflict quarantine"
)]
struct Cli {
    /// Custom vault store directory (defaults to SSV_STORE_DIR or platform App Support)
    #[arg(long, global = true)]
    store: Option<PathBuf>,

    /// Print structured JSON output
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run free sync-health & vault diagnostics check
    Doctor {
        paths: Vec<String>,
    },
    /// Manage watched folders
    Watch {
        #[command(subcommand)]
        action: WatchCmd,
    },
    /// Show sync health status across all watched folders
    Health,
    /// Create, list, diff, pin, unpin, GC, or inspect rolling snapshots
    Snapshot {
        #[command(subcommand)]
        action: SnapshotCmd,
    },
    /// Inspect, acknowledge, or snooze alerts
    Alerts {
        #[command(subcommand)]
        action: AlertsCmd,
    },
    /// Scan and cursor-query Trash / Recycle Bin / Snapshot indexes
    Trash {
        #[command(subcommand)]
        action: TrashCmd,
    },
    /// Dry-run preview or execute/resume bulk restore
    Restore(RestoreArgs),
    /// Inspect and resolve quarantined sync conflicts
    Conflicts {
        #[command(subcommand)]
        action: ConflictsCmd,
    },
    /// Configure, push, pull, or verify client-side encrypted BYO replica (XChaCha20-Poly1305)
    Replica {
        #[command(subcommand)]
        action: ReplicaCmd,
    },
    /// List, auto-detect, or apply curated app protection recipes
    Recipe {
        #[command(subcommand)]
        action: RecipeCmd,
    },
    /// Manage store configuration
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
    /// Activate or check offline Ed25519 lifetime license
    License {
        #[command(subcommand)]
        action: LicenseCmd,
    },
    /// Export privacy-safe redacted JSON diagnostics bundle
    ExportDiagnostics {
        #[arg(long)]
        include_paths: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Standalone disaster recovery directly from an SSVE v1 replica (zero DB, daemon, GUI, or license)
    RecoverStandalone {
        /// Replica directory path (or s3://bucket/prefix / r2://... / https://... with --features s3-replica)
        #[arg(long)]
        replica: String,
        /// Path to hex-encoded 32-byte master key (replica.key)
        #[arg(long, conflicts_with = "passphrase_stdin")]
        key_file: Option<PathBuf>,
        /// Read passphrase from stdin and derive key using replica.salt from the replica
        #[arg(long)]
        passphrase_stdin: bool,
        /// Verify every SSVE chunk envelope (AEAD tag + SSVC decode + BLAKE3) before/during recovery
        #[arg(long)]
        verify_all: bool,
        /// Brand-new destination directory for recovered files
        #[arg(long)]
        dest: PathBuf,
        /// Snapshot selector: latest or explicit snapshot ID
        #[arg(long, default_value = "latest")]
        snapshot: String,
        /// Recover all snapshots into <dest>/<snapshot_id>/
        #[arg(long)]
        all_snapshots: bool,
        /// Write machine-readable JSON recovery report to this path
        #[arg(long)]
        report_out: Option<PathBuf>,
        /// Optional S3/R2/WebDAV endpoint URL (requires --features s3-replica)
        #[arg(long)]
        endpoint: Option<String>,
        /// Optional S3/R2 signing region (requires --features s3-replica)
        #[arg(long)]
        region: Option<String>,
        /// Optional bucket prefix override (requires --features s3-replica)
        #[arg(long)]
        prefix: Option<String>,
        /// Use path-style S3 URLs (MinIO / custom endpoints; requires --features s3-replica)
        #[arg(long)]
        path_style: bool,
    },
}

#[derive(Subcommand, Debug)]
enum WatchCmd {
    Add {
        path: String,
        #[arg(long, default_value = "generic")]
        profile: String,
        #[arg(long)]
        heartbeat: Option<String>,
        #[arg(long)]
        ignore: Vec<String>,
        #[arg(long)]
        quota: Option<String>,
        #[arg(long)]
        include_large_media: bool,
    },
    List,
    Remove {
        id: String,
    },
    Enable {
        id_or_path: String,
    },
    Disable {
        id_or_path: String,
    },
}

#[derive(Subcommand, Debug)]
enum SnapshotCmd {
    Create {
        watch_id: String,
        #[arg(long, default_value = "manual")]
        reason: String,
        #[arg(long)]
        pin: bool,
    },
    List {
        watch_id: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    Diff {
        snap_a: String,
        snap_b: String,
    },
    Pin {
        snap_id: String,
    },
    Unpin {
        snap_id: String,
    },
    Gc {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        grace_sec: Option<i64>,
    },
    Status,
}

#[derive(Subcommand, Debug)]
enum AlertsCmd {
    List {
        #[arg(long)]
        open: bool,
    },
    Ack {
        id: String,
    },
    Snooze {
        watch_id: String,
        #[arg(long = "for", default_value = "30m")]
        duration: String,
    },
}

#[derive(Subcommand, Debug)]
enum TrashCmd {
    Scan {
        #[arg(default_value = "trash")]
        sources: Vec<String>,
    },
    List {
        scan_id: String,
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        until: Option<String>,
        #[arg(long)]
        glob: Option<String>,
        #[arg(long)]
        ext: Option<String>,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        #[arg(long)]
        cursor_ts: Option<i64>,
        #[arg(long)]
        cursor_id: Option<i64>,
    },
}

#[derive(Parser, Debug)]
struct RestoreArgs {
    #[command(subcommand)]
    sub: Option<RestoreSub>,

    /// Source descriptor: trash | mac_trash:<dir> | win_recycle:<dir> | snapshot:<id>
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    since: Option<String>,
    #[arg(long)]
    until: Option<String>,
    #[arg(long)]
    glob: Option<String>,
    #[arg(long)]
    ext: Option<String>,
    #[arg(long)]
    dest: Option<String>,
    #[arg(long, default_value = "rename")]
    on_conflict: String,
    #[arg(long, default_value_t = 4)]
    workers: usize,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    apply: bool,
    /// Load a saved restore preset by id or name
    #[arg(long)]
    preset: Option<String>,
    /// Save the current restore filters, destination, and conflict policy as a named preset
    #[arg(long)]
    save_preset: Option<String>,
}

#[derive(Subcommand, Debug)]
enum RestoreSub {
    Resume {
        job_id: String,
        #[arg(long, default_value_t = 4)]
        workers: usize,
    },
    /// List saved restore presets
    Presets,
    /// Delete a saved restore preset by id or name
    DeletePreset {
        id_or_name: String,
    },
}

#[derive(Subcommand, Debug)]
enum ConflictsCmd {
    List {
        #[arg(long)]
        open: bool,
    },
    Diff {
        conflict_id: String,
    },
    MergePreview {
        conflict_id: String,
    },
    Resolve {
        conflict_id: String,
        /// local | incoming | both | merged
        #[arg(long)]
        keep: String,
    },
}

#[derive(clap::Args, Debug)]
struct ReplicaConfigureArgs {
    /// local | local-dir | s3 | r2 | webdav
    #[arg(long, default_value = "local")]
    backend: String,
    /// Local/NAS/USB directory path (for local / local-dir backends)
    #[arg(long)]
    path: Option<PathBuf>,
    /// Remote endpoint URL (for s3 | r2 | webdav backends)
    #[arg(long)]
    endpoint: Option<String>,
    /// Bucket name (for s3 | r2 backends)
    #[arg(long)]
    bucket: Option<String>,
    /// Signing region (default: 'auto' for r2, 'us-east-1' for s3)
    #[arg(long)]
    region: Option<String>,
    /// Optional bucket/directory prefix scoping multiple vaults
    #[arg(long)]
    prefix: Option<String>,
    /// Use path-style S3 URLs (MinIO / custom endpoints)
    #[arg(long)]
    path_style: bool,
    /// Access key ID (or SSV_S3_ACCESS_KEY_ID; stored only in OS keyring / 0600 fallback)
    #[arg(long)]
    access_key_id: Option<String>,
    /// Secret access key (or SSV_S3_SECRET_ACCESS_KEY; NEVER written to SQLite/TOML/logs)
    #[arg(long)]
    secret_access_key: Option<String>,
    /// Optional session token (or SSV_S3_SESSION_TOKEN)
    #[arg(long)]
    session_token: Option<String>,
    /// WebDAV username (or SSV_WEBDAV_USER)
    #[arg(long)]
    username: Option<String>,
    /// WebDAV password (or SSV_WEBDAV_PASSWORD; NEVER written to SQLite/TOML/logs)
    #[arg(long)]
    password: Option<String>,
    /// Optional passphrase (falls back to SSV_REPLICA_PASSPHRASE env var)
    #[arg(long)]
    passphrase: Option<String>,
}

#[derive(Subcommand, Debug)]
enum ReplicaCmd {
    Configure(Box<ReplicaConfigureArgs>),
    Status,
    Push {
        #[arg(long)]
        passphrase: Option<String>,
    },
    Pull {
        #[arg(long)]
        passphrase: Option<String>,
        #[arg(long)]
        restore_to: Option<PathBuf>,
    },
    Verify {
        #[arg(long)]
        passphrase: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum RecipeCmd {
    List,
    Detect,
    Apply {
        /// obsidian | capcut-cn | wps-office | scan-folder
        recipe_id: String,
        #[arg(long)]
        path: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum ConfigCmd {
    Quota {
        watch_id: String,
        #[arg(long)]
        bytes: String,
    },
}

#[derive(Subcommand, Debug)]
enum LicenseCmd {
    Activate {
        key_or_path: String,
    },
    Status,
}

fn try_daemon_rpc(paths: &StorePaths, method: &str, params: serde_json::Value) -> Option<Result<serde_json::Value>> {
    let resp = match send_rpc_request(paths, method, params)? {
        Ok(r) => r,
        Err(e) => return Some(Err(e.into())),
    };
    if let Some(err) = resp.error {
        Some(Err(anyhow::anyhow!("ssvd RPC error {}: {}", err.code, err.message)))
    } else {
        Some(Ok(resp.result.unwrap_or(serde_json::Value::Null)))
    }
}

fn print_output<T: serde::Serialize>(json_mode: bool, value: &T, human: impl FnOnce()) -> Result<()> {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        human();
    }
    Ok(())
}

struct StandaloneRecoverArgs {
    replica: String,
    key_file: Option<PathBuf>,
    passphrase_stdin: bool,
    verify_all: bool,
    dest: PathBuf,
    snapshot: String,
    all_snapshots: bool,
    report_out: Option<PathBuf>,
    endpoint: Option<String>,
    region: Option<String>,
    prefix: Option<String>,
    path_style: bool,
    json_mode: bool,
}

fn run_recover_standalone(args: StandaloneRecoverArgs) -> Result<()> {
    let StandaloneRecoverArgs {
        replica,
        key_file,
        passphrase_stdin,
        verify_all,
        dest,
        snapshot,
        all_snapshots,
        report_out,
        endpoint,
        region,
        prefix,
        path_style,
        json_mode,
    } = args;
    use std::io::Read as _;
    let is_remote = replica.starts_with("s3://")
        || replica.starts_with("r2://")
        || replica.starts_with("http://")
        || replica.starts_with("https://");

    let backend_box: Box<dyn StreamingReplicaBackend> = if is_remote {
        #[cfg(feature = "s3-replica")]
        {
            use sync_safe_core::ipc_types::ReplicaConfig;
            use sync_safe_core::replica_remote::keyring_store::RemoteCredentials;
            use sync_safe_core::replica_remote::open_remote_backend;
            let (backend_kind, ep, bucket, auto_prefix) =
                if let Some(rest) = replica.strip_prefix("s3://") {
                    let mut parts = rest.splitn(2, '/');
                    let b = parts.next().unwrap_or("").to_string();
                    let p = parts.next().map(str::to_string);
                    ("s3".to_string(), endpoint.clone(), Some(b), p)
                } else if let Some(rest) = replica.strip_prefix("r2://") {
                    let mut parts = rest.splitn(2, '/');
                    let b = parts.next().unwrap_or("").to_string();
                    let p = parts.next().map(str::to_string);
                    ("r2".to_string(), endpoint.clone(), Some(b), p)
                } else {
                    ("webdav".to_string(), Some(replica.clone()), None, None)
                };
            let ep_final = ep.ok_or_else(|| {
                anyhow::anyhow!("--endpoint <url> is required when --replica uses {backend_kind}://")
            })?;
            let rcfg = ReplicaConfig {
                backend: backend_kind.clone(),
                target_path: replica.clone(),
                salt_hex: String::new(),
                configured_at: 0,
                last_push_at: None,
                last_verify_at: None,
                last_verify_ok: None,
                endpoint: Some(ep_final),
                bucket,
                region: region.or_else(|| {
                    if backend_kind == "r2" {
                        Some("auto".into())
                    } else {
                        Some("us-east-1".into())
                    }
                }),
                prefix: prefix.or(auto_prefix),
                path_style,
                credential_ref: None,
            };
            let creds = RemoteCredentials::from_env();
            open_remote_backend(&rcfg, &creds)?
        }
        #[cfg(not(feature = "s3-replica"))]
        {
            let _ = (endpoint, region, prefix, path_style);
            bail!(
                "remote replica URL '{replica}' requires building ssv with --features s3-replica (default build is zero-network)"
            );
        }
    } else {
        let _ = (endpoint, region, prefix, path_style);
        Box::new(LocalDirBackend::new(PathBuf::from(&replica)))
    };

    let keys = if let Some(kf) = key_file {
        let raw = std::fs::read_to_string(&kf)?;
        let master = hex_decode_32(raw.trim())?;
        ReplicaKeys::from_master_key(&master)
    } else if passphrase_stdin {
        let mut pw = String::new();
        std::io::stdin().read_to_string(&mut pw)?;
        let pw = pw.trim_end_matches(&['\r', '\n'][..]);
        if pw.is_empty() {
            bail!("empty passphrase on stdin");
        }
        let salt_bytes = backend_box.get_object(REPLICA_SALT_KEY)?;
        if salt_bytes.len() != 32 {
            bail!("remote replica.salt must be exactly 32 bytes (got {})", salt_bytes.len());
        }
        let mut salt = [0u8; 32];
        salt.copy_from_slice(&salt_bytes);
        ReplicaKeys::from_passphrase(pw, &salt)
    } else {
        bail!("either --key-file <replica.key> or --passphrase-stdin is required");
    };

    let report = recover_standalone(
        backend_box.as_ref(),
        &keys,
        &dest,
        &snapshot,
        all_snapshots,
        verify_all,
    )?;

    if let Some(ref out_path) = report_out {
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out_path, serde_json::to_string_pretty(&report)?)?;
    }

    print_output(json_mode, &report, || {
        println!(
            "Standalone DR {}: snapshots={}/{} files_ok={} files_failed={} bytes={} chunks_ok={}/{} corrupted={} missing={}",
            if report.ok { "OK" } else { "FAILED" },
            report.snapshots_recovered,
            report.snapshots_selected.len(),
            report.files_recovered,
            report.files_failed,
            report.bytes_recovered,
            report.chunks_ok,
            report.chunks_verified,
            report.corrupted_chunks.len(),
            report.missing_chunks.len()
        );
        if let Some(err) = &report.error {
            println!("  ERROR: {err}");
        }
    })?;

    if !report.ok {
        bail!(
            "{}",
            report
                .error
                .unwrap_or_else(|| "standalone disaster recovery integrity failure".into())
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Bypass store directory initialization and manifest.sqlite completely for standalone DR.
    if let Commands::RecoverStandalone {
        replica,
        key_file,
        passphrase_stdin,
        verify_all,
        dest,
        snapshot,
        all_snapshots,
        report_out,
        endpoint,
        region,
        prefix,
        path_style,
    } = cli.command
    {
        return run_recover_standalone(StandaloneRecoverArgs {
            replica,
            key_file,
            passphrase_stdin,
            verify_all,
            dest,
            snapshot,
            all_snapshots,
            report_out,
            endpoint,
            region,
            prefix,
            path_style,
            json_mode: cli.json,
        });
    }

    let paths = match cli.store {
        Some(d) => StorePaths::from_root(d),
        None => StorePaths::default_store(),
    };
    paths.ensure_dirs()?;
    let mut cfg = SsvConfig::load(&paths.config_file).unwrap_or_default();
    let store = ChunkStore::new(paths.chunks_dir.clone());
    let conn = open_store_db(&paths)?;

    match cli.command {
        Commands::Doctor { paths: extra } => {
            let report = if let Some(res) = try_daemon_rpc(
                &paths,
                "doctor.run",
                serde_json::json!({ "paths": extra }),
            ) {
                serde_json::from_value(res?)?
            } else {
                run_doctor(&conn, &paths.root, &extra)?
            };
            print_output(cli.json, &report, || {
                println!(
                    "SyncSafeVault Doctor — {} ({}/{})",
                    if report.ok { "OK" } else { "ISSUES FOUND" },
                    report.os,
                    report.arch
                );
                println!("  DB quick_check: {}", report.db_quick_check);
                println!(
                    "  Disk free:      {:.2} GiB / {:.2} GiB",
                    report.disk_free_bytes as f64 / 1_073_741_824.0,
                    report.disk_total_bytes as f64 / 1_073_741_824.0
                );
                println!("  Trash access:   {}", report.trash_accessible);
                if let Some(ref tr) = report.ipc_transport {
                    println!("  IPC transport:  {tr}");
                }
                if let Some(ref li) = report.login_item_status {
                    println!("  Login item:     {li}");
                }
                println!("  Roots checked:  {}", report.roots_checked);
                for f in &report.findings {
                    println!("  [{}] {}: {}", f.level.to_uppercase(), f.code, f.message);
                }
            })?;
        }
        Commands::Watch { action } => match action {
            WatchCmd::Add {
                path,
                profile,
                heartbeat,
                ignore,
                quota,
                include_large_media,
            } => {
                let quota_bytes = quota.as_deref().map(parse_size_bytes).transpose()?;
                let req = WatchAddRequest {
                    path,
                    profile,
                    heartbeat_glob: heartbeat,
                    ignore_globs: if ignore.is_empty() { None } else { Some(ignore) },
                    disconnect_threshold_sec: None,
                    burst_delete_count: None,
                    burst_window_sec: None,
                    quota_bytes,
                    max_single_file_bytes: Some(0),
                    include_large_media: Some(include_large_media),
                };
                let added = add_watched_root(&conn, &req)?;
                if let Some(ignores) = req.ignore_globs {
                    cfg.per_root_ignores.insert(added.id.clone(), ignores);
                    cfg.save(&paths.config_file)?;
                }
                print_output(cli.json, &added, || {
                    println!("Added watch {} ({}) -> {}", added.id, added.profile, added.path);
                })?;
            }
            WatchCmd::List => {
                let list = list_watched_roots(&conn)?;
                print_output(cli.json, &list, || {
                    if list.is_empty() {
                        println!("No watched folders configured.");
                    }
                    for r in &list {
                        println!(
                            "{}  [{}]  {}  quota={}B  state={}",
                            r.id, r.profile, r.path, r.quota_bytes, r.last_health_state
                        );
                    }
                })?;
            }
            WatchCmd::Remove { id } => {
                let ok = remove_watched_root(&conn, &id)?;
                print_output(cli.json, &serde_json::json!({ "removed": ok }), || {
                    println!("Removed={ok}");
                })?;
            }
            WatchCmd::Enable { id_or_path } => {
                let updated = if let Some(res) = try_daemon_rpc(
                    &paths,
                    "watch.set_enabled",
                    serde_json::json!({ "id_or_path": id_or_path, "enabled": true }),
                ) {
                    serde_json::from_value(res?)?
                } else {
                    set_watched_root_enabled(&conn, &id_or_path, true)?
                };
                print_output(cli.json, &updated, || {
                    println!("Enabled {} ({})", updated.id, updated.path);
                })?;
            }
            WatchCmd::Disable { id_or_path } => {
                let updated = if let Some(res) = try_daemon_rpc(
                    &paths,
                    "watch.set_enabled",
                    serde_json::json!({ "id_or_path": id_or_path, "enabled": false }),
                ) {
                    serde_json::from_value(res?)?
                } else {
                    set_watched_root_enabled(&conn, &id_or_path, false)?
                };
                print_output(cli.json, &updated, || {
                    println!("Disabled {} ({}) — snapshots preserved", updated.id, updated.path);
                })?;
            }
        },
        Commands::Health => {
            let env = SystemProbeEnv;
            let health = get_all_health(&conn, &env)?;
            print_output(cli.json, &health, || {
                if health.is_empty() {
                    println!("No watched folders configured.");
                }
                for h in &health {
                    println!(
                        "{}  [{}]  {}  snaps={}  store={}B/{}B  alerts={}  conflicts={}  {}",
                        h.root_id,
                        h.health_state.to_uppercase(),
                        h.path,
                        h.snapshot_count,
                        h.store_bytes,
                        h.quota_bytes,
                        h.open_alerts,
                        h.open_conflicts,
                        h.message
                    );
                }
            })?;
        }
        Commands::Snapshot { action } => match action {
            SnapshotCmd::Create {
                watch_id,
                reason,
                pin,
            } => {
                let ignores = cfg
                    .per_root_ignores
                    .get(&watch_id)
                    .cloned()
                    .unwrap_or_default();
                let outcome = create_snapshot(&conn, &store, &watch_id, &reason, pin, &ignores)?;
                print_output(cli.json, &outcome.snapshot, || {
                    println!(
                        "Snapshot {} created (files={}, bytes={}, new_chunks={}, pinned={})",
                        outcome.snapshot.id,
                        outcome.snapshot.total_files,
                        outcome.snapshot.total_bytes,
                        outcome.new_chunks_written,
                        outcome.snapshot.pinned
                    );
                    if !outcome.oversize_skipped.is_empty() {
                        println!("  oversize_skipped: {}", outcome.oversize_skipped.len());
                    }
                })?;
            }
            SnapshotCmd::List { watch_id, limit } => {
                let snaps = list_snapshots(&conn, watch_id.as_deref(), limit)?;
                print_output(cli.json, &snaps, || {
                    for s in &snaps {
                        println!(
                            "{}  root={}  reason={}  pinned={}  files={}  bytes={}",
                            s.id, s.root_id, s.reason, s.pinned, s.total_files, s.total_bytes
                        );
                    }
                })?;
            }
            SnapshotCmd::Diff { snap_a, snap_b } => {
                let diffs = diff_snapshots(&conn, &snap_a, &snap_b)?;
                print_output(cli.json, &diffs, || {
                    for d in &diffs {
                        println!("{}  {}", d.change.to_uppercase(), d.rel_path);
                    }
                })?;
            }
            SnapshotCmd::Pin { snap_id } => {
                let s = pin_snapshot(&conn, &snap_id, true)?;
                print_output(cli.json, &s, || println!("Pinned snapshot {}", s.id))?;
            }
            SnapshotCmd::Unpin { snap_id } => {
                let s = pin_snapshot(&conn, &snap_id, false)?;
                print_output(cli.json, &s, || println!("Unpinned snapshot {}", s.id))?;
            }
            SnapshotCmd::Gc { dry_run, grace_sec } => {
                let rep = run_gc(
                    &conn,
                    &store,
                    &cfg.retention,
                    grace_sec.unwrap_or(cfg.gc_grace_sec),
                    dry_run,
                )?;
                print_output(cli.json, &rep, || {
                    println!(
                        "GC (dry_run={}): pruned_snaps={} tombstoned={} deleted={} reclaimed={}B remaining={}B pinned_warn={}",
                        rep.dry_run,
                        rep.pruned_snapshots,
                        rep.tombstoned_chunks,
                        rep.deleted_chunks,
                        rep.reclaimed_bytes,
                        rep.remaining_stored_bytes,
                        rep.pinned_warning
                    );
                })?;
            }
            SnapshotCmd::Status => {
                let st = snapshot_status(&conn, &store)?;
                print_output(cli.json, &st, || {
                    println!(
                        "Roots={} Snapshots={} (pinned={}) Chunks={} Raw={}B Stored={}B Dedup={:.2}x OrphanTmpCleaned={}",
                        st.root_count,
                        st.snapshot_count,
                        st.pinned_count,
                        st.chunk_count,
                        st.total_raw_bytes,
                        st.total_stored_bytes,
                        st.dedup_ratio,
                        st.orphan_tmp_cleaned
                    );
                })?;
            }
        },
        Commands::Alerts { action } => match action {
            AlertsCmd::List { open } => {
                let alerts = list_alerts(&conn, open)?;
                print_output(cli.json, &alerts, || {
                    for a in &alerts {
                        println!(
                            "{}  [{}]  {}  root={}  count={}  pinned={:?}  acked={}",
                            a.id,
                            a.severity.to_uppercase(),
                            a.kind,
                            a.root_id,
                            a.affected_count,
                            a.pinned_snapshot_id,
                            a.acked_at.is_some()
                        );
                    }
                })?;
            }
            AlertsCmd::Ack { id } => {
                let ok = ack_alert(&conn, &id, now_ns())?;
                print_output(cli.json, &serde_json::json!({ "acked": ok }), || {
                    println!("Acked={ok}");
                })?;
            }
            AlertsCmd::Snooze { watch_id, duration } => {
                let secs = parse_duration_secs(&duration)?;
                let until = now_ns() + secs.saturating_mul(1_000_000_000);
                snooze_root(&conn, &watch_id, until)?;
                print_output(cli.json, &serde_json::json!({ "snoozed_sec": secs }), || {
                    println!("Snoozed alerts for {watch_id} for {secs}s");
                })?;
            }
        },
        Commands::Trash { action } => match action {
            TrashCmd::Scan { sources } => {
                let res = scan_sources(&conn, &sources)?;
                print_output(cli.json, &res, || {
                    println!(
                        "Scan {} complete: items={} bytes={} missing_payloads={}",
                        res.scan_id, res.total_items, res.total_bytes, res.missing_payloads
                    );
                })?;
            }
            TrashCmd::List {
                scan_id,
                since,
                until,
                glob,
                ext,
                limit,
                cursor_ts,
                cursor_id,
            } => {
                let filter = TrashQueryFilter {
                    since_ns: since.as_deref().map(parse_iso_to_ns).transpose()?,
                    until_ns: until.as_deref().map(parse_iso_to_ns).transpose()?,
                    glob,
                    exts: ext.map(|s| s.split(',').map(|x| x.trim().to_string()).collect()),
                    ..Default::default()
                };
                let cursor = match (cursor_ts, cursor_id) {
                    (Some(deleted_at_ns), Some(id)) => Some(TrashCursor { deleted_at_ns, id }),
                    _ => None,
                };
                let page = query_trash(&conn, &scan_id, &filter, cursor.as_ref(), limit)?;
                print_output(cli.json, &page, || {
                    println!("Total estimate: {} | showing {}", page.total_estimate, page.items.len());
                    for it in &page.items {
                        println!(
                            "  #{}  [{}|{}]  {}B  {}",
                            it.id,
                            it.source_kind,
                            it.path_confidence,
                            it.size_bytes,
                            it.orig_path.as_deref().unwrap_or("<missing>")
                        );
                    }
                    if let Some(nc) = &page.next_cursor {
                        println!("Next cursor: --cursor-ts {} --cursor-id {}", nc.deleted_at_ns, nc.id);
                    }
                })?;
            }
        },
        Commands::Restore(args) => {
            if let Some(sub) = args.sub {
                match sub {
                    RestoreSub::Resume { job_id, workers } => {
                        let st = execute_restore_job(&conn, &store, &job_id, workers, None, None)?;
                        print_output(cli.json, &st, || {
                            println!(
                                "Restore job {} -> {} (done={}/{}, failed={}, skipped={})",
                                st.job_id, st.status, st.done_items, st.total_items, st.failed_items, st.skipped_items
                            );
                        })?;
                    }
                    RestoreSub::Presets => {
                        let presets = list_restore_presets(&conn)?;
                        print_output(cli.json, &presets, || {
                            if presets.is_empty() {
                                println!("No saved restore presets.");
                            }
                            for p in &presets {
                                println!(
                                    "{}  {}  policy={}  sources={:?}  dest={:?}",
                                    p.id, p.name, p.conflict_policy, p.sources, p.dest_override
                                );
                            }
                        })?;
                    }
                    RestoreSub::DeletePreset { id_or_name } => {
                        let removed = delete_restore_preset(&conn, &id_or_name)?;
                        print_output(cli.json, &serde_json::json!({ "deleted": removed }), || {
                            println!("Deleted={removed}");
                        })?;
                    }
                }
            } else {
                let loaded_preset = match args.preset.as_deref() {
                    Some(name) => Some(get_restore_preset(&conn, name)?),
                    None => None,
                };
                let sources: Vec<String> = match args.source {
                    Some(s) => vec![s],
                    None => match &loaded_preset {
                        Some(p) if !p.sources.is_empty() => p.sources.clone(),
                        _ => bail!("--source is required (trash | mac_trash:<dir> | win_recycle:<dir> | snapshot:<id>) or pass --preset <name>"),
                    },
                };
                let mut filter = loaded_preset
                    .as_ref()
                    .map(|p| p.filter.clone())
                    .unwrap_or_default();
                if let Some(s) = args.since.as_deref() {
                    filter.since_ns = Some(parse_iso_to_ns(s)?);
                }
                if let Some(u) = args.until.as_deref() {
                    filter.until_ns = Some(parse_iso_to_ns(u)?);
                }
                if args.glob.is_some() {
                    filter.glob = args.glob;
                }
                if let Some(e) = args.ext {
                    filter.exts = Some(e.split(',').map(|x| x.trim().to_string()).collect());
                }
                let dest_override = args
                    .dest
                    .or_else(|| loaded_preset.as_ref().and_then(|p| p.dest_override.clone()));
                let policy = if args.on_conflict == "rename" {
                    loaded_preset
                        .as_ref()
                        .map(|p| p.conflict_policy.clone())
                        .unwrap_or_else(|| "rename".to_string())
                } else {
                    args.on_conflict.replace('-', "_")
                };
                if let Some(preset_name) = args.save_preset {
                    let saved = save_restore_preset(
                        &conn,
                        &RestorePresetInput {
                            name: preset_name,
                            sources: sources.clone(),
                            filter: filter.clone(),
                            dest_override: dest_override.clone(),
                            conflict_policy: policy.clone(),
                        },
                    )?;
                    eprintln!("Saved restore preset '{}' ({})", saved.name, saved.id);
                }
                let scan = scan_sources(&conn, &sources)?;
                let spec = RestorePreviewSpec {
                    scan_id: scan.scan_id,
                    dest_override,
                    conflict_policy: policy,
                    filter,
                    workers: Some(args.workers),
                };
                let preview = preview_restore(&conn, &spec)?;
                if args.dry_run || !args.apply {
                    print_output(cli.json, &preview, || {
                        println!("Dry-run restore preview (job {}):", preview.job_id);
                        println!("  matched items:    {}", preview.total_items);
                        println!("  total bytes:      {}", preview.total_bytes);
                        println!("  dest free bytes:  {}", preview.free_bytes);
                        println!("  collisions:       {}", preview.conflicts);
                        println!("  missing payloads: {}", preview.missing_payloads);
                        println!("  (Re-run with --apply to execute, or `ssv restore resume {}`)", preview.job_id);
                    })?;
                } else {
                    let st = execute_restore_job(&conn, &store, &preview.job_id, args.workers, None, None)?;
                    print_output(cli.json, &st, || {
                        println!(
                            "Restore job {} -> {} (done={}/{}, failed={}, skipped={})",
                            st.job_id, st.status, st.done_items, st.total_items, st.failed_items, st.skipped_items
                        );
                    })?;
                }
            }
        }
        Commands::Conflicts { action } => match action {
            ConflictsCmd::List { open } => {
                let items = list_conflicts(&conn, open)?;
                print_output(cli.json, &items, || {
                    for c in &items {
                        println!(
                            "{}  root={}  path={}  resolved={:?}",
                            c.id, c.root_id, c.rel_path, c.resolution
                        );
                    }
                })?;
            }
            ConflictsCmd::Diff { conflict_id } => {
                let diff = diff_conflict(&conn, &conflict_id)?;
                print_output(cli.json, &diff, || {
                    if diff.too_large {
                        println!("Conflict {} too large for inline text diff (>10 MiB).", diff.id);
                    } else if diff.is_binary {
                        println!(
                            "Binary conflict {}: local={}B ({}) incoming={}B ({})",
                            diff.id, diff.local_size, diff.local_blake3, diff.incoming_size, diff.incoming_blake3
                        );
                    } else if let Some(u) = &diff.unified_diff {
                        println!("{u}");
                    }
                })?;
            }
            ConflictsCmd::MergePreview { conflict_id } => {
                let preview = preview_merge_conflict(&conn, &store, &conflict_id)?;
                print_output(cli.json, &preview, || {
                    if preview.is_binary {
                        println!("Binary conflict {} cannot be 3-way merged.", preview.id);
                    } else if preview.too_large {
                        println!("Conflict {} exceeds 10 MiB text merge limit.", preview.id);
                    } else {
                        println!(
                            "3-way merge preview for {} (base_found={}, conflicts={}):",
                            preview.rel_path, preview.base_found, preview.conflict_count
                        );
                        if let Some(txt) = &preview.merged_text {
                            print!("{txt}");
                        }
                    }
                })?;
            }
            ConflictsCmd::Resolve { conflict_id, keep } => {
                let rec = resolve_conflict(&conn, &store, &conflict_id, &keep)?;
                print_output(cli.json, &rec, || {
                    println!("Resolved conflict {} keeping {:?}", rec.id, rec.resolution);
                })?;
            }
        },
        Commands::Replica { action } => match action {
            ReplicaCmd::Configure(boxed) => {
                let ReplicaConfigureArgs {
                    backend,
                    path,
                    endpoint,
                    bucket,
                    region,
                    prefix,
                    path_style,
                    access_key_id,
                    secret_access_key,
                    session_token,
                    username,
                    password,
                    passphrase,
                } = *boxed;
                let pw = passphrase
                    .or_else(|| std::env::var("SSV_REPLICA_PASSPHRASE").ok())
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "passphrase required via --passphrase or SSV_REPLICA_PASSPHRASE"
                        )
                    })?;
                let norm = backend.trim().to_ascii_lowercase().replace('-', "_");
                let rcfg = if norm == "local" || norm == "local_dir" {
                    let target = path.ok_or_else(|| {
                        anyhow::anyhow!("--path <dir> is required for local replica backend")
                    })?;
                    configure_local_replica(&conn, &paths, &backend, &target, &pw)?
                } else if matches!(norm.as_str(), "s3" | "r2" | "webdav") {
                    #[cfg(feature = "s3-replica")]
                    {
                        use sync_safe_core::replica_remote::keyring_store::{
                            OsKeyringStore, RemoteCredentials,
                        };
                        use sync_safe_core::replica_remote::{
                            configure_remote_replica, RemoteConfigureRequest,
                        };
                        let ep = endpoint.as_deref().ok_or_else(|| {
                            anyhow::anyhow!("--endpoint <url> is required for {norm} backend")
                        })?;
                        let cli_creds = RemoteCredentials {
                            access_key_id,
                            secret_access_key,
                            session_token,
                            username,
                            password,
                        };
                        let creds = cli_creds.merged_with_fallback(&RemoteCredentials::from_env());
                        let secret_store = OsKeyringStore::for_store(&paths);
                        configure_remote_replica(
                            &conn,
                            &paths,
                            &RemoteConfigureRequest {
                                backend: &norm,
                                endpoint: ep,
                                bucket: bucket.as_deref(),
                                region: region.as_deref(),
                                prefix: prefix.as_deref(),
                                path_style,
                                passphrase: &pw,
                                credentials: &creds,
                            },
                            &secret_store,
                        )?
                    }
                    #[cfg(not(feature = "s3-replica"))]
                    {
                        let _ = (
                            endpoint,
                            bucket,
                            region,
                            prefix,
                            path_style,
                            access_key_id,
                            secret_access_key,
                            session_token,
                            username,
                            password,
                        );
                        bail!(
                            "remote replica backend '{backend}' requires building with --features s3-replica (default build is zero-network)"
                        );
                    }
                } else {
                    bail!("unsupported replica backend '{backend}': expected local|local-dir|s3|r2|webdav");
                };
                print_output(cli.json, &rcfg, || {
                    println!(
                        "Configured encrypted replica ({}) -> {} (XChaCha20-Poly1305 SSVE v1)",
                        rcfg.backend, rcfg.target_path
                    );
                    println!(
                        "RECOVERY KIT WARNING: SyncSafeVault has zero key escrow or password reset. Back up your passphrase and '{}' offline.",
                        paths.replica_key_file.display()
                    );
                })?;
            }
            ReplicaCmd::Status => {
                let st = get_replica_status(&conn, &paths)?;
                print_output(cli.json, &st, || {
                    if st.configured {
                        println!(
                            "Replica configured: backend={:?} target={:?} key_present={} remote_feature={} last_verify_ok={:?}",
                            st.backend, st.target_path, st.key_present, st.remote_feature_enabled, st.last_verify_ok
                        );
                    } else {
                        println!(
                            "Replica not configured (remote_feature={}).",
                            st.remote_feature_enabled
                        );
                    }
                })?;
            }
            ReplicaCmd::Push { passphrase } => {
                let rcfg = load_replica_config(&conn)?
                    .ok_or_else(|| anyhow::anyhow!("replica not configured"))?;
                let keys = resolve_replica_keys(&paths, &rcfg, passphrase.as_deref())?;
                let rep = if rcfg.backend == "local_dir" {
                    let backend = LocalDirBackend::new(&rcfg.target_path);
                    push_replica(&conn, &store, &backend, &keys)?
                } else {
                    #[cfg(feature = "s3-replica")]
                    {
                        let creds = sync_safe_core::replica_remote::resolve_remote_credentials(
                            &paths, &rcfg, None,
                        )?;
                        let backend =
                            sync_safe_core::replica_remote::open_remote_backend(&rcfg, &creds)?;
                        sync_safe_core::replica::push_replica_streaming(
                            &conn,
                            &store,
                            backend.as_ref(),
                            &keys,
                        )?
                    }
                    #[cfg(not(feature = "s3-replica"))]
                    {
                        bail!(
                            "remote replica backend '{}' requires building with --features s3-replica (default build is zero-network)",
                            rcfg.backend
                        );
                    }
                };
                print_output(cli.json, &rep, || {
                    println!(
                        "Replica push complete: uploaded={} skipped={} bytes={} snapshots={} files={}",
                        rep.chunks_uploaded,
                        rep.chunks_skipped,
                        rep.bytes_uploaded,
                        rep.snapshots_synced,
                        rep.files_synced
                    );
                })?;
            }
            ReplicaCmd::Pull {
                passphrase,
                restore_to,
            } => {
                let rcfg = load_replica_config(&conn)?
                    .ok_or_else(|| anyhow::anyhow!("replica not configured"))?;
                let keys = resolve_replica_keys(&paths, &rcfg, passphrase.as_deref())?;
                let rep = if rcfg.backend == "local_dir" {
                    let backend = LocalDirBackend::new(&rcfg.target_path);
                    pull_replica(&conn, &store, &backend, &keys, restore_to.as_deref())?
                } else {
                    #[cfg(feature = "s3-replica")]
                    {
                        let creds = sync_safe_core::replica_remote::resolve_remote_credentials(
                            &paths, &rcfg, None,
                        )?;
                        let backend =
                            sync_safe_core::replica_remote::open_remote_backend(&rcfg, &creds)?;
                        sync_safe_core::replica::pull_replica_streaming(
                            &conn,
                            &store,
                            backend.as_ref(),
                            &keys,
                            restore_to.as_deref(),
                        )?
                    }
                    #[cfg(not(feature = "s3-replica"))]
                    {
                        bail!(
                            "remote replica backend '{}' requires building with --features s3-replica (default build is zero-network)",
                            rcfg.backend
                        );
                    }
                };
                print_output(cli.json, &rep, || {
                    println!(
                        "Replica pull complete: downloaded={} verified={} snapshots={} files={} restored={}",
                        rep.chunks_downloaded,
                        rep.chunks_verified,
                        rep.snapshots_imported,
                        rep.files_imported,
                        rep.restored_files
                    );
                })?;
            }
            ReplicaCmd::Verify { passphrase } => {
                let rcfg = load_replica_config(&conn)?
                    .ok_or_else(|| anyhow::anyhow!("replica not configured"))?;
                let keys = resolve_replica_keys(&paths, &rcfg, passphrase.as_deref())?;
                let rep = if rcfg.backend == "local_dir" {
                    let backend = LocalDirBackend::new(&rcfg.target_path);
                    verify_replica(Some(&conn), &backend, &keys)?
                } else {
                    #[cfg(feature = "s3-replica")]
                    {
                        let creds = sync_safe_core::replica_remote::resolve_remote_credentials(
                            &paths, &rcfg, None,
                        )?;
                        let backend =
                            sync_safe_core::replica_remote::open_remote_backend(&rcfg, &creds)?;
                        sync_safe_core::replica::verify_replica_streaming(
                            Some(&conn),
                            backend.as_ref(),
                            &keys,
                        )?
                    }
                    #[cfg(not(feature = "s3-replica"))]
                    {
                        bail!(
                            "remote replica backend '{}' requires building with --features s3-replica (default build is zero-network)",
                            rcfg.backend
                        );
                    }
                };
                print_output(cli.json, &rep, || {
                    println!(
                        "Replica verify: ok={} manifest_ok={} checked={} ok_chunks={} corrupted={} missing={}",
                        rep.ok,
                        rep.manifest_ok,
                        rep.chunks_checked,
                        rep.chunks_ok,
                        rep.corrupted_chunks.len(),
                        rep.missing_chunks.len()
                    );
                    if let Some(err) = &rep.error {
                        println!("  ERROR: {err}");
                    }
                })?;
                if !rep.ok {
                    bail!(
                        "{}",
                        rep.error
                            .unwrap_or_else(|| "replica verification failed".into())
                    );
                }
            }
        },
        Commands::Recipe { action } => match action {
            RecipeCmd::List => {
                let recipes = list_recipes();
                print_output(cli.json, &recipes, || {
                    for r in &recipes {
                        println!(
                            "{:<12} [{}] {} — {}",
                            r.id, r.profile, r.name, r.description
                        );
                    }
                })?;
            }
            RecipeCmd::Detect => {
                let watched = list_watched_roots(&conn).unwrap_or_default();
                let detected = detect_recipes_with_watched(&watched);
                print_output(cli.json, &detected, || {
                    for d in &detected {
                        let status = if !d.enabled_root_ids.is_empty() {
                            "enabled"
                        } else if d.app_installed {
                            "installed"
                        } else {
                            "missing"
                        };
                        println!(
                            "{:<14} {:<10} found={} enabled={} {:?}",
                            d.recipe_id,
                            status,
                            d.detected_paths.len(),
                            d.enabled_root_ids.len(),
                            d.detected_paths
                        );
                    }
                })?;
            }
            RecipeCmd::Apply { recipe_id, path } => {
                let added = apply_recipe(
                    &conn,
                    &mut cfg,
                    &paths.config_file,
                    &recipe_id,
                    path.as_deref(),
                )?;
                print_output(cli.json, &added, || {
                    println!(
                        "Applied recipe '{}' -> watch {} ({}) at {}",
                        recipe_id, added.id, added.profile, added.path
                    );
                })?;
            }
        },
        Commands::Config { action } => match action {
            ConfigCmd::Quota { watch_id, bytes } => {
                let b = parse_size_bytes(&bytes)?;
                update_root_quota(&conn, &watch_id, b)?;
                print_output(
                    cli.json,
                    &serde_json::json!({ "root_id": watch_id, "quota_bytes": b }),
                    || println!("Updated quota for {watch_id} to {b} bytes"),
                )?;
            }
        },
        Commands::License { action } => match action {
            LicenseCmd::Activate { key_or_path } => {
                let st = activate_license(&mut cfg, &paths.config_file, &key_or_path)?;
                print_output(cli.json, &st, || {
                    println!("Activated license tier={} holder={:?}", st.tier, st.holder);
                })?;
            }
            LicenseCmd::Status => {
                let st = load_license_status(&cfg);
                print_output(cli.json, &st, || {
                    println!(
                        "License tier={} active={} read_restore_unlocked={}",
                        st.tier, st.active, st.read_restore_unlocked
                    );
                })?;
            }
        },
        Commands::ExportDiagnostics { include_paths, out } => {
            let bundle = if let Some(res) = try_daemon_rpc(
                &paths,
                "diagnostics.export",
                serde_json::json!({ "include_paths": include_paths }),
            ) {
                serde_json::from_value(res?)?
            } else {
                export_diagnostics_with_context(&conn, &cfg, &paths, 0, include_paths)?
            };
            let encoded = serde_json::to_string_pretty(&bundle)?;
            if let Some(p) = out {
                std::fs::write(&p, &encoded)?;
                print_output(
                    cli.json,
                    &serde_json::json!({
                        "ok": true,
                        "path": p.display().to_string(),
                        "bytes": encoded.len()
                    }),
                    || println!("Diagnostics bundle written to {}", p.display()),
                )?;
            } else {
                println!("{encoded}");
            }
        }
        Commands::RecoverStandalone { .. } => unreachable!("handled before store init"),
    }

    Ok(())
}
