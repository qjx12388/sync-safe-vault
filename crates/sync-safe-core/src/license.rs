use crate::config::SsvConfig;
use crate::error::{Result, SsvError};
use crate::ipc_types::LicenseStatus;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Key rotation epoch for the embedded Ed25519 verifying key.
/// Epoch 1 was the retired v0.1-v0.3 RFC 8032 test vector #1 key (rejected in v0.5+).
/// Epoch 2 is the dedicated v0.5 production public key (private key is never committed).
pub const EMBEDDED_KEY_EPOCH: u32 = 2;

/// Embedded official Ed25519 verifying (public) key for v0.5+ offline lifetime keys.
/// Verification happens 100% locally with zero activation server or phone-home.
/// Rotated away from the RFC 8032 test vector #1 used in v0.1-v0.3 prototypes.
pub const EMBEDDED_PUBLIC_KEY_BYTES: [u8; 32] = [
    0xf8, 0xc5, 0x7a, 0x40, 0x81, 0x38, 0xaa, 0xb7, 0x6e, 0xd1, 0x96, 0x8d, 0xaa, 0xc4, 0x6e, 0x2c,
    0x4b, 0xab, 0x99, 0x72, 0x3e, 0x89, 0x3f, 0xb2, 0x15, 0xd9, 0x6c, 0x23, 0xbe, 0x77, 0x3d, 0xe9,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicensePayload {
    pub license_id: String,
    pub holder: String,
    pub tier: String, // "personal_lifetime" | "team"
    pub issued_at: String,
    #[serde(default)]
    pub key_epoch: Option<u32>,
    #[serde(default)]
    pub edition: Option<String>,
}

pub fn free_status() -> LicenseStatus {
    LicenseStatus {
        active: false,
        tier: "free".to_string(),
        holder: None,
        license_id: None,
        issued_at: None,
        // Existing snapshot read & restore remain permanently unlocked regardless of license state.
        read_restore_unlocked: true,
        max_watched_roots: Some(1),
    }
}

/// Signs a license payload into `SSV1.<b64-payload>.<b64-sig>` using an Ed25519 signing key.
pub fn sign_license_token(payload: &LicensePayload, signing_key: &SigningKey) -> Result<String> {
    let json = serde_json::to_vec(payload)?;
    let sig: Signature = signing_key.sign(&json);
    Ok(format!(
        "SSV1.{}.{}",
        URL_SAFE_NO_PAD.encode(&json),
        URL_SAFE_NO_PAD.encode(sig.to_bytes())
    ))
}

/// Verifies an offline license key against the embedded Ed25519 public key.
pub fn verify_license_token(token: &str) -> Result<LicenseStatus> {
    let vk = VerifyingKey::from_bytes(&EMBEDDED_PUBLIC_KEY_BYTES)
        .map_err(|e| SsvError::InvalidLicense(e.to_string()))?;
    verify_license_token_with_key(token, &vk)
}

/// Verifies an offline license key against a caller-supplied Ed25519 verifying key
/// (used directly in unit/integration tests and custom enterprise deployments).
pub fn verify_license_token_with_key(token: &str, verifying_key: &VerifyingKey) -> Result<LicenseStatus> {
    let trimmed = token.trim();
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() != 3 || parts[0] != "SSV1" {
        return Err(SsvError::InvalidLicense(
            "expected format SSV1.<payload>.<signature>".into(),
        ));
    }
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| SsvError::InvalidLicense("invalid base64 payload".into()))?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| SsvError::InvalidLicense("invalid base64 signature".into()))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| SsvError::InvalidLicense("signature must be 64 bytes".into()))?;
    let sig = Signature::from_bytes(&sig_arr);

    verifying_key
        .verify(&payload_bytes, &sig)
        .map_err(|_| SsvError::InvalidLicense("Ed25519 signature verification failed".into()))?;

    let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| SsvError::InvalidLicense(format!("invalid payload JSON: {e}")))?;

    Ok(LicenseStatus {
        active: true,
        tier: payload.tier,
        holder: Some(payload.holder),
        license_id: Some(payload.license_id),
        issued_at: Some(payload.issued_at),
        read_restore_unlocked: true,
        max_watched_roots: None,
    })
}

pub fn load_license_status(cfg: &SsvConfig) -> LicenseStatus {
    match cfg.license_key.as_deref() {
        Some(key) if !key.trim().is_empty() => {
            verify_license_token(key).unwrap_or_else(|_| free_status())
        }
        _ => free_status(),
    }
}

pub fn activate_license(cfg: &mut SsvConfig, cfg_path: &Path, key_or_path: &str) -> Result<LicenseStatus> {
    let raw = if Path::new(key_or_path).is_file() {
        std::fs::read_to_string(key_or_path)?
    } else {
        key_or_path.to_string()
    };
    let status = verify_license_token(&raw)?;
    cfg.license_key = Some(raw.trim().to_string());
    cfg.save(cfg_path)?;
    Ok(status)
}
