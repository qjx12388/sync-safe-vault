# Changelog

All notable changes to `sync-safe-vault` are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Semantic Versioning.

## [1.1.0] — 2026-12-23

### Added
- Upgraded Tauri v2 shell (`apps/tray-ui/`) into the full Archival Swiss Vault desktop application retaining CLI mode (`ssv` / `ssvd`) and tray controls.
- Expanded local app auto-detection to 13 supported apps/folders with per-watch enable/disable toggles.
- Added 5-language support (`en`, `zh-CN`, `ja`, `ko`, `es`) with automated i18n parity checks and 5 theme modes.
- Published multi-platform GitHub Release packages (`macOS arm64/x86_64 .dmg`, `Windows x64 .exe/.zip`, `Linux x86_64`, CLI & opt-in cloud-replica archives) with embedded `/assets/index-` verification.
- Synced 5-language READMEs with PII-free `v1.1.0` desktop screenshots.

## [1.0.0] — 2026-12-22

### Added
- **M1.1 Formal Format Freeze & Golden Vectors:**
  - Froze `SSVC` v1, FastCDC v2020 (`64 KiB` / `256 KiB` / `1 MiB`, `max_single_file_bytes = 0`), `SSVE` v1 (exact legacy KDF/AAD context literals, `KDF_ROUNDS = 20_000`), `SSV1` Ed25519 offline licenses (epoch `2`), and `manifest.sqlite` additive-only `v1.x` schema contract in `FORMAT_SPEC.md`.
  - Added read-only schema version pre-flight check refusing `schema_version >= 200` non-destructively (`SsvError::UnsupportedSchemaVersion`).
  - Added atomic `0600` pre-migration backup (`manifest.sqlite.bak-v<v>`) before transactional additive migration from `schema_version = 1` to `schema_version = 2` (`restore_presets` table + `replica_last_verified_at` meta key).
  - Committed binary golden vectors under `crates/sync-safe-core/tests/fixtures/golden_v1/` with `golden_vectors.rs` regression tests.
- **M1.2 Automated 50-Point Hard-Kill Chaos Harness:**
  - Added opt-in `chaos-test` Cargo feature (strictly excluded from `default` and release builds).
  - Wired exactly 50 distinct fault points (`chunk_01..15`, `snap_01..10`, `gc_01..10`, `restore_01..10`, `replica_01..05`) firing real `SIGKILL` (Unix) / `TerminateProcess` (Windows).
  - Added `chaos_50pt.rs` verifying crash survival, `PRAGMA quick_check == "ok"`, orphan `.tmp` cleanup, 100% BLAKE3 integrity of committed/pinned snapshots, and clean resume of restore/replica jobs.
  - Added `.github/workflows/chaos-ci.yml` enforcing chaos matrix, golden vectors, standalone DR, and zero `SSV_CHAOS_POINT` symbols in default release binaries across Linux, macOS, and Windows.
- **M1.3 Standalone CLI Disaster Recovery:**
  - Added `recover_standalone()` and `ssv recover-standalone` bypassing `manifest.sqlite`, daemon, GUI, and license checks completely (supports `--replica`, `--key-file`, `--passphrase-stdin`, `--verify-all`, `--dest`, `--snapshot`, `--all-snapshots`, `--report-out`, and opt-in S3/R2/WebDAV flags under `--features s3-replica`).
  - Added `docs/DISASTER_RECOVERY.md`, independent Python format verifier `scripts/verify_ssve_standalone.py`, and `standalone_dr.rs` (50 MiB file + nested CJK/long-path notes + 1-bit tamper failure).
- **M1.4 Track A — Consumer Pro GA UX & Obsidian Companion v1.0.0:**
  - Saved restore presets persisted in `restore_presets` (CLI, `ssvd` IPC, Tauri commands, and `BulkRestoreWindow` UI).
  - Replica scrub reminders (`last_verified_at` in `ReplicaStatus`, overdue reminder badge, and one-click Verify Replica action).
  - Per-root storage visualizer bar (`per_root_bytes` in `SnapshotSummary` and `TrayPopover` stacked bar + legend).
  - Offline turnkey BYO cloud setup wizard (`CloudWizardModal.tsx`) for Cloudflare R2, Backblaze B2, AWS S3, and Nextcloud/Synology WebDAV (zero network in default build).
  - Obsidian companion plugin `v1.0.0` deep-linking `sync-safe-vault://conflicts/<conflict_id>` directly into `ConflictDrawer.tsx`'s 3-way merge view.
  - Added `SECURITY.md`, `SUPPORT.md`, and `CHANGELOG.md`; updated `docs/v0.5-conversion-gate.md` recording user authorization for Track A v1.0 buildout.

### Hardened
- Added parent-directory `fsync` after atomic rename in `snapshot::restore_file_from_entry` and `restore::restore_single_item`.

## [0.5.0]
- Added opt-in `s3-replica` feature (S3/R2/WebDAV, 5 MiB resumable multipart uploads, OS keyring credential hygiene), FreeDesktop Trash adapter, `systemd --user` service, Obsidian plugin `v0.5.0`, Ed25519 epoch-2 key rotation, and static `$29` storefront template.

## [0.3.0]
- Added Windows native parity, cross-platform IPC transport (Unix 0600 socket / Windows Named Pipe SID DACL), `SMAppService` login item, FDA-free-first onboarding, CI/packaging, and `soak_50k`.

## [0.2.0]
- Initial baseline: Rust core (`SSVC` v1, FastCDC + BLAKE3 + zstd, `SSVE` v1 local replica), `ssvd`/`ssv`, Tauri v2 tray UI (`en`/`zh-CN`), 3-way conflict merge, and `sync-safe-ffi`.
