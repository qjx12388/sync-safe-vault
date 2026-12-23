import type {
  AlertRecord,
  ConflictDiff,
  ConflictMergePreview,
  ConflictRecord,
  ConflictResolution,
  DashboardState,
  DoctorReport,
  LicenseStatus,
  ReplicaStatus,
  ReplicaVerifyReport,
  RestoreJobStatus,
  RestorePreset,
  RestorePresetInput,
  RestorePreviewSpec,
  RestorePreviewSummary,
  SnapshotRecord,
  SnapshotSummary,
  TrashCursor,
  TrashItem,
  TrashQueryFilter,
  TrashQueryResult,
  TrashScanResult,
  WatchedRoot,
  WatchHealth,
} from "./ipc";

const GIB = 1024 * 1024 * 1024;
const MIB = 1024 * 1024;

let paused = false;
const enabledMockPaths = new Set<string>([
  "/Users/demo/Documents/ResearchVault",
  "/Users/demo/iCloud/DailyNotes",
  "/Users/demo/Documents/Notion Exports",
]);
let locale = "en";
let onboardingDone = true;
const storeDir = "/Users/demo/.local/share/sync-safe-vault";

let license: LicenseStatus = {
  active: true,
  tier: "personal_lifetime",
  holder: "Demo Local Vault",
  license_id: "lic-demo-001",
  issued_at: new Date(Date.now() - 86400_000 * 14).toISOString(),
  read_restore_unlocked: true,
  max_watched_roots: null,
};

let healthList: WatchHealth[] = [
  {
    root_id: "root-obsidian",
    path: "/Users/demo/Library/Mobile Documents/iCloud~md~obsidian/Documents/MainVault",
    profile: "obsidian",
    health_state: "warning",
    last_heartbeat_at: new Date(Date.now() - 18 * 60_000).toISOString(),
    last_snapshot_at: new Date(Date.now() - 4 * 60_000).toISOString(),
    snapshot_count: 142,
    store_bytes: Math.floor(1.42 * GIB),
    quota_bytes: 20 * GIB,
    open_alerts: 1,
    open_conflicts: 2,
    dataless_count: 3,
    message: "Heartbeat older than 15m while online",
  },
  {
    root_id: "root-creative",
    path: "/Users/demo/OneDrive/DesignAssets",
    profile: "creative",
    health_state: "healthy",
    last_heartbeat_at: new Date(Date.now() - 35_000).toISOString(),
    last_snapshot_at: new Date(Date.now() - 2 * 60_000).toISOString(),
    snapshot_count: 68,
    store_bytes: Math.floor(4.85 * GIB),
    quota_bytes: 20 * GIB,
    open_alerts: 0,
    open_conflicts: 0,
    dataless_count: 0,
    message: null,
  },
  {
    root_id: "root-docs",
    path: "/Users/demo/Dropbox/WorkDocs",
    profile: "general",
    health_state: "healthy",
    last_heartbeat_at: new Date(Date.now() - 42_000).toISOString(),
    last_snapshot_at: new Date(Date.now() - 9 * 60_000).toISOString(),
    snapshot_count: 54,
    store_bytes: Math.floor(0.92 * GIB),
    quota_bytes: 20 * GIB,
    open_alerts: 0,
    open_conflicts: 0,
    dataless_count: 0,
    message: null,
  },
];

let alerts: AlertRecord[] = [
  {
    id: "alert-101",
    root_id: "root-obsidian",
    kind: "silent_disconnect",
    severity: "warning",
    affected_count: 14,
    pinned_snapshot_id: "snap-pre-101",
    created_at: new Date(Date.now() - 12 * 60_000).toISOString(),
    acked_at: null,
    snoozed_until: null,
  },
];

