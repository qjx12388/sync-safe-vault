# `sync-safe-vault` (v0.3.0)

Local-first, zero-subscription desktop daemon (`ssvd`), CLI (`ssv`), Rust core (`sync-safe-core`), embeddable C-ABI SDK (`sync-safe-ffi`), Obsidian companion plugin (`obsidian-sync-safe`), and Tauri v2 menu-bar/tray app (`SyncSafeVault`) protecting Obsidian vaults, WPS/Office drafts, CapCut/剪映 desktop projects, scanned PDFs, and cloud-synced workspaces from silent disconnects, mid-edit crashes, and destructive bulk deletions.

**Zero cloud accounts · Zero credentials · Zero outbound HTTP/TLS dependencies in default `sync-safe-core`, `ssvd`, and `ssv`.**

## What's New in v0.3.0

- **Cross-Platform IPC Transport (`crates/sync-safe-core/src/ipc_transport.rs`):** `#[cfg(unix)]` preserves owner-only `0600` Unix domain sockets + macOS `SUN_LEN` `socket.path` redirect; `#[cfg(windows)]` adds owner-only Named Pipe `\\.\pipe\sync-safe-vault-<sid>` via `tokio::net::windows::named_pipe` with explicit SDDL `D:(A;;GA;;;<SID>)` DACL and `reject_remote_clients(true)`.
- **Windows Native Parity:** Fixed-drive `$Recycle.Bin\<SID>` enumeration + `\\?\` extended-length path normalization (`normalize_windows_long_path()`), real local-only `GetAdaptersAddresses` network check (zero outbound sockets), `CreateToolhelp32Snapshot` process liveness probe, and bounded exponential retry (`100 ms`, `500 ms`, `2 s`) on transient sharing/lock violations (`ERROR_SHARING_VIOLATION` / `ERROR_LOCK_VIOLATION`).
- **24-Hour Stability Hardening:** SQLite `PRAGMA cache_size = -4000` (~4 MiB page cache cap) + periodic idle `PRAGMA wal_checkpoint(PASSIVE)` to prevent RSS creep, plus redacted `os_version`, `ipc_transport`, `fda_granted`, `install_channel`, and `soak_uptime_sec` fields in diagnostics bundles.
- **macOS Native UX & `SMAppService`:** Tray popover (`decorations: false`, hidden when launched with `--autostart`, clean menu-bar toggle), `ssvd` IPC delegation with seamless embedded `sync-safe-core` fallback, `SMAppService` Login Item helper (`login_item.rs`, exposed in `doctor` & onboarding), Hardened Runtime zero-network `entitlements.plist`, and `LSUIElement: true` `Info.plist`.
- **FDA-Free-First Onboarding:** Step 1 selects non-FDA folders and runs `doctor` immediately; Step 2 guides optional Full Disk Access for `~/.Trash` & iCloud with a 1-click `x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles` link and live re-check (`100%` `en`/`zh-CN` parity).
- **CI Matrix, Packaging & Soak Harness:** `.github/workflows/{ci,release}.yml`, Homebrew Cask (`packaging/homebrew/sync-safe-vault.rb`), WinGet manifests (`packaging/winget/`), compressed UDZO `.dmg` builder (`scripts/build-macos-dmg.sh` enforcing `<= 15 MiB`), and repeatable `soak_50k` harness (`crates/sync-safe-core/examples/soak_50k.rs`).

## Workspace Structure

- `crates/sync-safe-core/` — FastCDC + BLAKE3 + zstd streaming content-addressed chunk store (`SSVC` v1, zero 4 MiB ceiling), SQLite WAL + `synchronous=FULL` + `cache_size = -4000` manifest, cross-platform IPC transport, `notify` watcher + `2s`/`15s` debouncer, health probes, burst watchdog + auto-pinning, two-phase GC, macOS `~/.Trash` + Windows `$Recycle.Bin` (`$I*` v1/v2 + `\\?\`), resumable atomic bulk restorer, conflict quarantine + 3-way Markdown merge, `XChaCha20-Poly1305` encrypted BYO replica (`SSVE` v1), curated app recipes, `doctor`, offline Ed25519 license verification, redacted diagnostics.
- `crates/sync-safe-ffi/` — Embeddable C-ABI autosave SDK (`rlib`, `staticlib`, `cdylib`) with `include/sync_safe_vault.h`.
- `crates/ssvd/` — Background daemon hosting watcher/probe/checkpoint loops and owner-only IPC JSON-RPC 2.0 server.
- `crates/ssv/` — Complete CLI (`doctor`, `watch`, `health`, `snapshot`, `alerts`, `trash`, `restore`, `conflicts`, `replica`, `recipe`, `config`, `license`, `export-diagnostics`).
- `plugins/obsidian-sync-safe/` — Zero-dependency Obsidian desktop companion plugin (`v0.2.0`).
- `apps/tray-ui/` — Tauri v2 + Preact/TypeScript/Vite menu-bar/tray app (`en` + `zh-CN` i18n, FDA-free-first onboarding, `SMAppService` helper, `ssvd` IPC delegation).
- `packaging/` — Homebrew Cask formula & WinGet manifest templates.
- `scripts/build-macos-dmg.sh` — Local compressed UDZO `.dmg` packager with entitlements check and `<= 15 MiB` gate.

## Build & Verify

Prerequisites: Rust 1.82+ (`cargo`), Node 22+ (`npm`), `cmake`, `clang`, macOS `hdiutil` / `codesign` (for `.dmg`).

```bash
cd projects/sync-safe-vault

