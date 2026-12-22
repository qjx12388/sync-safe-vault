import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import {
  basename,
  formatBytes,
  formatTimestampNs,
  t,
  type Locale,
  type MessageKey,
} from "../i18n";
import {
  ipc,
  type ConflictPolicy,
  type RestoreJobStatus,
  type RestorePreset,
  type RestorePreviewSummary,
  type TrashCursor,
  type TrashItem,
  type TrashQueryFilter,
} from "../ipc";
import {
  AlertTriangleIcon,
  CheckCircleIcon,
  HistoryIcon,
  PauseIcon,
  PlayIcon,
  RefreshIcon,
  SearchIcon,
  XIcon,
} from "./Icons";

interface BulkRestoreWindowProps {
  locale: Locale;
  onClose: () => void;
  onToast: (message: string) => void;
}

type RangePreset = "1h" | "today" | "24h" | "all" | "custom";

const ROW_HEIGHT = 36;
const OVERSCAN = 10;
const PAGE_LIMIT = 200;

const COMMON_EXTS = [".md", ".canvas", ".yaml", ".pdf", ".png", ".docx", ".mp4", ".zip"];
const SOURCE_OPTIONS = ["macos_trash", "snapshot_diff", "windows_recycle"] as const;
const POLICIES: ConflictPolicy[] = ["rename", "skip", "quarantine", "overwrite_with_backup"];

