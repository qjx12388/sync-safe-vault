# `sync-safe-vault` (v0.2)

Local-first, zero-subscription desktop daemon (`ssvd`), CLI (`ssv`), Rust core (`sync-safe-core`), embeddable C-ABI SDK (`sync-safe-ffi`), Obsidian companion plugin (`obsidian-sync-safe`), and Tauri v2 menu-bar/tray app (`SyncSafeVault`) protecting Obsidian vaults, WPS/Office drafts, CapCut/剪映 desktop projects, scanned PDFs, and cloud-synced workspaces from silent disconnects, mid-edit crashes, and destructive bulk deletions.

**Zero cloud accounts · Zero credentials · Zero outbound HTTP/TLS dependencies in default `sync-safe-core`.**

## Workspace Structure

- `crates/sync-safe-core/` — FastCDC + BLAKE3 + zstd streaming content-addressed chunk store (`SSVC` header, zero 4 MiB ceiling), SQLite WAL + `synchronous=FULL` manifest, `notify` watcher + `2s`/`15s` debouncer, health probes (`SF_DATALESS`, heartbeat mtime, process liveness), burst watchdog + auto-pinning, two-phase mark-and-sweep GC, macOS `~/.Trash` + Windows `$I*` v1/v2 indexer (keyset cursor pagination), resumable atomic bulk restorer, conflict quarantine + **3-way Markdown merge**, **client-side `XChaCha20-Poly1305` encrypted BYO replica (`SSVE` v1)**, **curated app recipes**, macOS `SUN_LEN`-safe socket resolution (`socket.path`), `doctor`, offline Ed25519 license verification, redacted diagnostics.
- `crates/sync-safe-ffi/` — Embeddable C-ABI autosave SDK (`rlib`, `staticlib`, `cdylib`) with `include/sync_safe_vault.h` for desktop/mobile app integration.
- `crates/ssvd/` — Background daemon hosting watcher/probe loops and an owner-only Unix domain socket (`0600`) length-prefixed NDJSON JSON-RPC 2.0 server (including `replica.status|push|verify`, `conflicts.merge_preview`, and deep-path socket fallback).
- `crates/ssv/` — Complete CLI (`doctor`, `watch`, `health`, `snapshot`, `alerts`, `trash`, `restore`, `conflicts`, `replica`, `recipe`, `config`, `license`, `export-diagnostics`).
- `plugins/obsidian-sync-safe/` — Zero-dependency Obsidian desktop companion plugin writing `.obsidian/ssv-heartbeat.json` every 30s and displaying `.ssv-conflicts/` count in the status bar.
- `apps/tray-ui/` — Lean Tauri v2 + Preact/TypeScript/Vite tray/menu-bar companion app (`en` + `zh-CN` i18n, tray popover, virtualized bulk restorer, conflict diff drawer with **3-way merge**, 3-step onboarding).

## Build

Prerequisites: Rust 1.82+ (`cargo`), Node 20+ (`npm`), `cmake`, `clang`, macOS `iconutil` (for `.icns`).

```bash
cd projects/sync-safe-vault

# 1. Build release Rust workspace binaries (ssvd, ssv, sync-safe-ffi)
cargo build --release --workspace

# 2. Build Tauri v2 frontend dist/
cd apps/tray-ui
npm install
npm run build

# 3. Build Tauri v2 native macOS binary
cargo build --release --manifest-path src-tauri/Cargo.toml
```

## Test

```bash
cargo test --workspace
```