let conflicts: ConflictRecord[] = [
  {
    id: "conf-1",
    root_id: "root-obsidian",
    rel_path: "Projects/2026-Roadmap.md",
    quarantine_dir: "/Users/demo/MainVault/.ssv-conflicts/20261222-conf1",
    local_blake3: "8d3e4f9a1c2b7e6d5a4f3c2b1a0987654321fedcba9876543210abcdef123456",
    incoming_blake3: "2a1b9c8d7e6f5a4b3c2d1e0f9876543210abcdef0123456789fedcba6543210f",
    created_at: new Date(Date.now() - 25 * 60_000).toISOString(),
    resolved_at: null,
    resolution: null,
  },
  {
    id: "conf-2",
    root_id: "root-obsidian",
    rel_path: "Assets/Architecture-Diagram.png",
    quarantine_dir: "/Users/demo/MainVault/.ssv-conflicts/20261222-conf2",
    local_blake3: "aa91bb82cc73dd64ee55ff4600112233445566778899aabbccddeeff00112233",
    incoming_blake3: "ff00ee11dd22cc33bb44aa5599887766554433221100ffeeddccbbaa99887766",
    created_at: new Date(Date.now() - 52 * 60_000).toISOString(),
    resolved_at: null,
    resolution: null,
  },
];

const conflictDiffs: Record<string, ConflictDiff> = {
  "conf-1": {
    id: "conf-1",
    rel_path: "Projects/2026-Roadmap.md",
    is_binary: false,
    too_large: false,
    local_size: 4820,
    incoming_size: 5112,
    local_blake3: conflicts[0]!.local_blake3,
    incoming_blake3: conflicts[0]!.incoming_blake3,
    unified_diff: [
      "--- local/Projects/2026-Roadmap.md",
      "+++ incoming/Projects/2026-Roadmap.md",
      "@@ -12,9 +12,11 @@",
      " ## Q1 Milestones",
      " - [x] FastCDC + BLAKE3 streaming chunk store",
      "-- [ ] Release v0.1 macOS menu-bar tray",
      "+- [x] Release v0.1 macOS menu-bar tray",
      " - [x] Atomic resumable bulk restorer",
      " ",
      " ## Recovery SLO",
      "-- Verified on 10,000 deleted notes",
      "+- Verified on 15,000 deleted notes (cursor pages)",
      "+- Zero 4 MiB ceiling verified with 50 MiB YAML payload",
      " - Offline Ed25519 license check only",
    ].join("\n"),
  },
  "conf-2": {
    id: "conf-2",
    rel_path: "Assets/Architecture-Diagram.png",
    is_binary: true,
    too_large: false,
    local_size: 1_842_331,
    incoming_size: 2_104_889,
    local_blake3: conflicts[1]!.local_blake3,
    incoming_blake3: conflicts[1]!.incoming_blake3,
    unified_diff: null,
  },
};

const TRASH_EXTS = [".md", ".canvas", ".pdf", ".png", ".yaml", ".docx", ".mp4", ".zip"];
let restorePresets: RestorePreset[] = [
  {
    id: "preset-md-recent",
    name: "Obsidian Markdown (.md)",
    sources: ["macos_trash", "snapshot_diff"],
    filter: { exts: [".md", ".canvas"] },
    dest_override: null,
    conflict_policy: "rename",
    created_at: Date.now() * 1e6 - 86400_000 * 1e6,
  },
];

let mockReplicaStatus: ReplicaStatus = {
  configured: true,
  backend: "local_dir",
  target_path: "/Volumes/NAS/ssv-replica",
  key_present: true,
  last_push_at: (Date.now() - 86400_000 * 2) * 1e6,
  last_verify_at: (Date.now() - 86400_000 * 35) * 1e6,
  last_verified_at: (Date.now() - 86400_000 * 35) * 1e6,
  last_verify_ok: true,
  encryption: "XChaCha20-Poly1305 (SSVE v1, BLAKE3 KDF, chunk-hash AAD)",
  remote_feature_enabled: false,
};

let cachedScan: { scan_id: string; items: TrashItem[]; total_bytes: number } | null = null;
const jobs = new Map<string, RestoreJobStatus & { timer?: number }>();

