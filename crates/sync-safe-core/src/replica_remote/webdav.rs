use crate::error::{Result, SsvError};
use crate::replica::{ReplicaBackend, StreamingReplicaBackend};
use crate::replica_remote::keyring_store::RemoteCredentials;
use crate::replica_remote::{build_agent, is_retryable_status, retry_delay, xml_local_name};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::VecDeque;
use std::io::{Read, Write};
use url::Url;

const MAX_RETRIES: usize = 3;
const STREAM_BUF_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct WebDavBackend {
    base_url: Url,
    prefix: String,
    auth_header: Option<String>,
    agent: ureq::Agent,
}

impl std::fmt::Debug for WebDavBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDavBackend")
            .field("base_url", &self.base_url.as_str())
            .field("prefix", &self.prefix)
            .field("auth_header", &self.auth_header.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl WebDavBackend {
    pub fn new(endpoint: &str, prefix: Option<&str>, creds: &RemoteCredentials) -> Result<Self> {
        let mut parsed = Url::parse(endpoint.trim())
            .map_err(|e| SsvError::InvalidInput(format!("invalid WebDAV endpoint URL: {e}")))?;
        if parsed.scheme() != "https" && parsed.scheme() != "http" {
            return Err(SsvError::InvalidInput(
                "WebDAV endpoint must use https:// or http://".into(),
            ));
        }
        if !parsed.path().ends_with('/') {
            let p = format!("{}/", parsed.path());
            parsed.set_path(&p);
        }

        let auth_header = match (
            creds.username.as_deref().filter(|s| !s.is_empty()),
            creds.password.as_deref(),
        ) {
            (Some(u), Some(p)) => Some(format!("Basic {}", STANDARD.encode(format!("{u}:{p}")))),
            _ => None,
        };

        let norm_prefix = prefix.unwrap_or("").trim().trim_matches('/').to_string();
        Ok(Self {
            base_url: parsed,
            prefix: norm_prefix,
            auth_header,
            agent: build_agent(),
        })
    }

    fn full_rel(&self, key: &str) -> String {
        let k = key.trim_start_matches('/').replace('\\', "/");
        if self.prefix.is_empty() {
            k
        } else if k.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{k}", self.prefix)
        }
    }

    fn url_for_rel(&self, rel: &str, trailing_slash: bool) -> String {
        let base = self.base_url.as_str().trim_end_matches('/');
        let cleaned = rel.trim_matches('/');
        if cleaned.is_empty() {
            if trailing_slash {
                format!("{base}/")
            } else {
                base.to_string()
            }
        } else {
            let encoded = cleaned
                .split('/')
                .map(|seg| crate::replica_remote::sigv4::aws_urlencode(seg, true))
                .collect::<Vec<_>>()
                .join("/");
            if trailing_slash {
                format!("{base}/{encoded}/")
            } else {
                format!("{base}/{encoded}")
            }
        }
    }

    fn req(&self, method: &str, url: &str) -> ureq::Request {
        let r = self.agent.request(method, url);
        match &self.auth_header {
            Some(h) => r.set("Authorization", h),
            None => r,
        }
    }

    fn ensure_parent_dirs(&self, rel: &str) -> Result<()> {
        let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 1 {
            if !self.prefix.is_empty() {
                self.mkcol(&self.prefix)?;
            }
            return Ok(());
        }
        let mut accum = String::new();
        for seg in &parts[..parts.len() - 1] {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(seg);
            self.mkcol(&accum)?;
        }
        Ok(())
    }

    fn mkcol(&self, rel_dir: &str) -> Result<()> {
        let url = self.url_for_rel(rel_dir, true);
        match self.req("MKCOL", &url).call() {
            Ok(_)
            | Err(ureq::Error::Status(405, _)) // already exists
            | Err(ureq::Error::Status(301, _))
            | Err(ureq::Error::Status(200, _)) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                Err(SsvError::Remote(format!(
                    "WebDAV MKCOL failed with HTTP {status}: {body}"
                )))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("WebDAV MKCOL transport error: {t}")))
            }
        }
    }

    fn propfind_dir(&self, rel_dir: &str) -> Result<Vec<(String, bool)>> {
        let url = self.url_for_rel(rel_dir, true);
        let body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#;
        let resp = match self
            .req("PROPFIND", &url)
            .set("Depth", "1")
            .set("Content-Type", "application/xml; charset=utf-8")
            .send_string(body)
        {
            Ok(r) => r,
            Err(ureq::Error::Status(404, _)) => return Ok(Vec::new()),
            Err(ureq::Error::Status(status, r)) => {
                let text = r.into_string().unwrap_or_default();
                return Err(SsvError::Remote(format!(
                    "WebDAV PROPFIND failed with HTTP {status}: {text}"
                )));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(SsvError::Remote(format!("WebDAV PROPFIND transport error: {t}")));
            }
        };
        let xml = resp
            .into_string()
            .map_err(|e| SsvError::Remote(format!("failed reading PROPFIND XML: {e}")))?;
        parse_propfind_xml(&xml)
    }

    fn href_to_logical_key(&self, href: &str) -> Option<String> {
        let decoded_path = if let Ok(u) = Url::parse(href) {
            u.path().to_string()
        } else {
            href.to_string()
        };
        let base_path = self.base_url.path().trim_end_matches('/');
        let rel = decoded_path
            .strip_prefix(base_path)
            .unwrap_or(&decoded_path)
            .trim_matches('/');
        if rel.is_empty() {
            return None;
        }
        let decoded = crate::trash::percent_decode_utf8(rel).unwrap_or_else(|_| rel.to_string());
        if self.prefix.is_empty() {
            Some(decoded)
        } else {
            let pfx = format!("{}/", self.prefix);
            decoded.strip_prefix(&pfx).map(str::to_string)
        }
    }
}

