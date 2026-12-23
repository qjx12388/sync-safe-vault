# `sync-safe-vault` (v1.0.0)

> **Languages:** **English** · [简体中文](./README.zh-CN.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md)

Local-first, zero-subscription desktop daemon (`ssvd`), CLI (`ssv`), Rust core (`sync-safe-core`), embeddable C-ABI SDK (`sync-safe-ffi`), Obsidian companion plugin (`obsidian-sync-safe` v1.0.0), and Tauri v2 menu-bar/tray app (`SyncSafeVault`) protecting Obsidian vaults, WPS/Office drafts, CapCut/剪映 desktop projects, scanned PDFs, and cloud-synced workspaces from silent disconnects, mid-edit crashes, and destructive bulk deletions.

**Zero cloud accounts · Zero credentials · Zero outbound HTTP/TLS dependencies in default `sync-safe-core`, `ssvd`, and `ssv`.**

## Purpose

Cloud-sync clients (iCloud, OneDrive, Dropbox) frequently fail silently, overwrite notes during offline edits, drop large files, or leave users digging through Trash manually after bulk deletions. **`sync-safe-vault`** adds a decade-durable local safety net—streaming FastCDC + BLAKE3 + zstd snapshots (`SSVC` v1), conflict quarantine with 3-way merge, cursor-paged bulk Trash restoration, and optional encrypted BYO replicas (`SSVE` v1)—that always lets you read and restore offline forever, even without a GUI or vendor server.

## Use Cases

1. **Catch silent cloud disconnects in Obsidian & Office:** Monitor folder heartbeats and cloud-only (dataless) files, pin pre-incident snapshots automatically, and receive local alerts before data diverges.
2. **Resolve sync conflicts without losing edits:** Quarantine colliding copies in `.ssv-conflicts/`, deep-link directly from Obsidian (`sync-safe-vault://conflicts/<id>`), inspect unified diffs, and run 3-way Markdown merges.
3. **Bulk-restore thousands of deleted files:** Cursor-page across macOS Trash, Windows Recycle Bin (`$I*`/`$R*`), Linux FreeDesktop Trash, and snapshot diffs (`15,000+` items, zero `OFFSET`), save reusable restore presets, and verify BLAKE3 integrity on restore.
4. **Maintain zero-knowledge off-site backups:** Push `XChaCha20-Poly1305` (`SSVE` v1) encrypted replicas to local/NAS/USB drives (default zero-network build) or Cloudflare R2 / Backblaze B2 / AWS S3 / WebDAV (opt-in `--features s3-replica`, resumable `5 MiB` multipart uploads).
5. **Recover archives decades later with zero vendor dependency:** Use `ssv recover-standalone` or the zero-dependency Python reference verifier ([`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py)) with only `replica.key` (or passphrase + `replica.salt`).

## Screenshots

| Tray popover: alerts, storage share, scrub reminder & quick actions | Conflict Quarantine (Obsidian deep-link → 3-way merge view) |
| :---: | :---: |
| ![SyncSafeVault tray popover showing storage share, scrub reminder, and watched folders](docs/screenshots/tray-popover.png) | ![SyncSafeVault Conflict Quarantine view showing unified diff and 3-way merge controls](docs/screenshots/conflict-quarantine.png) |

| Bulk Restore window: saved presets, extension/source filters & cursor-paged Trash index |
| :---: |
| ![SyncSafeVault Bulk Restore window with 15,000 indexed items, presets, and filters](docs/screenshots/bulk-restore-presets.png) |

## Examples

### 1. Watch a Folder, Snapshot & Save a Restore Preset
```bash
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')

ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"
ssv --store /tmp/ssv-demo/store restore presets
```

### 2. Encrypted Local / NAS Replica & Air-Gapped Disaster Recovery
```bash
# Default zero-network build supports local / NAS / USB directories
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify

# Standalone DR (zero GUI, zero manifest.sqlite, zero daemon, zero license key)
ssv recover-standalone \
  --replica /Volumes/NAS/ssv-backup \
  --key-file /tmp/ssv-demo/store/replica.key \
  --verify-all \
  --dest /tmp/ssv-demo/recovered

# Independently verify golden fixtures or a replica using pure Python stdlib
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1
python3 scripts/verify_ssve_standalone.py --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key
```

### 3. BYO Cloud Replica (`--features s3-replica`, Opt-In)
```bash
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" \
  --bucket my-vault --prefix macbook

ssv replica push
ssv replica verify
ssv replica pull --restore-to /path/to/recovered
```

## What's New in v1.0.0 (Shared Durability Core + Track A Consumer Pro GA)

- **M1.1 Formal On-Disk Format Freeze & Golden Vectors ([`FORMAT_SPEC.md`](FORMAT_SPEC.md)):** Froze `SSVC` v1, FastCDC v2020 (`64 KiB` / `256 KiB` / `1 MiB`, `max_single_file_bytes = 0`), `SSVE` v1 (exact legacy KDF/AAD literals + `KDF_ROUNDS = 20_000`), `SSV1` Ed25519 offline licenses (epoch `2`), and `manifest.sqlite` additive-only `v1.x` contract (`schema_version = 2`, non-destructive refusal for `>= 200`, `0600` pre-migration backup).
- **M1.2 Automated 50-Point `SIGKILL` / `TerminateProcess` Chaos Harness:** Opt-in `chaos-test` feature (NOT in `default`; release builds have `0` `SSV_CHAOS_POINT` symbols). Covers `chunk_store` (`15`), `create_snapshot` (`10`), `run_gc` (`10`), `execute_restore_job` (`10`), and `push_replica` (`5`).
- **M1.3 Standalone CLI Disaster Recovery ([`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)):** `ssv recover-standalone` + zero-dependency Python verifier `scripts/verify_ssve_standalone.py`.
- **M1.4 Track A — Consumer Pro GA UX & Obsidian Companion `v1.0.0`:** Saved restore presets, replica scrub reminders, per-root storage visualizer, offline BYO cloud setup wizard, Obsidian deep-link `sync-safe-vault://conflicts/<conflict_id>` wired into `ConflictDrawer.tsx`, plus [`SECURITY.md`](SECURITY.md), [`SUPPORT.md`](SUPPORT.md), and [`CHANGELOG.md`](CHANGELOG.md).

