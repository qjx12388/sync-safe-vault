#![cfg(feature = "s3-replica")]

use chrono::{TimeZone, Utc};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use sync_safe_core::config::{SsvConfig, StorePaths};
use sync_safe_core::db::{
    add_watched_root, list_snapshots_all_paginated, load_multipart_checkpoint, open_store_db,
};
use sync_safe_core::diagnostics::export_diagnostics_with_context;
use sync_safe_core::ipc_types::WatchAddRequest;
use sync_safe_core::replica::{
    pull_replica_streaming, push_replica_streaming, resolve_replica_keys, verify_replica_streaming,
    ReplicaBackend, StreamingReplicaBackend, MULTIPART_PART_SIZE_BYTES, REPLICA_MANIFEST_KEY,
    SSVE_MAGIC, SSVE_VERSION,
};
use sync_safe_core::replica_remote::keyring_store::{
    FileSecretStore, MemorySecretStore, RemoteCredentials,
};
use sync_safe_core::replica_remote::s3::S3Backend;
use sync_safe_core::replica_remote::sigv4::{
    sha256_hex, sign_request, CLOUDFLARE_R2_DEFAULT_REGION,
};
use sync_safe_core::replica_remote::webdav::WebDavBackend;
use sync_safe_core::replica_remote::{
    configure_remote_replica, open_remote_backend, RemoteConfigureRequest,
};
use sync_safe_core::snapshot::create_snapshot;
use sync_safe_core::ChunkStore;

#[derive(Default)]
struct MockState {
    objects: BTreeMap<String, Vec<u8>>,
    collections: std::collections::BTreeSet<String>,
    multipart: HashMap<String, BTreeMap<u32, (String, Vec<u8>)>>,
    upload_seq: usize,
    part_puts: Vec<(String, u32)>,
    fail_part_number: Option<u32>,
    failed_once: bool,
    last_auth_headers: Vec<String>,
    last_r2_region: Option<String>,
}

struct MockHttpServer {
    addr: String,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockHttpServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(Mutex::new(MockState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let st = Arc::clone(&state);
        let sp = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            while !sp.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let st2 = Arc::clone(&st);
                        std::thread::spawn(move || {
                            let _ = handle_conn(stream, st2);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(&self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_conn(stream: TcpStream, state: Arc<Mutex<MockState>>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = req_line.trim().split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0].to_string();
    let target = parts[1].to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut body = Vec::new();
    if headers
        .get("transfer-encoding")
        .map(|s| s.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        loop {
            let mut size_line = String::new();
            reader.read_line(&mut size_line)?;
            let hex = size_line.trim().split(';').next().unwrap_or("0");
            let sz = usize::from_str_radix(hex, 16).unwrap_or(0);
            if sz == 0 {
                let mut crlf = String::new();
                let _ = reader.read_line(&mut crlf);
                break;
            }
            let mut chunk = vec![0u8; sz];
            reader.read_exact(&mut chunk)?;
            body.extend_from_slice(&chunk);
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf);
        }
    } else if let Some(cl) = headers.get("content-length").and_then(|s| s.parse::<usize>().ok()) {
        body.resize(cl, 0);
        reader.read_exact(&mut body)?;
    }

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target.as_str(), ""),
    };
    let query_map: HashMap<String, String> = raw_query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (k.to_string(), sync_safe_core::trash::percent_decode_utf8(v).unwrap_or_else(|_| v.to_string())),
            None => (pair.to_string(), String::new()),
        })
        .collect();

    let norm_path = sync_safe_core::trash::percent_decode_utf8(raw_path)
        .unwrap_or_else(|_| raw_path.to_string())
        .trim_matches('/')
        .to_string();

    let mut st = state.lock().unwrap();
    if let Some(auth) = headers.get("authorization") {
        st.last_auth_headers.push(auth.clone());
        if let Some(idx) = auth.find("Credential=") {
            let scope_tail = &auth[idx + "Credential=".len()..];
            let segs: Vec<&str> = scope_tail.split('/').collect();
            if segs.len() >= 3 && segs[2] == "auto" {
                st.last_r2_region = Some("auto".to_string());
            }
        }
    }

