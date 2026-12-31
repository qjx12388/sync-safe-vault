import { invoke } from "@tauri-apps/api/core";

export type HealthState =
  | "healthy"
  | "warning"
  | "critical"
  | "paused"
  | "offline"
  | "degraded"
  | "disconnected"
  | "permission_denied"
  | string;

export type ConflictPolicy = "rename" | "skip" | "quarantine" | "overwrite_with_backup";
export type ConflictResolution = "local" | "incoming" | "both" | "merged";

export interface WatchHealth {
  root_id: string;
  path: string;
  profile: string;
  health_state: HealthState;
  last_heartbeat_at: string | number | null;
  last_snapshot_at: string | number | null;
  snapshot_count: number;
  store_bytes: number;
  quota_bytes: number;
  open_alerts: number;
  open_conflicts: number;
  dataless_count: number;
  message: string | null;
}

export interface WatchedRoot {
  id: string;
  path: string;
  profile: string;
  heartbeat_glob: string | null;
  enabled?: boolean;
  created_at?: string;
}

export interface SnapshotRecord {
  id: string;
  root_id: string;
  reason?: string;
  pinned?: boolean;
  created_at: string;
  file_count?: number;
  total_bytes?: number;
}

export interface TrashItem {
  id: number;
  scan_id: string;
  source_kind: string;
  orig_path: string;
  path_confidence: "exact" | "inferred" | "missing" | string;
  payload_ref: string | null;
  ext: string;
  size_bytes: number;
  deleted_at_ns: number;
}

export interface TrashCursor {
  deleted_at_ns: number;
  id: number;
}

export interface TrashQueryFilter {
  since_ns?: number;
  until_ns?: number;
  glob?: string;
  exts?: string[];
  min_bytes?: number;
  max_bytes?: number;
  source_kind?: string;
  missing_only?: boolean;
}

export interface TrashScanResult {
  scan_id: string;
  total_items: number;
  total_bytes: number;
}

export interface TrashQueryResult {
  items: TrashItem[];
  next_cursor: TrashCursor | null;
  total_estimate: number;
}

export interface RestorePreviewSpec {
  scan_id: string;
  dest_override?: string;
  conflict_policy: ConflictPolicy;
  filter: TrashQueryFilter;
}

export interface RestorePreviewSummary {
  job_id: string;
  total_items: number;
  total_bytes: number;
  conflicts: number;
  free_bytes: number;
  missing_payloads: number;
}

export interface RestoreJobStatus {
  job_id: string;
  status: "preview" | "running" | "paused" | "completed" | "cancelled" | "failed" | string;
  total_items: number;
  done_items: number;
  failed_items: number;
  conflict_policy: ConflictPolicy | string;
  source: string;
  dest_override: string | null;
}

export interface ConflictRecord {
  id: string;
  root_id: string;
  rel_path: string;
  quarantine_dir: string;
  local_blake3: string;
  incoming_blake3: string;
  created_at: string | number;
  resolved_at: string | number | null;
  resolution: ConflictResolution | string | null;
}

export interface ConflictDiff {
  id: string;
  rel_path: string;
  is_binary: boolean;
  too_large: boolean;
  local_size: number;
  incoming_size: number;
  local_blake3: string;
  incoming_blake3: string;
  unified_diff: string | null;
}

export interface ConflictMergePreview {
  id: string;
  rel_path: string;
  base_snapshot_id: string | null;
  base_found: boolean;
  is_binary: boolean;
  too_large: boolean;
  conflict_count: number;
  clean_merge: boolean;
  merged_text: string | null;
}

export interface AlertRecord {
  id: string;
  root_id: string;
  kind: string;
  severity: "critical" | "warning" | "info" | string;
  affected_count: number;
  pinned_snapshot_id: string | null;
  created_at: string | number;
  acked_at: string | number | null;
  snoozed_until: string | number | null;
}

export interface DoctorFinding {
  level: "ok" | "info" | "warning" | "error" | "critical" | string;
  code: string;
  message: string;
}

export interface DoctorReport {
  ok: boolean;
  os: string;
  arch: string;
  disk_free_bytes: number;
  disk_total_bytes: number;
  trash_accessible: boolean;
  fda_hint: string | null;
  db_quick_check: string;
  roots_checked: number;
  ipc_transport?: string | null;
  login_item_status?: string | null;
  findings: DoctorFinding[];
}

export interface LoginItemStatus {
  supported: boolean;
  enabled: boolean;
  requires_approval: boolean;
  status: string;
  mechanism: string;
}

