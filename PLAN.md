# `sync-safe-vault` — v0.1 Implementation Plan (`PLAN.md`)

**Status:** Executing v0.1 MVP (`FR-01`–`FR-09`; `FR-10` deferred to v0.2)  
**Spec:** [`REQUIREMENTS.md`](./REQUIREMENTS.md)  
**Targets:** macOS 13+ (`arm64` verified), Windows 10/11 (binary parsers & conditional stubs ready), Linux core compatible

---

## 1. Workspace Layout

```text
projects/sync-safe-vault/
├── Cargo.toml                  # Root workspace: crates/*
├── REQUIREMENTS.md
├── PLAN.md
├── README.md
├── crates/
│   ├── sync-safe-core/         # Core library (all storage, watcher, Trash, restore, conflict, license logic)
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   ├── error.rs        # Typed errors (thiserror)
│   │   │   ├── config.rs       # Store layout, Config TOML, folder profiles, ignore presets
│   │   │   ├── db.rs           # SQLite WAL + synchronous=FULL schema, migrations, quick_check
│   │   │   ├── chunk_store.rs  # FastCDC + BLAKE3 + zstd streaming store (SSVC header, atomic rename)
│   │   │   ├── snapshot.rs     # Snapshot creation, diff, pin/unpin, GFS retention, 2-phase GC, quota
│   │   │   ├── watcher.rs      # notify watcher, 2s/15s debouncer, ignore filter, tree diff fallback
│   │   │   ├── health.rs       # Process liveness, heartbeat mtime, SF_DATALESS probe, network state
│   │   │   ├── watchdog.rs     # Silent disconnect (offline-suppressed), mass delete/overwrite/dehydration burst, auto-pin
│   │   │   ├── trash.rs        # macOS ~/.Trash (+ putb/inferred) & Windows $I* v1/v2 parser + snapshot diff adapter + keyset pagination
│   │   │   ├── restore.rs      # Dry-run preview, bounded worker pool (4 default), atomic resumable bulk restorer
│   │   │   ├── conflict.rs     # .ssv-conflicts/ quarantine, unified text diff (<=10 MiB), local|incoming|both
│   │   │   ├── doctor.rs       # Free sync-health checker (risks, placeholders, Trash access, FDA hint, free disk)
│   │   │   ├── license.rs      # Offline Ed25519 lifetime key verification (no phone-home, read/restore always free)
│   │   │   ├── diagnostics.rs  # Redacted JSON diagnostics bundle (zero file contents, opt-in paths)
│   │   │   └── ipc_types.rs    # Shared JSON-RPC 2.0 request/response/event structs
│   │   └── tests/
│   │       ├── stress_15k.rs           # 15,000-file bulk delete, cursor pagination, interrupt+resume, BLAKE3 parity
│   │       ├── large_file.rs           # 50 MiB YAML/payload snapshot+restore (zero 4 MiB ceiling, bounded buffer)
│   │       ├── disconnect_conflict.rs  # Silent disconnect, offline suppression, conflict quarantine resolution
│   │       ├── crash_recovery.rs       # Orphan .tmp cleanup, PRAGMA quick_check, intact committed snapshots
│   │       └── trash_license_net.rs    # Windows $I* v1/v2 fixtures, macOS Trash restore, Ed25519 offline license, 0 sockets
│   ├── ssvd/                   # Background daemon: watcher/probe loops + 0600 Unix socket IPC
│   │   └── src/
│   │       ├── main.rs         # Daemon lifecycle, orphan .tmp sweep, quick_check, graceful shutdown
│   │       ├── ipc_server.rs   # 4-byte BE length-prefixed NDJSON JSON-RPC 2.0 server (all §7 methods)
│   │       └── client.rs       # Reusable IPC client helper (shared by ssv CLI or duplicated minimally)
│   └── ssv/                    # Complete CLI surface
│       └── src/
│           └── main.rs         # doctor, watch, health, snapshot, alerts, trash, restore, conflicts, config, license, export-diagnostics
└── apps/
    └── tray-ui/                # Lean Tauri v2 tray/menu-bar companion app (separate Cargo manifest sharing target/)
        ├── package.json        # Preact + TypeScript + Vite + @tauri-apps/api
        ├── index.html
        ├── vite.config.ts
        ├── tsconfig.json
        ├── src/
        │   ├── main.tsx
        │   ├── App.tsx
        │   ├── styles.css      # Native macOS/desktop vibrancy-inspired clean styling
        │   ├── i18n.ts         # Complete en + zh-CN message catalogs (100% parity)
        │   ├── ipc.ts          # Tauri invoke wrappers + live preview fallback
        │   └── components/
        │       ├── TrayPopover.tsx         # Health pill, watched folders, quota bar, quick actions
        │       ├── BulkRestoreWindow.tsx   # Virtualized cursor-paged table, date/glob/ext filters, dry-run, progress
        │       ├── ConflictDrawer.tsx      # Conflict list, unified line diff / binary metadata, resolution actions
        │       └── OnboardingWizard.tsx    # 3-step first-run setup (no account/login)
        └── src-tauri/
            ├── Cargo.toml
            ├── build.rs
            ├── tauri.conf.json
            ├── capabilities/default.json
            ├── icons/          # Generated PNG + ICNS icons (32, 128, 128@2x, icon.icns, icon.png, tray template)
            └── src/main.rs     # Tauri v2 tray menu, popover window toggle, IPC bridge commands -> ssvd/sync-safe-core
```

