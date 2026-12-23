# `sync-safe-vault` (v1.1.0)

> **Languages:** **English** · [简体中文](./README.zh-CN.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md)

Local-first, zero-subscription **desktop app (`SyncSafeVault`, Tauri v2 + Preact/Vite)**, daemon (`ssvd`), CLI (`ssv`), Rust core (`sync-safe-core`), embeddable C-ABI SDK (`sync-safe-ffi`), and Obsidian companion plugin (`obsidian-sync-safe` v1.0.0) protecting Obsidian vaults, WPS/Office drafts, CapCut/剪映 desktop projects, scanned PDFs, and cloud-synced workspaces from silent disconnects, mid-edit crashes, and destructive bulk deletions.

- **Auto-discovery & per-folder toggles:** Detects installed local apps across **13 curated recipes** plus custom folders so you can enable/disable monitoring in one click (with one-click **Install `ssv` to PATH** in Settings).
- **5 UI Languages & 5 Theme Modes:** `English`, `简体中文`, `日本語`, `한국어`, `Español` · `Follow System`, `Warm Stone`, `Archival Slate`, `Manuscript Sepia`, `Evergreen Night`.
- **Zero cloud accounts · Zero credentials · Zero outbound HTTP/TLS dependencies or network entitlements in default `sync-safe-core`, `ssvd`, `ssv`, and `SyncSafeVault`.**

## Purpose

Cloud-sync clients (iCloud, OneDrive, Dropbox) frequently fail silently, overwrite notes during offline edits, drop large files, or leave users digging through Trash manually after bulk deletions. **`sync-safe-vault`** adds a decade-durable local safety net—streaming FastCDC + BLAKE3 + zstd snapshots (`SSVC` v1), conflict quarantine with 3-way merge, cursor-paged bulk Trash restoration, and optional encrypted BYO replicas (`SSVE` v1)—that always lets you read and restore offline forever, even without a GUI or vendor server.

## Use Cases