Included integration/stress suites (`crates/sync-safe-core/tests/` & `crates/sync-safe-ffi/tests/`):
1. `stress_15k.rs` — 15,000-file bulk delete, burst alert + auto-pin, keyset cursor pagination (zero `OFFSET`), dry-run, mid-job pause at 7,500, clean resume, 100% BLAKE3 parity.
2. `large_file.rs` — 50 MiB YAML snapshot & restore proving zero 4 MiB ceiling, FastCDC chunking, zstd compression, dedup, and BLAKE3 parity.
3. `disconnect_conflict.rs` — Simulated Obsidian silent disconnect, offline suppression, `.ssv-conflicts/` quarantine, unified diff, and `local`/`incoming`/`both` resolution retaining the losing copy in snapshots.
4. `crash_recovery.rs` — Orphan `.tmp` cleanup, `PRAGMA quick_check == "ok"`, intact prior snapshots, pinned-snapshot GC protection.
5. `trash_license_net.rs` — Windows `$I*` v1/v2 binary fixtures (including CJK UTF-16LE & orphaned `$R*`), Trash restore, offline Ed25519 license verification, and zero-outbound-network source check.
6. `v02_features.rs` — Deep-path (`>110` bytes) macOS `SUN_LEN` socket fallback + `0600` `socket.path` discovery, `XChaCha20-Poly1305` `SSVE` replica encrypt/push/pull/tamper-reject + zero plaintext leak audit, 3-way Markdown clean merge + collision markers + all-3-versions-preserved, and macOS/Windows recipe auto-detect/apply.
7. `ffi_roundtrip.rs` — End-to-end `extern "C"` checkpoint/restore/error/null-safety verification across `sync-safe-ffi`.

## CLI Quickstart

```bash
SSV=./target/release/ssv

# Free sync-health & integrity check (no account required)
$SSV doctor

# Discover & apply curated app recipes (obsidian | capcut-cn | wps-office | scan-folder)
$SSV recipe list
$SSV recipe detect
$SSV recipe apply obsidian --path ~/Documents/MyVault

# Take a manual snapshot & check status
$SSV snapshot create <watch-id> --reason manual --pin
$SSV snapshot status
$SSV snapshot list <watch-id>

# Conflict quarantine & 3-way Markdown merge
$SSV conflicts list --open
$SSV conflicts merge-preview <conflict-id>
$SSV conflicts resolve <conflict-id> --keep merged

# Client-side encrypted BYO replica (XChaCha20-Poly1305 SSVE v1, local/NAS/USB directory)
SSV_REPLICA_PASSPHRASE="strong-passphrase" $SSV replica configure --backend local-dir --path /Volumes/NAS/ssv-replica
$SSV replica push
$SSV replica verify
$SSV replica pull --restore-to ~/RestoredFromReplica

# Bulk Trash / Recycle Bin scan & dry-run restore
$SSV trash scan trash
$SSV restore --source trash --dest ~/Recovered --on-conflict rename --dry-run
$SSV restore --source trash --dest ~/Recovered --on-conflict rename --apply

# Export redacted diagnostics (no file contents; paths omitted by default)
$SSV export-diagnostics

# Run background daemon (owner-only 0600 Unix socket IPC; auto-redirects when path > 96 bytes)
./target/release/ssvd --store ~/Library/Application\ Support/SyncSafeVault
```

## Obsidian Companion Plugin

Copy `plugins/obsidian-sync-safe/` (`manifest.json`, `main.js`, `README.md`) into `<your-vault>/.obsidian/plugins/obsidian-sync-safe/`, enable **SyncSafeVault Companion** in Obsidian settings, and pair with `ssv recipe apply obsidian --path <your-vault>`.

## Embeddable C-ABI Autosave SDK (`sync-safe-ffi`)

Include [`crates/sync-safe-ffi/include/sync_safe_vault.h`](./crates/sync-safe-ffi/include/sync_safe_vault.h) and link `target/release/libsync_safe_ffi.{a,dylib}`:

```c
SsvStoreHandle *h = ssv_store_open("/path/to/store", "/path/to/app_drafts");
char *snap_id = ssv_checkpoint_file(h, "doc/page1.pdf", bytes, len);
if (snap_id) {
    ssv_free_string(snap_id);
}
if (ssv_restore_latest(h, "doc/page1.pdf", "/path/to/recovered.pdf") != 0) {
    fprintf(stderr, "restore error: %s\n", ssv_last_error());
}
ssv_store_close(h);
```

## Launch Tauri Tray App

After building `apps/tray-ui/dist` and `apps/tray-ui/src-tauri`:

```bash
./apps/tray-ui/src-tauri/target/release/sync-safe-vault-tray
```

Click the menu-bar icon to toggle the popover, open **Bulk Restore** or **Conflicts** (with **Preview Merge** & **Merge (3-Way)**), switch live between `English` and `简体中文`, or complete the 3-step no-account onboarding.