**Design note:** Keeping `apps/tray-ui/src-tauri` as a standalone Cargo package pointing to `../../../crates/sync-safe-core` prevents `cargo test --workspace` from needing a built `dist/` or GUI event loop, while sharing `CARGO_TARGET_DIR` (or building cleanly into its own `target/`) produces the native macOS Tauri v2 app binary.

---

## 2. Core Data & Storage Architecture

### 2.1 SQLite Manifest (`manifest.sqlite`)
Exact schema from `REQUIREMENTS.md` §7 with:
- `PRAGMA journal_mode = WAL;`
- `PRAGMA synchronous = FULL;`
- `PRAGMA foreign_keys = ON;`
- Startup `PRAGMA quick_check;` returning `"ok"` or failing loudly.
- Tables: `watched_roots`, `snapshots`, `chunks`, `file_entries`, `file_chunks`, `alerts`, `conflicts`, `trash_index_cache`, `restore_jobs`, `restore_items`.
- Indexes: `idx_snapshots_root_time`, `idx_entries_snap_path`, `idx_trash_cursor` `(scan_id, deleted_at_ns DESC, id DESC)`, `idx_trash_ext`, `idx_restore_pending`.
- Optional lightweight metadata table `app_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)` for schema version, license key blob, and snooze/config state without altering any §7 table columns.

### 2.2 Content-Addressed Chunk Store (`chunk_store.rs`)
- **Chunker:** `fastcdc` v2020 (`min = 64 KiB`, `avg = 256 KiB`, `max = 1 MiB`) streaming from `std::io::Read` with a bounded working buffer (`2 MiB`, strictly `≤ 4 MiB` per worker).
- **Zero 4 MiB Ceiling (`CN-PL-035`):** `max_single_file_bytes` defaults to `0` (unlimited). Files of 50 MiB, 500 MiB, or 10+ GiB stream incrementally chunk-by-chunk; only if a user sets a positive cap does a larger file record an `oversize_skipped` warning without crashing or truncating.
- **Digest:** `blake3` 256-bit digest per chunk and full-file streaming BLAKE3 digest.
- **Compression:** Skip zstd for pre-compressed extensions (`.mp4`, `.mov`, `.zip`, `.gz`, `.jpg`, `.jpeg`, `.png`, `.webp`, `.zst`, `.7z`, `.rar`) or when compressed size ≥ raw size; otherwise `zstd` level 3.
- **On-Disk Format (`SSVC` header):**
  `magic = "SSVC"` (4 bytes) | `version = 1` (1 byte) | `codec` (`0 = raw`, `1 = zstd`, 1 byte) | `raw_len` (`u32 LE`, 4 bytes) | payload bytes.
- **Path Sharding & Atomicity:**
  `<store>/chunks/<h[0..2]>/<h[2..4]>/<blake3-hex>.chunk`
  Write to `<store>/chunks/.tmp-<rand>` → `sync_all()` → `rename()` → update `chunks` table inside SQLite transaction. Startup sweeps stale `.tmp-*` files older than the live process.