function ensureScan(sources: string[]): { scan_id: string; items: TrashItem[]; total_bytes: number } {
  const count = 15_000;
  const nowNs = Date.now() * 1e6;
  const items: TrashItem[] = [];
  let totalBytes = 0;
  const srcList = sources.length > 0 ? sources : ["macos_trash", "snapshot_diff"];
  for (let i = 0; i < count; i++) {
    const ext = TRASH_EXTS[i % TRASH_EXTS.length]!;
    const source_kind = srcList[i % srcList.length]!;
    const folder = i % 3 === 0 ? "MainVault/DailyNotes" : i % 3 === 1 ? "DesignAssets/Exports" : "WorkDocs/2026";
    const size_bytes = ext === ".mp4" ? 18 * MIB + (i % 50) * 90_000 : 2_048 + ((i * 7919) % 480_000);
    const id = count - i; // descending id aligned with descending time
    const deleted_at_ns = nowNs - i * 18_000 * 1e6; // spaced 18s apart
    const missing = i % 211 === 0;
    const confidence = missing ? "missing" : i % 7 === 0 ? "inferred" : "exact";
    const name =
      i % 19 === 0
        ? `会议纪要-${String(id).padStart(5, "0")}${ext}`
        : `document-${String(id).padStart(5, "0")}${ext}`;
    items.push({
      id,
      scan_id: "scan-mock-1",
      source_kind,
      orig_path: `/Users/demo/${folder}/${name}`,
      path_confidence: confidence,
      payload_ref: missing ? null : `/Users/demo/.Trash/${name}`,
      ext,
      size_bytes,
      deleted_at_ns,
    });
    totalBytes += size_bytes;
  }
  cachedScan = { scan_id: "scan-mock-1", items, total_bytes: totalBytes };
  return cachedScan;
}

function globToRegex(glob: string): RegExp {
  const escaped = glob
    .replace(/[.+^${}()|[\]\\]/g, "\\$&")
    .replace(/\*\*/g, "__DBLSTAR__")
    .replace(/\*/g, "[^/]*")
    .replace(/\?/g, ".")
    .replace(/__DBLSTAR__/g, ".*");
  return new RegExp(escaped, "i");
}

function applyFilter(items: TrashItem[], filter: TrashQueryFilter): TrashItem[] {
  const re = filter.glob?.trim() ? globToRegex(filter.glob.trim()) : null;
  const exts = filter.exts?.length ? new Set(filter.exts.map((e) => e.toLowerCase())) : null;
  return items.filter((item) => {
    if (filter.since_ns !== undefined && item.deleted_at_ns < filter.since_ns) return false;
    if (filter.until_ns !== undefined && item.deleted_at_ns > filter.until_ns) return false;
    if (filter.source_kind && item.source_kind !== filter.source_kind) return false;
    if (filter.missing_only && item.payload_ref !== null) return false;
    if (filter.min_bytes !== undefined && item.size_bytes < filter.min_bytes) return false;
    if (filter.max_bytes !== undefined && item.size_bytes > filter.max_bytes) return false;
    if (exts && !exts.has(item.ext.toLowerCase())) return false;
    if (re && !re.test(item.orig_path)) return false;
    return true;
  });
}

function buildDashboard(): DashboardState {
  const open_alerts = alerts.filter((a) => !a.acked_at).length;
  const open_conflicts = conflicts.filter((c) => !c.resolved_at).length;
  const total_store_bytes = healthList.reduce((acc, r) => acc + r.store_bytes, 0);
  const total_quota_bytes = 20 * GIB;
  return {
    health: healthList.map((h) => ({
      ...h,
      health_state: paused ? "paused" : h.health_state,
      open_alerts: alerts.filter((a) => a.root_id === h.root_id && !a.acked_at).length,
      open_conflicts: conflicts.filter((c) => c.root_id === h.root_id && !c.resolved_at).length,
    })),
    open_alerts,
    open_conflicts,
    paused,
    license,
    total_store_bytes,
    total_quota_bytes,
    store_dir: storeDir,
    onboarding_done: onboardingDone,
    locale,
  };
}

function startJobTicker(job: RestoreJobStatus & { timer?: number }) {
  if (job.timer !== undefined) window.clearInterval(job.timer);
  job.status = "running";
  job.timer = window.setInterval(() => {
    if (job.status !== "running") {
      if (job.timer !== undefined) window.clearInterval(job.timer);
      job.timer = undefined;
      return;
    }
    const step = Math.max(1, Math.ceil(job.total_items / 18));
    job.done_items = Math.min(job.total_items - job.failed_items, job.done_items + step);
    if (job.done_items + job.failed_items >= job.total_items) {
      job.status = "completed";
      if (job.timer !== undefined) window.clearInterval(job.timer);
      job.timer = undefined;
    }
  }, 300);
}

