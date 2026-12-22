use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SsvError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("SQLite error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("Serialization error: {0}")]
    SerdeJson(#[from] serde_json::Error),

    #[error("TOML decode error: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("TOML encode error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("Glob pattern error: {0}")]
    Glob(#[from] globset::Error),

    #[error("Watcher error: {0}")]
    Notify(#[from] notify::Error),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Corrupt chunk or store data: {0}")]
    Corruption(String),

    #[error("Missing chunk: {0}")]
    MissingChunk(String),

    #[error("Permission denied accessing {path}: {detail}")]
    PermissionDenied { path: PathBuf, detail: String },

    #[error("Emergency low disk space ({free_bytes} bytes free < {floor_bytes} bytes floor)")]
    LowDisk { free_bytes: u64, floor_bytes: u64 },

    #[error("License required: {0}")]
    LicenseRequired(String),

    #[error("Invalid license: {0}")]
    InvalidLicense(String),

    #[error("Database integrity check failed: {0}")]
    IntegrityCheckFailed(String),

    #[error("Job cancelled: {0}")]
    Cancelled(String),

    #[error("Remote replica error: {0}")]
    Remote(String),

    #[error("Optional feature required: {0}")]
    FeatureRequired(String),

    #[error("Unsupported schema version {found} (binary supports v1.x up to schema {max_supported}; refusing to modify database)")]
    UnsupportedSchemaVersion { found: i64, max_supported: i64 },
}

pub type Result<T> = std::result::Result<T, SsvError>;