### 2.3 Snapshot Engine, GFS Retention & Two-Phase GC (`snapshot.rs`)
- **Incremental tree walk:** Honours built-in ignore presets (`.git/objects`, `node_modules`, `target`, `*.tmp`, `*.part`, `~$*`, `.DS_Store`, `.ssv-conflicts/`) and `.ssvignore`, skips external symlinks (cycle prevention), and respects `include_large_media` (`>200 MiB` `.mp4`/`.mov` opt-in for `creative`).
- **Truncation protection:** Zero-byte overwrite of a previously `>1 KiB` file preserves prior snapshot data and emits a truncation signal to the watchdog.
- **Emergency disk floor:** If OS free space drops below `1 GiB`, pauses new snapshots cleanly with a `low_disk` alert.
- **GFS Retention:** Keep all snapshots `24h`, hourly `7d`, daily `30d`, weekly `90d`. Pinned snapshots (`pinned = 1`) are exempt from TTL and quota eviction.
- **Two-Phase Safe GC:**
  1. Mark chunks reachable from all live + pinned `snapshots` via `file_entries` → `file_chunks`.
  2. Tombstone unreferenced chunks (`tombstoned_at = now`).
  3. After grace window (`60s`, configurable for tests), delete tombstoned chunk files and prune `chunks` rows (`ref_count = 0`).
  4. Enforce hard quota (`min(10% free disk, 20 GiB)` default, floor `1 GiB`). If only pinned snapshots remain and exceed `90%` of quota, emit an Amber warning and never delete pinned chunks.

---

## 3. Watcher, Health Probes & Burst Watchdog (`FR-01`, `FR-02`)

- **Watcher (`watcher.rs`):** `notify` recursive watch (`FSEvents` on macOS, `ReadDirectoryChangesW` on Windows, `inotify` on Linux) feeding a custom debouncer (`2s` idle debounce, `15s` `max_wait` cap) so sustained editing checkpoints at least every `15s`. `EventKind::Other` / rescan triggers incremental tree diff against the latest snapshot manifest.
- **Health Probes (`health.rs`, default `30s` poll):**
  - Process liveness check (e.g., `Obsidian`, `OneDrive`, `Dropbox`, `bird`/`cloudd` on macOS; injectable process probe trait for deterministic tests).
  - Heartbeat file/glob `mtime` age check.
  - Cloud-placeholder detection: macOS `st_flags & SF_DATALESS` (`0x40000000`) via `std::os::darwin::fs::MetadataExt`; Windows attribute flags under `#[cfg(windows)]`.
  - Permission/TCC error surfacing (`permission_denied`, never silent).
  - OS sleep/wake jump grace period (`90s`) and network-reachability probe trait (local-only check without making outbound HTTP requests or DNS lookups—e.g. network interface state inspection or injected test flag).
- **Watchdog (`watchdog.rs`):**
  - **Silent disconnect:** Stale heartbeat or exited sync process `> disconnect_threshold_sec` (`900s` default) while network is `online` AND user recently modified files in the root. **Suppressed when `offline`** (zero false alerts in airplane mode).
  - **Mass-delete burst:** `> burst_delete_count` (`50`) deletions in sliding `burst_window_sec` (`10s`).
  - **Mass-overwrite/truncation burst:** `> 20` files overwritten to `0` bytes or `>90%` size drop in `10s`.
  - **Mass-dehydration burst:** `> 50` files turned `SF_DATALESS`/offline in `10s`.
  - **Auto-pinning & coalescing:** Immediately sets `pinned = 1` on the latest clean pre-incident snapshot and coalesces repeated events within `cooldown = 30s` into one alert row with incremented `affected_count`.

---

## 4. Streaming Trash Indexer & Atomic Resumable Bulk Restorer (`FR-05`, `FR-06`)

- **macOS Trash Adapter:** Streams `~/.Trash` (and custom directory roots for tests) + accessible volume `.Trashes/<uid>`, attempting best-effort `.DS_Store` `putb`/`ptbN` lookup and falling back cleanly to `path_confidence = "inferred"` / `"missing"` with explicit restore destination override.
- **Windows `$I*` Binary Parser (`trash.rs`):** Pure-Rust binary reader (runs on all OSes for fixture testing) supporting:
  - **v1** (Vista/7/8): `i64 version=1`, `i64 size`, `i64 filetime`, fixed 520-byte UTF-16LE path buffer (260 chars, null-terminated).
  - **v2** (Win 10/11): `i64 version=2`, `i64 size`, `i64 filetime`, `u32 char_count`, variable-length UTF-16LE path (`char_count * 2` bytes).
  - Converts Windows `FILETIME` (100ns ticks since `1601-01-01`) to Unix epoch ns; pairs `$I<id>` with sibling `$R<id>`, reporting `payload_missing` when `$R*` is absent.
