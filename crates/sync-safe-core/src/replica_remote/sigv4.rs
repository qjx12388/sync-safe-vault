use crate::config::hex_encode;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

pub const AWS4_ALGORITHM: &str = "AWS4-HMAC-SHA256";
pub const CLOUDFLARE_R2_DEFAULT_REGION: &str = "auto";
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

#[derive(Debug, Clone)]
pub struct SignedRequestHeaders {
    pub amz_date: String,
    pub payload_hash: String,
    pub authorization: String,
    pub security_token: Option<String>,
    pub canonical_request: String,
    pub string_to_sign: String,
    pub signature: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(msg);
    let out = mac.finalize().into_bytes();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

/// RFC 3986 percent-encoding used by AWS Signature Version 4.
/// Unreserved characters (`A-Z a-z 0-9 - _ . ~`) stay literal; everything else is `%XX` uppercase.
pub fn aws_urlencode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~')
            || (!encode_slash && b == b'/');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

pub fn canonical_uri(raw_path: &str) -> String {
    if raw_path.is_empty() {
        return "/".to_string();
    }
    let prefixed = if raw_path.starts_with('/') {
        raw_path.to_string()
    } else {
        format!("/{raw_path}")
    };
    aws_urlencode(&prefixed, false)
}

pub fn canonical_query_string(params: &[(String, String)]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let mut encoded: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (aws_urlencode(k, true), aws_urlencode(v, true)))
        .collect();
    encoded.sort();
    encoded
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Computes AWS Signature Version 4 headers for an HTTP request (S3, MinIO, B2 S3, Wasabi, Cloudflare R2).
#[allow(clippy::too_many_arguments)]
pub fn sign_request(
    method: &str,
    path: &str,
    query: &[(String, String)],
    host: &str,
    extra_headers: &[(String, String)],
    payload_hash: &str,
    access_key_id: &str,
    secret_access_key: &str,
    session_token: Option<&str>,
    region: &str,
    service: &str,
    timestamp: DateTime<Utc>,
) -> SignedRequestHeaders {
    let amz_date = timestamp.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = timestamp.format("%Y%m%d").to_string();

    let mut hdrs: Vec<(String, String)> = vec![
        ("host".to_string(), host.trim().to_string()),
        ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
        ("x-amz-date".to_string(), amz_date.clone()),
    ];
    let sec_tok = session_token.map(str::trim).filter(|s| !s.is_empty());
    if let Some(tok) = sec_tok {
        hdrs.push(("x-amz-security-token".to_string(), tok.to_string()));
    }
    for (k, v) in extra_headers {
        let lk = k.trim().to_ascii_lowercase();
        let tv = v.split_whitespace().collect::<Vec<_>>().join(" ");
        if lk != "host"
            && lk != "x-amz-date"
            && lk != "x-amz-content-sha256"
            && lk != "x-amz-security-token"
        {
            hdrs.push((lk, tv));
        }
    }
    hdrs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let canonical_headers = hdrs
        .iter()
        .map(|(k, v)| format!("{k}:{v}\n"))
        .collect::<String>();
    let signed_headers = hdrs
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let c_uri = canonical_uri(path);
    let c_query = canonical_query_string(query);
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        c_uri,
        c_query,
        canonical_headers,
        signed_headers,
        payload_hash
    );

    let credential_scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "{AWS4_ALGORITHM}\n{amz_date}\n{credential_scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_secret = format!("AWS4{secret_access_key}");
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_encode(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "{AWS4_ALGORITHM} Credential={access_key_id}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    SignedRequestHeaders {
        amz_date,
        payload_hash: payload_hash.to_string(),
        authorization,
        security_token: sec_tok.map(str::to_string),
        canonical_request,
        string_to_sign,
        signature,
    }
}