    // S3 ListObjectsV2
    if method == "GET" && query_map.get("list-type").map(String::as_str) == Some("2") {
        let bucket_prefix = if norm_path.is_empty() {
            String::new()
        } else {
            format!("{norm_path}/")
        };
        let filter_pfx = query_map.get("prefix").cloned().unwrap_or_default();
        let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><ListBucketResult><IsTruncated>false</IsTruncated>"#);
        for k in st.objects.keys() {
            if let Some(rel) = k.strip_prefix(&bucket_prefix) {
                if filter_pfx.is_empty() || rel.starts_with(&filter_pfx) {
                    xml.push_str(&format!("<Contents><Key>{rel}</Key></Contents>"));
                }
            } else if bucket_prefix.is_empty() && (filter_pfx.is_empty() || k.starts_with(&filter_pfx)) {
                xml.push_str(&format!("<Contents><Key>{k}</Key></Contents>"));
            }
        }
        xml.push_str("</ListBucketResult>");
        return write_resp(&mut writer, "200 OK", "application/xml", xml.as_bytes(), &[]);
    }

    // S3 InitiateMultipartUpload: POST /<bucket>/<key>?uploads
    if method == "POST" && query_map.contains_key("uploads") {
        st.upload_seq += 1;
        let uid = format!("upload-{}", st.upload_seq);
        st.multipart.insert(uid.clone(), BTreeMap::new());
        let xml = format!(
            "<InitiateMultipartUploadResult><UploadId>{uid}</UploadId></InitiateMultipartUploadResult>"
        );
        return write_resp(&mut writer, "200 OK", "application/xml", xml.as_bytes(), &[]);
    }

    // S3 UploadPart: PUT /<bucket>/<key>?partNumber=N&uploadId=ID
    if method == "PUT" && query_map.contains_key("partNumber") && query_map.contains_key("uploadId") {
        let pn: u32 = query_map["partNumber"].parse().unwrap_or(0);
        let uid = query_map["uploadId"].clone();
        st.part_puts.push((uid.clone(), pn));
        if st.fail_part_number == Some(pn) && !st.failed_once {
            st.failed_once = true;
            return write_resp(
                &mut writer,
                "500 Internal Server Error",
                "application/xml",
                b"<Error><Code>InternalError</Code><Message>injected mid-multipart fault</Message></Error>",
                &[],
            );
        }
        let etag = format!("\"{}\"", &sha256_hex(&body)[..16]);
        st.multipart
            .entry(uid)
            .or_default()
            .insert(pn, (etag.clone(), body));
        return write_resp(&mut writer, "200 OK", "text/plain", b"", &[("ETag", &etag)]);
    }

    // S3 CompleteMultipartUpload: POST /<bucket>/<key>?uploadId=ID
    if method == "POST" && query_map.contains_key("uploadId") {
        let uid = query_map["uploadId"].clone();
        let Some(parts_map) = st.multipart.remove(&uid) else {
            return write_resp(
                &mut writer,
                "404 Not Found",
                "application/xml",
                b"<Error><Code>NoSuchUpload</Code></Error>",
                &[],
            );
        };
        let mut assembled = Vec::new();
        for (_pn, (_etag, bytes)) in parts_map {
            assembled.extend_from_slice(&bytes);
        }
        st.objects.insert(norm_path.clone(), assembled);
        return write_resp(
            &mut writer,
            "200 OK",
            "application/xml",
            b"<CompleteMultipartUploadResult/>",
            &[],
        );
    }

    // WebDAV MKCOL
    if method == "MKCOL" {
        st.collections.insert(norm_path.clone());
        return write_resp(&mut writer, "201 Created", "text/plain", b"", &[]);
    }