1. **Auto-discover and protect local app folders in seconds:** Scan 13 curated note, office, creative, and cloud-drive recipes, pick exactly which detected vaults or folders to watch, or add custom directories.
2. **Catch silent cloud disconnects in Obsidian & Office:** Monitor folder heartbeats and cloud-only (dataless) files, pin pre-incident snapshots automatically, and receive local alerts before data diverges.
3. **Resolve sync conflicts without losing edits:** Quarantine colliding copies in `.ssv-conflicts/`, deep-link directly from Obsidian (`sync-safe-vault://conflicts/<id>`), inspect unified diffs, and run 3-way Markdown merges.
4. **Bulk-restore thousands of deleted files:** Cursor-page across macOS Trash, Windows Recycle Bin (`$I*`/`$R*`), Linux FreeDesktop Trash, and snapshot diffs (`15,000+` items, zero `OFFSET`), save reusable restore presets, and verify BLAKE3 integrity on restore.
5. **Maintain zero-knowledge off-site backups:** Push `XChaCha20-Poly1305` (`SSVE` v1) encrypted replicas to local/NAS/USB drives (default zero-network build) or Cloudflare R2 / Backblaze B2 / AWS S3 / WebDAV (opt-in `--features s3-replica`, resumable `5 MiB` multipart uploads).
6. **Recover archives decades later with zero vendor dependency:** Use `ssv recover-standalone` or the zero-dependency Python reference verifier ([`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py)) with only `replica.key` (or passphrase + `replica.salt`).

## Curated App Recipes (13 Auto-Detected + Custom Folders)

| Category | Recipe IDs | Apps / Folders |
| :--- | :--- | :--- |
| **Notes** (4) | `obsidian`, `notion-local`, `logseq`, `typora` | Obsidian Vault, Notion Local Exports, Logseq Graph, Typora Markdown |
| **Office** (2) | `wps-office`, `ms-office` | WPS Office Recovery & Drafts, Microsoft Office AutoRecovery |
| **Creative** (2) | `capcut-cn`, `blender` | CapCut CN / 剪映专业版, Blender Projects & Autosaves |
| **Cloud Drives** (4) | `icloud-drive`, `google-drive`, `onedrive`, `dropbox` | iCloud Drive, Google Drive, OneDrive, Dropbox |
| **Custom** (1) | `scan-folder` | Scanned PDF & Document Landing Folder (plus any user-selected path) |

## Screenshots

| Desktop App (`SyncSafeVault` v1.1.0): Auto-detected apps & per-folder toggles | Desktop App: Overview & Health, storage visualizer & alerts |
| :---: | :---: |
| ![SyncSafeVault desktop Apps & Folders view showing 13 recipes and per-folder toggles](docs/screenshots/desktop-apps.png) | ![SyncSafeVault desktop Overview & Health view showing alerts, storage share, and watched folders](docs/screenshots/desktop-overview.png) |

| Tray popover: alerts, storage share, scrub reminder & quick actions | Conflict Quarantine (Obsidian deep-link → 3-way merge view) |
| :---: | :---: |
| ![SyncSafeVault tray popover showing storage share, scrub reminder, and watched folders](docs/screenshots/tray-popover.png) | ![SyncSafeVault Conflict Quarantine view showing unified diff and 3-way merge controls](docs/screenshots/conflict-quarantine.png) |

| Bulk Restore window: saved presets, extension/source filters & cursor-paged Trash index |
| :---: |
| ![SyncSafeVault Bulk Restore window with 15,000 indexed items, presets, and filters](docs/screenshots/bulk-restore-presets.png) |

## Examples

### 1. Auto-Discover & Apply App Recipes (`ssv recipe`)
```bash
ssv recipe list
ssv recipe detect
ssv recipe apply obsidian
```

### 2. Watch a Folder, Snapshot & Save a Restore Preset
```bash
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')

ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"
ssv --store /tmp/ssv-demo/store restore presets
```

### 3. Encrypted Local / NAS Replica & Air-Gapped Disaster Recovery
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

### 4. BYO Cloud Replica (`--features s3-replica`, Opt-In)
```bash
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" \
  --bucket my-vault --prefix macbook

ssv replica push
ssv replica verify
ssv replica pull --restore-to /path/to/recovered
```

## Pre-Built Multi-Platform Releases (`v1.1.0`)

Download desktop packages and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/qjx12388/sync-safe-vault/releases) (zero outbound network entitlements/dependencies in default builds):

- **macOS (Apple Silicon):** `SyncSafeVault-1.1.0-arm64.dmg`
- **macOS (Intel):** `SyncSafeVault-1.1.0-x86_64.dmg`
- **Windows x64:** `SyncSafeVault-1.1.0-windows-x64.zip`
- **Linux x64:** `SyncSafeVault-1.1.0-linux-x86_64.tar.gz`
- **Checksums:** `SHA256SUMS.txt`

## What's New in v1.1.0

- **Desktop App (`SyncSafeVault`, Tauri v2 + Preact/Vite):** Full-window desktop interface retaining CLI mode (`ssv` & `ssvd`) with one-click `Install ssv to PATH` symlink in Settings.
- **Automatic Local App Discovery:** Scans 13 curated app recipes with category filters, per-folder enable/disable toggles, `Enable All Detected`, and custom folder support.
- **5 UI Languages & 5 Theme Modes:** `English`, `简体中文`, `日本語`, `한국어`, `Español` · `Follow System`, `Warm Stone`, `Archival Slate`, `Manuscript Sepia`, `Evergreen Night`.
- **Cross-Platform Packaging:** macOS `arm64`/`x86_64` DMGs, Windows `x64` `.zip`, Linux `x86_64` `.tar.gz`, with Tauri `custom-protocol` and IPC CSP verified.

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

# 4. Obsidian plugin, Desktop UI (5-language parity) & macOS DMG
node --check plugins/obsidian-sync-safe/main.js
cd apps/tray-ui && npm ci && npm run check-i18n && npm run build
cargo build --release --manifest-path src-tauri/Cargo.toml
cd ../.. && ./scripts/build-macos-dmg.sh --version 1.1.0
```

## Linux `systemd --user` Setup

```bash
mkdir -p ~/.config/systemd/user ~/.local/share/applications
cp packaging/linux/ssvd.service ~/.config/systemd/user/ssvd.service
cp packaging/linux/sync-safe-vault.desktop ~/.local/share/applications/
systemctl --user daemon-reload && systemctl --user enable --now ssvd.service
```

## Workspace Structure

- `crates/sync-safe-core/` — `SSVC` v1 store, SQLite WAL manifest, IPC transport, Trash adapters, conflict quarantine + 3-way merge, `SSVE` v1 replica, opt-in `replica_remote/`, Ed25519 license (`epoch 2`), `recipes`, `doctor`, diagnostics.
- `crates/sync-safe-ffi/` — Embeddable C-ABI autosave SDK (`include/sync_safe_vault.h`).
- `crates/ssvd/` & `crates/ssv/` — Background daemon and CLI (default zero-network & `--features s3-replica`).
- `plugins/obsidian-sync-safe/` — Zero-dependency Obsidian companion plugin (`v1.0.0`).
- `apps/tray-ui/` — Tauri v2 + Preact/TypeScript/Vite desktop & tray UI (`en`, `zh-CN`, `ja`, `ko`, `es` · 5 themes).
- `packaging/` · `storefront/index.html` · `docs/v0.5-conversion-gate.md`

> **Post-Release Items (Pending External Resources):** Air-gapped production Ed25519 private key + Merchant-of-Record checkout, Obsidian Community Plugin PR submission, Apple Developer ID notarization / Windows Authenticode signing, and dedicated 24h 50k-file multi-OS soak runners.