- **Snapshot Diff Adapter:** Streams files present in a snapshot (or deleted/overwritten between snapshot and live tree) directly into `trash_index_cache`.
- **Keyset Pagination:** Queries `trash_index_cache` strictly using `(deleted_at_ns DESC, id DESC)` cursor (zero `OFFSET`), default page size `200`, with filters for `since_ns`, `until_ns`, `glob`, `exts`, `min_bytes`, `max_bytes`, `source`, and `disk_status`.
- **Bulk Restorer (`restore.rs`):**
  - `preview`: Computes matched count, total bytes, destination free bytes, collision count, missing-payload count; inserts `restore_jobs` (`status='preview'`) + `restore_items` (`status='pending'`) with zero target-tree mutations.
  - `start` / `resume`: Bounded Tokio/rayon-free worker pool (`4` default, configurable `1–8` threads) draining `pending` items in batches. Writes to `<dest-dir>/.ssv-restore-<job-id>-<item-id>.tmp`, verifies BLAKE3 (snapshots) or byte count + readback (Trash), `sync_all()`, and atomically renames. Persists every item outcome (`done | skipped | failed`) immediately in SQLite so mid-job crash/stop resumes cleanly without duplicating completed items.
  - Conflict policies: `rename` (default `name.restored-<YYYYMMDD-HHMMSS>.ext`), `skip`, `quarantine` (delegates to `FR-07`), `overwrite_with_backup` (snapshots displaced target first).

---

## 5. Conflict Quarantine, Doctor, License & Diagnostics (`FR-07`, `FR-08`, `FR-09`)

- **Conflict Quarantine (`conflict.rs`):**
  - Quarantines into `<root>/.ssv-conflicts/<YYYYMMDD-HHMMSS>-<short-id>/` with `local.<ext>`, `incoming.<ext>`, and `meta.json` (plus optional side-by-side copy toggle).
  - Streams unified line diff (pure Rust LCS/Myers-style bounded diff via `similar` crate or small self-contained diff helper) for UTF-8 text `≤ 10 MiB`; binary/oversized files report metadata + hashes.
  - Resolution `local | incoming | both` records the choice in `conflicts` and **always snapshots the losing copy** in the vault so history is never destroyed.
- **Sync-Health Doctor (`doctor.rs`):**
  - Inspects user-selected roots plus known opt-in paths (Obsidian, iCloud Drive, OneDrive, Dropbox, WPS/CapCut desktop dirs if present—no full-drive crawl).
  - Reports disk free space, Trash accessibility, macOS FDA hint, cloud-placeholder ratio, disconnect risk heuristics, and vault store `PRAGMA quick_check`.
- **Offline Ed25519 License (`license.rs`):**
  - Format: `SSV1.<base64url-payload-json>.<base64url-ed25519-sig>` (signed JSON contains `holder`, `tier`, `issued_at`, `license_id`).
  - Verified strictly offline with embedded Ed25519 public key (zero network calls).
  - Free tier allows `FR-05`/`FR-06` bulk restore, `ssv doctor`, and 1 watched root; Personal Lifetime unlocks unlimited roots, rolling snapshots, auto-pinning, and conflict quarantine. Revoking/removing a license **never blocks reading or restoring existing snapshots**.
- **Diagnostics Bundle (`diagnostics.rs`):**
  - Exports redacted JSON (`version`, `os`, `arch`, `db_quick_check`, `watched_count`, `snapshot_count`, `chunk_count`, `open_alerts`, `open_conflicts`, `error_counters`). Strips paths unless `--include-paths` is passed; never includes file contents.

---

## 6. Daemon IPC (`ssvd`) & CLI (`ssv`)

- **IPC Transport:** 4-byte big-endian length prefix + UTF-8 JSON-RPC 2.0 NDJSON payload over owner-only Unix domain socket (`<store>/ipc/ssvd.sock`, `chmod 0600`).
- **All §7 RPC Methods:**
  `health.get_all`, `watch.add`, `watch.remove`, `watch.list`, `snapshot.create`, `snapshot.list`, `snapshot.diff`, `snapshot.pin`, `snapshot.gc`, `alerts.list`, `alerts.ack`, `alerts.snooze`, `trash.scan_start`, `trash.query`, `restore.preview`, `restore.start`, `restore.pause`, `restore.resume`, `restore.cancel`, `restore.status`, `conflicts.list`, `conflicts.diff`, `conflicts.resolve`, `doctor.run`, `license.activate`, `license.status`, `diagnostics.export`, `config.quota`.
