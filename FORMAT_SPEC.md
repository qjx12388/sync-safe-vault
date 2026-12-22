# `sync-safe-vault` Frozen On-Disk Format Specification (`FORMAT_SPEC.md`)

**Status:** **FROZEN (`v1.0.0`)**  
**License:** MIT OR Apache-2.0 (permanently public; zero proprietary lock-in)  
**Compatibility Promise:** Every `v1.x` release MUST remain able to read, verify, and restore archives created in `SSVC` v1, `SSVE` v1, `SSV1` license tokens, and `manifest.sqlite` `v1.x` stores.

---

## 1. Local Content-Addressed Chunk Format — `SSVC` v1

Implemented in `crates/sync-safe-core/src/chunk_store.rs`.

### 1.1 File Path
```text
<store>/chunks/<blake3_hex[0..2]>/<blake3_hex[2..4]>/<blake3_hex>.chunk
```
- `<blake3_hex>` is the lowercase 64-character hexadecimal BLAKE3-256 digest of the **uncompressed plaintext chunk**.
- Writes use atomic `<store>/chunks/.tmp-<uuid>` → `fsync` → `rename` → parent directory `fsync`.

### 1.2 Header (`SSVC_HEADER_LEN = 10` bytes)

| Offset | Length | Field | Frozen Value / Semantics |
| --- | --- | --- | --- |
| `0` | `4 B` | `magic` | ASCII `"SSVC"` (`0x53 0x53 0x56 0x43`) |
| `4` | `1 B` | `version` | `1u8` (readers MUST reject unknown versions loudly) |
| `5` | `1 B` | `codec` | `0u8` = raw uncompressed bytes; `1u8` = zstd frame (written at level `3`; any valid zstd frame accepted on read) |
| `6` | `4 B` | `raw_len` | Unsigned 32-bit little-endian uncompressed length (`<= 1,048,576` bytes) |
| `10` | `N B` | `payload` | Plaintext bytes (`codec = 0`) or zstd-compressed frame (`codec = 1`) |

### 1.3 Integrity Rules
1. `magic` MUST equal `b"SSVC"` and `version` MUST equal `1`.
2. `codec` MUST be `0` or `1`; unknown values MUST fail loudly.
3. Decompressed byte length MUST equal `raw_len`.
4. `BLAKE3-256(decoded_bytes)` MUST equal the expected 32-byte chunk hash / filename digest.

### 1.4 Frozen Chunking Parameters (FastCDC v2020)
- Algorithm: `fastcdc::v2020::StreamCDC`
- `CHUNK_MIN_BYTES = 65_536` (`64 KiB`)
- `CHUNK_AVG_BYTES = 262_144` (`256 KiB`)
- `CHUNK_MAX_BYTES = 1_048_576` (`1 MiB`)
- `STREAM_BUFFER_BYTES = 2_097_152` (`2 MiB` bounded working buffer; **NOT** a file size ceiling)
- `max_single_file_bytes = 0` (**unlimited** single-file size)
- Empty (`0`-byte) files record an empty chunk list (`[]`) and `file_blake3 = BLAKE3("")` (`af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262`).

---

## 2. Encrypted Off-Site Replica Format — `SSVE` v1

Implemented in `crates/sync-safe-core/src/replica.rs`.

### 2.1 Object Layout
| Key | Contents |
| --- | --- |
| `replica.salt` | Raw `32`-byte CSPRNG salt (`OsRng`) used with passphrase KDF |
| `chunks/<remote_id[0..2]>/<remote_id[2..4]>/<remote_id>.ssve` | `SSVE` v1 encrypted `SSVC` v1 chunk envelope |
| `manifests/latest.ssve` | `SSVE` v1 encrypted UTF-8 JSON `ReplicaManifest` |
| `manifests/<epoch>-<timestamp>.ssve` *(optional additive)* | Optional immutable history pointers for rollback protection |

Local key file (`<store>/replica.key`, Unix mode `0600`): lowercase 64-character hex encoding of the 32-byte `master_key`, followed by optional trailing newline. Never stores the raw passphrase.

### 2.2 Envelope Header (`SSVE_HEADER_LEN = 29` bytes)

| Offset | Length | Field | Frozen Value / Semantics |
| --- | --- | --- | --- |
| `0` | `4 B` | `magic` | ASCII `"SSVE"` (`0x53 0x53 0x56 0x45`) |
| `4` | `1 B` | `version` | `1u8` (readers MUST reject unknown versions loudly) |
| `5` | `24 B` | `nonce` | Fresh CSPRNG 24-byte `XNonce` (`OsRng`) per encrypted object |
| `29` | `M + 16 B` | `ciphertext + tag` | `XChaCha20-Poly1305` ciphertext followed by 16-byte Poly1305 authentication tag |

Minimum valid envelope length: `29 + 16 = 45` bytes.

### 2.3 Frozen KDF, Subkeys, Opaque IDs & AAD Literals

> **Critical Compatibility Note:** The context strings below deliberately retain their exact original `"v0.2"` and `"v2"` literals verbatim for 100% compatibility across every `v0.2`–`v1.x` replica. **NEVER rename them in `v1.x`.**

1. **Base key derivation:**
   ```text
   base_key = BLAKE3::derive_key("sync-safe-vault/v0.2/replica-kdf-v1", passphrase_utf8_bytes)
   ```
2. **Iterated stretching (`KDF_ROUNDS = 20_000`):**
   ```text
   state = BLAKE3::keyed_hash(base_key, salt[32])
   for round in 0..20_000:
       input = state[32] || salt[32] || u64_le(round)[8]   # 72 bytes total
       state = BLAKE3::keyed_hash(base_key, input)
   master_key = state                                       # 32 bytes
   ```