impl ReplicaBackend for WebDavBackend {
    fn backend_kind(&self) -> &'static str {
        "webdav"
    }

    fn target_label(&self) -> String {
        if self.prefix.is_empty() {
            self.base_url.to_string()
        } else {
            format!("{}{}", self.base_url, self.prefix)
        }
    }

    fn put_object(&self, key: &str, data: &[u8]) -> Result<()> {
        let mut cursor = std::io::Cursor::new(data);
        self.put_stream(key, &mut cursor, data.len() as u64)
    }

    fn get_object(&self, key: &str) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.get_stream(key, &mut buf)?;
        Ok(buf)
    }

    fn exists(&self, key: &str) -> Result<bool> {
        let rel = self.full_rel(key);
        let url = self.url_for_rel(&rel, false);
        match self.req("HEAD", &url).call() {
            Ok(_) => Ok(true),
            Err(ureq::Error::Status(404, _)) => Ok(false),
            Err(ureq::Error::Status(status, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(SsvError::Remote(format!(
                    "WebDAV HEAD failed with HTTP {status}: {text}"
                )))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("WebDAV HEAD transport error: {t}")))
            }
        }
    }

    fn list_objects(&self, prefix: &str) -> Result<Vec<String>> {
        let norm_filter = prefix.trim_start_matches('/').replace('\\', "/");
        let start_dir = self.full_rel("");
        let mut queue = VecDeque::new();
        queue.push_back(start_dir);
        let mut visited_dirs = std::collections::HashSet::new();
        let mut files = Vec::new();

        while let Some(dir) = queue.pop_front() {
            let norm_dir = dir.trim_matches('/').to_string();
            if !visited_dirs.insert(norm_dir.clone()) {
                continue;
            }
            for (href, is_collection) in self.propfind_dir(&norm_dir)? {
                let base_path = self.base_url.path().trim_end_matches('/');
                let raw_path = if let Ok(u) = Url::parse(&href) {
                    u.path().to_string()
                } else {
                    href.clone()
                };
                let full_rel = raw_path
                    .strip_prefix(base_path)
                    .unwrap_or(&raw_path)
                    .trim_matches('/');
                let decoded_full =
                    crate::trash::percent_decode_utf8(full_rel).unwrap_or_else(|_| full_rel.to_string());
                if decoded_full == norm_dir || decoded_full.is_empty() {
                    continue;
                }
                if is_collection {
                    queue.push_back(decoded_full);
                } else if let Some(logical) = self.href_to_logical_key(&href) {
                    if norm_filter.is_empty() || logical.starts_with(&norm_filter) {
                        files.push(logical);
                    }
                }
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }

    fn delete_object(&self, key: &str) -> Result<()> {
        let rel = self.full_rel(key);
        let url = self.url_for_rel(&rel, false);
        match self.req("DELETE", &url).call() {
            Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(SsvError::Remote(format!(
                    "WebDAV DELETE failed with HTTP {status}: {text}"
                )))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("WebDAV DELETE transport error: {t}")))
            }
        }
    }
}