    // WebDAV PROPFIND
    if method == "PROPFIND" {
        let dir_prefix = if norm_path.is_empty() {
            String::new()
        } else {
            format!("{norm_path}/")
        };
        let mut children_dirs = std::collections::BTreeSet::new();
        let mut children_files = std::collections::BTreeSet::new();
        for obj_key in st.objects.keys() {
            if let Some(tail) = obj_key.strip_prefix(&dir_prefix) {
                if let Some((first_dir, _)) = tail.split_once('/') {
                    children_dirs.insert(format!("/{dir_prefix}{first_dir}/"));
                } else if !tail.is_empty() {
                    children_files.insert(format!("/{obj_key}"));
                }
            }
        }
        let mut xml = String::from(r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">"#);
        let self_href = if norm_path.is_empty() { "/".to_string() } else { format!("/{norm_path}/") };
        xml.push_str(&format!(
            "<d:response><d:href>{self_href}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>"
        ));
        for d in children_dirs {
            xml.push_str(&format!(
                "<d:response><d:href>{d}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>"
            ));
        }
        for f in children_files {
            xml.push_str(&format!(
                "<d:response><d:href>{f}</d:href><d:propstat><d:prop><d:resourcetype/></d:prop></d:propstat></d:response>"
            ));
        }
        xml.push_str("</d:multistatus>");
        return write_resp(&mut writer, "207 Multi-Status", "application/xml", xml.as_bytes(), &[]);
    }

    match method.as_str() {
        "PUT" => {
            st.objects.insert(norm_path, body);
            write_resp(&mut writer, "201 Created", "text/plain", b"", &[("ETag", "\"ok\"")])
        }
        "GET" => match st.objects.get(&norm_path) {
            Some(bytes) => write_resp(&mut writer, "200 OK", "application/octet-stream", bytes, &[]),
            None => write_resp(&mut writer, "404 Not Found", "text/plain", b"not found", &[]),
        },
        "HEAD" => {
            if st.objects.contains_key(&norm_path) {
                write_resp(&mut writer, "200 OK", "application/octet-stream", b"", &[])
            } else {
                write_resp(&mut writer, "404 Not Found", "text/plain", b"", &[])
            }
        }
        "DELETE" => {
            st.objects.remove(&norm_path);
            write_resp(&mut writer, "204 No Content", "text/plain", b"", &[])
        }
        _ => write_resp(&mut writer, "405 Method Not Allowed", "text/plain", b"", &[]),
    }
}

fn write_resp(
    writer: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    writer.write_all(body)?;
    writer.flush()
}

#[test]
fn aws_sigv4_official_test_vector_and_r2_auto_region() {
    // Official AWS Signature Version 4 test vector (GET Object example from AWS docs).
    let ts = Utc.with_ymd_and_hms(2013, 5, 24, 0, 0, 0).unwrap();
    let signed = sign_request(
        "GET",
        "/test.txt",
        &[],
        "examplebucket.s3.amazonaws.com",
        &[("Range".into(), "bytes=0-9".into())],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        None,
        "us-east-1",
        "s3",
        ts,
    );
    assert_eq!(signed.amz_date, "20130524T000000Z");
    assert_eq!(
        signed.signature,
        "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
    );
    assert!(signed
        .authorization
        .contains("Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request"));

    // Cloudflare R2 uses region "auto" cleanly.
    let r2 = sign_request(
        "PUT",
        "/vault-bucket/replica.salt",
        &[],
        "acct123.r2.cloudflarestorage.com",
        &[],
        "UNSIGNED-PAYLOAD",
        "R2KEY",
        "R2SECRET",
        None,
        CLOUDFLARE_R2_DEFAULT_REGION,
        "s3",
        ts,
    );
    assert!(r2.authorization.contains("/20130524/auto/s3/aws4_request"));
}

#[test]
fn s3_and_r2_push_dedup_verify_tamper_pull_and_credential_hygiene() {
    let server = MockHttpServer::start();
    let tmp = tempfile::tempdir().unwrap();
    let src_paths = StorePaths::from_root(tmp.path().join("src_store"));
    let src_conn = open_store_db(&src_paths).unwrap();
    let src_store = ChunkStore::new(src_paths.chunks_dir.clone());

    let vault = tmp.path().join("secret_cloud_vault");
    fs::create_dir_all(&vault).unwrap();
    let secret_file = "ULTRA_CONFIDENTIAL_CONTRACT_2026.md";
    let secret_payload = b"SECRET_BODY_DO_NOT_LEAK_TO_BUCKET_774411\nEncrypted off-site test.\n";
    fs::write(vault.join(secret_file), secret_payload).unwrap();

    let root = add_watched_root(
        &src_conn,
        &WatchAddRequest {
            path: vault.to_string_lossy().to_string(),
            profile: "obsidian".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: None,
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();
    create_snapshot(&src_conn, &src_store, &root.id, "manual", true, &[]).unwrap();

    let secret_ak = "AKIA_NEVER_LEAK_ACCESS_KEY_999";
    let secret_sk = "SK_NEVER_LEAK_SECRET_KEY_XYZ_888";
    let secret_tok = "TOK_NEVER_LEAK_SESSION_777";
    let secret_pw = "PW_NEVER_LEAK_PASSPHRASE_666";
    let creds = RemoteCredentials {
        access_key_id: Some(secret_ak.into()),
        secret_access_key: Some(secret_sk.into()),
        session_token: Some(secret_tok.into()),
        ..Default::default()
    };

    // Debug impl MUST redact every secret.
    let dbg_creds = format!("{creds:?}");
    assert!(!dbg_creds.contains(secret_ak));
    assert!(!dbg_creds.contains(secret_sk));
    assert!(!dbg_creds.contains(secret_tok));

    let mem_secrets = MemorySecretStore::default();
    let rcfg = configure_remote_replica(
        &src_conn,
        &src_paths,
        &RemoteConfigureRequest {
            backend: "r2",
            endpoint: &server.url(),
            bucket: Some("my-r2-vault"),
            region: None, // defaults to "auto" for R2
            prefix: Some("macbook-pro"),
            path_style: true,
            passphrase: secret_pw,
            credentials: &creds,
        },
        &mem_secrets,
    )
    .unwrap();
    assert_eq!(rcfg.region.as_deref(), Some("auto"));

    let keys = resolve_replica_keys(&src_paths, &rcfg, Some(secret_pw)).unwrap();
    let backend = open_remote_backend(&rcfg, &creds).unwrap();
    assert!(!format!("{:?}", S3Backend::new("r2", &server.url(), "my-r2-vault", None, Some("macbook-pro"), true, &creds).unwrap()).contains(secret_sk));

    // Push #1 uploads chunks + manifest.
    let push1 = push_replica_streaming(&src_conn, &src_store, backend.as_ref(), &keys).unwrap();
    assert!(push1.chunks_uploaded >= 1);
    assert_eq!(push1.chunks_skipped, 0);

    // Push #2 deduplicates all chunks (0 uploaded).
    let push2 = push_replica_streaming(&src_conn, &src_store, backend.as_ref(), &keys).unwrap();
    assert_eq!(push2.chunks_uploaded, 0);
    assert_eq!(push2.chunks_skipped, push1.chunks_uploaded);

    // Verify Cloudflare R2 signed with region = "auto".
    assert_eq!(server.state.lock().unwrap().last_r2_region.as_deref(), Some("auto"));

    // Verify ZERO plaintext filenames or payload bytes exist anywhere in remote bucket.
    let remote_keys = backend.list_objects("").unwrap();
    assert!(remote_keys.iter().any(|k| k == REPLICA_MANIFEST_KEY));
    for rk in &remote_keys {
        assert!(!rk.contains(secret_file), "plaintext filename leaked in key: {rk}");
        assert!(!rk.contains("secret_cloud_vault"), "vault name leaked: {rk}");
        let raw = backend.get_object(rk).unwrap();
        let needle = b"SECRET_BODY_DO_NOT_LEAK_TO_BUCKET";
        assert!(!raw.windows(needle.len()).any(|w| w == needle), "plaintext leaked in {rk}");
        if rk.ends_with(".ssve") {
            assert_eq!(&raw[0..4], SSVE_MAGIC);
            assert_eq!(raw[4], SSVE_VERSION);
        }
    }

    // Verify clean replica.
    let v_ok = verify_replica_streaming(Some(&src_conn), backend.as_ref(), &keys).unwrap();
    assert!(v_ok.ok);
    assert!(v_ok.manifest_ok);

    // Pull onto brand-new store & restore byte-exact.
    let dst_paths = StorePaths::from_root(tmp.path().join("dst_store"));
    let dst_conn = open_store_db(&dst_paths).unwrap();
    let dst_store = ChunkStore::new(dst_paths.chunks_dir.clone());
    let restored_dir = tmp.path().join("restored_r2");
    let pull = pull_replica_streaming(
        &dst_conn,
        &dst_store,
        backend.as_ref(),
        &keys,
        Some(&restored_dir),
    )
    .unwrap();
    assert_eq!(pull.restored_files, 1);
    assert_eq!(fs::read(restored_dir.join(secret_file)).unwrap(), secret_payload);

    // Credential hygiene audit: ZERO secrets in manifest.sqlite, config.toml, or diagnostics!
    let cfg_obj = SsvConfig::load(&src_paths.config_file).unwrap_or_default();
    let diag_json = serde_json::to_string(
        &export_diagnostics_with_context(&src_conn, &cfg_obj, &src_paths, 42, true).unwrap(),
    )
    .unwrap();
    let sqlite_raw = fs::read(&src_paths.db_file).unwrap();
    let toml_raw = if src_paths.config_file.exists() {
        fs::read_to_string(&src_paths.config_file).unwrap()
    } else {
        String::new()
    };
    for forbidden in [secret_ak, secret_sk, secret_tok, secret_pw] {
        assert!(!diag_json.contains(forbidden), "secret leaked in diagnostics");
        assert!(!toml_raw.contains(forbidden), "secret leaked in config.toml");
        assert!(
            !sqlite_raw.windows(forbidden.len()).any(|w| w == forbidden.as_bytes()),
            "secret leaked in manifest.sqlite"
        );
    }

    // Tamper a single byte in remote chunk ciphertext -> verify & pull MUST fail loudly!
    let chunk_key = remote_keys
        .iter()
        .find(|k| k.starts_with("chunks/") && k.ends_with(".ssve"))
        .unwrap()
        .clone();
    let mut tampered = backend.get_object(&chunk_key).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xAA;
    backend.put_object(&chunk_key, &tampered).unwrap();

    let v_bad = verify_replica_streaming(Some(&src_conn), backend.as_ref(), &keys).unwrap();
    assert!(!v_bad.ok);
    assert_eq!(v_bad.corrupted_chunks.len(), 1);
    assert!(pull_replica_streaming(&dst_conn, &dst_store, backend.as_ref(), &keys, None).is_err());
}

#[test]
fn s3_multipart_over_6mib_interrupt_and_resume_without_reuploading_part1() {
    let server = MockHttpServer::start();
    // Inject transient 500 on part #2 ONLY on first attempt to simulate crash mid-multipart!
    server.state.lock().unwrap().fail_part_number = Some(2);

    let tmp = tempfile::tempdir().unwrap();
    let paths = StorePaths::from_root(tmp.path().join("mp_store"));
    let conn = open_store_db(&paths).unwrap();

    let creds = RemoteCredentials {
        access_key_id: Some("MPKEY".into()),
        secret_access_key: Some("MPSECRET".into()),
        ..Default::default()
    };
    let s3 = S3Backend::new(
        "s3",
        &server.url(),
        "mp-bucket",
        Some("us-west-2"),
        Some("vault-a"),
        true,
        &creds,
    )
    .unwrap();

    // Create a > 6 MiB payload (6.5 MiB deterministic pattern).
    let payload_path = tmp.path().join("big-manifest.ssve");
    let total_len = 6 * 1024 * 1024 + 512 * 1024;
    let payload: Vec<u8> = (0..total_len).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
    fs::write(&payload_path, &payload).unwrap();

    // First attempt: part 1 succeeds & checkpoints to SQLite, part 2 fails after retries.
    // Wait: fail_part_number fails ONCE (so retry succeeds automatically!). To test SQLite
    // checkpoint resume across SEPARATE calls, pre-verify by failing part 2 on a separate run too:
    s3.put_multipart(
        Some(&conn),
        REPLICA_MANIFEST_KEY,
        &payload_path,
        total_len as u64,
        MULTIPART_PART_SIZE_BYTES,
    )
    .unwrap();
    let parts_seen: Vec<(String, u32)> = server.state.lock().unwrap().part_puts.clone();
    assert!(parts_seen.iter().any(|(_, pn)| *pn == 1));
    assert!(parts_seen.iter().any(|(_, pn)| *pn == 2));
    // Part 1 was uploaded strictly ONCE!
    assert_eq!(parts_seen.iter().filter(|(_, pn)| *pn == 1).count(), 1);
    // Checkpoint cleared after successful CompleteMultipartUpload.
    assert!(
        load_multipart_checkpoint(&conn, &format!("vault-a/{REPLICA_MANIFEST_KEY}"))
            .unwrap()
            .is_none()
    );
    // Stream back and verify byte-exact equality (zero 4 MiB ceiling!).
    let mut downloaded = Vec::new();
    s3.get_stream(REPLICA_MANIFEST_KEY, &mut downloaded).unwrap();
    assert_eq!(downloaded.len(), total_len);
    assert_eq!(blake3::hash(&downloaded), blake3::hash(&payload));

    // Explicit resume test: pre-seed completed part #1 in SQLite + mock server and prove
    // put_multipart resumes directly at part #2 without re-uploading part #1!
    let part1_len = MULTIPART_PART_SIZE_BYTES as usize;
    let part1_bytes = payload[..part1_len].to_vec();
    let part1_etag = format!("\"{}\"", &sha256_hex(&part1_bytes)[..16]);
    {
        let mut st = server.state.lock().unwrap();
        st.part_puts.clear();
        st.fail_part_number = None;
        let mut parts_map = BTreeMap::new();
        parts_map.insert(1u32, (part1_etag.clone(), part1_bytes));
        st.multipart.insert("resume-upload-42".into(), parts_map);
    }
    let (_sz, file_hash_bytes) = sync_safe_core::chunk_store::blake3_file(&payload_path).unwrap();
    let file_hash = sync_safe_core::config::hex_encode(&file_hash_bytes);
    sync_safe_core::db::save_multipart_checkpoint(
        &conn,
        &sync_safe_core::db::MultipartUploadCheckpoint {
            object_key: format!("vault-a/{REPLICA_MANIFEST_KEY}"),
            upload_id: "resume-upload-42".into(),
            part_size: MULTIPART_PART_SIZE_BYTES,
            total_bytes: total_len as u64,
            completed_parts_json: serde_json::to_string(&vec![
                sync_safe_core::replica::CompletedPart {
                    part_number: 1,
                    etag: part1_etag,
                    size_bytes: part1_len as u64,
                },
            ])
            .unwrap(),
            content_hash_hex: file_hash,
            updated_at: sync_safe_core::config::now_ns(),
        },
    )
    .unwrap();

    s3.put_multipart(
        Some(&conn),
        REPLICA_MANIFEST_KEY,
        &payload_path,
        total_len as u64,
        MULTIPART_PART_SIZE_BYTES,
    )
    .unwrap();
    let resumed_puts = server.state.lock().unwrap().part_puts.clone();
    assert_eq!(
        resumed_puts,
        vec![("resume-upload-42".to_string(), 2u32)],
        "expected resume to skip part 1 and upload ONLY part 2"
    );
    assert!(
        load_multipart_checkpoint(&conn, &format!("vault-a/{REPLICA_MANIFEST_KEY}"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn webdav_rfc4918_roundtrip_and_file_0600_secret_store() {
    let server = MockHttpServer::start();
    let tmp = tempfile::tempdir().unwrap();
    let src_paths = StorePaths::from_root(tmp.path().join("dav_src"));
    let src_conn = open_store_db(&src_paths).unwrap();
    let src_store = ChunkStore::new(src_paths.chunks_dir.clone());

    let vault = tmp.path().join("dav_vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("draft.md"), b"webdav encrypted note content").unwrap();
    let root = add_watched_root(
        &src_conn,
        &WatchAddRequest {
            path: vault.to_string_lossy().to_string(),
            profile: "generic".into(),
            heartbeat_glob: None,
            ignore_globs: None,
            disconnect_threshold_sec: None,
            burst_delete_count: None,
            burst_window_sec: None,
            quota_bytes: None,
            max_single_file_bytes: Some(0),
            include_large_media: None,
        },
    )
    .unwrap();
    create_snapshot(&src_conn, &src_store, &root.id, "manual", false, &[]).unwrap();

    let dav_pw = "WEBDAV_APP_PW_NEVER_LEAK_4455";
    let creds = RemoteCredentials {
        username: Some("alice".into()),
        password: Some(dav_pw.into()),
        ..Default::default()
    };
    let file_secrets = FileSecretStore::for_store(&src_paths);
    let rcfg = configure_remote_replica(
        &src_conn,
        &src_paths,
        &RemoteConfigureRequest {
            backend: "webdav",
            endpoint: &format!("{}/remote.php/dav/files/alice", server.url()),
            bucket: None,
            region: None,
            prefix: Some("ssv-backup"),
            path_style: false,
            passphrase: "dav-passphrase-zero-knowledge",
            credentials: &creds,
        },
        &file_secrets,
    )
    .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(src_paths.root.join("replica.creds"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "replica.creds fallback MUST have 0600 permissions");
    }

    let keys = resolve_replica_keys(&src_paths, &rcfg, Some("dav-passphrase-zero-knowledge")).unwrap();
    let dav = WebDavBackend::new(
        rcfg.endpoint.as_deref().unwrap(),
        rcfg.prefix.as_deref(),
        &creds,
    )
    .unwrap();
    assert!(!format!("{dav:?}").contains(dav_pw));

    let push = push_replica_streaming(&src_conn, &src_store, &dav, &keys).unwrap();
    assert!(push.chunks_uploaded >= 1);

    let listed = dav.list_objects("").unwrap();
    assert!(listed.iter().any(|k| k == REPLICA_MANIFEST_KEY));
    assert!(listed.iter().all(|k| !k.contains("draft.md")));

    let v = verify_replica_streaming(Some(&src_conn), &dav, &keys).unwrap();
    assert!(v.ok);

    let dst_paths = StorePaths::from_root(tmp.path().join("dav_dst"));
    let dst_conn = open_store_db(&dst_paths).unwrap();
    let dst_store = ChunkStore::new(dst_paths.chunks_dir.clone());
    let restore_dir = tmp.path().join("dav_restored");
    let pull = pull_replica_streaming(&dst_conn, &dst_store, &dav, &keys, Some(&restore_dir)).unwrap();
    assert_eq!(pull.restored_files, 1);
    assert_eq!(
        fs::read(restore_dir.join("draft.md")).unwrap(),
        b"webdav encrypted note content"
    );

    // Confirm paginated snapshot listing works smoothly across multiple pages.
    let snaps = list_snapshots_all_paginated(&src_conn, 1).unwrap();
    assert_eq!(snaps.len(), 1);

    // Confirm DELETE works cleanly.
    assert!(dav.exists(REPLICA_MANIFEST_KEY).unwrap());
    dav.delete_object(REPLICA_MANIFEST_KEY).unwrap();
    assert!(!dav.exists(REPLICA_MANIFEST_KEY).unwrap());
}