3. **Domain-separated subkeys:**
   ```text
   chunk_key    = BLAKE3::keyed_hash(master_key, b"ssv/v2/chunk-aead")
   manifest_key = BLAKE3::keyed_hash(master_key, b"ssv/v2/manifest-aead")
   id_key       = BLAKE3::keyed_hash(master_key, b"ssv/v2/remote-id")
   ```
4. **Opaque remote object ID (prevents plaintext hash/filename leakage):**
   ```text
   remote_id = hex_lower(BLAKE3::keyed_hash(id_key, chunk_hash_raw_32))
   ```
5. **Associated Authenticated Data (AAD):**
   - Chunk envelopes: raw 32-byte plaintext `chunk_hash` (`BLAKE3-256(raw_chunk_bytes)`).
   - Manifest envelope: `BLAKE3-256(b"ssv-replica-manifest-v1")` (32 raw bytes).

### 2.4 `ReplicaManifest` JSON Schema (`version = 1`)
```json
{
  "version": 1,
  "exported_at_ns": 0,
  "roots": [ { "id": "...", "path": "...", "profile": "...", "...": "..." } ],
  "snapshots": [ { "id": "...", "root_id": "...", "created_at": 0, "reason": "...", "pinned": false, "total_files": 0, "total_bytes": 0 } ],
  "chunks": [ { "hash_hex": "<64-hex>", "remote_id": "<64-hex>", "codec": 1, "raw_len": 0, "stored_len": 0 } ],
  "file_entries": [ { "snapshot_id": "...", "rel_path": "...", "size_bytes": 0, "mtime_ns": 0, "file_blake3_hex": "<64-hex>", "is_deleted": false, "chunk_hashes_hex": ["<64-hex>"] } ]
}
```
Large manifests (`> 5 MiB`) stream via S3-compatible `5 MiB` multipart uploads (`MULTIPART_THRESHOLD_BYTES = 5_242_880`, `MULTIPART_PART_SIZE_BYTES = 5_242_880`), checkpointed in SQLite `replica_multipart_uploads`.

---

## 3. Offline Ed25519 License Format — `SSV1`

Implemented in `crates/sync-safe-core/src/license.rs`.

```text
SSV1.<base64url_nopad(payload_utf8_json)>.<base64url_nopad(ed25519_sig_64)>
```
- Signature is standard Ed25519 over the **exact raw UTF-8 JSON bytes** of the payload segment.
- Payload JSON fields:
  - `license_id`: string
  - `holder`: string
  - `tier`: `"personal_lifetime"` | `"team"`
  - `issued_at`: ISO-8601 timestamp string
  - `key_epoch` *(optional)*: integer (epoch `1` retired/rejected; epoch `2` active)
  - `edition` *(optional)*: string
- **Embedded Verifying Key (`EMBEDDED_KEY_EPOCH = 2`):**
  ```text
  f8c57a408138aab76ed1968daac46e2c4bab99723e893fb215d96c23be773de9
  ```
- **Permanent Offline Restore Guarantee:** Reading and restoring existing snapshots, bulk Trash recovery, `ssv doctor`, and `ssv recover-standalone` remain permanently unlocked (`read_restore_unlocked = true`) regardless of license state.

---

## 4. SQLite Manifest Contract — `manifest.sqlite` (`v1.x`)

Implemented in `crates/sync-safe-core/src/db.rs`.

- Required PRAGMAs: `journal_mode = WAL`, `synchronous = FULL`, `foreign_keys = ON`, `busy_timeout = 5000`.
- Core tables: `watched_roots`, `snapshots`, `chunks`, `file_entries`, `file_chunks`, `alerts`, `conflicts`, `trash_index_cache`, `restore_jobs`, `restore_items`, `app_meta`, `replica_multipart_uploads`, and `restore_presets` (added in `schema_version = 2`).
- **Schema Versioning Policy:**
  - `app_meta['schema_version']` holds a monotonic integer string.
  - `v0.2–v0.5` used `schema_version = "1"`.
  - `v1.0` uses `schema_version = "2"` (adds `restore_presets` table and `app_meta['replica_last_verified_at']` tracking key).
  - **Additive-only rule:** Inside `v1.x`, migrations MUST only add tables, indexes, nullable/defaulted columns, or optional `app_meta` keys. Existing columns MUST NOT be dropped, renamed, or retyped.
  - **Pre-migration backup:** Before migrating an existing DB where `0 < v < CURRENT_SCHEMA_VERSION`, `open_db()` writes an atomic `0600` backup `manifest.sqlite.bak-v<v>` (via `VACUUM INTO` when possible, fallback file copy) and runs additive DDL inside a single transaction.
  - **Non-destructive forward refusal:** Opening a DB with `schema_version >= 200` MUST probe read-only before running `SCHEMA_SQL` and immediately fail with `SsvError::UnsupportedSchemaVersion` without modifying a single byte.

---

## 5. Frozen Golden Test Vectors

Committed fixtures live under `crates/sync-safe-core/tests/fixtures/golden_v1/`:
- `ssvc_raw.chunk`
- `ssvc_zstd.chunk`
- `ssve_chunk.ssve`
- `ssve_manifest.ssve`
- `replica.salt`
- `replica_test.key` *(strictly a synthetic test fixture derived from the test passphrase in `vectors.json`)*
- `manifest_v1.sqlite` *(real `schema_version = 1` SQLite database before v1.0 migration)*
- `vectors.json` *(checksums, keys, expected metadata)*

Verified continuously by:
- `cargo test -p sync-safe-core --test golden_vectors`
- `python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1`

Breaking any byte of a committed fixture or format contract fails CI immediately. Future incompatible changes require bumping the envelope version byte (`2u8`) while retaining `v1` readers permanently.