# 1. Full Rust test suite (all v0.2 + v0.3 tests, 0 ignored)
cargo test --workspace

# 2. Enforce zero HTTP/TLS dependencies in default sync-safe-core
cargo tree -p sync-safe-core -e normal

# 3. Release binaries (ssv, ssvd, sync-safe-ffi)
cargo build --release --workspace

# 4. Tray UI i18n parity, plugin syntax check & frontend build
node --check plugins/obsidian-sync-safe/main.js
cd apps/tray-ui && npm ci && npm run check-i18n && npm run build

# 5. Native Tauri tray binary
cargo build --release --manifest-path src-tauri/Cargo.toml

# 6. Build compressed macOS UDZO .dmg & enforce <= 15 MiB gate
cd ../..
./scripts/build-macos-dmg.sh --skip-build --output /tmp/SyncSafeVault-0.3.0-arm64.dmg
```

## FDA-Free-First Onboarding

1. **Step 1 (no Full Disk Access needed):** Choose Free Restorer or Protected Vault, add ordinary folders (e.g., `~/Documents/ObsidianVault`, `~/Documents`), and click **Run Health Check Now** to run `doctor` immediately.
2. **Step 2 (optional Full Disk Access):** Only needed if Bulk Restore must scan `~/.Trash` or protected iCloud containers. Click **Open System Settings** (`x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles`), toggle SyncSafeVault ON, and click **Re-check Status** to confirm live `trash_accessible`.
3. **Step 3:** Review automatic hard quota (`min(10% free disk, 20 GiB)` with 1 GiB floor), optionally enable **Launch at Login (`SMAppService`)**, and confirm the zero-cloud privacy guarantee.

## 50,000-File Soak Harness (`soak_50k`)

```bash
# Accelerated local smoke soak (5,000 files, 15s duration, 5s atomic-rename bursts)
cargo run --release -p sync-safe-core --example soak_50k -- \
  --files 5000 --duration-secs 15 --burst-interval-secs 5 \
  --report-json /tmp/soak-smoke.json

# Full 24-hour dedicated runner soak (50,000 files, hourly 50-file bursts)
cargo run --release -p sync-safe-core --example soak_50k -- \
  --files 50000 --duration-secs 86400 --burst-interval-secs 3600 \
  --report-json /tmp/soak-24h.json
```

The harness seeds 5 watched roots (Obsidian `.md`, WPS `.wps`, CapCut `.json`, docs), attaches `RootWatcher`, injects atomic-rename bursts, runs idle `PRAGMA wal_checkpoint(PASSIVE)`, samples RSS and single-core CPU%, verifies event loss, and asserts `PRAGMA quick_check == "ok"`.

## Packaging, CI & Signing Status

- **CI matrix (`.github/workflows/ci.yml`):** Runs on `macos-14`, `macos-15-intel`, `windows-latest`, and `ubuntu-latest` with `cargo test --workspace`, zero-HTTP/TLS `cargo tree` gate, `check-i18n`, plugin syntax check, and `<= 15 MiB` installer ceiling check.
- **Release workflow (`.github/workflows/release.yml`):** Targets `https://github.com/qjx12388/sync-safe-vault`, supporting Developer ID + `notarytool` + `stapler` macOS `.dmg` signing, Windows Authenticode `.msi` signing, `SHA256SUMS.txt`, and CycloneDX/Cargo metadata SBOM.
- **Package managers:** Templates provided at `packaging/homebrew/sync-safe-vault.rb` and `packaging/winget/SyncSafeVault.SyncSafeVault.{yaml,installer.yaml,locale.en-US.yaml}` (replace SHA-256 placeholders at release cut).

> **Post-Push Release Items (Pending External Resources):**
> - Apple Developer ID Application signing + `notarytool` notarization secrets (`APPLE_DEVELOPER_ID`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`) and Windows Authenticode / Azure Trusted Signing certificate (`WINDOWS_SIGN_CERT_PFX`) are not provisioned in this local environment; local `.dmg` builds are ad-hoc signed with Hardened Runtime + zero-network entitlements for verification.
> - Only an accelerated local soak (`--files 5000 --duration-secs 15`) is run during automated verification; the full 24-hour 50,000-file soak on dedicated physical macOS & Windows runners must be executed post-push before tagging `v0.3.0`.
> - Real Windows `$Recycle.Bin` / Named Pipe cross-user DACL execution runs on the `windows-latest` CI runner post-push.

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