impl StreamingReplicaBackend for WebDavBackend {
    fn put_stream(&self, key: &str, reader: &mut dyn Read, total_bytes: u64) -> Result<()> {
        let rel = self.full_rel(key);
        self.ensure_parent_dirs(&rel)?;
        let url = self.url_for_rel(&rel, false);
        match self
            .req("PUT", &url)
            .set("Content-Length", &total_bytes.to_string())
            .set("Content-Type", "application/octet-stream")
            .send(reader)
        {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(status, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(SsvError::Remote(format!(
                    "WebDAV PUT failed with HTTP {status}: {text}"
                )))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SsvError::Remote(format!("WebDAV PUT transport error: {t}")))
            }
        }
    }

    fn get_stream(&self, key: &str, writer: &mut dyn Write) -> Result<u64> {
        let rel = self.full_rel(key);
        let url = self.url_for_rel(&rel, false);
        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            match self.req("GET", &url).call() {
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
                    let text = resp.into_string().unwrap_or_default();
                    if is_retryable_status(status) && attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!(
                            "WebDAV GET failed with HTTP {status}: {text}"
                        )));
                        continue;
                    }
                    return Err(SsvError::Remote(format!(
                        "WebDAV GET failed with HTTP {status}: {text}"
                    )));
                }
                Err(ureq::Error::Transport(t)) => {
                    if attempt + 1 < MAX_RETRIES {
                        std::thread::sleep(retry_delay(attempt));
                        last_err = Some(SsvError::Remote(format!("WebDAV GET transport error: {t}")));
                        continue;
                    }
                    return Err(SsvError::Remote(format!("WebDAV GET transport error: {t}")));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SsvError::Remote("WebDAV GET failed".into())))
    }
}

fn parse_propfind_xml(xml: &str) -> Result<Vec<(String, bool)>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut items = Vec::new();
    let mut in_response = false;
    let mut in_href = false;
    let mut in_resourcetype = false;
    let mut cur_href = String::new();
    let mut cur_is_col = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let name = xml_local_name(qn.as_ref());
                match name {
                    "response" => {
                        in_response = true;
                        cur_href.clear();
                        cur_is_col = false;
                    }
                    "href" if in_response => in_href = true,
                    "resourcetype" if in_response => in_resourcetype = true,
                    "collection" if in_resourcetype => cur_is_col = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let qn = e.name();
                let name = xml_local_name(qn.as_ref());
                if name == "collection" && in_resourcetype {
                    cur_is_col = true;
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let name = xml_local_name(qn.as_ref());
                match name {
                    "href" => in_href = false,
                    "resourcetype" => in_resourcetype = false,
                    "response" => {
                        if in_response && !cur_href.is_empty() {
                            items.push((cur_href.clone(), cur_is_col));
                        }
                        in_response = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_href => {
                cur_href.push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(SsvError::Remote(format!("malformed WebDAV PROPFIND XML: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Ok(items)
}
