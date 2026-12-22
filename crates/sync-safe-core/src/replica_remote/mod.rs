pub mod keyring_store;
pub mod s3;
pub mod sigv4;
pub mod webdav;

use crate::config::{hex_encode, now_ns, StorePaths};
use crate::error::{Result, SsvError};
use crate::ipc_types::ReplicaConfig;
use crate::replica::{
    derive_master_key_from_passphrase, save_replica_config, write_master_key_file,
    StreamingReplicaBackend, REPLICA_SALT_KEY,
};
use keyring_store::{
    load_remote_credentials, save_remote_credentials, OsKeyringStore, RemoteCredentials,
    SecretStore,
};
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::Connection;
use s3::S3Backend;
use std::time::Duration;
use webdav::WebDavBackend;

pub fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .build()
}

pub fn is_retryable_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..=599).contains(&status)
}

pub fn retry_delay(attempt: usize) -> Duration {
    match attempt {
        0 => Duration::from_millis(100),
        1 => Duration::from_millis(300),
        _ => Duration::from_millis(900),
    }
}

pub fn xml_local_name(raw: &[u8]) -> &str {
    let s = std::str::from_utf8(raw).unwrap_or("");
    s.rsplit(':').next().unwrap_or(s)
}

pub struct RemoteConfigureRequest<'a> {
    pub backend: &'a str,
    pub endpoint: &'a str,
    pub bucket: Option<&'a str>,
    pub region: Option<&'a str>,
    pub prefix: Option<&'a str>,
    pub path_style: bool,
    pub passphrase: &'a str,
    pub credentials: &'a RemoteCredentials,
}

/// Opens a configured remote `StreamingReplicaBackend` (`s3`, `r2`, or `webdav`)
/// using caller-provided credentials (never stored in SQLite or TOML).
pub fn open_remote_backend(
    cfg: &ReplicaConfig,
    creds: &RemoteCredentials,
) -> Result<Box<dyn StreamingReplicaBackend>> {
    let endpoint = cfg
        .endpoint
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SsvError::InvalidInput("missing remote replica endpoint URL".into()))?;
    match cfg.backend.as_str() {
        "s3" => {
            let bucket = cfg
                .bucket
                .as_deref()
                .ok_or_else(|| SsvError::InvalidInput("missing S3 bucket name".into()))?;
            Ok(Box::new(S3Backend::new(
                "s3",
                endpoint,
                bucket,
                cfg.region.as_deref(),
                cfg.prefix.as_deref(),
                cfg.path_style,
                creds,
            )?))
        }
        "r2" => {
            let bucket = cfg
                .bucket
                .as_deref()
                .ok_or_else(|| SsvError::InvalidInput("missing Cloudflare R2 bucket name".into()))?;
            Ok(Box::new(S3Backend::new(
                "r2",
                endpoint,
                bucket,
                cfg.region.as_deref().or(Some(sigv4::CLOUDFLARE_R2_DEFAULT_REGION)),
                cfg.prefix.as_deref(),
                cfg.path_style,
                creds,
            )?))
        }
        "webdav" => Ok(Box::new(WebDavBackend::new(
            endpoint,
            cfg.prefix.as_deref(),
            creds,
        )?)),
        other => Err(SsvError::InvalidInput(format!(
            "backend '{other}' is not a remote backend (expected s3|r2|webdav)"
        ))),
    }
}

