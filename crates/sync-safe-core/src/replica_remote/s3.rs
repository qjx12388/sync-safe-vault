use crate::config::now_ns;
use crate::db::{
    delete_multipart_checkpoint, load_multipart_checkpoint, save_multipart_checkpoint,
    MultipartUploadCheckpoint,
};
use crate::error::{Result, SsvError};
use crate::replica::{CompletedPart, ReplicaBackend, StreamingReplicaBackend};
use crate::replica_remote::keyring_store::RemoteCredentials;
use crate::replica_remote::sigv4::{
    aws_urlencode, canonical_query_string, sha256_hex, sign_request,
    CLOUDFLARE_R2_DEFAULT_REGION, UNSIGNED_PAYLOAD,
};
use crate::replica_remote::{build_agent, is_retryable_status, retry_delay, xml_local_name};
use chrono::Utc;
use quick_xml::events::Event;
use quick_xml::Reader;
use rusqlite::Connection;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use url::Url;

const MAX_RETRIES: usize = 3;
const STREAM_BUF_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct S3Backend {
    kind: &'static str, // "s3" or "r2"
    endpoint: Url,
    bucket: String,
    region: String,
    prefix: String,
    path_style: bool,
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
    agent: ureq::Agent,
    /// Optional test/telemetry hook counting multipart part PUT attempts.
    parts_uploaded_counter: std::sync::Arc<AtomicUsize>,
}

impl std::fmt::Debug for S3Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Backend")
            .field("kind", &self.kind)
            .field("endpoint", &self.endpoint.as_str())
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("prefix", &self.prefix)
            .field("path_style", &self.path_style)
            .field("access_key_id", &"[REDACTED]")
            .field("secret_access_key", &"[REDACTED]")
            .finish()
    }
}

