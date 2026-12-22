# `sync-safe-vault` — Product & Engineering Requirements (`REQUIREMENTS.md`)

**Document Status:** Draft v0.1 (Engineering-Ready Specification)  
**Opportunity Cluster:** `OPP-06` — *Zero-Data-Loss Local Sync, Chunked Autosave & Bulk Restore Engine* (Rank #12, Score `70.0/100`)  
**Evidence Corpus:** [`data/negative_reviews.json`](../../data/negative_reviews.json) · [`reports/negative_reviews_innovation_report.md`](../../reports/negative_reviews_innovation_report.md) (`6` verified reviews: `EN=3`, `CN=3`, avg severity `4.33/5`)  
**Deliverables:** Rust core library (`sync-safe-core`), background daemon (`ssvd`), CLI (`ssv`), and Tauri v2 menu-bar/tray UI (`SyncSafeVault`)

---

## 1. Executive Summary & Positioning

**`sync-safe-vault`** is a lightweight, zero-subscription, local-first desktop menu-bar/tray daemon and streaming recovery utility that protects knowledge vaults (Obsidian), creative and office draft folders (WPS/Office, CapCut/剪映 desktop, scanned PDF landing directories), and cloud-synced workspaces (iCloud Drive, OneDrive, Dropbox) from **silent sync disconnects**, **mid-edit/export crashes**, and **destructive bulk deletions**.

Consumer sync engines and creative apps still default to silent background disconnects, last-write-wins overwrites, in-memory editing buffers, arbitrary payload caps, and freezing OS recovery shells. `sync-safe-vault` runs alongside those apps—requiring **zero cloud accounts**, **zero credentials**, and **zero file uploads**—to enforce four practical local invariants:

1. **No Silent Disconnects:** Continuous watcher + sync-client health probes surface native alerts the moment sync stalls or a bulk-delete/overwrite burst starts.
2. **No Silent Overwrites:** Divergent edits and restore collisions quarantine *both* versions cleanly instead of wiping edit history.
3. **No Crash-Erased Drafts or Artificial Ceilings:** Debounced, content-addressed, crash-proof rolling snapshots stream arbitrary file sizes (zero hard-coded 4 MiB payload ceilings) with bounded memory and hard disk quotas.
4. **No Freezing Bulk Recovery:** A cursor-paginated, streaming Trash/Recycle Bin and snapshot restorer handles **10,000+ deleted or overwritten files** by date window and path glob without stalling the UI or OS shell.

| Attribute | Specification |
| --- | --- |
| **Target Platforms (v0.1)** | macOS 13+ (`arm64` primary, `x86_64`) & Windows 10/11 (`x86_64`, `arm64`); Rust core compiles & tests on Linux |
| **Architecture & Stack** | Rust daemon/CLI (`notify`, `rusqlite`, `blake3`, `fastcdc`, `zstd`, `tokio`) + Tauri v2 native tray UI (~10 MB binary) |
| **Hard Idle Budgets** | `<50 MB` idle RSS · `<1%` idle CPU · `<200 ms` UI open · `100%` offline-first · `≥50,000`-file watched trees |
| **Distribution Wedge** | Free **Bulk Trash Restorer & Sync-Health Checker** (no account, no login) |
| **Monetization** | **$29 one-time personal license** (offline Ed25519 key, lifetime local use) · B2B `sync-safe-core` SDK pivot if conversion `<3%` |
| **Localization (v0.1)** | English (`en`) & Simplified Chinese (`zh-CN`) |

---

## 2. Evidence Grounding

All requirements trace directly to the **6 verified reviews** tagged `opportunity_cluster_id == "OPP-06"` in [`data/negative_reviews.json`](../../data/negative_reviews.json).  
- **Corpus Split:** `6` total (`EN=3`, `CN=3`) across `5` platforms: Apple App Store China (`2`), Apple App Store US (`1`), GitHub (`1`), Discourse Forum (`1`), StackExchange (`1`).  
- **Severity:** `4, 4, 5, 3, 5, 5` → mean **`4.33 / 5.00`**.  
- **Report Priority Score (`OPP-06`):** `((0.30 × 2) + (0.30 × 4.33) + (0.20 × 4) + (0.20 × 4)) × 20 = 70.0 / 100`.

| Review ID | Lang | Platform | Product / Service | Rating | Date | Sev | Pain Signal (`data/negative_reviews.json`) | Source | Mapped FRs |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `EN-EA-019` | `en` | Apple App Store US | Adobe Scan: PDF & Doc Scanner | `2/5` | `2026-12-01` | `4` | Crashes causing multi-page scan data loss, PDF orientation bugs, and absent technical support | [source](https://itunes.apple.com/us/review?id=1199564834&type=Purple%20Software) | `FR-03`, `FR-04`, `FR-10` |
| `CN-PL-019` | `zh` | Apple App Store China | WPS Office | `1/5` | `2026-12-20` | `4` | Typing lag and mid-edit crash causing data loss | [source](https://itunes.apple.com/cn/review?id=599852710&type=Purple%20Software) | `FR-03`, `FR-04`, `FR-10` |
| `CN-PL-032` | `zh` | Apple App Store China | 剪映 (CapCut CN) | `1/5` | `2026-12-20` | `5` | Chronic render freezes, black exports, crashes, and missing draft autosave | [source](https://itunes.apple.com/cn/review?id=1458072671&type=Purple%20Software) | `FR-03`, `FR-04`, `FR-10` |
| `CN-PL-035` | `zh` | GitHub | Clash Verge Rev 2.6.0 | `null` | `2026-12-22` | `3` | Hard-coded 4 MiB response limit in update breaks large remote configs | [source](https://github.com/clash-verge-rev/clash-verge-rev/issues/9059) | `FR-03`, `FR-04` |
| `EN-RF-029` | `en` | Discourse Forum | Obsidian Sync | `null` | `2026-12-16` | `5` | Silent cloud-sync disconnect leading to overwritten user data loss | [source](https://forum.obsidian.md/t/desktop-app-randomly-disconnects-from-remoe-vault-then-sync-eats-my-changes/122952) | `FR-01`, `FR-02`, `FR-07`, `FR-08` |
| `EN-RF-031` | `en` | StackExchange | Windows File Sync / Recycle Bin | `null` | `2022-07-05` | `5` | Cloud/file sync error deleting thousands of files with broken bulk restore | [source](https://superuser.com/questions/1730017/fastest-and-easiest-way-to-recover-large-amount-of-specific-files-from-windows-r) | `FR-01`, `FR-02`, `FR-05`, `FR-06`, `FR-08` |

> **Scope Honesty Note (Mobile vs. Desktop Boundary):** Three evidence records (`EN-EA-019`, `CN-PL-019`, `CN-PL-032`) originate from iOS App Store reviews where mobile OS sandboxes prevent third-party daemons from inspecting another app's unsaved RAM buffers. In v0.1, `sync-safe-vault` protects **desktop** draft directories (WPS/Office desktop files & recovery folders, CapCut/剪映 desktop `draft_content.json` projects, and synced/exported PDF scan folders). Fixing in-app mobile buffering directly is addressed by the v0.2+/pivot **embeddable `sync-safe-core` autosave SDK** (`FR-10`). Also, `EN-RF-029` occurred on Ubuntu + Android; v0.1 ships macOS & Windows tray apps while keeping the Rust daemon/CLI portable to Linux (`inotify`).

---

## 3. Target Users & Core Jobs-to-be-Done (JTBD)

| Persona | Primary Environment | Evidence | Core JTBD |
| --- | --- | --- | --- |
| **Local-First Knowledge Worker** | Obsidian (Sync / iCloud / OneDrive / Dropbox) on macOS/Windows | `EN-RF-029` | *"When my desktop vault silently disconnects from sync while I keep writing, I want an immediate warning and a quarantined copy of both versions on reconnect, so sync never overwrites my notes or history."* |
| **Creative & Office Power User** | CapCut/剪映 desktop, WPS/Office drafts, scanned PDF archives | `EN-EA-019`, `CN-PL-019`, `CN-PL-032` | *"When an editor freezes during export or crashes mid-draft, I want low-overhead rolling local snapshots on disk so I can recover my exact pre-crash timeline, document, or scan batch in seconds."* |
| **Sync-Disaster Recoverer** | Windows Recycle Bin / macOS Trash after a botched cloud sync | `EN-RF-031` | *"When a sync error deletes 10,000+ files today, I want a fast date-filtered bulk restorer that previews and restores them without Explorer/Finder hanging or crashing."* |
| **Large-Asset / Config Power User** | Multi-MB YAML/JSON configs, large PDFs, multi-GB media project manifests | `CN-PL-035` | *"When I snapshot or sync large config files and project assets, I want streaming chunked storage with zero arbitrary 4 MiB ceilings so updates and backups never silently fail."* |
| **Secondary (Pivot) Buyer: App Engineering Team** | Mobile/desktop scanner, office, or video-editor vendors | `EN-EA-019`, `CN-PL-019`, `CN-PL-032` | *"When we ship a document or timeline editor, we want an embeddable crash-safe chunked autosave SDK instead of building storage durability from scratch."* |

---

## 4. Functional Requirements — MVP (v0.1) & v0.2 Stretch

### Summary Matrix

| ID | Priority | Target | Requirement | Evidence |
| --- | --- | --- | --- | --- |
| `FR-01` | `P0` | v0.1 | OS filesystem event watcher & sync-client health probes | `EN-RF-029`, `EN-RF-031` |
| `FR-02` | `P0` | v0.1 | Silent-disconnect & mass-delete/overwrite burst watchdog | `EN-RF-029`, `EN-RF-031` |
| `FR-03` | `P0` | v0.1 | Crash-proof rolling content-addressed snapshot vault (no 4 MiB cap) | `EN-EA-019`, `CN-PL-019`, `CN-PL-032`, `CN-PL-035` |
| `FR-04` | `P0` | v0.1 | Retention policy, pinned snapshots & hard disk quota GC | `EN-EA-019`, `CN-PL-032`, `CN-PL-035` |
| `FR-05` | `P0` | v0.1 | Streaming Trash / Recycle Bin & snapshot metadata indexer | `EN-RF-031` |
| `FR-06` | `P0` | v0.1 | Non-freezing dry-run preview & atomic resumable bulk restorer | `EN-RF-031` |
| `FR-07` | `P0` | v0.1 | One-click conflict quarantine & non-destructive branch resolution | `EN-RF-029` |
| `FR-08` | `P1` | v0.1 | Tauri v2 menu-bar/tray UI, bilingual UX & free `ssv doctor` | All 6 |
| `FR-09` | `P1` | v0.1 | Offline Ed25519 lifetime license & redacted diagnostics bundle | All 6 |
| `FR-10` | `P2` | v0.2 | BYO encrypted S3/R2/NAS replica, app plugins & embeddable SDK | `EN-EA-019`, `CN-PL-019`, `CN-PL-032` |

---

### `FR-01` (`P0`, v0.1): Filesystem Event Watcher & Sync-Client Health Probes
- **Scope:** Monitor user-selected directories recursively using `notify` (`FSEvents` on macOS, `ReadDirectoryChangesW` on Windows, `inotify` on Linux core) paired with periodic lightweight sync-client health probes (default poll: `30s`).
- **Folder Profiles:** `obsidian`, `creative` (CapCut/剪映, Adobe/PDF scans), `office` (WPS/Word/Excel), `cloud-sync` (iCloud Drive, OneDrive, Dropbox), and `generic`.
- **Health Probes:**
  1. **Process liveness:** Checks whether the configured sync client/app process is running (e.g., `Obsidian`, `OneDrive`, `Dropbox`, `bird`/`cloudd` on macOS).
  2. **Metadata/log `mtime` heartbeat:** Monitors configured heartbeat files/globs (e.g., Obsidian `.obsidian/` sync state or workspace log mtime, OneDrive/Dropbox local sync DB/journal mtime, or custom user-defined heartbeat file) while the OS reports network connectivity.
  3. **Cloud-placeholder anomaly detection:** Detects macOS dataless/evicted stubs (`SF_DATALESS` stat flag) and Windows cloud-recall/offline attributes (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` | `FILE_ATTRIBUTE_OFFLINE`), flagging sudden mass dehydration or zero-byte hydration failures.
- **CLI / UI:** `ssv watch add <path> --profile <name> [--heartbeat <glob>] [--ignore <glob>]`, `ssv watch list`, `ssv watch remove <id>`, `ssv health [--json]`; tray popover renders Green (`Healthy`) / Amber (`Degraded` / `Stale`) / Red (`Disconnect` / `Burst` / `Permission Error`) indicator per folder.
- **Edge Cases:**
  - OS sleep/wake clock jumps suppress disconnect alerts for a configurable grace period (default `90s` post-wake).
  - Watcher queue overflow (`EventKind::Other` / rescan flag) triggers an incremental metadata tree diff against SQLite rather than silently dropping events.
  - macOS TCC / Full Disk Access denials emit an actionable `permission_denied` status with deep-link instructions—never silent failure.
- **Acceptance Criteria:**
  - Adding a `50,000`-file directory completes initial index and begins monitoring without dropping events under rapid write bursts.
  - Stopping the mock sync client or freezing its heartbeat mtime past threshold flips `ssv health` status to `stale`/`disconnected` within `1` probe interval (`≤30s` past threshold).

### `FR-02` (`P0`, v0.1): Silent-Disconnect & Mass-Delete/Overwrite Burst Watchdog
- **Scope:** Real-time anomaly detector consuming `FR-01` events and health probes, firing native desktop notifications + tray warning badge + alert log entries.
- **Detection Rules (all user-configurable per folder):**
  1. **Silent disconnect:** Heartbeat stale or sync process exited for `> disconnect_threshold` (default `15m`) **while** OS network is reachable and the user is actively modifying files inside the watched folder (suppressed when offline so airplane mode causes zero alert fatigue).
  2. **Mass-deletion burst:** `> N` deletions or moves-to-Trash within sliding window `T` (default `N=50` files in `T=10s`).
  3. **Mass-overwrite / truncation burst:** `> M` files overwritten with `0`-byte payload or `>90%` size drop within `T` seconds (default `M=20` files in `T=10s`).
  4. **Mass cloud-dehydration anomaly:** `> N` local files flipped to dataless/offline placeholders within `T` seconds.
- **Automatic Incident Pinning:** At burst onset or disconnect→reconnect transition, immediately marks the latest clean pre-incident snapshot as **`pinned = 1`** so rolling quota eviction cannot destroy recovery evidence.
- **Alert Actions:** Native notification buttons / tray CTA: `Inspect & Restore`, `Pin Current State`, `Snooze 30m`, `Acknowledge`. Optional read-only advisory banner for Obsidian vaults (does **not** silently `chmod` user files unless explicitly enabled via `--opt-in-readonly-guard`).
- **CLI / UI:** `ssv alerts list [--open]`, `ssv alerts ack <id>`, `ssv alerts snooze <watch-id> --for 30m`.
- **Edge Cases:** Built-in ignore presets (`.git/objects`, `node_modules`, `target`, `*.tmp`, `*.part`, `~$*`, `.DS_Store`, `.ssv-conflicts/`) plus per-folder `.ssvignore` avoid false positives during builds or `git checkout`. Burst episodes coalesce into **one** grouped notification per episode with live count updates (`cooldown = 30s`).
- **Acceptance Criteria:**
  - Deleting `55` files in `5s` triggers a native OS notification + tray Red badge within `≤2s` of crossing `N=50` and auto-pins the preceding clean snapshot.
  - Modifying files while simulated network state is `offline` does **not** emit a false silent-disconnect alert.

### `FR-03` (`P0`, v0.1): Crash-Proof Rolling Local Content-Addressed Snapshot Vault
- **Scope:** Incremental background snapshot engine protecting configured desktop work/draft folders without degrading host-app typing or export responsiveness.
- **Scheduling & Debounce:** Debounce `2s` idle after file change, with `max_wait = 15s` cap so sustained continuous typing/editing still checkpoints at least every `15s`. Runs at background I/O priority (`IOPOL_THROTTLE` / `nice` on macOS, `THREAD_MODE_BACKGROUND_BEGIN` on Windows).
- **Profile Defaults:**
  - `obsidian`: `.md`, `.canvas`, `.base`, `.obsidian/*.json`, attachments (default on).
  - `office`: `.docx`, `.xlsx`, `.pptx`, `.wps`, `.et`, `.dps`, `.odt`, plus configured app autosave recovery dirs.
  - `creative`: CapCut/剪映 desktop draft manifests (`draft_content.json`, `draft_meta_info.json`, subtitle/timeline JSONs) and scanned PDF/image landing dirs (`.pdf`, `.png`, `.tiff`, `.jpg`). Heavy static source media (`.mp4`/`.mov` `>200 MiB`) defaults to **opt-in** per folder with an explicit size indicator in onboarding so users intentionally choose quota allocation.
- **Storage Pipeline:**
  1. Stream file using bounded working buffer (`≤4 MiB` per worker thread—**buffer size, never a payload cap**).
  2. Slice via **FastCDC** content-defined chunking (`min=64 KiB`, `avg=256 KiB`, `max=1 MiB`).
  3. Hash each chunk with **BLAKE3-256** (plus full-file BLAKE3 digest for end-to-end restore verification).
  4. Skip compression for pre-compressed formats (`.mp4`, `.mov`, `.zip`, `.jpg`, `.png`, `.zst`, or high-entropy sample); otherwise compress with **zstd level 3**.
  5. Deduplicate against `chunks` table; write new chunk atomically to `<store>/chunks/.tmp-<rand>` → `fsync` → `rename` into `<store>/chunks/<h[0..2]>/<h[2..4]>/<blake3>.chunk`.
  6. Commit snapshot tree atomically to SQLite manifest (`WAL`, `synchronous=FULL`).
- **Zero Hard-Coded 4 MiB Ceiling (`CN-PL-035`):** `max_single_file_bytes` defaults to `0` (unlimited). Files of `50 MiB`, `500 MiB`, or `10+ GiB` stream cleanly through the chunker. If a user explicitly sets a cap, exceeded files emit an `oversize_skipped` warning badge—never silent truncation or hard crash.
- **CLI / UI:** `ssv snapshot create <watch-id> [--reason manual] [--pin]`, `ssv snapshot list <watch-id> [--limit 50]`, `ssv snapshot diff <snap-a> <snap-b>`, `ssv snapshot status`.
- **Edge Cases:** Windows locked files open with `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` and retry with exponential backoff (`100ms, 500ms, 2s`). Atomic-save editors (`write tmp -> rename`, used by Obsidian/WPS/CapCut) resolve to the final path post-debounce. Zero-byte corrupt writes never erase prior good snapshots and flag a truncation anomaly when previous size `>1 KiB`. Symlinks outside the watched root are not followed (cycle prevention).
- **Acceptance Criteria:**
  - Editing a `1 MiB` document checkpoints within `≤150 ms` after debounce expires without stalling host-app input.
  - Snapshotting and restoring a `50 MiB` YAML config and a `500 MiB` PDF completes with 100% BLAKE3 equality and daemon heap delta `<16 MiB`.
  - Duplicate content across `10` snapshots consumes `≤1.05×` single-copy chunk bytes (excluding SQLite metadata).

### `FR-04` (`P0`, v0.1): Retention Policy, Pinned Snapshots & Hard Disk Quota Eviction
- **Scope:** Bounded disk usage with deterministic garbage collection.
- **Default GFS Retention Policy (configurable):** Keep all snapshots for `24h`, hourly for `7d`, daily for `30d`, weekly for `90d`.
- **Hard Quota:** Default `min(10% of free OS disk at setup, 20 GiB)` per vault store (user-configurable floor `1 GiB`, ceiling unlimited).
- **Two-Phase Safe GC:** Mark reachable chunk IDs from all live + pinned snapshots → tombstone unreferenced chunks for grace window (`60s`) → unlink chunk files → prune DB rows. Never leaves committed snapshots pointing to missing chunks.
- **Pinned Snapshot Protection:** Incident-pinned (`FR-02`) and user-pinned snapshots are exempt from routine TTL eviction. If pinned snapshots consume `>90%` of quota, emit an Amber warning asking the user to unpin or raise quota. If OS free disk falls below `1 GiB` emergency floor, pause new snapshots gracefully and notify—never corrupt existing data.
- **CLI / UI:** `ssv config quota <watch-id> --bytes 20GiB`, `ssv snapshot pin|unpin <snap-id>`, `ssv snapshot gc [--dry-run]`.
- **Acceptance Criteria:** Exceeding configured quota triggers GC automatically and brings store size `≤100%` quota (unless blocked solely by pinned snapshots, in which case Amber alert fires and no pinned chunk is deleted).

### `FR-05` (`P0`, v0.1): Streaming Trash / Recycle Bin & Snapshot Metadata Indexer
- **Scope:** Available in the **Free tier** with zero prior SyncSafeVault snapshots required. Replaces freezing OS shell calculations with a fast, cursor-paginated metadata index.
- **Source Adapters:**
  1. **Windows Recycle Bin:** Streams `$Recycle.Bin\<SID>\$I*` binary metadata files directly (supporting v1 Vista/7/8 and v2 Win 10/11 header layouts: version, file size, `FILETIME` deletion timestamp, UTF-16LE original path) paired with `$R*` payload files/directories across fixed drives.
  2. **macOS Trash:** Reads `~/.Trash` and accessible volume `.Trashes/<uid>` entries plus Finder `.DS_Store` `putb` (original path) / `ptbN` metadata when present, falling back to `btime`/`ctime` and explicit `original_path_confidence = "inferred"` / `"missing"` tags (defaulting restore destination to a user-chosen recovery folder when `putb` is absent).
  3. **SyncSafeVault Snapshots:** Unified adapter streaming files deleted or overwritten between a chosen snapshot/time range and the current live tree.
- **Cursor Pagination & Filters:** Never uses `OFFSET`; queries SQLite temp/index table via keyset cursor `(deleted_at_ns, item_id)` with default page size `200`. Filters:
  - Exact deletion timestamp window (`--since`, `--until` ISO-8601 / local time, UI presets: `Today`, `Last 1h`, `Last 24h`, `Custom Exact Window`)
  - Original path glob (`--glob "**/obsidian/**"`)
  - File extension / category (`--ext md,pdf,docx`)
  - Size range (`--min-bytes`, `--max-bytes`)
  - Source (`trash` | `snapshot:<id>` | `all`) and disk status (`missing-only` | `would-conflict` | `all`).
- **Acceptance Criteria:** Indexing `15,000` Trash entries streams progressively into the UI with page 1 visible in **`<200 ms`** after scan start (total metadata index `<3s` on SSD) and `<16 ms` scroll frame time.

### `FR-06` (`P0`, v0.1): Non-Freezing Dry-Run Preview & Atomic Resumable Bulk Restorer
- **Scope:** Safe bulk restoration of **10,000+ deleted or overwritten files** from Trash/Recycle Bin or snapshots via CLI and GUI.
- **Dry-Run Preview:** Mandatory preview summary (exact matched count, total bytes, required vs. available destination disk space, collision count, missing-payload count, virtualized scrollable file table) with zero filesystem mutations until user confirms.
- **Atomic Execution & Resume:**
  - Bounded worker pool (`4` default, configurable `1–8` I/O threads) so the desktop stays responsive.
  - Writes payload to `<dest-dir>/.ssv-restore-<job-id>.tmp`, verifies BLAKE3 digest (snapshots) or byte length + readback (Trash), `fsync`s, then atomically renames into target path. Cross-volume restores copy-verify-delete cleanly.
  - Persists every item's state (`pending | done | skipped | failed`) in SQLite `restore_jobs` / `restore_items`; crashing or quitting mid-restore allows one-click **Resume** without duplicating or corrupting completed files.
- **Conflict Policy:** Default `--on-conflict rename` (`name.restored-<YYYYMMDD-HHMMSS>.ext`); alternatives: `skip`, `quarantine` (routes to `FR-07`). `--on-conflict overwrite-with-backup` is permitted only with explicit confirmation and snapshots the displaced target first.
- **CLI / UI:**
  - `ssv restore --source trash|snapshot:<id> --since "2026-12-22T00:00:00" --until "2026-12-22T23:59:59" [--glob "..."] [--ext md,pdf] [--dest <path>] [--on-conflict rename|skip|quarantine] [--dry-run | --apply]`
  - `ssv restore resume <job-id>`
  - GUI displays live progress (`done/total`, `MB/s`, ETA, Pause / Cancel / Export Failed CSV).
- **Edge Cases:** Windows extended paths (`\\?\` prefix for `>260`-char paths), auto-creation of missing parent directories, Unicode NFC/NFD normalization awareness, permission errors logged per file without aborting the remaining batch, missing `$R*` orphaned `$I*` entries reported accurately as `payload_missing`.
- **Acceptance Criteria:** Restoring `15,000` files (or a filtered `3,500`-file date window) succeeds with `100%` BLAKE3 parity, zero OS shell freeze, UI frame time `<16 ms`, peak worker RSS `<128 MB`, and clean resume after `SIGKILL` at file `7,500`.

### `FR-07` (`P0`, v0.1): One-Click Conflict Quarantine & Non-Destructive Branch Preservation
- **Scope:** Eliminates silent last-write-wins overwrites and history loss (`EN-RF-029`).
- **Triggers:**
  1. External/sync overwrite replaces a locally modified file during an active disconnect or within the configurable post-reconnect grace window (`10m`).
  2. Sudden divergent hash swap paired with mtime inversion or `>50%` truncation after local edit.
  3. Restore collision when `--on-conflict quarantine` is selected.
- **Quarantine Layout:** Preserves **both** versions inside `<watch-root>/.ssv-conflicts/<YYYYMMDD-HHMMSS>-<short-id>/` (`local.<ext>` and `incoming.<ext>` + `meta.json`), keeping active Obsidian/editor trees uncluttered while remaining accessible in one click. Optional toggle exposes side-by-side `<name>.conflict-local-<ts>.<ext>` directly inside the folder for users who prefer in-app Obsidian visibility. `.ssv-conflicts/` is excluded from re-triggering watcher bursts (loop prevention).
- **Resolution Flow (CLI & UI):**
  - `ssv conflicts list [--open]`, `ssv conflicts diff <conflict-id>`, `ssv conflicts resolve <conflict-id> --keep local|incoming|both`.
  - UI renders unified line diff for UTF-8 text/Markdown files `≤10 MiB` (streamed safely); binary or larger files display size/timestamp/BLAKE3 metadata plus `Open Local` / `Open Incoming` buttons.
  - Every resolution choice retains the losing copy inside the immutable snapshot vault so zero history is ever wiped irreversibly.
- **Acceptance Criteria:** Simulating a reconnect overwrite on an edited Markdown note quarantines both versions automatically, increments the tray badge, renders an accurate diff, and leaves the unselected copy recoverable via `ssv snapshot list`.

### `FR-08` (`P1`, v0.1): Native Tray/Menu-Bar App, Onboarding & Free Sync-Health Checker
- **Scope:** Tauri v2 menu-bar (macOS) / system-tray (Windows) companion UI communicating with `ssvd` over local IPC, fully localized in `en` and `zh-CN`.
- **Views:**
  1. **Tray Popover (`<200 ms` open):** Aggregate health pill, watched-folder list (status + last snapshot age + quota bar), open alerts/conflicts count, quick buttons (`Bulk Restore`, `Run Health Check`, `Pause 1h`, `Quit`).
  2. **Bulk Restore Window:** Virtualized scrolling table (`200`-row cursor pages), exact date/time range picker, glob/extension chips, Dry-Run Summary modal, live progress bar with Pause/Resume.
  3. **Conflict Quarantine Drawer:** List of unresolved conflicts + unified text diff / binary metadata view + one-click `Keep Local` / `Keep Incoming` / `Keep Both`.
  4. **Free Sync-Health Checker (`ssv doctor`):** Opt-in scan of user-selected roots + common known config paths (Obsidian vaults, iCloud Drive, OneDrive, Dropbox, WPS/CapCut desktop draft folders—never unprompted full-drive crawling); checks disconnect risks, cloud-placeholder ratio, Trash metadata availability, disk free space, and macOS FDA status in `<5s`.
  5. **3-Step First-Run Onboarding:** Choose mode (`Free Restorer & Health Checker` or `Protected Vault`), select folders + profile, confirm quota & local-only privacy promise. Zero signup/login.
- **Acceptance Criteria:** Cold-opening the popover while `ssvd` runs renders interactive state in `<200 ms` p95; switching UI locale `en` ↔ `zh-CN` translates 100% of labels, notifications, and error strings without restart.

### `FR-09` (`P1`, v0.1): Offline Lifetime License Verification & Privacy-Safe Diagnostics
- **Scope:** Clean free/paid boundary with zero cloud dependency or backup ransom.
- **Tier Gating:**
  - **Free Forever:** `FR-05` + `FR-06` (full Trash/Recycle Bin bulk restorer, 10k+ files), `FR-08` (`ssv doctor`), and basic `FR-01` health check for `1` folder.
  - **Personal Lifetime (`$29` one-time):** Unlocks unlimited watched folders, `FR-03`/`FR-04` rolling snapshots, `FR-02` automated burst pinning, and `FR-07` conflict quarantine. Users who downgrade or lose license validity retain **permanent read/restore access** to all existing snapshots.
- **Offline Verification:** Ed25519-signed license key (`ssv license activate <key|path>`) verified strictly locally using embedded public key; zero phone-home or activation servers required.
- **Diagnostics Bundle:** `ssv export-diagnostics [--include-paths]` outputs a redacted JSON report (version, OS, watcher counters, error codes, DB `quick_check` result; zero file contents, zero paths unless user explicitly passes `--include-paths`).
- **Acceptance Criteria:** Activating a test Ed25519 key while completely offline unlocks Pro features immediately; revoking key still permits full restore of pre-existing snapshots.

### `FR-10` (`P2`, v0.2 Stretch): BYO Encrypted Replica, App Plugins & Embeddable SDK
- **BYO Off-Site Replication:** Client-side `XChaCha20-Poly1305` encrypted chunk sync to user-owned S3, Cloudflare R2, WebDAV, SMB, or local NAS (resumable multipart upload, zero 4 MiB ceiling, zero vendor-hosted storage).
- **Companion Integrations:** Obsidian plugin (status-bar sync heartbeat + inline conflict branch view), curated WPS/CapCut desktop recovery presets, and 3-way Markdown merge for text conflicts.
- **Linux Desktop Tray Polish:** AppIndicator/SNI tray package + `systemd --user` service unit.
- **B2B Embeddable SDK (`sync-safe-core`):** C-ABI / Swift / Kotlin wrappers providing transactional per-page/per-keystroke chunked autosave for mobile scanner, office, and video-editor vendors (directly closing the iOS sandbox gap in `EN-EA-019`, `CN-PL-019`, `CN-PL-032`).

---

## 5. Non-Functional Requirements

| Category | Hard Budget / Target | Measurement / Enforcement |
| --- | --- | --- |
| **Idle Daemon RAM (RSS)** | **`<50 MB`** (target `20–35 MB`) | Measured after 10 min idle watching `5` roots / `50,000` files |
| **Idle Daemon CPU** | **`<1%`** single-core avg | 10-min quiet soak across OS watcher + `30s` probe loop |
| **Tray UI Open Latency** | **`<200 ms`** p95 | Click tray icon → interactive popover with live RPC state |
| **UI Frame Responsiveness** | **`<16 ms`**/frame (60 fps) | During `10,000+` file browse, filter & restore via virtualized cursor pagination |
| **Binary / Installer Size** | `~10 MB` app target (`≤15 MB` ceiling) | Release stripped Rust + Tauri v2 bundle (zero Electron/Chromium) |
| **Bulk Restore Peak RSS** | `<128 MB` worker memory | `15,000`-file Trash/snapshot restore stress test |
| **Snapshot Latency** | `≤150 ms` post-debounce (`1 MiB` delta) | Low I/O priority so host apps suffer zero measurable typing lag |
| **Large-File Scaling** | **Zero `4 MiB` ceiling** (`≥10 GiB` single file) | Streamed via bounded `≤4 MiB` per-worker buffer (`CN-PL-035`) |
| **Scale Target** | `≥50,000` files / watched root | Synthetic watcher + incremental tree-diff benchmark |
| **Crash Safety / Durability** | Zero committed snapshot corruption | Temp-write + `fsync` + atomic `rename`; SQLite `WAL` + `synchronous=FULL`; startup `PRAGMA quick_check` |
| **Network & Privacy** | **`0` outbound connections** in v0.1 | Verified via packet/socket capture; owner-only IPC (`0600` Unix socket / SID Named Pipe) |
| **Privileges** | Zero root/admin required | Standard user install; explicit opt-in FDA guidance on macOS |
| **Localization & Paths** | `en` + `zh-CN`; full UTF-8 / NFD / UTF-16LE | Including CJK filenames and Windows `\\?\` paths `>260` chars |
| **Accessibility** | Keyboard-navigable Restore & Conflict UI | Status conveyed via icon + text label + color (never color-only) |

---

## 6. Out of Scope & Banned Anti-Patterns

### Explicit Non-Goals (v0.1)
- **No vendor-hosted cloud backup or sync storage** (BYO S3/R2/WebDAV/NAS deferred to v0.2).
- **No iOS or Android mobile app** in v0.1.
- **No custom note, PDF, office, or video editor**—strictly a companion daemon and recovery utility.
- **No forced SaaS subscription, user account, or cloud login wall.**
- **No third-party cloud API scraping or credential storage** (never prompts for iCloud, OneDrive, Dropbox, Obsidian, WPS, or CapCut passwords/tokens).

### Banned Anti-Patterns

| Banned Anti-Pattern | Why It Is Banned | Related Evidence / Principle |
| --- | --- | --- |
| Electron / bundled Chromium runtime | Blows past `<50 MB` idle RAM and `~10 MB` binary budget | Performance / zero bloat |
| Hard-coded `4 MiB` (or low fixed) file/payload ceiling | Breaks large configs, PDFs, and creative draft manifests | `CN-PL-035` |
| Loading full file or directory list into RAM | OOMs and hangs on `10k+` file restores or large scans | `EN-RF-031`, `EN-EA-019` |
| Silent last-write-wins overwrite or history wipe | Destroys user edits permanently during sync conflicts | `EN-RF-029` |
| Swallowing watcher / sync-probe / permission errors | Causes silent false sense of safety | `EN-RF-029` |
| Synchronous main-thread OS Trash/stat loops | Freezes UI and mirrors Windows Explorer's hang | `EN-RF-031` |
| Cloud ransom or license phone-home | Blocks offline recovery of a user's own files | Local-first trust promise |

---

## 7. System Architecture & Tech Stack

### Tech Stack
- **Core Workspace (`sync-safe-core`, Rust 1.82+):** `tokio` (async runtime + bounded I/O pools), `notify` + `notify-debouncer-full` (`FSEvents` / `ReadDirectoryChangesW` / `inotify`), `fastcdc`, `blake3`, `zstd`, `rusqlite` (bundled SQLite with WAL), `ed25519-dalek` (offline license), `serde` / `toml`, `tracing` (JSONL logs).
- **Daemon (`ssvd`) & CLI (`ssv`):** Single lightweight Rust workspace binaries sharing `sync-safe-core`.
- **Desktop UI (`SyncSafeVault`):** **Tauri v2** native tray/menu-bar shell using OS WebView (WKWebView on macOS, WebView2 on Windows) + lean static Preact/TypeScript frontend (zero Node runtime shipped, ~10 MB total app binary).

### Architecture Flowchart

```mermaid
flowchart LR
    subgraph OS["User Machine (100% Offline in v0.1)"]
        FS["Watched Folders (Obsidian, WPS, CapCut Drafts, PDFs)"]
        TRASH["OS Trash / Recycle Bin ($I*/$R*, ~/.Trash)"]
        SYNC["Sync Clients (Process, Heartbeat, Placeholders)"]
    end

    subgraph DAEMON["ssvd Daemon (Rust Core, sub-50 MB Idle RSS)"]
        WATCH["Event Watcher (notify: FSEvents / ReadDirectoryChangesW)"]
        PROBE["Health & Burst Watchdog (FR-01, FR-02)"]
        CHUNK["Streaming Chunker (FastCDC + BLAKE3 + zstd, no 4 MiB cap)"]
        CONF["Conflict Quarantine Engine (FR-07)"]
        TIDX["Trash Metadata Indexer (FR-05)"]
        REST["Atomic Resumable Restorer (4-8 workers, FR-06)"]
        IPC["Local IPC Server (JSON-RPC / NDJSON, 0600 or SID Pipe)"]
    end

    subgraph STORE["Local Vault Store (App Support / LOCALAPPDATA)"]
        DB["manifest.sqlite (WAL + synchronous=FULL)"]
        CHUNKS["Content-Addressed Chunks (/chunks/ab/cd/hash.chunk)"]
        LOGS["ssvd.jsonl (Structured Diagnostics)"]
    end

    subgraph CLIENTS["User Surfaces"]
        UI["Tauri v2 Tray UI (~10 MB, en / zh-CN, sub-200 ms open)"]
        CLI["ssv CLI (restore, doctor, snapshot, conflicts)"]
        NOTIF["Native Desktop Notifications & Badge"]
    end

    FS -->|"OS events"| WATCH
    SYNC -->|"30s health probes"| PROBE
    WATCH -->|"debounced 2s / 15s"| PROBE
    WATCH -->|"changed paths"| CHUNK
    PROBE -->|"disconnect / burst alert"| NOTIF
    PROBE -->|"auto-pin clean snapshot"| DB
    PROBE -->|"divergent overwrite"| CONF
    CONF -->|"preserve both"| FS
    CONF --> DB
    CHUNK -->|"temp + fsync + rename"| CHUNKS
    CHUNK --> DB
    TRASH -->|"streaming parse"| TIDX
    TIDX --> DB
    REST -->|"verify BLAKE3 + atomic rename"| FS
    CHUNKS --> REST
    TRASH --> REST
    DB --> REST
    PROBE -->|"structured events"| LOGS
    IPC <-->|"state & jobs"| DB
    IPC <-->|"cursor-paginated RPC"| UI
    IPC <-->|"JSON-RPC"| CLI
```

### On-Disk Vault Store Layout
- **macOS:** `~/Library/Application Support/SyncSafeVault/` · **Windows:** `%LOCALAPPDATA%\SyncSafeVault\` · **Linux (core):** `~/.local/share/sync-safe-vault/` (config: `~/.config/sync-safe-vault/config.toml` or unified store root).
- Layout:
  - `config.toml` — watched roots, thresholds, retention, quota, locale.
  - `manifest.sqlite` (+ `-wal`, `-shm`) — canonical metadata & job journal.
  - `chunks/<ab>/<cd>/<blake3-hex>.chunk` — immutable content-addressed blobs; header: `magic="SSVC"` (4B) + `version=1` (1B) + `codec` (`0=raw`, `1=zstd`, 1B) + `raw_len` (`u32 LE`, 4B) + payload.
  - `logs/ssvd.jsonl` — rotated structured logs (`10 MiB × 3`).
  - `ipc/ssvd.sock` (`chmod 0600` on Unix) or `\\.\pipe\sync-safe-vault-<user-sid>` (owner-only DACL on Windows).

### SQLite Manifest Schema (Core Tables)

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;

CREATE TABLE watched_roots (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  profile TEXT NOT NULL,              -- obsidian | office | creative | cloud-sync | generic
  heartbeat_glob TEXT,
  disconnect_threshold_sec INTEGER NOT NULL DEFAULT 900,
  burst_delete_count INTEGER NOT NULL DEFAULT 50,
  burst_window_sec INTEGER NOT NULL DEFAULT 10,
  quota_bytes INTEGER NOT NULL,
  max_single_file_bytes INTEGER NOT NULL DEFAULT 0, -- 0 = unlimited (no 4 MiB cap)
  include_large_media INTEGER NOT NULL DEFAULT 0,
  enabled INTEGER NOT NULL DEFAULT 1,
  last_health_state TEXT NOT NULL DEFAULT 'unknown',
  last_heartbeat_at INTEGER
);

CREATE TABLE snapshots (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  created_at INTEGER NOT NULL,        -- unix epoch ns
  reason TEXT NOT NULL,               -- debounce | manual | pre_incident | pre_overwrite
  pinned INTEGER NOT NULL DEFAULT 0,
  total_files INTEGER NOT NULL,
  total_bytes INTEGER NOT NULL
);
CREATE INDEX idx_snapshots_root_time ON snapshots(root_id, created_at DESC);

CREATE TABLE chunks (
  hash BLOB PRIMARY KEY,              -- 32-byte BLAKE3
  codec INTEGER NOT NULL,             -- 0=raw, 1=zstd
  raw_len INTEGER NOT NULL,
  stored_len INTEGER NOT NULL,
  ref_count INTEGER NOT NULL DEFAULT 0,
  tombstoned_at INTEGER
);

CREATE TABLE file_entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  mtime_ns INTEGER NOT NULL,
  file_blake3 BLOB NOT NULL,
  is_deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_entries_snap_path ON file_entries(snapshot_id, rel_path);

CREATE TABLE file_chunks (
  entry_id INTEGER NOT NULL REFERENCES file_entries(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  chunk_hash BLOB NOT NULL REFERENCES chunks(hash),
  PRIMARY KEY (entry_id, seq)
);

CREATE TABLE alerts (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  kind TEXT NOT NULL,                 -- silent_disconnect | mass_delete | mass_overwrite | dehydration | permission | low_disk
  severity TEXT NOT NULL,             -- amber | red
  affected_count INTEGER NOT NULL DEFAULT 0,
  pinned_snapshot_id TEXT REFERENCES snapshots(id),
  created_at INTEGER NOT NULL,
  acked_at INTEGER,
  snoozed_until INTEGER
);

CREATE TABLE conflicts (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES watched_roots(id),
  rel_path TEXT NOT NULL,
  quarantine_dir TEXT NOT NULL,
  local_blake3 BLOB NOT NULL,
  incoming_blake3 BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  resolved_at INTEGER,
  resolution TEXT                     -- local | incoming | both
);

CREATE TABLE trash_index_cache (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan_id TEXT NOT NULL,
  source_kind TEXT NOT NULL,          -- win_recycle | mac_trash | snapshot
  orig_path TEXT,
  path_confidence TEXT NOT NULL,      -- exact | inferred | missing
  payload_ref TEXT NOT NULL,
  ext TEXT,
  size_bytes INTEGER NOT NULL,
  deleted_at_ns INTEGER NOT NULL
);
CREATE INDEX idx_trash_cursor ON trash_index_cache(scan_id, deleted_at_ns DESC, id DESC);
CREATE INDEX idx_trash_ext ON trash_index_cache(scan_id, ext, deleted_at_ns DESC);

CREATE TABLE restore_jobs (
  id TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  dest_override TEXT,
  conflict_policy TEXT NOT NULL,      -- rename | skip | quarantine | overwrite_with_backup
  status TEXT NOT NULL,               -- preview | running | paused | completed | failed | cancelled
  total_items INTEGER NOT NULL,
  done_items INTEGER NOT NULL DEFAULT 0,
  failed_items INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE restore_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL REFERENCES restore_jobs(id) ON DELETE CASCADE,
  source_ref TEXT NOT NULL,
  target_path TEXT NOT NULL,
  expected_blake3 BLOB,
  status TEXT NOT NULL,               -- pending | done | skipped | failed
  error_msg TEXT
);
CREATE INDEX idx_restore_pending ON restore_items(job_id, status, id);
```

### Daemon ↔ UI / CLI IPC Contract
- Transport: length-prefixed NDJSON (JSON-RPC 2.0) over owner-only Unix domain socket / Windows Named Pipe.
- Core RPC methods:
  - `health.get_all() -> WatchHealth[]`
  - `watch.add(config) / watch.remove(id) / watch.list()`
  - `snapshot.create(root_id, reason, pin) / snapshot.list(root_id, cursor, limit) / snapshot.pin(id, bool) / snapshot.gc(dry_run)`
  - `alerts.list(open_only) / alerts.ack(id) / alerts.snooze(root_id, seconds)`
  - `trash.scan_start(sources) -> scan_id` (emits streaming `trash.scan_progress` events)
  - `trash.query(scan_id, filters, cursor, limit=200) -> { items[], next_cursor, total_estimate }`
  - `restore.preview(filter_spec) -> { job_id, total_items, total_bytes, conflicts, free_bytes, missing_payloads }`
  - `restore.start(job_id) / restore.pause(job_id) / restore.resume(job_id) / restore.cancel(job_id)` (emits `restore.progress` events every `200 ms`)
  - `conflicts.list(open_only) / conflicts.diff(id) / conflicts.resolve(id, policy)`
  - `doctor.run(paths[]) / license.activate(key) / diagnostics.export(include_paths)`

### CLI Surface (`ssv`)
`ssv doctor` · `ssv watch add|list|remove` · `ssv health` · `ssv snapshot create|list|diff|pin|unpin|gc|status` · `ssv alerts list|ack|snooze` · `ssv trash scan|list` · `ssv restore [--dry-run|--apply|resume]` · `ssv conflicts list|diff|resolve` · `ssv config quota` · `ssv license activate|status` · `ssv export-diagnostics`.

---

## 8. Milestones & Delivery Plan

> *Schedule assumes 2 focused engineers (1 Rust systems + 1 Tauri/UI); a solo full-stack engineer should budget 6–8 weeks for the same v0.1 gates.*

| Phase | Timeline | Deliverables | Concrete Exit Gate |
| --- | --- | --- | --- |
| **M1: Core Engine** | Week 1 | `sync-safe-core` workspace: FastCDC + BLAKE3 + zstd atomic chunk store, SQLite WAL manifest + two-phase GC, `notify` watcher + debounce + ignore presets | Unit + property tests green; `50 MiB` YAML & `500 MiB` PDF round-trip with zero 4 MiB ceiling |
| **M2: Daemon & CLI** | Week 2 | `ssvd` + IPC server, sync-client health probes (`FR-01`), burst watchdog + auto-pin (`FR-02`), Win `$I*` / macOS Trash indexer (`FR-05`), resumable `ssv restore` (`FR-06`), `ssv conflicts` (`FR-07`), `ssv doctor` (`FR-08`) | `15,000`-file synthetic delete/restore + `kill -9` mid-write crash tests pass on macOS & Windows CI |
| **M3: Tauri v2 Tray UI** | Week 3 | Menu-bar/tray shell, `<200 ms` popover, 3-step onboarding, virtualized Bulk Restore UI (`10k+` rows), Conflict diff drawer, native notifications, `en`/`zh-CN` i18n, Ed25519 offline license loader | UI `<16 ms` frame time during `10k`-file restore; binary `≤15 MB`; zero outbound sockets |
| **M4: Hardening & v0.1 GA** | Week 4 | macOS codesign/notarization (`.dmg` + Homebrew cask), Windows Authenticode installer (`.msi` + WinGet manifest), FDA UX polish, 24h idle RAM/CPU soak, free-wedge landing page | `<50 MB` idle RSS, `<1%` CPU on `50k`-file watch; zero P0/P1 bugs; public v0.1 release |
| **M5: v0.2 Stretch** | Weeks 5–10 | BYO S3/R2/WebDAV/NAS encrypted replica (`XChaCha20-Poly1305`), Obsidian companion plugin, WPS/CapCut draft recipes, 3-way Markdown merge, Linux tray package, `sync-safe-core` SDK alpha | Opt-in beta users restoring off-site replica; SDK POC integrated into 1 partner app if pivot triggered |

---

## 9. Verification & Testing Strategy

| Test Suite | Target FRs / NFRs | Procedure | Pass Criteria |
| --- | --- | --- | --- |
| **15k-File Synthetic Bulk-Delete & Restore Stress** | `FR-02`, `FR-05`, `FR-06`, `EN-RF-031` | Seed `15,000` nested files (mixed sizes, CJK/Unicode names, Windows `>260`-char paths). Mass-delete `15,000` (with `3,500` in a target 5-min timestamp window). Run Trash scan, date filter, dry-run, full/subset restore; kill daemon at item `7,500` and resume. | Burst alert fires `≤2s` past threshold; Trash page 1 `<200 ms`; UI frame time `<16 ms`; peak worker RSS `<128 MB`; `100%` BLAKE3 parity after resume |
| **Simulated Obsidian Sync Disconnect & Conflict** | `FR-01`, `FR-02`, `FR-07`, `EN-RF-029` | Mock Obsidian process + stale heartbeat mtime `>15m` with online flag → assert alert. Repeat with offline flag → assert suppressed. Reconnect and overwrite locally edited `.md` note with divergent remote content. | Disconnect alert fires once (coalesced); offline mode emits `0` false alerts; both versions preserved in `.ssv-conflicts/`; `Keep Local/Incoming/Both` leaves losing copy recoverable in snapshots |
| **Mid-Write `kill -9` Crash Recovery** | `FR-03`, `FR-04`, durability | Inject `SIGKILL` (Unix) / `TerminateProcess` (Win) across 50 randomized fault points during (a) chunk write, (b) SQLite manifest commit, (c) mark-and-sweep GC, and (d) active restore. Restart `ssvd`. | `PRAGMA quick_check == ok`; zero missing chunks for committed snapshots; orphan `.tmp` cleaned; prior snapshot 100% intact; restore job resumes cleanly |
| **Large-File / Zero-4 MiB-Ceiling Test** | `FR-03`, `CN-PL-035` | Snapshot and restore a `50 MiB` YAML config, `500 MiB` scanned PDF, and `10 GiB` sparse video draft file. | All succeed without payload-size errors; daemon heap delta `<16 MiB` (bounded streaming buffer) |
| **50k-File Scale & Idle Resource Soak** | NFRs | Watch `5` folders totaling `50,000` files over 24h soak with periodic atomic-rename edit bursts (WPS/CapCut simulation). Profile RSS, CPU, tray open latency, and release binary size. | Idle RSS `<50 MB`, idle CPU `<1%`, tray open `<200 ms` p95, bundle `≤15 MB`, `0` lost watcher events |
| **Zero-Network & IPC Security Audit** | Privacy / Security | Run full v0.1 workflow (watch, snapshot, alert, Trash restore, offline license activation) under `lsof`/`tcpdump` (macOS) and firewall capture (Windows); attempt cross-user IPC socket connect. | `0` outbound TCP/UDP packets; unauthorized local user rejected (`0600` / SID DACL) |
| **i18n & Cross-OS Matrix** | `FR-08`, compatibility | Automated tests across macOS 13+/14+ (`arm64`), Windows 10/11 (`x86_64`), and Linux core CI; verify all UI keys exist in both `en` and `zh-CN`. | `0` missing translation keys; `100%` CI green on all 3 Rust core OS targets |

---

## 10. Validation, Monetization, Risks & Kill Criteria

### Distribution Wedge & Monetization Model
- **Acquisition Wedge (Free Forever, No Login):** Ship the **Bulk Trash Restorer & Sync-Health Checker** via direct downloads, Homebrew, WinGet, and GitHub Releases—targeted directly at high-intent recovery queries (`r/ObsidianMD`, SuperUser/Windows Recycle Bin threads, V2EX, CapCut/剪映 & WPS creator communities).
- **Primary Revenue (`$29` One-Time Personal License):** Offline Ed25519 lifetime key unlocking unlimited watched vaults, rolling content-addressed snapshots, automated burst pinning, and Conflict Quarantine. Zero subscriptions, zero ads, zero backup ransom. *(Optional early-bird launch A/B test may validate `$12` launch vs. `$29` standard anchor pricing during the first 30 days, aligned with `OPP-06`.)*
- **B2B Pivot Path:** Embeddable `sync-safe-core` crash-safe autosave SDK licensed to mobile/desktop scanner, office, and video-editor teams (annual seat/royalty licensing, zero vendor storage infra).

### 30-Day Validation Metrics (Post-v0.1 Launch)

| Metric | 30-Day Target | Signal Purpose |
| --- | --- | --- |
| Total Free Wedge Installs | `≥1,500` (tracking toward `5,000` decision gate) | Organic pull from recovery & sync-health pain |
| Completed Free Trash Restores / `ssv doctor` Runs | `≥600` (`≥40%` activation) | Proves wedge solves real immediate job |
| Pro Snapshot Trial / Watch-Folder Enablement | `≥20%` of activated users | Interest in proactive protection after diagnosis |
| Free → `$29` Paid Conversion | **`≥3.0%`** (stretch `≥5.0%`) | Validates standalone desktop buyer WTP |
| Crash-Free Daemon Sessions | `≥99.5%` | Durability trust baseline |
| Data-Loss / Corrupt-Snapshot Bugs | **`0`** | Non-negotiable product invariant |
| Median macOS Onboarding Completion | `≥65%` | Detects TCC / Full Disk Access drop-off |

### Key Risks & Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| **Disaster-only discovery** (users only search *after* losing files, leaving a niche proactive buyer pool) | High | Pair free disaster-recovery wedge (`FR-05`/`FR-06`) with proactive `ssv doctor` risk report highlighting silent-disconnect exposure right at peak motivation |
| **macOS TCC / Full Disk Access friction** blocks watching `~/.Trash` or iCloud Drive | High | Let Trash-only vs. non-FDA user folders work immediately; provide 1-click System Settings jump with clear visual walkthrough |
| **Incomplete macOS Trash `putb` metadata** prevents exact original path recovery on CLI-deleted files | Medium | Surface explicit `path_confidence` badge (`exact` / `inferred` / `missing`) and allow restoring cleanly into a dated recovery directory |
| **False-positive burst alerts** from builds, `git checkout`, or cloud re-indexing | Medium | Curated `.ssvignore` presets, per-folder profiles, grouped burst notifications, and instant `Snooze 30m` |
| **CapCut/剪映 or WPS desktop internal format/path changes** | Medium | Profile paths live in updatable TOML recipes; users can always pick any arbitrary draft directory manually |
| **Code-signing & notarization overhead** (Apple Developer ID + Windows EV/Trusted Signing) | Low–Med | Budget certs before M4; publish reproducible SHA-256 checksums + Homebrew/WinGet manifests |

### Kill & Pivot Criteria (Aligned with `OPP-06`)
1. **Primary Commercial Pivot Gate:** If organic conversion from the free Bulk Trash Restorer / Sync-Health Checker utility to the **`$29` one-time proactive vault monitor stays `<3.0%` after `5,000` installs**, freeze consumer desktop feature expansion (keep free CLI/restorer maintained) and **pivot primarily to selling `sync-safe-core` as a B2B embeddable crash-safe autosave SDK** to mobile scanner, office, and video-editor developers.
2. **Pricing Sensitivity Gate:** If `$29` conversion is `1.5–2.9%` while Day-14 active snapshot retention exceeds `40%`, run one bounded `$12–$19` price test before triggering the B2B SDK pivot.
3. **Onboarding Friction Gate:** If macOS Full Disk Access abandonment exceeds `60%` during the first 14 days, decouple onboarding so users start strictly with an FDA-free selected folder + health check before prompting for Trash permissions.
4. **Hard Durability Stop-Ship Gate:** Any confirmed silent corruption or data-loss defect inside `FR-03` or `FR-06` triggers an immediate release freeze and mandatory hotfix before any marketing push continues.