export async function mockInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  await new Promise((r) => setTimeout(r, 40));

  switch (cmd) {
    case "get_dashboard_state":
      return buildDashboard() as T;
    case "get_health_all":
      return buildDashboard().health as T;
    case "add_watch_root": {
      const path = String(args?.path ?? "").trim();
      const profile = String(args?.profile ?? "general");
      const heartbeatGlob = (args?.heartbeatGlob as string | null | undefined) ?? null;
      const id = `root-${Date.now()}`;
      healthList = [
        ...healthList,
        {
          root_id: id,
          path,
          profile,
          health_state: "healthy",
          last_heartbeat_at: new Date().toISOString(),
          last_snapshot_at: new Date().toISOString(),
          snapshot_count: 1,
          store_bytes: 12 * MIB,
          quota_bytes: 20 * GIB,
          open_alerts: 0,
          open_conflicts: 0,
          dataless_count: 0,
          message: null,
        },
      ];
      const rec: WatchedRoot = { id, path, profile, heartbeat_glob: heartbeatGlob };
      return rec as T;
    }
    case "remove_watch_root": {
      const id = String(args?.id ?? "");
      healthList = healthList.filter((h) => h.root_id !== id);
      return true as T;
    }
    case "create_snapshot": {
      const rootId = String(args?.rootId ?? "");
      healthList = healthList.map((h) =>
        h.root_id === rootId
          ? { ...h, snapshot_count: h.snapshot_count + 1, last_snapshot_at: new Date().toISOString() }
          : h,
      );
      const snap: SnapshotRecord = {
        id: `snap-${Date.now()}`,
        root_id: rootId,
        reason: String(args?.reason ?? "manual"),
        pinned: Boolean(args?.pin),
        created_at: new Date().toISOString(),
      };
      return snap as T;
    }
    case "list_alerts": {
      const openOnly = Boolean(args?.openOnly);
      return (openOnly ? alerts.filter((a) => !a.acked_at) : alerts) as T;
    }
    case "ack_alert": {
      const id = String(args?.id ?? "");
      alerts = alerts.map((a) => (a.id === id ? { ...a, acked_at: new Date().toISOString() } : a));
      healthList = healthList.map((h) => ({
        ...h,
        open_alerts: alerts.filter((a) => a.root_id === h.root_id && !a.acked_at).length,
        health_state:
          alerts.some((a) => a.root_id === h.root_id && !a.acked_at) ? h.health_state : "healthy",
      }));
      return true as T;
    }
    case "snooze_root": {
      const rootId = String(args?.rootId ?? "");
      const seconds = Number(args?.seconds ?? 3600);
      const until = new Date(Date.now() + seconds * 1000).toISOString();
      alerts = alerts.map((a) => (a.root_id === rootId ? { ...a, snoozed_until: until } : a));
      return true as T;
    }
    case "trash_scan_start": {
      const sources = (args?.sources as string[]) ?? ["macos_trash", "snapshot_diff"];
      const scan = ensureScan(sources);
      const res: TrashScanResult = {
        scan_id: scan.scan_id,
        total_items: scan.items.length,
        total_bytes: scan.total_bytes,
      };
      return res as T;
    }
    case "trash_query": {
      if (!cachedScan) ensureScan(["macos_trash", "snapshot_diff"]);
      const filter = (args?.filters as TrashQueryFilter) ?? {};
      const cursor = (args?.cursor as TrashCursor | null) ?? null;
      const limit = Math.min(500, Math.max(1, Number(args?.limit ?? 200)));
      const filtered = applyFilter(cachedScan!.items, filter);
      const afterCursor = cursor
        ? filtered.filter(
            (it) =>
              it.deleted_at_ns < cursor.deleted_at_ns ||
              (it.deleted_at_ns === cursor.deleted_at_ns && it.id < cursor.id),
          )
        : filtered;
      const page = afterCursor.slice(0, limit);
      const last = page[page.length - 1];
      const next_cursor: TrashCursor | null =
        afterCursor.length > limit && last ? { deleted_at_ns: last.deleted_at_ns, id: last.id } : null;
      const res: TrashQueryResult = {
        items: page,
        next_cursor,
        total_estimate: filtered.length,
      };
      return res as T;
    }
    case "restore_preview": {
      if (!cachedScan) ensureScan(["macos_trash", "snapshot_diff"]);
      const spec = args?.spec as RestorePreviewSpec;
      const matched = applyFilter(cachedScan!.items, spec.filter ?? {});
      const missing_payloads = matched.filter((it) => it.payload_ref === null).length;
      const total_bytes = matched.reduce((acc, it) => acc + it.size_bytes, 0);
      const job_id = `job-${Date.now()}`;
      const summary: RestorePreviewSummary = {
        job_id,
        total_items: matched.length,
        total_bytes,
        conflicts: Math.min(matched.length, Math.floor(matched.length * 0.04)),
        free_bytes: 184 * GIB,
        missing_payloads,
      };
      jobs.set(job_id, {
        job_id,
        status: "preview",
        total_items: matched.length,
        done_items: 0,
        failed_items: missing_payloads,
        conflict_policy: spec.conflict_policy,
        source: spec.scan_id,
        dest_override: spec.dest_override ?? null,
      });
      return summary as T;
    }
    case "restore_start": {
      const jobId = String(args?.jobId ?? "");
      const job = jobs.get(jobId);
      if (!job) throw new Error(`Unknown job ${jobId}`);
      startJobTicker(job);
      return { ...job, timer: undefined } as T;
    }
    case "restore_pause": {
      const jobId = String(args?.jobId ?? "");
      const job = jobs.get(jobId);
      if (!job) throw new Error(`Unknown job ${jobId}`);
      job.status = "paused";
      if (job.timer !== undefined) window.clearInterval(job.timer);
      job.timer = undefined;
      return { ...job, timer: undefined } as T;
    }
    case "restore_resume": {
      const jobId = String(args?.jobId ?? "");
      const job = jobs.get(jobId);
      if (!job) throw new Error(`Unknown job ${jobId}`);
      startJobTicker(job);
      return { ...job, timer: undefined } as T;
    }
    case "restore_cancel": {
      const jobId = String(args?.jobId ?? "");
      const job = jobs.get(jobId);
      if (!job) throw new Error(`Unknown job ${jobId}`);
      job.status = "cancelled";
      if (job.timer !== undefined) window.clearInterval(job.timer);
      job.timer = undefined;
      return { ...job, timer: undefined } as T;
    }
    case "restore_status": {
      const jobId = String(args?.jobId ?? "");
      const job = jobs.get(jobId);
      if (!job) throw new Error(`Unknown job ${jobId}`);
      return { ...job, timer: undefined } as T;
    }
    case "conflicts_list": {
      const openOnly = Boolean(args?.openOnly);
      return (openOnly ? conflicts.filter((c) => !c.resolved_at) : conflicts) as T;
    }
    case "conflicts_diff": {
      const id = String(args?.id ?? "");
      const diff = conflictDiffs[id];
      if (!diff) throw new Error(`Conflict ${id} not found`);
      return diff as T;
    }
    case "conflicts_merge_preview": {
      const id = String(args?.id ?? "");
      const diff = conflictDiffs[id];
      if (!diff) throw new Error(`Conflict ${id} not found`);
      const preview: ConflictMergePreview = diff.is_binary
        ? {
            id: diff.id,
            rel_path: diff.rel_path,
            base_snapshot_id: null,
            base_found: false,
            is_binary: true,
            too_large: false,
            conflict_count: 0,
            clean_merge: false,
            merged_text: null,
          }
        : {
            id: diff.id,
            rel_path: diff.rel_path,
            base_snapshot_id: "snap-base-001",
            base_found: true,
            is_binary: false,
            too_large: false,
            conflict_count: 0,
            clean_merge: true,
            merged_text: [
              "## Q1 Milestones",
              "- [x] FastCDC + BLAKE3 streaming chunk store",
              "- [x] Release v0.1 macOS menu-bar tray",
              "- [x] Atomic resumable bulk restorer",
              "",
              "## Recovery SLO",
              "- Verified on 15,000 deleted notes (cursor pages)",
              "- Zero 4 MiB ceiling verified with 50 MiB YAML payload",
              "- Offline Ed25519 license check only",
            ].join("\n"),
          };
      return preview as T;
    }
    case "conflicts_resolve": {
      const id = String(args?.id ?? "");
      const policy = String(args?.policy ?? "local") as ConflictResolution;
      const now = new Date().toISOString();
      let updated: ConflictRecord | undefined;
      conflicts = conflicts.map((c) => {
        if (c.id !== id) return c;
        updated = { ...c, resolved_at: now, resolution: policy };
        return updated;
      });
      if (!updated) throw new Error(`Conflict ${id} not found`);
      return updated as T;
    }
    case "doctor_run": {
      const report: DoctorReport = {
        ok: true,
        os: "macos",
        arch: "arm64",
        disk_free_bytes: 184 * GIB,
        disk_total_bytes: 512 * GIB,
        trash_accessible: true,
        fda_hint:
          "Grant Full Disk Access to SyncSafeVault in System Settings if ~/.Trash or iCloud Drive returns permission errors.",
        db_quick_check: "ok",
        roots_checked: healthList.length,
        ipc_transport: "unix_socket",
        login_item_status: "not_registered",
        findings: [
          {
            level: "ok",
            code: "sqlite_integrity",
            message: "manifest.sqlite PRAGMA quick_check returned ok (WAL + synchronous=FULL).",
          },
          {
            level: "warning",
            code: "dataless_placeholders",
            message: "3 SF_DATALESS cloud-only placeholders detected inside MainVault.",
          },
          {
            level: "info",
            code: "zero_outbound_net",
            message: "v0.1 offline mode active: 0 outbound network sockets.",
          },
        ],
      };
      return report as T;
    }
    case "get_login_item_status":
      return {
        supported: true,
        enabled: false,
        requires_approval: false,
        status: "not_registered",
        mechanism: "SMAppService",
      } as T;
    case "set_login_item_enabled": {
      const enabled = Boolean(args?.enabled);
      return {
        supported: true,
        enabled,
        requires_approval: false,
        status: enabled ? "enabled" : "not_registered",
        mechanism: "SMAppService",
      } as T;
    }
    case "open_fda_settings":
      return true as T;
    case "license_status":
      return license as T;
    case "replica_status":
      return { ...mockReplicaStatus } as T;
    case "replica_verify": {
      const ts = Date.now() * 1e6;
      mockReplicaStatus = {
        ...mockReplicaStatus,
        last_verify_at: ts,
        last_verified_at: ts,
        last_verify_ok: true,
      };
      const rep: ReplicaVerifyReport = {
        ok: true,
        backend: mockReplicaStatus.backend ?? "local_dir",
        target_path: mockReplicaStatus.target_path ?? "",
        manifest_ok: true,
        chunks_checked: 128,
        chunks_ok: 128,
        corrupted_chunks: [],
        missing_chunks: [],
        error: null,
      };
      return rep as T;
    }
    case "snapshot_status": {
      const totalStored = healthList.reduce((acc, h) => acc + h.store_bytes, 0);
      const summary: SnapshotSummary = {
        root_count: healthList.length,
        snapshot_count: healthList.reduce((acc, h) => acc + h.snapshot_count, 0),
        pinned_count: 2,
        chunk_count: 1420,
        total_raw_bytes: Math.floor(totalStored * 1.45),
        total_stored_bytes: totalStored,
        dedup_ratio: 1.45,
        orphan_tmp_cleaned: 0,
        per_root_bytes: healthList.map((h) => ({
          root_id: h.root_id,
          path: h.path,
          profile: h.profile,
          stored_bytes: h.store_bytes,
          raw_bytes: Math.floor(h.store_bytes * 1.45),
          quota_bytes: h.quota_bytes,
          snapshot_count: h.snapshot_count,
        })),
      };
      return summary as T;
    }
    case "restore_presets_list":
      return [...restorePresets] as T;
    case "restore_preset_save": {
      const input = args?.input as RestorePresetInput;
      const saved: RestorePreset = {
        id: `preset-${Date.now()}`,
        name: input.name,
        sources: input.sources,
        filter: input.filter ?? {},
        dest_override: input.dest_override ?? null,
        conflict_policy: input.conflict_policy ?? "rename",
        created_at: Date.now() * 1e6,
      };
      restorePresets = [saved, ...restorePresets];
      return saved as T;
    }
    case "restore_preset_delete": {
      const idOrName = String(args?.idOrName ?? "");
      const before = restorePresets.length;
      restorePresets = restorePresets.filter((p) => p.id !== idOrName && p.name !== idOrName);
      return (restorePresets.length < before) as T;
    }
    case "consume_initial_deep_link":
      return null as T;
    case "license_activate": {
      const key = String(args?.key ?? "").trim();
      if (!key.startsWith("SSV1.") || key.split(".").length !== 3) {
        throw new Error("Invalid offline license format (expected SSV1.<payload>.<signature>)");
      }
      license = {
        active: true,
        tier: "personal_lifetime",
        holder: "Offline Verified User",
        license_id: `lic-${Date.now()}`,
        issued_at: new Date().toISOString(),
        read_restore_unlocked: true,
        max_watched_roots: null,
      };
      return license as T;
    }
    case "set_locale":
      locale = String(args?.locale ?? "en");
      return true as T;
    case "set_onboarding_done":
      onboardingDone = Boolean(args?.done);
      return true as T;
    case "set_paused":
      paused = Boolean(args?.paused);
      return true as T;
    case "recipes_detect": {
      const recipes = [
        {
          recipe_id: "obsidian",
          name: "Obsidian Vault",
          category: "notes",
          profile: "obsidian",
          description: "Markdown knowledge vaults discovered from obsidian.json and default folders.",
          app_installed: true,
          app_bundle_path: "/Applications/Obsidian.app",
          detected_paths: ["/Users/demo/Documents/ResearchVault", "/Users/demo/iCloud/DailyNotes"],
          enabled_root_ids: healthList.filter((h) => h.path.includes("MainVault") || h.path.includes("Research")).map((h) => h.root_id),
          enabled_paths: ["/Users/demo/Documents/ResearchVault"],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: ".obsidian/ssv-heartbeat.json",
          ignore_globs: [".obsidian/workspace*.json"],
        },
        {
          recipe_id: "notion-local",
          name: "Notion Local Exports",
          category: "notes",
          profile: "generic",
          description: "Snapshots local Notion Markdown/CSV export archives and workspace cache.",
          app_installed: true,
          app_bundle_path: "/Applications/Notion.app",
          detected_paths: ["/Users/demo/Documents/Notion Exports"],
          enabled_root_ids: ["mock-notion"],
          enabled_paths: ["/Users/demo/Documents/Notion Exports"],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["**/Cache/**"],
        },
        {
          recipe_id: "wps-office",
          name: "WPS Office Recovery & Drafts",
          category: "office",
          profile: "office",
          description: "Protects WPS Office local backup & draft folders against mid-edit crashes.",
          app_installed: true,
          app_bundle_path: "/Applications/wpsoffice.app",
          detected_paths: ["/Users/demo/Library/Containers/com.kingsoft.wpsoffice.mac/backup"],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: "*.backup",
          ignore_globs: ["~$*", "*.tmp"],
        },
        {
          recipe_id: "blender",
          name: "Blender Projects & Autosaves",
          category: "creative",
          profile: "creative",
          description: "Snapshots .blend project files and local Blender configuration/autosaves.",
          app_installed: true,
          app_bundle_path: "/Applications/Blender.app",
          detected_paths: ["/Users/demo/Library/Application Support/Blender"],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["*.blend1"],
        },
        {
          recipe_id: "google-drive",
          name: "Google Drive",
          category: "cloud_drive",
          profile: "generic",
          description: "Monitors local CloudStorage/GoogleDrive-* mounts for sync conflicts and deletions.",
          app_installed: true,
          app_bundle_path: "/Applications/Google Drive.app",
          detected_paths: ["/Users/demo/Library/CloudStorage/GoogleDrive-demo@example.com"],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: [".tmp.drivedownload/**"],
        },
        {
          recipe_id: "icloud-drive",
          name: "iCloud Drive",
          category: "cloud_drive",
          profile: "generic",
          description: "Guards synced iCloud Drive documents against eviction glitches and mass deletes.",
          app_installed: true,
          app_bundle_path: null,
          detected_paths: ["/Users/demo/Library/Mobile Documents/com~apple~CloudDocs"],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: [".DS_Store", "*.icloud"],
        },
        {
          recipe_id: "capcut-cn",
          name: "CapCut CN / 剪映专业版",
          category: "creative",
          profile: "creative",
          description: "Protects JianyingPro/CapCut desktop draft_content.json timelines & subtitles.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: "*/draft_content.json",
          ignore_globs: ["**/Cache/**"],
        },
        {
          recipe_id: "ms-office",
          name: "Microsoft Office AutoRecovery",
          category: "office",
          profile: "office",
          description: "Safeguards Word, Excel, and PowerPoint AutoRecovery folders locally.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["~$*"],
        },
        {
          recipe_id: "logseq",
          name: "Logseq Graph",
          category: "notes",
          profile: "obsidian",
          description: "Protects local-first Logseq journals, pages, and graph assets.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["logseq/bak/**"],
        },
        {
          recipe_id: "typora",
          name: "Typora Markdown",
          category: "notes",
          profile: "generic",
          description: "Versions Markdown documents and draft folders edited with Typora.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["*.tmp"],
        },
        {
          recipe_id: "onedrive",
          name: "OneDrive",
          category: "cloud_drive",
          profile: "generic",
          description: "Snapshots local OneDrive synced folders and detects silent sync pauses.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["*.tmp"],
        },
        {
          recipe_id: "dropbox",
          name: "Dropbox",
          category: "cloud_drive",
          profile: "generic",
          description: "Protects local Dropbox folders from accidental deletes and conflict overwrites.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: [".dropbox.cache/**"],
        },
        {
          recipe_id: "scan-folder",
          name: "Scanned PDF & Document Landing Folder",
          category: "custom",
          profile: "creative",
          description: "Snapshots multi-page scanned PDFs and receipts immediately upon landing.",
          app_installed: false,
          app_bundle_path: null,
          detected_paths: [],
          enabled_root_ids: [],
          enabled_paths: [],
          disabled_root_ids: [],
          disabled_paths: [],
          heartbeat_glob: null,
          ignore_globs: ["*.tmp"],
        },
      ];
      return recipes.map((r) => ({
        ...r,
        enabled_paths: r.detected_paths.filter((p) => enabledMockPaths.has(p)),
        enabled_root_ids: r.detected_paths.filter((p) => enabledMockPaths.has(p)).map((p) => `mock-${p}`),
      })) as T;
    }
    case "recipes_apply": {
      const target = String(args?.path ?? "");
      if (target) enabledMockPaths.add(target);
      return {
        id: `mock-${Date.now()}`,
        path: target,
        profile: "generic",
        heartbeat_glob: null,
        enabled: true,
      } as T;
    }
    case "watch_set_enabled": {
      const target = String(args?.idOrPath ?? "");
      const en = Boolean(args?.enabled);
      if (en) enabledMockPaths.add(target);
      else enabledMockPaths.delete(target);
      return {
        id: target,
        path: target,
        profile: "generic",
        heartbeat_glob: null,
        enabled: en,
      } as T;
    }
    case "pick_folder":
      return "/Users/demo/Documents/CustomProject" as T;
    case "get_cli_install_status":
      return {
        installed: true,
        target_path: "/Users/demo/.local/bin/ssv",
        source_path: "/Applications/SyncSafeVault.app/Contents/MacOS/ssv",
        in_path: true,
      } as T;
    case "install_cli_symlink":
      return {
        installed: true,
        target_path: "/Users/demo/.local/bin/ssv",
        source_path: "/Applications/SyncSafeVault.app/Contents/MacOS/ssv",
        in_path: true,
      } as T;
    case "quit_app":
      return undefined as T;
    default:
      throw new Error(`Unhandled mock IPC command: ${cmd}`);
  }
}