/// Configures a BYO S3, Cloudflare R2, or WebDAV encrypted replica.
/// Stores ONLY non-secret endpoint/bucket/region/prefix and an opaque `credential_ref` in SQLite.
/// Stores secrets exclusively in `secret_store` (OS Keyring / `0600` fallback file).
pub fn configure_remote_replica(
    conn: &Connection,
    paths: &StorePaths,
    req: &RemoteConfigureRequest<'_>,
    secret_store: &dyn SecretStore,
) -> Result<ReplicaConfig> {
    let kind = req.backend.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "s3" | "r2" | "webdav") {
        return Err(SsvError::InvalidInput(format!(
            "unsupported remote backend '{}': expected s3|r2|webdav",
            req.backend
        )));
    }
    if req.passphrase.is_empty() {
        return Err(SsvError::InvalidInput(
            "replica passphrase cannot be empty".into(),
        ));
    }

    let credential_ref = format!("ssv-replica-{}-{}", kind, uuid::Uuid::new_v4().simple());
    let tmp_cfg = ReplicaConfig {
        backend: kind.clone(),
        target_path: format_target_label(&kind, req.endpoint, req.bucket, req.prefix),
        salt_hex: String::new(),
        configured_at: now_ns(),
        last_push_at: None,
        last_verify_at: None,
        last_verify_ok: None,
        endpoint: Some(req.endpoint.trim().to_string()),
        bucket: req.bucket.map(|s| s.trim().to_string()),
        region: Some(
            req.region
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(if kind == "r2" {
                    sigv4::CLOUDFLARE_R2_DEFAULT_REGION
                } else if kind == "s3" {
                    "us-east-1"
                } else {
                    ""
                })
                .to_string(),
        )
        .filter(|s| !s.is_empty()),
        prefix: req
            .prefix
            .map(|s| s.trim().trim_matches('/').to_string())
            .filter(|s| !s.is_empty()),
        path_style: req.path_style,
        credential_ref: Some(credential_ref.clone()),
    };

    let backend = open_remote_backend(&tmp_cfg, req.credentials)?;
    let salt: [u8; 32] = if backend.exists(REPLICA_SALT_KEY)? {
        let bytes = backend.get_object(REPLICA_SALT_KEY)?;
        if bytes.len() != 32 {
            return Err(SsvError::Corruption("remote replica.salt must be 32 bytes".into()));
        }
        let mut s = [0u8; 32];
        s.copy_from_slice(&bytes);
        s
    } else {
        let mut s = [0u8; 32];
        OsRng.fill_bytes(&mut s);
        backend.put_object(REPLICA_SALT_KEY, &s)?;
        s
    };

    if !req.credentials.is_empty() {
        save_remote_credentials(secret_store, &credential_ref, req.credentials)?;
    }

    let master_key = derive_master_key_from_passphrase(req.passphrase, &salt);
    write_master_key_file(paths, &master_key)?;

    let mut final_cfg = tmp_cfg;
    final_cfg.salt_hex = hex_encode(&salt);
    save_replica_config(conn, &final_cfg)?;
    Ok(final_cfg)
}

/// Resolves credentials for a configured remote replica from:
/// 1) explicit overrides / environment variables, then
/// 2) the OS Keyring / `0600` credential store keyed by `cfg.credential_ref`.
pub fn resolve_remote_credentials(
    paths: &StorePaths,
    cfg: &ReplicaConfig,
    override_creds: Option<&RemoteCredentials>,
) -> Result<RemoteCredentials> {
    let env_creds = RemoteCredentials::from_env();
    let explicit = match override_creds {
        Some(c) => c.merged_with_fallback(&env_creds),
        None => env_creds,
    };
    let stored = match cfg.credential_ref.as_deref() {
        Some(cref) => {
            let store = OsKeyringStore::for_store(paths);
            load_remote_credentials(&store, cref)?.unwrap_or_default()
        }
        None => RemoteCredentials::default(),
    };
    Ok(explicit.merged_with_fallback(&stored))
}

fn format_target_label(
    kind: &str,
    endpoint: &str,
    bucket: Option<&str>,
    prefix: Option<&str>,
) -> String {
    let pfx = prefix.unwrap_or("").trim().trim_matches('/');
    match (kind, bucket) {
        ("s3" | "r2", Some(b)) if !pfx.is_empty() => format!("{kind}://{b}/{pfx}"),
        ("s3" | "r2", Some(b)) => format!("{kind}://{b}"),
        _ if !pfx.is_empty() => format!("{}/{pfx}", endpoint.trim_end_matches('/')),
        _ => endpoint.trim().to_string(),
    }
}
