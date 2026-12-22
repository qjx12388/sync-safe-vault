# `sync-safe-vault` (v1.0.0)

Local-first, zero-subscription desktop daemon (`ssvd`), CLI (`ssv`), Rust core (`sync-safe-core`), embeddable C-ABI SDK (`sync-safe-ffi`), Obsidian companion plugin (`obsidian-sync-safe` v1.0.0), and Tauri v2 menu-bar/tray app (`SyncSafeVault`) protecting Obsidian vaults, WPS/Office drafts, CapCut/剪映 desktop projects, scanned PDFs, and cloud-synced workspaces from silent disconnects, mid-edit crashes, and destructive bulk deletions.

**Zero cloud accounts · Zero credentials · Zero outbound HTTP/TLS dependencies in default `sync-safe-core`, `ssvd`, and `ssv`.**

## What's New in v1.0.0 (Shared Durability Core + Track A Consumer Pro GA)

- **M1.1 Formal On-Disk Format Freeze & Golden Vectors ([`FORMAT_SPEC.md`](FORMAT_SPEC.md)):**
  - Froze `SSVC` v1, FastCDC v2020 (`64 KiB` / `256 KiB` / `1 MiB`, `max_single_file_bytes = 0`), `SSVE` v1 (exact legacy KDF/AAD literals + `KDF_ROUNDS = 20_000`), `SSV1` Ed25519 offline licenses (epoch `2`), and `manifest.sqlite` additive-only `v1.x` contract (`schema_version = 2`).
  - Read-only schema probe refuses `schema_version >= 200` non-destructively (`SsvError::UnsupportedSchemaVersion`); atomic `0600` pre-migration backup (`manifest.sqlite.bak-v<v>`) written before transactional additive migration.
  - Committed binary golden vectors under `crates/sync-safe-core/tests/fixtures/golden_v1/` verified by `golden_vectors.rs` and `scripts/verify_ssve_standalone.py`.
- **M1.2 Automated 50-Point `SIGKILL` / `TerminateProcess` Chaos Harness:**
  - Opt-in `chaos-test` feature (NOT in `default`; CI enforces `0` `SSV_CHAOS_POINT` symbols in default release binaries).
  - 50 named fault points across `chunk_store.rs` (`15`), `snapshot.rs::create_snapshot` (`10`), `snapshot.rs::run_gc` (`10`), `restore.rs::execute_restore_job` (`10`), and `replica.rs::push_replica` (`5`).
  - Multi-OS matrix in `.github/workflows/chaos-ci.yml`.