- **CLI (`ssv`):** Executes directly against `sync-safe-core` or via `ssvd` socket when `--daemon` / socket is active, covering:
  `doctor`, `watch add|list|remove`, `health`, `snapshot create|list|diff|pin|unpin|gc|status`, `alerts list|ack|snooze`, `trash scan|list`, `restore [--dry-run|--apply|resume]`, `conflicts list|diff|resolve`, `config quota`, `license activate|status`, `export-diagnostics`.

---

## 7. Tauri v2 Tray UI (`apps/tray-ui`)

- Lean Preact + TypeScript + Vite frontend bundled into `dist/` (no Electron, no Node shipped).
- Complete `en` and `zh-CN` translation dictionaries with zero missing keys.
- Views:
  1. `TrayPopover`: Aggregate health pill, watched folders, last snapshot age, quota bar, open alerts/conflicts badges, quick buttons (`Bulk Restore`, `Health Check`, `Pause 1h`, `Quit`).
  2. `BulkRestoreWindow`: Exact date/time window picker, glob & ext chips, virtualized cursor-paged table (`200`-row pages), Dry-Run Summary modal, live progress bar with Pause/Resume/Cancel.
  3. `ConflictDrawer`: Unresolved conflict list, unified line diff / binary metadata view, `Keep Local` / `Keep Incoming` / `Keep Both`.
  4. `OnboardingWizard`: 3-step no-account flow (mode → folder/profile → quota & local-only privacy promise).
- Valid PNG & macOS ICNS icons generated via Python stdlib + `iconutil` into `apps/tray-ui/src-tauri/icons/`.
- Tauri v2 backend (`src-tauri/src/main.rs`) bridges commands directly to `ssvd` (with `sync-safe-core` fallback so the tray app operates smoothly even if `ssvd` is stopped) and registers the native macOS menu-bar tray icon + popover toggle.

---

## 8. Test & Stress-Test Matrix

1. **`stress_15k.rs`:** Seed 15,000 nested files (mixed sizes, CJK names, long nested paths); simulate mass delete with burst alert firing & auto-pinning; scan + cursor-paginate (`OFFSET`-free); dry-run + restore with simulated mid-job interruption at ~7,500 items + clean resume; assert 100% BLAKE3 parity.
2. **`large_file.rs`:** Snapshot and restore a 50 MiB compressible YAML file verifying zero 4 MiB ceiling, `SSVC` chunking, bounded working buffer, and 100% BLAKE3 equality (plus dedup check across repeated snapshots).
3. **`disconnect_conflict.rs`:** Simulated Obsidian process + stale heartbeat while online (alert emitted, coalesced), repeated while offline (0 alerts), then reconnect overwrite triggering `.ssv-conflicts/` quarantine and `Keep Local` / `Keep Incoming` / `Keep Both` with losing copy preserved in snapshots.
4. **`crash_recovery.rs`:** Orphan `.tmp-*` chunk and restore temp files left in store, simulated aborted transaction state; startup sweeps orphan `.tmp`, `PRAGMA quick_check == "ok"`, all prior committed snapshots intact and restorable.
5. **`trash_license_net.rs`:** Binary Windows `$I*` v1 & v2 fixture parser (including orphaned missing `$R*` and CJK UTF-16LE paths), real macOS Trash-style folder restore, offline Ed25519 license verify/reject/downgrade-still-restores, and verification of zero outbound network calls (static check + runtime socket assertion).
6. **CLI smoke test:** Release `ssv doctor`, `ssv watch add`, `ssv snapshot create`, `ssv snapshot list`, `ssv restore --dry-run`, `ssv export-diagnostics`.
7. **Deferred to v0.2 (`FR-10`):** BYO S3/R2/WebDAV/NAS encrypted replication, Obsidian plugin, 3-way Markdown merge, Linux tray package, and C-ABI/Swift/Kotlin embeddable SDK.

---

## 9. v0.2 Iteration Plan (`FR-10` & v0.1 Caveat Fixes)