impl S3Backend {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: &'static str,
        endpoint: &str,
        bucket: &str,
        region: Option<&str>,
        prefix: Option<&str>,
        path_style: bool,
        creds: &RemoteCredentials,
    ) -> Result<Self> {
        let parsed = Url::parse(endpoint.trim())
            .map_err(|e| SsvError::InvalidInput(format!("invalid S3/R2 endpoint URL: {e}")))?;
        if parsed.scheme() != "https" && parsed.scheme() != "http" {
            return Err(SsvError::InvalidInput(
                "S3/R2 endpoint must use https:// or http://".into(),
            ));
        }
        let bucket = bucket.trim().to_string();
        if bucket.is_empty() {
            return Err(SsvError::InvalidInput("S3/R2 bucket name is required".into()));
        }
        let access_key_id = creds
            .access_key_id
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                SsvError::InvalidInput("missing S3/R2 access key id (set env or keyring)".into())
            })?;
        let secret_access_key = creds
            .secret_access_key
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                SsvError::InvalidInput("missing S3/R2 secret access key (set env or keyring)".into())
            })?;
        let eff_region = region
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if kind == "r2" {
                CLOUDFLARE_R2_DEFAULT_REGION
            } else {
                "us-east-1"
            })
            .to_string();
        let norm_prefix = prefix
            .unwrap_or("")
            .trim()
            .trim_matches('/')
            .to_string();

        Ok(Self {
            kind,
            endpoint: parsed,
            bucket,
            region: eff_region,
            prefix: norm_prefix,
            path_style,
            access_key_id,
            secret_access_key,
            session_token: creds.session_token.clone().filter(|s| !s.is_empty()),
            agent: build_agent(),
            parts_uploaded_counter: std::sync::Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn multipart_parts_sent(&self) -> usize {
        self.parts_uploaded_counter.load(Ordering::SeqCst)
    }

    fn full_key(&self, key: &str) -> String {
        let k = key.trim_start_matches('/').replace('\\', "/");
        if self.prefix.is_empty() {
            k
        } else if k.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{k}", self.prefix)
        }
    }

    fn strip_prefix(&self, key: &str) -> String {
        if self.prefix.is_empty() {
            key.to_string()
        } else {
            let pfx = format!("{}/", self.prefix);
            key.strip_prefix(&pfx).unwrap_or(key).to_string()
        }
    }

    fn build_url_and_host(&self, object_key: Option<&str>, query: &[(String, String)]) -> (String, String, String) {
        let base_host = match (self.endpoint.host_str(), self.endpoint.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_string(),
            _ => String::new(),
        };
        let base_path = self.endpoint.path().trim_end_matches('/');

        let (host, raw_path) = if self.path_style {
            let p = match object_key {
                Some(k) if !k.is_empty() => format!("{base_path}/{}/{}", self.bucket, k),
                _ => format!("{base_path}/{}", self.bucket),
            };
            (base_host, p)
        } else {
            let vhost = format!("{}.{base_host}", self.bucket);
            let p = match object_key {
                Some(k) if !k.is_empty() => format!("{base_path}/{k}"),
                _ => {
                    if base_path.is_empty() {
                        "/".to_string()
                    } else {
                        base_path.to_string()
                    }
                }
            };
            (vhost, p)
        };

        let encoded_path = if raw_path.starts_with('/') {
            aws_urlencode(&raw_path, false)
        } else {
            format!("/{}", aws_urlencode(&raw_path, false))
        };
        let q = canonical_query_string(query);
        let url = if q.is_empty() {
            format!("{}://{host}{encoded_path}", self.endpoint.scheme())
        } else {
            format!("{}://{host}{encoded_path}?{q}", self.endpoint.scheme())
        };
        (url, host, raw_path)
    }

    fn make_signed_request(
        &self,
        method: &str,
        object_key: Option<&str>,
        query: &[(String, String)],
        payload_hash: &str,
        extra_headers: &[(String, String)],
    ) -> ureq::Request {
        let (url, host, raw_path) = self.build_url_and_host(object_key, query);
        let signed = sign_request(
            method,
            &raw_path,
            query,
            &host,
            extra_headers,
            payload_hash,
            &self.access_key_id,
            &self.secret_access_key,
            self.session_token.as_deref(),
            &self.region,
            "s3",
            Utc::now(),
        );
        let mut req = self
            .agent
            .request(method, &url)
            .set("Host", &host)
            .set("x-amz-date", &signed.amz_date)
            .set("x-amz-content-sha256", &signed.payload_hash)
            .set("Authorization", &signed.authorization);
        if let Some(ref tok) = signed.security_token {
            req = req.set("x-amz-security-token", tok);
        }
        for (k, v) in extra_headers {
            req = req.set(k, v);
        }
        req
    }

    fn map_http_error(op: &str, status: u16, body: &str) -> SsvError {
        let skew_hint = if body.contains("RequestTimeTooSkewed") {
            " (system clock skew detected; sync system NTP clock)"
        } else {
            ""
        };
        SsvError::Remote(format!(
            "S3/R2 {op} failed with HTTP {status}{skew_hint}: {}",
            truncate_body(body)
        ))
    }

    fn initiate_multipart(&self, full_key: &str) -> Result<String> {
        let query = vec![("uploads".to_string(), String::new())];
        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            let req = self.make_signed_request("POST", Some(full_key), &query, &sha256_hex(b""), &[]);
            match req.send_bytes(&[]) {
                Ok(resp) => {
                    let xml = resp
                        .into_string()
                        .map_err(|e| SsvError::Remote(format!("failed reading initiate XML: {e}")))?;
                    return parse_upload_id(&xml);
                }
                Err(ureq::Error::Status(status, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(Self::map_http_error("initiate multipart", status, &body));
                        continue;
                    }
                    return Err(Self::map_http_error("initiate multipart", status, &body));
                }
                Err(ureq::Error::Transport(t)) => {
                    if attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!("S3/R2 transport error: {t}")));
                        continue;
                    }
                    return Err(SsvError::Remote(format!("S3/R2 transport error: {t}")));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SsvError::Remote("initiate multipart failed".into())))
    }

    fn upload_part(
        &self,
        full_key: &str,
        upload_id: &str,
        part_number: u32,
        bytes: &[u8],
    ) -> Result<String> {
        let query = vec![
            ("partNumber".to_string(), part_number.to_string()),
            ("uploadId".to_string(), upload_id.to_string()),
        ];
        let payload_hash = sha256_hex(bytes);
        let extra = vec![("content-length".to_string(), bytes.len().to_string())];
        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            let req = self.make_signed_request("PUT", Some(full_key), &query, &payload_hash, &extra);
            match req.send_bytes(bytes) {
                Ok(resp) => {
                    self.parts_uploaded_counter.fetch_add(1, Ordering::SeqCst);
                    let etag = resp
                        .header("ETag")
                        .or_else(|| resp.header("etag"))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            SsvError::Remote(format!(
                                "S3/R2 upload_part {part_number} response missing ETag header"
                            ))
                        })?;
                    return Ok(etag);
                }
                Err(ureq::Error::Status(status, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(Self::map_http_error(
                            &format!("upload part {part_number}"),
                            status,
                            &body,
                        ));
                        continue;
                    }
                    return Err(Self::map_http_error(
                        &format!("upload part {part_number}"),
                        status,
                        &body,
                    ));
                }
                Err(ureq::Error::Transport(t)) => {
                    if attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!(
                            "S3/R2 upload part {part_number} transport error: {t}"
                        )));
                        continue;
                    }
                    return Err(SsvError::Remote(format!(
                        "S3/R2 upload part {part_number} transport error: {t}"
                    )));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SsvError::Remote("upload part failed".into())))
    }

    fn complete_multipart(
        &self,
        full_key: &str,
        upload_id: &str,
        parts: &[CompletedPart],
    ) -> Result<()> {
        let mut sorted = parts.to_vec();
        sorted.sort_by_key(|p| p.part_number);
        let mut body = String::from("<CompleteMultipartUpload>");
        for p in &sorted {
            let escaped_etag = p
                .etag
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            body.push_str(&format!(
                "<Part><PartNumber>{}</PartNumber><ETag>{escaped_etag}</ETag></Part>",
                p.part_number
            ));
        }
        body.push_str("</CompleteMultipartUpload>");
        let bytes = body.into_bytes();
        let query = vec![("uploadId".to_string(), upload_id.to_string())];
        let payload_hash = sha256_hex(&bytes);
        let extra = vec![
            ("content-type".to_string(), "application/xml".to_string()),
            ("content-length".to_string(), bytes.len().to_string()),
        ];

        let req = self.make_signed_request("POST", Some(full_key), &query, &payload_hash, &extra);
        match req.send_bytes(&bytes) {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(Self::map_http_error("complete multipart", status, &text))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("complete multipart transport error: {t}")))
            }
        }
    }
}