function toLocalDateTimeInput(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function sourceLabel(locale: Locale, source: string): string {
  const key = `restore.source.${source}` as MessageKey;
  const val = t(locale, key);
  return val === key ? source : val;
}

function confidenceBadge(locale: Locale, confidence: string): { cls: string; label: string } {
  switch (confidence) {
    case "exact":
      return { cls: "pill-ok", label: t(locale, "restore.conf.exact") };
    case "inferred":
      return { cls: "pill-warning", label: t(locale, "restore.conf.inferred") };
    case "missing":
      return { cls: "pill-critical", label: t(locale, "restore.conf.missing") };
    default:
      return { cls: "pill-neutral", label: confidence };
  }
}

export function BulkRestoreWindow({ locale, onClose, onToast }: BulkRestoreWindowProps) {
  const [selectedSources, setSelectedSources] = useState<string[]>([
    "macos_trash",
    "snapshot_diff",
  ]);
  const [scanId, setScanId] = useState<string | null>(null);
  const [scanStats, setScanStats] = useState<{ total_items: number; total_bytes: number } | null>(
    null,
  );
  const [scanning, setScanning] = useState(false);

  // Filter state
  const [preset, setPreset] = useState<RangePreset>("all");
  const [customSince, setCustomSince] = useState(() =>
    toLocalDateTimeInput(Date.now() - 24 * 3600_000),
  );
  const [customUntil, setCustomUntil] = useState(() => toLocalDateTimeInput(Date.now()));
  const [glob, setGlob] = useState("");
  const [selectedExts, setSelectedExts] = useState<string[]>([]);
  const [customExtInput, setCustomExtInput] = useState("");
  const [extChoices, setExtChoices] = useState<string[]>(COMMON_EXTS);
  const [minBytesInput, setMinBytesInput] = useState("");
  const [maxBytesInput, setMaxBytesInput] = useState("");
  const [missingOnly, setMissingOnly] = useState(false);
  const [destOverride, setDestOverride] = useState("");
  const [conflictPolicy, setConflictPolicy] = useState<ConflictPolicy>("rename");

  // Cursor-paged rows & virtualization state
  const [rows, setRows] = useState<TrashItem[]>([]);
  const [nextCursor, setNextCursor] = useState<TrashCursor | null>(null);
  const [totalEstimate, setTotalEstimate] = useState(0);
  const [querying, setQuerying] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [error, setError] = useState<string | null>(null);

  // Saved restore presets (schema v2)
  const [presets, setPresets] = useState<RestorePreset[]>([]);
  const [selectedPresetId, setSelectedPresetId] = useState("");
  const [newPresetName, setNewPresetName] = useState("");

  // Dry-run & active job state
  const [previewing, setPreviewing] = useState(false);
  const [previewSummary, setPreviewSummary] = useState<RestorePreviewSummary | null>(null);
  const [activeJob, setActiveJob] = useState<RestoreJobStatus | null>(null);

  useEffect(() => {
    ipc
      .restore_presets_list()
      .then(setPresets)
      .catch(() => setPresets([]));
  }, []);

  const viewportRef = useRef<HTMLDivElement | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(320);

  const buildFilter = useCallback((): TrashQueryFilter => {
    const f: TrashQueryFilter = {};
    const now = Date.now();
    if (preset === "1h") {
      f.since_ns = (now - 3600_000) * 1e6;
    } else if (preset === "24h") {
      f.since_ns = (now - 24 * 3600_000) * 1e6;
    } else if (preset === "today") {
      const start = new Date();
      start.setHours(0, 0, 0, 0);
      f.since_ns = start.getTime() * 1e6;
    } else if (preset === "custom") {
      const s = Date.parse(customSince);
      const u = Date.parse(customUntil);
      if (Number.isFinite(s)) f.since_ns = s * 1e6;
      if (Number.isFinite(u)) f.until_ns = u * 1e6;
    }
    if (glob.trim()) f.glob = glob.trim();
    if (selectedExts.length > 0) f.exts = selectedExts;
    if (missingOnly) f.missing_only = true;
    const minB = Number(minBytesInput);
    if (minBytesInput.trim() && Number.isFinite(minB) && minB >= 0) f.min_bytes = Math.floor(minB);
    const maxB = Number(maxBytesInput);
    if (maxBytesInput.trim() && Number.isFinite(maxB) && maxB >= 0) f.max_bytes = Math.floor(maxB);
    return f;
  }, [preset, customSince, customUntil, glob, selectedExts, missingOnly, minBytesInput, maxBytesInput]);

  const queryPage = useCallback(
    async (sid: string, cursor: TrashCursor | null, reset: boolean, filterOverride?: TrashQueryFilter) => {
      setQuerying(true);
      setError(null);
      try {
        const res = await ipc.trash_query({
          scanId: sid,
          filters: filterOverride ?? buildFilter(),
          cursor,
          limit: PAGE_LIMIT,
        });
        setRows((prev) => (reset ? res.items : [...prev, ...res.items]));
        setNextCursor(res.next_cursor);
        setTotalEstimate(res.total_estimate);
        if (reset) {
          setSelectedIndex(0);
          setScrollTop(0);
          if (viewportRef.current) viewportRef.current.scrollTop = 0;
        }
      } catch (e) {
        setError(String(e));
      } finally {
        setQuerying(false);
      }
    },
    [buildFilter],
  );

  const runScan = useCallback(async () => {
    setScanning(true);
    setError(null);
    try {
      const res = await ipc.trash_scan_start({
        sources: selectedSources.length > 0 ? selectedSources : ["macos_trash"],
      });
      setScanId(res.scan_id);
      setScanStats({ total_items: res.total_items, total_bytes: res.total_bytes });
      await queryPage(res.scan_id, null, true);
    } catch (e) {
      setError(String(e));
    } finally {
      setScanning(false);
    }
  }, [selectedSources, queryPage]);

  // Keep viewportHeight synced with container size
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const measure = () => setViewportHeight(el.clientHeight || 320);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Poll active restore job progress
  useEffect(() => {
    if (!activeJob) return;
    if (activeJob.status !== "running") return;
    const timer = window.setInterval(async () => {
      try {
        const status = await ipc.restore_status({ jobId: activeJob.job_id });
        setActiveJob(status);
      } catch (e) {
        setError(String(e));
      }
    }, 400);
    return () => window.clearInterval(timer);
  }, [activeJob?.job_id, activeJob?.status]);

  // Auto-prefetch next 200-row cursor page near bottom
  const onScroll = useCallback(
    (e: Event) => {
      const el = e.currentTarget as HTMLDivElement;
      setScrollTop(el.scrollTop);
      const distanceFromBottom = el.scrollHeight - (el.scrollTop + el.clientHeight);
      if (distanceFromBottom < ROW_HEIGHT * 20 && scanId && nextCursor && !querying) {
        void queryPage(scanId, nextCursor, false);
      }
    },
    [scanId, nextCursor, querying, queryPage],
  );

  // Virtualized window slice
  const totalHeight = rows.length * ROW_HEIGHT;
  const startIdx = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const endIdx = Math.min(
    rows.length,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN,
  );
  const visibleRows = useMemo(() => rows.slice(startIdx, endIdx), [rows, startIdx, endIdx]);

  const handleTableKeyDown = (e: KeyboardEvent) => {
    if (rows.length === 0) return;
    let next = selectedIndex;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      next = Math.min(rows.length - 1, selectedIndex + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      next = Math.max(0, selectedIndex - 1);
    } else if (e.key === "Home") {
      e.preventDefault();
      next = 0;
    } else if (e.key === "End") {
      e.preventDefault();
      next = rows.length - 1;
    } else {
      return;
    }
    setSelectedIndex(next);
    const el = viewportRef.current;
    if (el) {
      const top = next * ROW_HEIGHT;
      if (top < el.scrollTop) el.scrollTop = top;
      else if (top + ROW_HEIGHT > el.scrollTop + el.clientHeight) {
        el.scrollTop = top + ROW_HEIGHT - el.clientHeight;
      }
    }
  };

  const toggleSource = (src: string) => {
    setSelectedSources((prev) =>
      prev.includes(src) ? prev.filter((s) => s !== src) : [...prev, src],
    );
  };

  const toggleExt = (ext: string) => {
    setSelectedExts((prev) =>
      prev.includes(ext) ? prev.filter((e) => e !== ext) : [...prev, ext],
    );
  };

  const addCustomExt = () => {
    const raw = customExtInput.trim().toLowerCase();
    if (!raw) return;
    const normalized = raw.startsWith(".") ? raw : `.${raw}`;
    if (!extChoices.includes(normalized)) setExtChoices((prev) => [...prev, normalized]);
    if (!selectedExts.includes(normalized)) setSelectedExts((prev) => [...prev, normalized]);
    setCustomExtInput("");
  };

  const handleResetFilters = () => {
    setPreset("all");
    setGlob("");
    setSelectedExts([]);
    setMinBytesInput("");
    setMaxBytesInput("");
    setMissingOnly(false);
    setSelectedPresetId("");
    if (scanId) void queryPage(scanId, null, true, {});
  };

  const handleLoadPreset = (presetId: string) => {
    setSelectedPresetId(presetId);
    const p = presets.find((x) => x.id === presetId);
    if (!p) return;
    if (p.sources.length > 0) setSelectedSources(p.sources);
    setGlob(p.filter.glob ?? "");
    const nextExts = p.filter.exts ?? [];
    setSelectedExts(nextExts);
    setExtChoices((prev) => Array.from(new Set([...prev, ...nextExts])));
    setMinBytesInput(p.filter.min_bytes !== undefined ? String(p.filter.min_bytes) : "");
    setMaxBytesInput(p.filter.max_bytes !== undefined ? String(p.filter.max_bytes) : "");
    setMissingOnly(Boolean(p.filter.missing_only));
    setDestOverride(p.dest_override ?? "");
    const pol = p.conflict_policy as ConflictPolicy;
    if (POLICIES.includes(pol)) setConflictPolicy(pol);
    onToast(t(locale, "restore.presetBar.appliedToast", { name: p.name }));
    if (scanId) void queryPage(scanId, null, true, p.filter);
  };

  const handleSavePreset = async () => {
    const trimmed = newPresetName.trim();
    if (!trimmed) return;
    try {
      const saved = await ipc.restore_preset_save({
        input: {
          name: trimmed,
          sources: selectedSources,
          filter: buildFilter(),
          dest_override: destOverride.trim() || undefined,
          conflict_policy: conflictPolicy,
        },
      });
      setPresets((prev) => [saved, ...prev]);
      setSelectedPresetId(saved.id);
      setNewPresetName("");
      onToast(t(locale, "restore.presetBar.savedToast", { name: saved.name }));
    } catch (e) {
      setError(String(e));
    }
  };

  const handleDeletePreset = async () => {
    if (!selectedPresetId) return;
    try {
      await ipc.restore_preset_delete({ idOrName: selectedPresetId });
      setPresets((prev) => prev.filter((p) => p.id !== selectedPresetId));
      setSelectedPresetId("");
      onToast(t(locale, "restore.presetBar.deletedToast"));
    } catch (e) {
      setError(String(e));
    }
  };

  const handlePreview = async () => {
    if (!scanId) {
      await runScan();
      return;
    }
    setPreviewing(true);
    setError(null);
    try {
      const summary = await ipc.restore_preview({
        spec: {
          scan_id: scanId,
          dest_override: destOverride.trim() || undefined,
          conflict_policy: conflictPolicy,
          filter: buildFilter(),
        },
      });
      setPreviewSummary(summary);
    } catch (e) {
      setError(String(e));
    } finally {
      setPreviewing(false);
    }
  };

  const handleStartJob = async () => {
    if (!previewSummary) return;
    setError(null);
    try {
      const job = await ipc.restore_start({ jobId: previewSummary.job_id });
      setActiveJob(job);
      setPreviewSummary(null);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleJobAction = async (action: "pause" | "resume" | "cancel") => {
    if (!activeJob) return;
    try {
      const next =
        action === "pause"
          ? await ipc.restore_pause({ jobId: activeJob.job_id })
          : action === "resume"
            ? await ipc.restore_resume({ jobId: activeJob.job_id })
            : await ipc.restore_cancel({ jobId: activeJob.job_id });
      setActiveJob(next);
      if (action === "cancel") onToast(t(locale, "restore.job.status.cancelled"));
    } catch (e) {
      setError(String(e));
    }
  };

  const jobProgressPct =
    activeJob && activeJob.total_items > 0
      ? Math.min(100, ((activeJob.done_items + activeJob.failed_items) / activeJob.total_items) * 100)
      : 0;

  return (
    <main class="full-window" aria-label={t(locale, "restore.title")}>
      <header class="panel-header">
        <div class="brand">
          <div class="brand-mark" aria-hidden="true">
            <HistoryIcon size={17} />
          </div>
          <div>
            <div class="brand-title">{t(locale, "restore.title")}</div>
            <div class="brand-sub">{t(locale, "restore.subtitle")}</div>
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
          {scanStats && (
            <span class="pill pill-accent tabular">
              {t(locale, "restore.scanSummary", {
                items: scanStats.total_items.toLocaleString(),
                bytes: formatBytes(scanStats.total_bytes),
              })}
            </span>
          )}
          <button
            type="button"
            class="btn btn-primary btn-sm"
            onClick={runScan}
            disabled={scanning}
          >
            <RefreshIcon size={12} />
            <span>{scanning ? t(locale, "restore.scanning") : t(locale, "restore.scanBtn")}</span>
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-icon"
            onClick={onClose}
            aria-label={t(locale, "common.close")}
          >
            <XIcon size={16} />
          </button>
        </div>
      </header>

      {error && (
        <div class="banner banner-error" role="alert">
          <AlertTriangleIcon size={13} />
          <span style={{ flex: 1 }}>
            {t(locale, "common.errorPrefix")} {error}
          </span>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onClick={() => setError(null)}
          >
            {t(locale, "common.dismiss")}
          </button>
        </div>
      )}

      {activeJob && (
        <div
          class="section"
          style={{ background: "var(--accent-soft)", borderBottom: "1px solid var(--border)" }}
          aria-live="polite"
        >
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: "8px", marginBottom: "6px" }}>
            <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
              <strong>{t(locale, "restore.job.title")}</strong>
              <span
                class={`pill pill-mini ${
                  activeJob.status === "completed"
                    ? "pill-ok"
                    : activeJob.status === "cancelled" || activeJob.status === "failed"
                      ? "pill-critical"
                      : activeJob.status === "paused"
                        ? "pill-warning"
                        : "pill-info"
                }`}
              >
                {t(locale, `restore.job.status.${activeJob.status}` as MessageKey)}
              </span>
              <span class="tabular" style={{ fontSize: "11.5px", color: "var(--text-secondary)" }}>
                {t(locale, "restore.job.counts", {
                  done: activeJob.done_items.toLocaleString(),
                  total: activeJob.total_items.toLocaleString(),
                  failed: activeJob.failed_items.toLocaleString(),
                })}
              </span>
            </div>
            <div style={{ display: "flex", gap: "5px" }}>
              {activeJob.status === "running" && (
                <button type="button" class="btn btn-sm" onClick={() => handleJobAction("pause")}>
                  <PauseIcon size={11} />
                  <span>{t(locale, "restore.job.pause")}</span>
                </button>
              )}
              {activeJob.status === "paused" && (
                <button type="button" class="btn btn-sm btn-primary" onClick={() => handleJobAction("resume")}>
                  <PlayIcon size={11} />
                  <span>{t(locale, "restore.job.resume")}</span>
                </button>
              )}
              {(activeJob.status === "running" || activeJob.status === "paused") && (
                <button type="button" class="btn btn-sm btn-danger" onClick={() => handleJobAction("cancel")}>
                  {t(locale, "restore.job.cancel")}
                </button>
              )}
              {(activeJob.status === "completed" ||
                activeJob.status === "cancelled" ||
                activeJob.status === "failed") && (
                <button type="button" class="btn btn-sm" onClick={() => setActiveJob(null)}>
                  {t(locale, "restore.job.dismiss")}
                </button>
              )}
            </div>
          </div>
          <div class="bar-track" role="progressbar" aria-valuenow={Math.round(jobProgressPct)} aria-valuemin={0} aria-valuemax={100}>
            <div
              class={`bar-fill ${activeJob.failed_items > 0 ? "warn" : ""}`}
              style={{ width: `${jobProgressPct}%` }}
            />
          </div>
        </div>
      )}

      <section class="restore-toolbar" aria-label={t(locale, "restore.filtersTitle")}>
        <div class="toolbar-row" aria-label={t(locale, "restore.presetBar.label")}>
          <span class="section-title">{t(locale, "restore.presetBar.label")}:</span>
          <select
            class="select"
            style={{ width: "200px" }}
            aria-label={t(locale, "restore.presetBar.label")}
            value={selectedPresetId}
            onChange={(e) => handleLoadPreset((e.currentTarget as HTMLSelectElement).value)}
          >
            <option value="">{t(locale, "restore.presetBar.selectPlaceholder")}</option>
            {presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          {selectedPresetId && (
            <button type="button" class="btn btn-sm btn-danger" onClick={() => void handleDeletePreset()}>
              {t(locale, "restore.presetBar.deleteBtn")}
            </button>
          )}
          <input
            type="text"
            class="input"
            style={{ width: "160px", padding: "4px 8px" }}
            placeholder={t(locale, "restore.presetBar.namePlaceholder")}
            aria-label={t(locale, "restore.presetBar.namePlaceholder")}
            value={newPresetName}
            onInput={(e) => setNewPresetName((e.currentTarget as HTMLInputElement).value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleSavePreset();
            }}
          />
          <button
            type="button"
            class="btn btn-sm"
            disabled={!newPresetName.trim()}
            onClick={() => void handleSavePreset()}
          >
            {t(locale, "restore.presetBar.saveBtn")}
          </button>
        </div>

        <div class="toolbar-row">
          <span class="section-title" style={{ marginRight: "2px" }}>
            {t(locale, "restore.sources")}:
          </span>
          {SOURCE_OPTIONS.map((src) => (
            <label key={src} class="checkbox-label">
              <input
                type="checkbox"
                checked={selectedSources.includes(src)}
                onChange={() => toggleSource(src)}
              />
              <span>{sourceLabel(locale, src)}</span>
            </label>
          ))}

          <span style={{ width: "12px" }} />
          <span class="section-title">{t(locale, "restore.timeRange")}:</span>
          {(["1h", "today", "24h", "all", "custom"] as RangePreset[]).map((p) => (
            <button
              key={p}
              type="button"
              class={`chip ${preset === p ? "active" : ""}`}
              onClick={() => setPreset(p)}
            >
              {t(locale, `restore.preset.${p}` as MessageKey)}
            </button>
          ))}
        </div>

        {preset === "custom" && (
          <div class="toolbar-row">
            <label style={{ display: "flex", alignItems: "center", gap: "5px", fontSize: "11.5px" }}>
              <span>{t(locale, "restore.since")}</span>
              <input
                type="datetime-local"
                class="input"
                style={{ width: "185px", padding: "4px 6px" }}
                value={customSince}
                onInput={(e) => setCustomSince((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
            <label style={{ display: "flex", alignItems: "center", gap: "5px", fontSize: "11.5px" }}>
              <span>{t(locale, "restore.until")}</span>
              <input
                type="datetime-local"
                class="input"
                style={{ width: "185px", padding: "4px 6px" }}
                value={customUntil}
                onInput={(e) => setCustomUntil((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
          </div>
        )}

        <div class="toolbar-row">
          <div style={{ position: "relative", flex: "1 1 210px", minWidth: "180px" }}>
            <input
              type="text"
              class="input mono"
              placeholder={t(locale, "restore.globPlaceholder")}
              aria-label={t(locale, "restore.globLabel")}
              value={glob}
              onInput={(e) => setGlob((e.currentTarget as HTMLInputElement).value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && scanId) void queryPage(scanId, null, true);
              }}
            />
          </div>

          <input
            type="number"
            min="0"
            class="input tabular"
            style={{ width: "102px" }}
            placeholder={t(locale, "restore.minBytes")}
            aria-label={t(locale, "restore.minBytes")}
            value={minBytesInput}
            onInput={(e) => setMinBytesInput((e.currentTarget as HTMLInputElement).value)}
          />
          <input
            type="number"
            min="0"
            class="input tabular"
            style={{ width: "102px" }}
            placeholder={t(locale, "restore.maxBytes")}
            aria-label={t(locale, "restore.maxBytes")}
            value={maxBytesInput}
            onInput={(e) => setMaxBytesInput((e.currentTarget as HTMLInputElement).value)}
          />
          <label class="checkbox-label">
            <input
              type="checkbox"
              checked={missingOnly}
              onChange={(e) => setMissingOnly((e.currentTarget as HTMLInputElement).checked)}
            />
            <span>{t(locale, "restore.missingOnly")}</span>
          </label>
          <button
            type="button"
            class="btn btn-sm"
            onClick={() => scanId && void queryPage(scanId, null, true)}
            disabled={!scanId || querying}
          >
            <SearchIcon size={12} />
            <span>{t(locale, "restore.applyFilters")}</span>
          </button>
          <button type="button" class="btn btn-ghost btn-sm" onClick={handleResetFilters}>
            {t(locale, "restore.clearFilters")}
          </button>
        </div>

        <div class="toolbar-row">
          <span class="section-title">{t(locale, "restore.extLabel")}:</span>
          {extChoices.map((ext) => (
            <button
              key={ext}
              type="button"
              class={`chip mono ${selectedExts.includes(ext) ? "active" : ""}`}
              onClick={() => toggleExt(ext)}
            >
              {ext}
            </button>
          ))}
          <div style={{ display: "flex", gap: "4px", alignItems: "center" }}>
            <input
              type="text"
              class="input mono"
              style={{ width: "110px", padding: "3px 7px", fontSize: "11px" }}
              placeholder={t(locale, "restore.extCustomPlaceholder")}
              value={customExtInput}
              onInput={(e) => setCustomExtInput((e.currentTarget as HTMLInputElement).value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") addCustomExt();
              }}
            />
            <button type="button" class="btn btn-sm" onClick={addCustomExt}>
              {t(locale, "restore.extAdd")}
            </button>
          </div>
        </div>

        <div class="toolbar-row">
          <input
            type="text"
            class="input"
            style={{ flex: "1 1 220px" }}
            placeholder={t(locale, "restore.destPlaceholder")}
            aria-label={t(locale, "restore.destOverride")}
            value={destOverride}
            onInput={(e) => setDestOverride((e.currentTarget as HTMLInputElement).value)}
          />
          <select
            class="select"
            style={{ width: "190px" }}
            aria-label={t(locale, "restore.conflictPolicy")}
            value={conflictPolicy}
            onChange={(e) =>
              setConflictPolicy((e.currentTarget as HTMLSelectElement).value as ConflictPolicy)
            }
          >
            {POLICIES.map((p) => (
              <option key={p} value={p}>
                {t(locale, `restore.policy.${p}` as MessageKey)}
              </option>
            ))}
          </select>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            onClick={handlePreview}
            disabled={previewing || scanning}
          >
            {previewing ? t(locale, "restore.previewing") : t(locale, "restore.previewBtn")}
          </button>
        </div>
      </section>

      <div class="vtable-wrap">
        <div class="vtable-header" role="row">
          <span>{t(locale, "restore.table.file")}</span>
          <span>{t(locale, "restore.table.source")}</span>
          <span>{t(locale, "restore.table.confidence")}</span>
          <span>{t(locale, "restore.table.ext")}</span>
          <span style={{ textAlign: "right" }}>{t(locale, "restore.table.size")}</span>
          <span style={{ textAlign: "right" }}>{t(locale, "restore.table.deletedAt")}</span>
        </div>

        <div
          ref={viewportRef}
          class="vtable-viewport"
          tabIndex={0}
          role="grid"
          aria-rowcount={rows.length}
          aria-label={t(locale, "restore.title")}
          onScroll={onScroll}
          onKeyDown={handleTableKeyDown}
        >
          {rows.length === 0 ? (
            <div class="empty-state" style={{ marginTop: "40px" }}>
              <HistoryIcon size={26} />
              <span>
                {!scanId ? t(locale, "restore.emptyScan") : t(locale, "restore.emptyMatches")}
              </span>
            </div>
          ) : (
            <div style={{ height: `${totalHeight}px`, position: "relative", width: "100%" }}>
              {visibleRows.map((item, offset) => {
                const rowIndex = startIdx + offset;
                const badge = confidenceBadge(locale, item.path_confidence);
                const dir = item.orig_path.slice(0, Math.max(0, item.orig_path.length - basename(item.orig_path).length - 1));
                return (
                  <div
                    key={`${item.id}-${item.source_kind}`}
                    role="row"
                    aria-rowindex={rowIndex + 1}
                    aria-selected={rowIndex === selectedIndex}
                    class={`vtable-row ${rowIndex === selectedIndex ? "selected" : ""}`}
                    style={{ transform: `translateY(${rowIndex * ROW_HEIGHT}px)` }}
                    onClick={() => setSelectedIndex(rowIndex)}
                  >
                    <div class="vtable-cell-path" title={item.orig_path}>
                      <span class="vtable-name">{basename(item.orig_path)}</span>
                      <span class="vtable-dir mono">{dir || "/"}</span>
                    </div>
                    <span class="pill pill-neutral pill-mini" style={{ justifySelf: "start" }}>
                      {sourceLabel(locale, item.source_kind)}
                    </span>
                    <span class={`pill ${badge.cls} pill-mini`} style={{ justifySelf: "start" }}>
                      {badge.label}
                    </span>
                    <span class="mono" style={{ fontSize: "11px", color: "var(--text-secondary)" }}>
                      {item.ext || "—"}
                    </span>
                    <span class="tabular" style={{ textAlign: "right", fontWeight: 500 }}>
                      {formatBytes(item.size_bytes)}
                    </span>
                    <span
                      class="tabular"
                      style={{ textAlign: "right", fontSize: "11px", color: "var(--text-muted)" }}
                    >
                      {formatTimestampNs(locale, item.deleted_at_ns)}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <footer class="vtable-footer">
          <div style={{ display: "flex", alignItems: "center", gap: "10px" }}>
            <span class="tabular">
              {scanId
                ? t(locale, "restore.cursorLoaded", {
                    loaded: rows.length.toLocaleString(),
                    estimate: totalEstimate.toLocaleString(),
                  })
                : t(locale, "restore.keyboardHint")}
            </span>
            <span style={{ color: "var(--text-muted)", fontSize: "11px" }}>
              {t(locale, "restore.keyboardHint")}
            </span>
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
            {nextCursor ? (
              <button
                type="button"
                class="btn btn-sm"
                onClick={() => scanId && void queryPage(scanId, nextCursor, false)}
                disabled={querying}
              >
                {querying ? t(locale, "common.loading") : t(locale, "restore.loadMore")}
              </button>
            ) : (
              scanId && <span style={{ color: "var(--text-muted)" }}>{t(locale, "restore.noMoreRows")}</span>
            )}
          </div>
        </footer>
      </div>

      {previewSummary && (
        <div
          class="modal-backdrop"
          role="presentation"
          onClick={() => setPreviewSummary(null)}
        >
          <div
            class="modal-card"
            role="dialog"
            aria-modal="true"
            aria-labelledby="dry-run-title"
            onClick={(e) => e.stopPropagation()}
          >
            <header class="panel-header">
              <div>
                <h2 id="dry-run-title" style={{ margin: 0, fontSize: "14px" }}>
                  {t(locale, "restore.dryRun.title")}
                </h2>
                <div class="brand-sub">{t(locale, "restore.dryRun.subtitle")}</div>
              </div>
              <button
                type="button"
                class="btn btn-ghost btn-icon"
                onClick={() => setPreviewSummary(null)}
                aria-label={t(locale, "common.close")}
              >
                <XIcon size={15} />
              </button>
            </header>

            <div class="modal-body">
              <div class="kv-grid tabular">
                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.matched")}
                </span>
                <strong>{previewSummary.total_items.toLocaleString()}</strong>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.totalBytes")}
                </span>
                <strong>{formatBytes(previewSummary.total_bytes)}</strong>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.freeSpace")}
                </span>
                <span
                  style={{
                    color:
                      previewSummary.total_bytes > previewSummary.free_bytes
                        ? "var(--crit)"
                        : "var(--ok)",
                    fontWeight: 600,
                  }}
                >
                  {formatBytes(previewSummary.free_bytes)}
                </span>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.conflicts")}
                </span>
                <span>{previewSummary.conflicts.toLocaleString()}</span>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.missing")}
                </span>
                <span style={{ color: previewSummary.missing_payloads > 0 ? "var(--warn)" : undefined }}>
                  {previewSummary.missing_payloads.toLocaleString()}
                </span>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.policy")}
                </span>
                <span>{t(locale, `restore.policy.${conflictPolicy}` as MessageKey)}</span>

                <span style={{ color: "var(--text-secondary)" }}>
                  {t(locale, "restore.dryRun.destination")}
                </span>
                <span class="mono" style={{ fontSize: "11px" }}>
                  {destOverride.trim() || t(locale, "restore.dryRun.originalPaths")}
                </span>
              </div>

              {previewSummary.total_bytes > previewSummary.free_bytes && (
                <div class="banner banner-error" style={{ borderRadius: "var(--radius-sm)" }}>
                  <AlertTriangleIcon size={14} />
                  <span>{t(locale, "restore.dryRun.lowSpaceWarning")}</span>
                </div>
              )}

              {previewSummary.missing_payloads > 0 && (
                <div
                  style={{
                    padding: "8px 10px",
                    borderRadius: "var(--radius-sm)",
                    background: "var(--warn-soft)",
                    color: "var(--warn)",
                    display: "flex",
                    alignItems: "center",
                    gap: "7px",
                    fontSize: "12px",
                  }}
                >
                  <AlertTriangleIcon size={14} />
                  <span>
                    {t(locale, "restore.dryRun.missingWarning", {
                      n: previewSummary.missing_payloads.toLocaleString(),
                    })}
                  </span>
                </div>
              )}
            </div>

            <footer class="modal-footer">
              <button type="button" class="btn" onClick={() => setPreviewSummary(null)}>
                {t(locale, "common.cancel")}
              </button>
              <button
                type="button"
                class="btn btn-primary"
                onClick={handleStartJob}
                disabled={previewSummary.total_items === 0}
              >
                <CheckCircleIcon size={13} />
                <span>{t(locale, "restore.dryRun.startBtn")}</span>
              </button>
            </footer>
          </div>
        </div>
      )}
    </main>
  );
}