**Status:** Executing v0.2 (`FR-10a`–`FR-10d` + macOS `SUN_LEN` socket fix)  
**Invariants Preserved:** 100% of passing v0.1 tests · Zero outbound HTTP/TLS dependencies in default `sync-safe-core` · `en`/`zh-CN` 100% i18n parity · Tauri v2 release binary `<= 15 MB`.

| Deliverable | Files | Scope & Acceptance Criteria |
| --- | --- | --- |
| **1. macOS `SUN_LEN` Socket Fix** | `crates/sync-safe-core/src/config.rs`, `crates/ssvd/src/ipc_server.rs`, `crates/ssv/src/main.rs`, `apps/tray-ui/src-tauri/src/main.rs` | When `<store>/ipc/ssvd.sock` exceeds 96 bytes, bind `0600` socket at `temp_dir()/ssvd-<blake3(canonical_store)[0..12]>.sock` and atomically record it in `<store>/ipc/socket.path` (`0600`). Verified with a `>110`-byte store path bind/connect test. |
| **2. `FR-10a` Encrypted BYO Replica** | `crates/sync-safe-core/src/replica.rs`, `crates/ssv/src/main.rs`, `crates/ssvd/src/ipc_server.rs` | Client-side `XChaCha20-Poly1305` (`chacha20poly1305 = "0.10"`) + BLAKE3 KDF (`SSVE` v1 envelope: magic `"SSVE"`, version `1`, 24B random nonce, chunk-hash AAD, ciphertext). Pluggable `ReplicaBackend` trait + offline `LocalDirBackend` (works across local/NAS/SMB/NFS/USB). Encrypted manifest, keyed remote chunk IDs (zero plaintext filenames or payloads on remote), incremental push/pull/verify, loud AEAD tamper rejection. CLI: `ssv replica configure\|push\|pull\|verify\|status`. IPC: `replica.status`, `replica.push`, `replica.verify`. |
| **3. `FR-10b` 3-Way Markdown Merge** | `crates/sync-safe-core/src/conflict.rs`, `crates/sync-safe-core/src/ipc_types.rs`, `crates/ssvd/src/ipc_server.rs`, `crates/ssv/src/main.rs`, `apps/tray-ui/` | Locate last common snapshot ancestor (`base`) + `local` + `incoming`; deterministic 3-way line merge via `similar`. Cleanly merges non-overlapping edits; emits `<<<<<<< local` / `=======` / `>>>>>>> incoming` on true same-line collisions; keeps all 3 versions recoverable in snapshots. CLI: `ssv conflicts merge-preview <id>` & `resolve <id> --keep merged`. IPC: `conflicts.merge_preview`. Wired into `ConflictDrawer.tsx` + `src-tauri/src/main.rs` + `en`/`zh-CN` catalogs. |
| **4. `FR-10c` App Recipes & Obsidian Plugin** | `crates/sync-safe-core/src/recipes.rs`, `crates/ssv/src/main.rs`, `plugins/obsidian-sync-safe/` | `ssv recipe list\|detect\|apply <obsidian\|capcut-cn\|wps-office\|scan-folder>` with accurate macOS/Windows default draft path auto-detection, ignore presets, and heartbeat globs. Zero-dependency Obsidian plugin (`manifest.json`, `main.js`, `README.md`) writing `.obsidian/ssv-heartbeat.json` every 30s and displaying `.ssv-conflicts/` count in Obsidian's status bar. |
| **5. `FR-10d` Embeddable C-ABI SDK** | `crates/sync-safe-ffi/` (`Cargo.toml`, `src/lib.rs`, `include/sync_safe_vault.h`, `tests/ffi_roundtrip.rs`) | `rlib` + `staticlib` + `cdylib` exposing panic-guarded, null-checked `ssv_store_open`, `ssv_checkpoint_file`, `ssv_restore_latest`, `ssv_last_error`, `ssv_free_string`, `ssv_store_close` with end-to-end `extern "C"` test. |
| **6. Documentation & Verification** | `README.md`, `crates/sync-safe-core/tests/v02_features.rs` | Full workspace tests (`cargo test --workspace`), `cargo tree` zero-HTTP/TLS check, `tsc --noEmit && npm run build && npm run check-i18n`, `node --check plugins/obsidian-sync-safe/main.js`, and release builds of `ssv`, `ssvd`, `sync-safe-ffi`, and Tauri v2 (`<= 15 MB`). |