export interface LicenseStatus {
  active: boolean;
  tier: string;
  holder: string | null;
  license_id: string | null;
  issued_at: string | null;
  read_restore_unlocked: true;
  max_watched_roots: number | null;
}

export interface ReplicaStatus {
  configured: boolean;
  backend: string | null;
  target_path: string | null;
  key_present: boolean;
  last_push_at: number | null;
  last_verify_at: number | null;
  last_verified_at?: number | null;
  last_verify_ok: boolean | null;
  encryption: string;
  endpoint?: string | null;
  bucket?: string | null;
  region?: string | null;
  prefix?: string | null;
  remote_feature_enabled?: boolean;
}

export interface ReplicaVerifyReport {
  ok: boolean;
  backend: string;
  target_path: string;
  manifest_ok: boolean;
  chunks_checked: number;
  chunks_ok: number;
  corrupted_chunks: string[];
  missing_chunks: string[];
  error: string | null;
}

export interface RootStorageUsage {
  root_id: string;
  path: string;
  profile: string;
  stored_bytes: number;
  raw_bytes: number;
  quota_bytes: number;
  snapshot_count: number;
}

export interface SnapshotSummary {
  root_count: number;
  snapshot_count: number;
  pinned_count: number;
  chunk_count: number;
  total_raw_bytes: number;
  total_stored_bytes: number;
  dedup_ratio: number;
  orphan_tmp_cleaned: number;
  per_root_bytes?: RootStorageUsage[];
}

export interface RestorePreset {
  id: string;
  name: string;
  sources: string[];
  filter: TrashQueryFilter;
  dest_override: string | null;
  conflict_policy: ConflictPolicy | string;
  created_at: number;
}

export interface RestorePresetInput {
  name: string;
  sources: string[];
  filter: TrashQueryFilter;
  dest_override?: string;
  conflict_policy: ConflictPolicy;
}

export interface DashboardState {
  health: WatchHealth[];
  open_alerts: number;
  open_conflicts: number;
  paused: boolean;
  license: LicenseStatus;
  total_store_bytes: number;
  total_quota_bytes: number;
  store_dir: string;
  onboarding_done: boolean;
  locale: string;
}

export interface DetectedRecipe {
  recipe_id: string;
  name: string;
  category: string;
  profile: string;
  description: string;
  app_installed: boolean;
  app_bundle_path: string | null;
  detected_paths: string[];
  enabled_root_ids: string[];
  enabled_paths: string[];
  disabled_root_ids: string[];
  disabled_paths: string[];
  heartbeat_glob: string | null;
  ignore_globs: string[];
}

export interface CliInstallStatus {
  installed: boolean;
  target_path: string;
  source_path: string;
  in_path: boolean;
}

type MockModule = typeof import("./mock");
let mockModPromise: Promise<MockModule> | null = null;

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauriRuntime()) {
    return invoke<T>(cmd, args);
  }
  if (!mockModPromise) {
    mockModPromise = import("./mock");
  }
  const { mockInvoke } = await mockModPromise;
  return mockInvoke<T>(cmd, args);
}