impl ReplicaBackend for S3Backend {
    fn backend_kind(&self) -> &'static str {
        self.kind
    }

    fn target_label(&self) -> String {
        if self.prefix.is_empty() {
            format!("{}://{}/{}", self.kind, self.bucket, "")
                .trim_end_matches('/')
                .to_string()
        } else {
            format!("{}://{}/{}", self.kind, self.bucket, self.prefix)
        }
    }

    fn put_object(&self, key: &str, data: &[u8]) -> Result<()> {
        let full_key = self.full_key(key);
        let payload_hash = sha256_hex(data);
        let extra = vec![
            ("content-length".to_string(), data.len().to_string()),
            ("content-type".to_string(), "application/octet-stream".to_string()),
        ];
        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            let req = self.make_signed_request("PUT", Some(&full_key), &[], &payload_hash, &extra);
            match req.send_bytes(data) {
                Ok(_) => return Ok(()),
                Err(ureq::Error::Status(status, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(Self::map_http_error("PUT", status, &body));
                        continue;
                    }
                    return Err(Self::map_http_error("PUT", status, &body));
                }
                Err(ureq::Error::Transport(t)) => {
                    if attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!("S3/R2 PUT transport error: {t}")));
                        continue;
                    }
                    return Err(SsvError::Remote(format!("S3/R2 PUT transport error: {t}")));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SsvError::Remote("S3/R2 PUT failed".into())))
    }

    fn get_object(&self, key: &str) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.get_stream(key, &mut buf)?;
        Ok(buf)
    }

    fn exists(&self, key: &str) -> Result<bool> {
        let full_key = self.full_key(key);
        let req = self.make_signed_request("HEAD", Some(&full_key), &[], &sha256_hex(b""), &[]);
        match req.call() {
            Ok(_) => Ok(true),
            Err(ureq::Error::Status(404, _)) => Ok(false),
            Err(ureq::Error::Status(status, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                Err(Self::map_http_error("HEAD", status, &body))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("S3/R2 HEAD transport error: {t}")))
            }
        }
    }

    fn list_objects(&self, prefix: &str) -> Result<Vec<String>> {
        let full_prefix = self.full_key(prefix);
        let mut out = Vec::new();
        let mut continuation: Option<String> = None;

        loop {
            let mut query = vec![("list-type".to_string(), "2".to_string())];
            if !full_prefix.is_empty() {
                query.push(("prefix".to_string(), full_prefix.clone()));
            }
            if let Some(ref tok) = continuation {
                query.push(("continuation-token".to_string(), tok.clone()));
            }
            let req = self.make_signed_request("GET", None, &query, &sha256_hex(b""), &[]);
            let xml = match req.call() {
                Ok(resp) => resp
                    .into_string()
                    .map_err(|e| SsvError::Remote(format!("failed reading ListObjectsV2 XML: {e}")))?,
                Err(ureq::Error::Status(status, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    return Err(Self::map_http_error("ListObjectsV2", status, &body));
                }
                Err(ureq::Error::Transport(t)) => {
                    return Err(SsvError::Remote(format!("ListObjectsV2 transport error: {t}")));
                }
            };

            let (keys, truncated, next_tok) = parse_list_v2_xml(&xml)?;
            for k in keys {
                out.push(self.strip_prefix(&k));
            }
            if truncated {
                if let Some(nt) = next_tok {
                    continuation = Some(nt);
                    continue;
                }
            }
            break;
        }
        out.sort();
        Ok(out)
    }

    fn delete_object(&self, key: &str) -> Result<()> {
        let full_key = self.full_key(key);
        let req = self.make_signed_request("DELETE", Some(&full_key), &[], &sha256_hex(b""), &[]);
        match req.call() {
            Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                Err(Self::map_http_error("DELETE", status, &body))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("S3/R2 DELETE transport error: {t}")))
            }
        }
    }
}