- **M1.3 Standalone CLI Disaster Recovery ([`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)):**
  - `ssv recover-standalone` recovers directly from `SSVE` v1 replicas (local/NAS/USB, or S3/R2/WebDAV with `--features s3-replica`) with zero prior `manifest.sqlite`, zero daemon, zero GUI, and zero license key.
  - Independent Python reference verifier `scripts/verify_ssve_standalone.py`.
- **M1.4 Track A — Consumer Pro GA UX & Obsidian Companion `v1.0.0`:**
  - Saved restore presets (`restore_presets` table, CLI, `ssvd` IPC, Tauri, and `BulkRestoreWindow` UI).
  - Replica scrub reminders (`last_verified_at`, overdue badge, Verify Replica button) and per-root storage visualizer bar (`TrayPopover`).
  - Offline turnkey BYO cloud setup wizard (Cloudflare R2, Backblaze B2, AWS S3, Nextcloud/Synology WebDAV) generating exact CLI commands with zero network in default build.
  - Obsidian plugin `v1.0.0` deep-link `sync-safe-vault://conflicts/<conflict_id>` wired directly into `ConflictDrawer.tsx` 3-way merge view.
  - Added [`SECURITY.md`](SECURITY.md), [`SUPPORT.md`](SUPPORT.md), and [`CHANGELOG.md`](CHANGELOG.md).

## What's New in v0.5.0

- **Opt-In Feature `s3-replica` (`default = []`) — BYO Encrypted Cloud Replica:**
  - Compiles strictly behind `--features s3-replica` using lean `ureq` + `rustls` (pure-Rust TLS, **NO OpenSSL**, **NO `aws-sdk-s3`**), `hmac`, `sha2`, `quick-xml`, and `url`.
  - Default `sync-safe-core`, `ssvd`, and `ssv` remain **100% zero HTTP/TLS dependencies** (enforced by CI `cargo tree` gate on both default and `--no-default-features`, plus `zero_outbound_network_code_invariant()`).
  - Supports **AWS S3 / MinIO / B2 S3 / Wasabi** (real SigV4 signing), **Cloudflare R2** (`auto` region), and **WebDAV** (RFC 4918 `MKCOL`/`HEAD`/`PUT`/`GET`/`PROPFIND`/`DELETE`).
  - Fixes the former `100_000` snapshot cap with keyset-paginated manifest export (`list_snapshots_all_paginated`) and streams objects `> 5 MiB` via resumable `5 MiB` S3 multipart uploads checkpointed in SQLite `replica_multipart_uploads` (zero 4 MiB ceiling!).
  - Opaque `derive_remote_chunk_id()` object keys + `SSVE` v1 `XChaCha20-Poly1305` encryption with chunk-hash AAD; zero plaintext filenames or contents leave the device.
  - Credentials stored solely via OS Keyring / `0600` fallback file (`replica.creds`), **never** in `manifest.sqlite`, `config.toml`, logs, or diagnostics.
- **Linux FreeDesktop Trash, `systemd --user` & Obsidian Community Plugin `v0.5.0`:**
  - Cross-platform FreeDesktop Trash parser (`~/.local/share/Trash/info/*.trashinfo` + `files/*`, RFC 3986 UTF-8 `Path=` decoding, ISO-8601 `DeletionDate=`, `payload_missing` detection).
  - `packaging/linux/ssvd.service` (`Restart=on-failure`, `MemoryMax=128M`, `Nice=10`, `IOSchedulingClass=idle`) and `packaging/linux/sync-safe-vault.desktop` (`x-scheme-handler/sync-safe-vault`).
  - Dual-feature CI/release matrix (`.github/workflows/{ci,release}.yml`) including Linux package artifacts.
  - `plugins/obsidian-sync-safe/` `v0.5.0`: `versions.json`, `LICENSE`, bilingual `README.md`, `isDesktopOnly: true`, and status-bar click deep link (`sync-safe-vault://conflicts`).
- **Offline Ed25519 Key Rotation (`epoch 2`), `$29` Storefront Template & Tray UI:**
  - Rotated `EMBEDDED_PUBLIC_KEY_BYTES` away from the retired RFC 8032 test vector #1 (`epoch 1` tokens are explicitly rejected!). Added optional `key_epoch` and `edition` fields on `LicensePayload`. Reading & restoring snapshots stays permanently free (`read_restore_unlocked = true`).
  - Zero-bloat bilingual static storefront template (`storefront/index.html`) and conversion-gate record (`docs/v0.5-conversion-gate.md`, **PENDING** live 5,000-install cohort data).
  - Tray UI Settings modal gains BYO Encrypted Replica status and `$29` Lifetime overview with **100% `en`/`zh-CN` i18n parity**.

## Build & Verify

```bash
cd projects/sync-safe-vault

# 1. Default zero-network build & tests (0 ignored)
cargo test --workspace

# 2. Enforce zero HTTP/TLS dependencies in default & --no-default-features
cargo tree -p sync-safe-core -e normal
cargo tree -p sync-safe-core --no-default-features -e normal

# 3. Opt-in s3-replica tests (in-process mock S3/R2/WebDAV + >6 MiB multipart resume + credential hygiene)
cargo test --workspace --features s3-replica

# 4. Release binaries (default + opt-in s3-replica)
cargo build --release --workspace
cargo build --release -p ssv -p ssvd --features s3-replica

# 5. Obsidian plugin & Tray UI (i18n parity + build + Tauri <= 15 MiB)
node --check plugins/obsidian-sync-safe/main.js
cd apps/tray-ui && npm ci && npm run check-i18n && npm run build
cargo build --release --manifest-path src-tauri/Cargo.toml
```

## BYO Encrypted Replica CLI Usage (`--features s3-replica`)

```bash
# Local / NAS / USB directory (supported in default zero-network build)
ssv replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."

# Cloudflare R2 (auto region, requires s3-replica build; secrets read from env/keyring only)
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" \
  --bucket my-vault --prefix macbook

# Push, verify & pull
ssv replica push
ssv replica verify
ssv replica pull --restore-to /path/to/recovered
```

## Linux `systemd --user` Setup

```bash
mkdir -p ~/.config/systemd/user ~/.local/share/applications
cp packaging/linux/ssvd.service ~/.config/systemd/user/ssvd.service
cp packaging/linux/sync-safe-vault.desktop ~/.local/share/applications/
systemctl --user daemon-reload && systemctl --user enable --now ssvd.service
```

## Workspace Structure

- `crates/sync-safe-core/` — FastCDC + BLAKE3 + zstd streaming store (`SSVC` v1), SQLite WAL manifest + `replica_multipart_uploads`, cross-platform IPC transport, Trash/Recycle Bin/FreeDesktop Trash adapters, conflict quarantine + 3-way merge, `SSVE` v1 replica, opt-in `replica_remote/` (`#[cfg(feature = "s3-replica")]`), offline Ed25519 license (`epoch 2`), `doctor`, diagnostics.
- `crates/sync-safe-ffi/` — Embeddable C-ABI autosave SDK (`include/sync_safe_vault.h`).
- `crates/ssvd/` & `crates/ssv/` — Background daemon and CLI (both default zero-network and `--features s3-replica`).
- `plugins/obsidian-sync-safe/` — Zero-dependency Obsidian companion plugin (`v0.5.0`).
- `apps/tray-ui/` — Tauri v2 + Preact/TypeScript/Vite tray UI (`en` + `zh-CN`).
- `packaging/` — Homebrew Cask, WinGet manifests, and Linux `systemd --user` / `.desktop` files.
- `storefront/index.html` — Static zero-tracking `$29` lifetime checkout template.
- `docs/v0.5-conversion-gate.md` — 5,000-install conversion gate spec (pending live cohort data).

> **Post-Push Release Items (Pending External Resources):**
> - Real air-gapped Ed25519 production private key + Merchant-of-Record checkout (Stripe / Lemon Squeezy / Paddle) must be provisioned before accepting live `$29` orders (only the rotated epoch-2 public key is committed).
> - Obsidian Community Plugin PR submission to `obsidianmd/obsidian-releases` and live 5,000-install conversion gate tracking run post-release.
> - Apple Developer ID notarization, Windows Authenticode signing, and full 24h 50k-file macOS/Windows/Linux soak run on dedicated CI/release runners.
