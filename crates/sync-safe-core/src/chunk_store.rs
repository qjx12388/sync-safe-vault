use crate::chaos_point;
use crate::config::{
    hex_encode, is_precompressed_ext, sync_parent_dir, CHUNK_AVG_BYTES, CHUNK_MAX_BYTES,
    CHUNK_MIN_BYTES,
};
use crate::error::{Result, SsvError};
use fastcdc::v2020::StreamCDC;
use rusqlite::{params, Connection, OptionalExtension};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const SSVC_MAGIC: &[u8; 4] = b"SSVC";
pub const SSVC_VERSION: u8 = 1;
pub const CODEC_RAW: u8 = 0;
pub const CODEC_ZSTD: u8 = 1;
pub const ZSTD_LEVEL: i32 = 3;
pub const SSVC_HEADER_LEN: usize = 10;

#[derive(Debug, Clone)]
pub struct StoredChunkMeta {
    pub hash: [u8; 32],
    pub codec: u8,
    pub raw_len: u32,
    pub stored_len: u64,
    pub newly_written: bool,
}

#[derive(Debug, Clone)]
pub struct StreamedFileResult {
    pub size_bytes: u64,
    pub file_blake3: [u8; 32],
    pub chunk_hashes: Vec<[u8; 32]>,
    pub new_chunks_written: usize,
}

#[derive(Debug, Clone)]
pub struct ChunkStore {
    chunks_dir: PathBuf,
}

impl ChunkStore {
    pub fn new(chunks_dir: impl Into<PathBuf>) -> Self {
        Self {
            chunks_dir: chunks_dir.into(),
        }
    }

    pub fn chunks_dir(&self) -> &Path {
        &self.chunks_dir
    }