impl StreamingReplicaBackend for S3Backend {
    fn put_stream(&self, key: &str, reader: &mut dyn Read, total_bytes: u64) -> Result<()> {
        let full_key = self.full_key(key);
        let extra = vec![
            ("content-length".to_string(), total_bytes.to_string()),
            ("content-type".to_string(), "application/octet-stream".to_string()),
        ];
        let req = self.make_signed_request("PUT", Some(&full_key), &[], UNSIGNED_PAYLOAD, &extra);
        match req.send(reader) {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                Err(Self::map_http_error("streaming PUT", status, &body))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("S3/R2 streaming PUT transport error: {t}")))
            }
        }
    }

    fn get_stream(&self, key: &str, writer: &mut dyn Write) -> Result<u64> {
        let full_key = self.full_key(key);
        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            let req = self.make_signed_request("GET", Some(&full_key), &[], &sha256_hex(b""), &[]);
            match req.call() {
                Ok(resp) => {
                    let mut reader = resp.into_reader();
                    let mut buf = [0u8; STREAM_BUF_BYTES];
                    let mut total = 0u64;
                    loop {
                        let n = reader.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        writer.write_all(&buf[..n])?;
                        total = total.saturating_add(n as u64);
                    }
                    return Ok(total);
                }
                Err(ureq::Error::Status(404, _)) => {
                    return Err(SsvError::NotFound(format!("replica object '{key}'")));
                }
                Err(ureq::Error::Status(status, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(Self::map_http_error("GET", status, &body));
                        continue;
                    }
                    return Err(Self::map_http_error("GET", status, &body));
                }
                Err(ureq::Error::Transport(t)) => {
                    if attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!("S3/R2 GET transport error: {t}")));
                        continue;
                    }
                    return Err(SsvError::Remote(format!("S3/R2 GET transport error: {t}")));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SsvError::Remote("S3/R2 GET failed".into())))
    }

    fn put_multipart(
        &self,
        conn: Option<&Connection>,
        key: &str,
        file_path: &Path,
        total_bytes: u64,
        part_size: u64,
    ) -> Result<()> {
        let eff_part_size = part_size.max(5 * 1024 * 1024);
        if total_bytes <= eff_part_size {
            let mut f = BufReader::new(File::open(file_path)?);
            return self.put_stream(key, &mut f, total_bytes);
        }

        let full_key = self.full_key(key);
        let (_sz, content_hash_bytes) = crate::chunk_store::blake3_file(file_path)?;
        let content_hash_str = crate::config::hex_encode(&content_hash_bytes);

        let mut upload_id: Option<String> = None;
        let mut completed: HashMap<u32, CompletedPart> = HashMap::new();

        if let Some(c) = conn {
            if let Some(cp) = load_multipart_checkpoint(c, &full_key)? {
                if cp.content_hash_hex == content_hash_str
                    && cp.part_size == eff_part_size
                    && cp.total_bytes == total_bytes
                {
                    upload_id = Some(cp.upload_id);
                    if let Ok(parts) = serde_json::from_str::<Vec<CompletedPart>>(&cp.completed_parts_json) {
                        for p in parts {
                            completed.insert(p.part_number, p);
                        }
                    }
                }
            }
        }

        let active_upload_id = match upload_id {
            Some(id) => id,
            None => {
                let id = self.initiate_multipart(&full_key)?;
                if let Some(c) = conn {
                    save_multipart_checkpoint(
                        c,
                        &MultipartUploadCheckpoint {
                            object_key: full_key.clone(),
                            upload_id: id.clone(),
                            part_size: eff_part_size,
                            total_bytes,
                            completed_parts_json: "[]".to_string(),
                            content_hash_hex: content_hash_str.clone(),
                            updated_at: now_ns(),
                        },
                    )?;
                }
                id
            }
        };

        let mut file = File::open(file_path)?;
        let num_parts = total_bytes.div_ceil(eff_part_size) as u32;
        let mut part_buf = vec![0u8; eff_part_size as usize];

        for part_number in 1..=num_parts {
            if completed.contains_key(&part_number) {
                continue;
            }
            let offset = (part_number as u64 - 1) * eff_part_size;
            let expected_len = (total_bytes - offset).min(eff_part_size) as usize;
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut part_buf[..expected_len])?;

            let etag = self.upload_part(&full_key, &active_upload_id, part_number, &part_buf[..expected_len])?;
            completed.insert(
                part_number,
                CompletedPart {
                    part_number,
                    etag,
                    size_bytes: expected_len as u64,
                },
            );

            if let Some(c) = conn {
                let mut list: Vec<CompletedPart> = completed.values().cloned().collect();
                list.sort_by_key(|p| p.part_number);
                save_multipart_checkpoint(
                    c,
                    &MultipartUploadCheckpoint {
                        object_key: full_key.clone(),
                        upload_id: active_upload_id.clone(),
                        part_size: eff_part_size,
                        total_bytes,
                        completed_parts_json: serde_json::to_string(&list)?,
                        content_hash_hex: content_hash_str.clone(),
                        updated_at: now_ns(),
                    },
                )?;
            }
        }

        let all_parts: Vec<CompletedPart> = completed.into_values().collect();
        match self.complete_multipart(&full_key, &active_upload_id, &all_parts) {
            Ok(()) => {
                if let Some(c) = conn {
                    let _ = delete_multipart_checkpoint(c, &full_key);
                }
                Ok(())
            }
            Err(e) => {
                if let Some(c) = conn {
                    if e.to_string().contains("NoSuchUpload") {
                        let _ = delete_multipart_checkpoint(c, &full_key);
                    }
                }
                Err(e)
            }
        }
    }
}