## Build & Verify

```bash
# 1. Default zero-network build & tests + zero HTTP/TLS crate check
cargo test --workspace
cargo tree -p sync-safe-core -e normal

# 2. Opt-in s3-replica tests & 50-point SIGKILL chaos matrix
cargo test --workspace --features s3-replica
cargo test -p sync-safe-core --features chaos-test --test chaos_50pt

# 3. Release binaries (verify 0 chaos symbols in default release)
cargo build --release --workspace
cargo build --release -p ssv -p ssvd --features s3-replica
strings target/release/ssv target/release/ssvd | grep -c SSV_CHAOS_POINT || true

# 4. Obsidian plugin, Tray UI (i18n parity + build <= 15 MiB) & macOS DMG
node --check plugins/obsidian-sync-safe/main.js
cd apps/tray-ui && npm ci && npm run check-i18n && npm run build
cargo build --release --manifest-path src-tauri/Cargo.toml
```

## Linux `systemd --user` Setup

```bash
mkdir -p ~/.config/systemd/user ~/.local/share/applications
cp packaging/linux/ssvd.service ~/.config/systemd/user/ssvd.service
cp packaging/linux/sync-safe-vault.desktop ~/.local/share/applications/
systemctl --user daemon-reload && systemctl --user enable --now ssvd.service
```

## Workspace Structure

- `crates/sync-safe-core/` — `SSVC` v1 store, SQLite WAL manifest, IPC transport, Trash adapters, conflict quarantine + 3-way merge, `SSVE` v1 replica, opt-in `replica_remote/`, Ed25519 license (`epoch 2`), `doctor`, diagnostics.
- `crates/sync-safe-ffi/` — Embeddable C-ABI autosave SDK (`include/sync_safe_vault.h`).
- `crates/ssvd/` & `crates/ssv/` — Background daemon and CLI (default zero-network & `--features s3-replica`).
- `plugins/obsidian-sync-safe/` — Zero-dependency Obsidian companion plugin (`v1.0.0`).
- `apps/tray-ui/` — Tauri v2 + Preact/TypeScript/Vite tray UI (`en` + `zh-CN`).
- `packaging/` · `storefront/index.html` · `docs/v0.5-conversion-gate.md`

> **Post-Release Items (Pending External Resources):** Air-gapped production Ed25519 private key + Merchant-of-Record checkout, Obsidian Community Plugin PR submission, Apple Developer ID notarization / Windows Authenticode signing, and dedicated 24h 50k-file multi-OS soak runners.