export const ipc = {
  get_dashboard_state(): Promise<DashboardState> {
    return call<DashboardState>("get_dashboard_state");
  },

  get_health_all(): Promise<WatchHealth[]> {
    return call<WatchHealth[]>("get_health_all");
  },

  add_watch_root(args: {
    path: string;
    profile: string;
    heartbeatGlob?: string | null;
  }): Promise<WatchedRoot> {
    return call<WatchedRoot>("add_watch_root", args);
  },

  remove_watch_root(args: { id: string }): Promise<boolean> {
    return call<boolean>("remove_watch_root", args);
  },

  create_snapshot(args: {
    rootId: string;
    reason?: string;
    pin?: boolean;
  }): Promise<SnapshotRecord> {
    return call<SnapshotRecord>("create_snapshot", args);
  },

  list_alerts(args: { openOnly: boolean }): Promise<AlertRecord[]> {
    return call<AlertRecord[]>("list_alerts", args);
  },

  ack_alert(args: { id: string }): Promise<boolean> {
    return call<boolean>("ack_alert", args);
  },

  snooze_root(args: { rootId: string; seconds: number }): Promise<boolean> {
    return call<boolean>("snooze_root", args);
  },

  trash_scan_start(args: { sources: string[] }): Promise<TrashScanResult> {
    return call<TrashScanResult>("trash_scan_start", args);
  },

  trash_query(args: {
    scanId: string;
    filters: TrashQueryFilter;
    cursor: TrashCursor | null;
    limit: number;
  }): Promise<TrashQueryResult> {
    return call<TrashQueryResult>("trash_query", args);
  },

  restore_preview(args: { spec: RestorePreviewSpec }): Promise<RestorePreviewSummary> {
    return call<RestorePreviewSummary>("restore_preview", args);
  },

  restore_start(args: { jobId: string }): Promise<RestoreJobStatus> {
    return call<RestoreJobStatus>("restore_start", args);
  },

  restore_pause(args: { jobId: string }): Promise<RestoreJobStatus> {
    return call<RestoreJobStatus>("restore_pause", args);
  },

  restore_resume(args: { jobId: string }): Promise<RestoreJobStatus> {
    return call<RestoreJobStatus>("restore_resume", args);
  },

  restore_cancel(args: { jobId: string }): Promise<RestoreJobStatus> {
    return call<RestoreJobStatus>("restore_cancel", args);
  },

  restore_status(args: { jobId: string }): Promise<RestoreJobStatus> {
    return call<RestoreJobStatus>("restore_status", args);
  },

  conflicts_list(args: { openOnly: boolean }): Promise<ConflictRecord[]> {
    return call<ConflictRecord[]>("conflicts_list", args);
  },

  conflicts_diff(args: { id: string }): Promise<ConflictDiff> {
    return call<ConflictDiff>("conflicts_diff", args);
  },

  conflicts_merge_preview(args: { id: string }): Promise<ConflictMergePreview> {
    return call<ConflictMergePreview>("conflicts_merge_preview", args);
  },

  conflicts_resolve(args: {
    id: string;
    policy: ConflictResolution;
  }): Promise<ConflictRecord> {
    return call<ConflictRecord>("conflicts_resolve", args);
  },

  doctor_run(args: { paths: string[] }): Promise<DoctorReport> {
    return call<DoctorReport>("doctor_run", args);
  },

  get_login_item_status(): Promise<LoginItemStatus> {
    return call<LoginItemStatus>("get_login_item_status");
  },

  set_login_item_enabled(args: { enabled: boolean }): Promise<LoginItemStatus> {
    return call<LoginItemStatus>("set_login_item_enabled", args);
  },

  open_fda_settings(): Promise<boolean> {
    return call<boolean>("open_fda_settings");
  },

  license_status(): Promise<LicenseStatus> {
    return call<LicenseStatus>("license_status");
  },

  license_activate(args: { key: string }): Promise<LicenseStatus> {
    return call<LicenseStatus>("license_activate", args);
  },

  replica_status(): Promise<ReplicaStatus> {
    return call<ReplicaStatus>("replica_status");
  },

  replica_verify(): Promise<ReplicaVerifyReport> {
    return call<ReplicaVerifyReport>("replica_verify");
  },

  snapshot_status(): Promise<SnapshotSummary> {
    return call<SnapshotSummary>("snapshot_status");
  },

  restore_presets_list(): Promise<RestorePreset[]> {
    return call<RestorePreset[]>("restore_presets_list");
  },

  restore_preset_save(args: { input: RestorePresetInput }): Promise<RestorePreset> {
    return call<RestorePreset>("restore_preset_save", args);
  },

  restore_preset_delete(args: { idOrName: string }): Promise<boolean> {
    return call<boolean>("restore_preset_delete", args);
  },

  consume_initial_deep_link(): Promise<string | null> {
    return call<string | null>("consume_initial_deep_link");
  },

  set_locale(args: { locale: string }): Promise<boolean> {
    return call<boolean>("set_locale", args);
  },

  set_onboarding_done(args: { done: boolean }): Promise<boolean> {
    return call<boolean>("set_onboarding_done", args);
  },

  set_paused(args: { paused: boolean }): Promise<boolean> {
    return call<boolean>("set_paused", args);
  },

  recipes_detect(): Promise<DetectedRecipe[]> {
    return call<DetectedRecipe[]>("recipes_detect");
  },

  recipes_apply(args: { recipeId: string; path?: string | null }): Promise<WatchedRoot> {
    return call<WatchedRoot>("recipes_apply", args);
  },

  watch_set_enabled(args: { idOrPath: string; enabled: boolean }): Promise<WatchedRoot> {
    return call<WatchedRoot>("watch_set_enabled", args);
  },

  pick_folder(): Promise<string | null> {
    return call<string | null>("pick_folder");
  },

  get_cli_install_status(): Promise<CliInstallStatus> {
    return call<CliInstallStatus>("get_cli_install_status");
  },

  install_cli_symlink(): Promise<CliInstallStatus> {
    return call<CliInstallStatus>("install_cli_symlink");
  },

  quit_app(): Promise<void> {
    return call<void>("quit_app");
  },
};