fn parse_upload_id(xml: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_upload_id = false;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if xml_local_name(e.name().as_ref()) == "UploadId" {
                    in_upload_id = true;
                }
            }
            Ok(Event::End(e)) => {
                if xml_local_name(e.name().as_ref()) == "UploadId" {
                    in_upload_id = false;
                }
            }
            Ok(Event::Text(t)) if in_upload_id => {
                let s = String::from_utf8_lossy(t.as_ref()).trim().to_string();
                if !s.is_empty() {
                    return Ok(s);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(SsvError::Remote(format!("malformed S3 InitiateMultipartUpload XML: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Err(SsvError::Remote("S3 InitiateMultipartUpload XML missing <UploadId>".into()))
}

fn parse_list_v2_xml(xml: &str) -> Result<(Vec<String>, bool, Option<String>)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut keys = Vec::new();
    let mut truncated = false;
    let mut next_tok: Option<String> = None;
    let mut in_contents = false;
    let mut current_tag = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let name = xml_local_name(qn.as_ref()).to_string();
                if name == "Contents" {
                    in_contents = true;
                }
                current_tag = name;
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let name = xml_local_name(qn.as_ref());
                if name == "Contents" {
                    in_contents = false;
                }
                current_tag.clear();
            }
            Ok(Event::Text(t)) => {
                let val = String::from_utf8_lossy(t.as_ref()).trim().to_string();
                if in_contents && current_tag == "Key" && !val.is_empty() {
                    keys.push(val);
                } else if current_tag == "IsTruncated" {
                    truncated = val.eq_ignore_ascii_case("true");
                } else if current_tag == "NextContinuationToken" && !val.is_empty() {
                    next_tok = Some(val);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(SsvError::Remote(format!("malformed S3 ListObjectsV2 XML: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Ok((keys, truncated, next_tok))
}

fn truncate_body(s: &str) -> String {
    let clean = s.replace('\n', " ");
    if clean.len() > 240 {
        format!("{}...", &clean[..240])
    } else {
        clean
    }
}