    pub fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.chunks_dir)?;
        Ok(())
    }

    pub fn chunk_path(&self, hash: &[u8; 32]) -> PathBuf {
        let hex = hex_encode(hash);
        self.chunks_dir
            .join(&hex[0..2])
            .join(&hex[2..4])
            .join(format!("{hex}.chunk"))
    }

    /// Streams a file of arbitrary size (zero 4 MiB ceiling!) through FastCDC
    /// (min=64 KiB, avg=256 KiB, max=1 MiB), computes chunk + full-file BLAKE3,
    /// compresses conditionally with zstd-3, writes atomically with `fsync` + `rename`,
    /// and registers chunk rows in SQLite.
    pub fn put_file(
        &self,
        conn: &Connection,
        file_path: &Path,
        rel_path_hint: &str,
        max_single_file_bytes: i64,
    ) -> Result<Option<StreamedFileResult>> {
        self.ensure_dir()?;
        let meta = fs::metadata(file_path)?;
        let expected_size = meta.len();
        if max_single_file_bytes > 0 && expected_size > max_single_file_bytes as u64 {
            return Ok(None); // caller logs oversize_skipped warning without crash/truncation
        }
        chaos_point!("chunk_01");

        let file = open_shared_read(file_path)?;
        let skip_compress = is_precompressed_ext(rel_path_hint);
        let mut reader = BufReader::with_capacity(CHUNK_MAX_BYTES as usize, file);

        // Handle 0-byte files cleanly (empty chunk list, valid BLAKE3 of empty input).
        if expected_size == 0 {
            let empty_hash = *blake3::hash(&[]).as_bytes();
            return Ok(Some(StreamedFileResult {
                size_bytes: 0,
                file_blake3: empty_hash,
                chunk_hashes: Vec::new(),
                new_chunks_written: 0,
            }));
        }

        let mut file_hasher = blake3::Hasher::new();
        let mut total_size: u64 = 0;
        let mut chunk_hashes = Vec::new();
        let mut new_chunks_written = 0usize;

        let cdc = StreamCDC::new(
            &mut reader,
            CHUNK_MIN_BYTES,
            CHUNK_AVG_BYTES,
            CHUNK_MAX_BYTES,
        );
        chaos_point!("chunk_02");

        for chunk_res in cdc {
            let chunk = chunk_res.map_err(|e| SsvError::Io(io::Error::other(e.to_string())))?;
            let data = &chunk.data;
            chaos_point!("chunk_03");
            total_size = total_size.saturating_add(data.len() as u64);
            file_hasher.update(data);
            chaos_point!("chunk_04");
            let stored = self.put_chunk(conn, data, skip_compress)?;
            if stored.newly_written {
                new_chunks_written += 1;
            }
            chunk_hashes.push(stored.hash);
        }

        Ok(Some(StreamedFileResult {
            size_bytes: total_size,
            file_blake3: *file_hasher.finalize().as_bytes(),
            chunk_hashes,
            new_chunks_written,
        }))
    }

    pub fn put_bytes(&self, conn: &Connection, data: &[u8], rel_path_hint: &str) -> Result<StreamedFileResult> {
        self.ensure_dir()?;
        if data.is_empty() {
            return Ok(StreamedFileResult {
                size_bytes: 0,
                file_blake3: *blake3::hash(&[]).as_bytes(),
                chunk_hashes: Vec::new(),
                new_chunks_written: 0,
            });
        }
        let skip_compress = is_precompressed_ext(rel_path_hint);
        let mut file_hasher = blake3::Hasher::new();
        let mut chunk_hashes = Vec::new();
        let mut new_chunks_written = 0usize;
        let mut cursor = io::Cursor::new(data);
        let cdc = StreamCDC::new(
            &mut cursor,
            CHUNK_MIN_BYTES,
            CHUNK_AVG_BYTES,
            CHUNK_MAX_BYTES,
        );
        for chunk_res in cdc {
            let chunk = chunk_res.map_err(|e| SsvError::Io(io::Error::other(e.to_string())))?;
            file_hasher.update(&chunk.data);
            let stored = self.put_chunk(conn, &chunk.data, skip_compress)?;
            if stored.newly_written {
                new_chunks_written += 1;
            }
            chunk_hashes.push(stored.hash);
        }
        Ok(StreamedFileResult {
            size_bytes: data.len() as u64,
            file_blake3: *file_hasher.finalize().as_bytes(),
            chunk_hashes,
            new_chunks_written,
        })
    }

    pub fn put_chunk(&self, conn: &Connection, raw: &[u8], skip_compress: bool) -> Result<StoredChunkMeta> {
        let hash = *blake3::hash(raw).as_bytes();
        let raw_len = u32::try_from(raw.len())
            .map_err(|_| SsvError::InvalidInput("chunk exceeds u32 length".into()))?;
        let target = self.chunk_path(&hash);
        chaos_point!("chunk_05");

        let existing: Option<(i64, i64, i64)> = conn
            .query_row(
                "SELECT codec, raw_len, stored_len FROM chunks WHERE hash = ?1",
                params![&hash[..]],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        chaos_point!("chunk_06");

        if let Some((codec, rlen, slen)) = existing {
            if target.exists() {
                // Resurrect tombstoned chunk if reused before GC unlinks it.
                conn.execute(
                    "UPDATE chunks SET tombstoned_at = NULL WHERE hash = ?1 AND tombstoned_at IS NOT NULL",
                    params![&hash[..]],
                )?;
                return Ok(StoredChunkMeta {
                    hash,
                    codec: codec as u8,
                    raw_len: rlen as u32,
                    stored_len: slen as u64,
                    newly_written: false,
                });
            }
        }

        let (codec, payload_owned): (u8, Vec<u8>) = if skip_compress || raw.len() < 128 {
            (CODEC_RAW, Vec::new())
        } else {
            let compressed = zstd::bulk::compress(raw, ZSTD_LEVEL)
                .map_err(|e| SsvError::Io(io::Error::other(e)))?;
            if compressed.len() < raw.len() {
                (CODEC_ZSTD, compressed)
            } else {
                (CODEC_RAW, Vec::new())
            }
        };
        chaos_point!("chunk_07");

        let payload: &[u8] = if codec == CODEC_ZSTD {
            &payload_owned
        } else {
            raw
        };

        let stored_len = (SSVC_HEADER_LEN + payload.len()) as u64;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        chaos_point!("chunk_08");

        // Atomic temp + fsync + rename inside chunks root so crash sweep catches orphans.
        let tmp_path = self
            .chunks_dir
            .join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
        {
            let f = File::create(&tmp_path)?;
            chaos_point!("chunk_09");
            let mut w = BufWriter::new(f);
            w.write_all(SSVC_MAGIC)?;
            w.write_all(&[SSVC_VERSION, codec])?;
            w.write_all(&raw_len.to_le_bytes())?;
            chaos_point!("chunk_10");
            w.write_all(payload)?;
            chaos_point!("chunk_11");
            let f = w.into_inner().map_err(|e| e.into_error())?;
            f.sync_all()?;
        }
        chaos_point!("chunk_12");
        fs::rename(&tmp_path, &target)?;
        chaos_point!("chunk_13");
        if let Some(parent) = target.parent() {
            sync_parent_dir(parent);
        }
        chaos_point!("chunk_14");

        conn.execute(
            "INSERT INTO chunks (hash, codec, raw_len, stored_len, ref_count, tombstoned_at)
             VALUES (?1, ?2, ?3, ?4, 0, NULL)
             ON CONFLICT(hash) DO UPDATE SET
               codec = excluded.codec,
               raw_len = excluded.raw_len,
               stored_len = excluded.stored_len,
               tombstoned_at = NULL",
            params![&hash[..], codec as i64, raw_len as i64, stored_len as i64],
        )?;
        chaos_point!("chunk_15");

        Ok(StoredChunkMeta {
            hash,
            codec,
            raw_len,
            stored_len,
            newly_written: true,
        })
    }

    pub fn get_chunk(&self, hash: &[u8; 32]) -> Result<Vec<u8>> {
        let path = self.chunk_path(hash);
        if !path.exists() {
            return Err(SsvError::MissingChunk(hex_encode(hash)));
        }
        let mut f = File::open(&path)?;
        let mut header = [0u8; SSVC_HEADER_LEN];
        f.read_exact(&mut header)?;
        if &header[0..4] != SSVC_MAGIC {
            return Err(SsvError::Corruption(format!(
                "bad magic in chunk {}",
                hex_encode(hash)
            )));
        }
        let version = header[4];
        if version != SSVC_VERSION {
            return Err(SsvError::Corruption(format!(
                "unsupported chunk version {version} in {}",
                hex_encode(hash)
            )));
        }
        let codec = header[5];
        let raw_len = u32::from_le_bytes([header[6], header[7], header[8], header[9]]) as usize;

        let mut payload = Vec::new();
        f.read_to_end(&mut payload)?;
        let raw = match codec {
            CODEC_RAW => payload,
            CODEC_ZSTD => zstd::bulk::decompress(&payload, raw_len.max(CHUNK_MAX_BYTES as usize))
                .map_err(|e| SsvError::Corruption(format!("zstd decode failed: {e}")))?,
            other => {
                return Err(SsvError::Corruption(format!(
                    "unknown codec {other} in chunk {}",
                    hex_encode(hash)
                )))
            }
        };
        if raw.len() != raw_len {
            return Err(SsvError::Corruption(format!(
                "chunk length mismatch for {}: expected {raw_len}, got {}",
                hex_encode(hash),
                raw.len()
            )));
        }
        let actual_hash = *blake3::hash(&raw).as_bytes();
        if actual_hash != *hash {
            return Err(SsvError::Corruption(format!(
                "BLAKE3 mismatch for chunk {}",
                hex_encode(hash)
            )));
        }
        Ok(raw)
    }

    pub fn restore_chunks_to_writer<W: Write>(
        &self,
        chunk_hashes: &[[u8; 32]],
        writer: &mut W,
    ) -> Result<(u64, [u8; 32])> {
        let mut hasher = blake3::Hasher::new();
        let mut total: u64 = 0;
        for hash in chunk_hashes {
            let raw = self.get_chunk(hash)?;
            hasher.update(&raw);
            writer.write_all(&raw)?;
            total = total.saturating_add(raw.len() as u64);
        }
        Ok((total, *hasher.finalize().as_bytes()))
    }

    pub fn delete_chunk_file(&self, hash: &[u8; 32]) -> Result<bool> {
        let path = self.chunk_path(hash);
        if path.exists() {
            fs::remove_file(&path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Reads the raw on-disk `SSVC` envelope bytes for a stored chunk.
    pub fn read_encoded_chunk(&self, hash: &[u8; 32]) -> Result<Vec<u8>> {
        let path = self.chunk_path(hash);
        if !path.exists() {
            return Err(SsvError::MissingChunk(hex_encode(hash)));
        }
        Ok(fs::read(&path)?)
    }

    /// Verifies and stores raw `SSVC` envelope bytes (used by encrypted replica pull).
    pub fn put_encoded_chunk(
        &self,
        conn: &Connection,
        expected_hash: &[u8; 32],
        encoded: &[u8],
    ) -> Result<StoredChunkMeta> {
        if encoded.len() < SSVC_HEADER_LEN {
            return Err(SsvError::Corruption("truncated SSVC chunk header".into()));
        }
        if &encoded[0..4] != SSVC_MAGIC {
            return Err(SsvError::Corruption(format!(
                "bad SSVC magic for chunk {}",
                hex_encode(expected_hash)
            )));
        }
        let version = encoded[4];
        if version != SSVC_VERSION {
            return Err(SsvError::Corruption(format!(
                "unsupported SSVC version {version} for chunk {}",
                hex_encode(expected_hash)
            )));
        }
        let codec = encoded[5];
        let raw_len = u32::from_le_bytes([encoded[6], encoded[7], encoded[8], encoded[9]]) as usize;
        let payload = &encoded[SSVC_HEADER_LEN..];
        let raw = match codec {
            CODEC_RAW => payload.to_vec(),
            CODEC_ZSTD => zstd::bulk::decompress(payload, raw_len.max(CHUNK_MAX_BYTES as usize))
                .map_err(|e| SsvError::Corruption(format!("zstd decode failed: {e}")))?,
            other => {
                return Err(SsvError::Corruption(format!(
                    "unknown codec {other} for chunk {}",
                    hex_encode(expected_hash)
                )))
            }
        };
        if raw.len() != raw_len {
            return Err(SsvError::Corruption(format!(
                "SSVC raw_len mismatch for {}: expected {raw_len}, got {}",
                hex_encode(expected_hash),
                raw.len()
            )));
        }
        let actual_hash = *blake3::hash(&raw).as_bytes();
        if actual_hash != *expected_hash {
            return Err(SsvError::Corruption(format!(
                "BLAKE3 mismatch for pulled chunk {}",
                hex_encode(expected_hash)
            )));
        }

        self.ensure_dir()?;
        let target = self.chunk_path(expected_hash);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let newly_written = !target.exists();
        if newly_written {
            let tmp_path = self
                .chunks_dir
                .join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
            {
                let mut f = File::create(&tmp_path)?;
                f.write_all(encoded)?;
                f.sync_all()?;
            }
            fs::rename(&tmp_path, &target)?;
            if let Some(parent) = target.parent() {
                sync_parent_dir(parent);
            }
        }

        let stored_len = encoded.len() as u64;
        conn.execute(
            "INSERT INTO chunks (hash, codec, raw_len, stored_len, ref_count, tombstoned_at)
             VALUES (?1, ?2, ?3, ?4, 0, NULL)
             ON CONFLICT(hash) DO UPDATE SET
               codec = excluded.codec,
               raw_len = excluded.raw_len,
               stored_len = excluded.stored_len,
               tombstoned_at = NULL",
            params![&expected_hash[..], codec as i64, raw_len as i64, stored_len as i64],
        )?;

        Ok(StoredChunkMeta {
            hash: *expected_hash,
            codec,
            raw_len: raw_len as u32,
            stored_len,
            newly_written,
        })
    }

    /// Removes orphan `.tmp-*` files left behind by mid-write crashes.
    pub fn sweep_orphan_tmp(&self) -> Result<usize> {
        if !self.chunks_dir.exists() {
            return Ok(0);
        }
        let mut removed = 0usize;
        for entry in WalkDir::new(&self.chunks_dir).max_depth(3) {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().is_file() {
                continue;
            }
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with(".tmp-") {
                    if fs::remove_file(entry.path()).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        Ok(removed)
    }
}

pub const SHARING_RETRY_DELAYS_MS: [u64; 3] = [100, 500, 2000];

/// Detects transient sharing/lock violations (Windows `ERROR_SHARING_VIOLATION` = 32,
/// `ERROR_LOCK_VIOLATION` = 33, or `WouldBlock`) worth bounded exponential backoff.
pub fn is_transient_sharing_error(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32) | Some(33)) || err.kind() == io::ErrorKind::WouldBlock
}

/// Runs `open_fn` with bounded exponential backoff retries strictly on transient
/// sharing/lock violations. Non-transient errors (e.g. `NotFound`) return immediately.
pub fn open_with_sharing_retry<F, T>(delays_ms: &[u64], mut open_fn: F) -> io::Result<T>
where
    F: FnMut() -> io::Result<T>,
{
    let mut attempt = 0usize;
    loop {
        match open_fn() {
            Ok(v) => return Ok(v),
            Err(e) if attempt < delays_ms.len() && is_transient_sharing_error(&e) => {
                let delay = delays_ms[attempt];
                attempt += 1;
                if delay > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn open_shared_read(path: &Path) -> Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        const FILE_SHARE_DELETE: u32 = 0x4;
        let f = open_with_sharing_retry(&SHARING_RETRY_DELAYS_MS, || {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .open(path)
        })?;
        Ok(f)
    }
    #[cfg(not(windows))]
    {
        let f = open_with_sharing_retry(&SHARING_RETRY_DELAYS_MS, || File::open(path))?;
        Ok(f)
    }
}

pub fn blake3_file(path: &Path) -> Result<(u64, [u8; 32])> {
    let mut f = BufReader::with_capacity(CHUNK_MAX_BYTES as usize, open_shared_read(path)?);
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; CHUNK_MAX_BYTES as usize];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, *hasher.finalize().as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_retry_recovers_after_transient_errors_and_caps_attempts() {
        assert_eq!(SHARING_RETRY_DELAYS_MS, [100, 500, 2000]);
        assert!(is_transient_sharing_error(&io::Error::from_raw_os_error(32)));
        assert!(is_transient_sharing_error(&io::Error::from_raw_os_error(33)));
        assert!(is_transient_sharing_error(&io::Error::from(
            io::ErrorKind::WouldBlock
        )));
        assert!(!is_transient_sharing_error(&io::Error::from(
            io::ErrorKind::NotFound
        )));

        // Succeeds on 3rd try after 2 transient sharing errors.
        let mut calls = 0usize;
        let out = open_with_sharing_retry(&[0, 0, 0], || {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from_raw_os_error(32))
            } else {
                Ok("ok")
            }
        })
        .unwrap();
        assert_eq!(out, "ok");
        assert_eq!(calls, 3);

        // Fails immediately on permanent error without retrying.
        let mut nf_calls = 0usize;
        let err = open_with_sharing_retry(&[0, 0, 0], || -> io::Result<()> {
            nf_calls += 1;
            Err(io::Error::from(io::ErrorKind::NotFound))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert_eq!(nf_calls, 1);

        // Exhausts bounded retries (1 initial + 3 retries = 4 calls).
        let mut max_calls = 0usize;
        let _ = open_with_sharing_retry(&[0, 0, 0], || -> io::Result<()> {
            max_calls += 1;
            Err(io::Error::from_raw_os_error(33))
        })
        .unwrap_err();
        assert_eq!(max_calls, 4);
    }
}
