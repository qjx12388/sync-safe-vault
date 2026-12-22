# Standalone Disaster Recovery Runbook (`ssv recover-standalone`)

This runbook explains how to recover **100% of your files** from an `SSVE` v1 encrypted replica using **only** the `ssv` CLI binary and either `replica.key` or your passphrase + remote `replica.salt`.

No GUI, no `ssvd` daemon, no existing `manifest.sqlite`, no internet/vendor server, and no license key are required.

---

## 1. Prerequisites

1. The `ssv` binary for your OS/architecture (default binary works for local/NAS/USB directories; `--features s3-replica` build adds S3/R2/WebDAV).
2. Access to your encrypted replica containing:
   - `replica.salt` (32 bytes)
   - `manifests/latest.ssve`
   - `chunks/<aa>/<bb>/<remote_id>.ssve`
3. Either:
   - Your backed-up `replica.key` (hex-encoded 32-byte master key), **or**
   - Your original replica passphrase (supplied via stdin so it stays out of shell history and process listings).

---

## 2. Recovery Commands

### 2.1 Local Directory / NAS / External USB (Zero-Network Default `ssv`)

Using `replica.key`:
```bash
ssv recover-standalone \
  --replica /Volumes/NAS/ssv-replica \
  --key-file ./replica.key \
  --verify-all \
  --dest ./RecoveredWorkspace \
  --snapshot latest \
  --report-out ./recovery-report.json
```

Using passphrase via stdin (derives the key from remote `replica.salt`):
```bash
printf '%s\n' "$SSV_PASSPHRASE" | ssv recover-standalone \
  --replica /Volumes/NAS/ssv-replica \
  --passphrase-stdin \
  --verify-all \
  --dest ./RecoveredWorkspace \
  --snapshot latest \
  --report-out ./recovery-report.json
```

### 2.2 Recover Every Historical Snapshot

Recovers each snapshot into `<dest>/<snapshot_id>/`:
```bash
ssv recover-standalone \
  --replica /Volumes/NAS/ssv-replica \
  --key-file ./replica.key \
  --all-snapshots \
  --verify-all \
  --dest ./RecoveredAll \
  --report-out ./recovery-report-all.json
```

### 2.3 Recover a Specific Snapshot ID

```bash
ssv recover-standalone \
  --replica /Volumes/NAS/ssv-replica \
  --key-file ./replica.key \
  --snapshot <snapshot_id> \
  --dest ./RecoveredSnapshot
```

### 2.4 Recover from S3 / Cloudflare R2 / WebDAV (`--features s3-replica` build)

Credentials are read strictly from environment variables and never written to disk:

```bash
# Cloudflare R2 / AWS S3 / MinIO / Backblaze B2
SSV_S3_ACCESS_KEY_ID="..." \
SSV_S3_SECRET_ACCESS_KEY="..." \
ssv recover-standalone \
  --replica s3://my-vault-bucket/macbook \
  --endpoint https://<account>.r2.cloudflarestorage.com \
  --region auto \
  --key-file ./replica.key \
  --verify-all \
  --dest ./RecoveredFromR2 \
  --report-out ./recovery-report.json

# WebDAV (Nextcloud / Synology)
SSV_WEBDAV_USER="..." \
SSV_WEBDAV_PASSWORD="..." \
ssv recover-standalone \
  --replica https://nas.example.com/dav/ssv-backup \
  --key-file ./replica.key \
  --verify-all \
  --dest ./RecoveredFromWebDAV \
  --report-out ./recovery-report.json
```

---

## 3. Integrity Pipeline & Exit Codes

For every recovered file, `ssv recover-standalone`:
1. Downloads and decrypts `manifests/latest.ssve` using `manifest_key` and `BLAKE3("ssv-replica-manifest-v1")` AAD.
2. When `--verify-all` is set, verifies every chunk envelope in the manifest before/during recovery.
3. Streams each file chunk-by-chunk (`SSVE` v1 → `XChaCha20-Poly1305` AEAD with chunk hash AAD → `SSVC` v1 raw/zstd decode → chunk `raw_len` + BLAKE3 check) into a temp file `.ssv-dr-<uuid>.tmp`.
4. Calls `fsync` on the temp file, checks full-file BLAKE3 and byte size, atomically renames into `--dest`, and `fsync`s the parent directory.
5. Writes the JSON report (if `--report-out` is passed) with `ok`, `snapshots_recovered`, `files_recovered`, `files_failed`, `bytes_recovered`, `chunks_verified`, `chunks_ok`, `corrupted_chunks`, `missing_chunks`, and `error`.
6. Exits **`0`** only if every requested file and verified chunk passes integrity; exits **non-zero** on any tampering, wrong key, or missing chunk.

---

## 4. Independent Format Verification (Without `ssv`)

Even without the `ssv` binary, you can independently verify `SSVC` v1 and `SSVE` v1 objects following [`FORMAT_SPEC.md`](../FORMAT_SPEC.md):

```bash
# Verify committed golden vectors
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1

# Verify an actual replica directory
python3 scripts/verify_ssve_standalone.py --replica /Volumes/NAS/ssv-replica --key-file ./replica.key
```
