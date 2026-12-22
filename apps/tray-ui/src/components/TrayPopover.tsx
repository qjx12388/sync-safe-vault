import { useMemo, useState } from "preact/hooks";
import {
  basename,
  formatBytes,
  formatRelativeAge,
  t,
  type Locale,
  type MessageKey,
} from "../i18n";
import type {
  AlertRecord,
  DashboardState,
  DoctorReport,
  ReplicaStatus,
  SnapshotSummary,
  WatchHealth,
} from "../ipc";
import {
  AlertOctagonIcon,
  AlertTriangleIcon,
  BellOffIcon,
  CheckCircleIcon,
  CloudOffIcon,
  FolderIcon,
  GitCompareIcon,
  GlobeIcon,
  HistoryIcon,
  PauseIcon,
  PinIcon,
  PlayIcon,
  PowerIcon,
  RefreshIcon,
  SettingsIcon,
  ShieldIcon,
  StethoscopeIcon,
  TrashIcon,
  XIcon,
} from "./Icons";

interface TrayPopoverProps {
  dashboard: DashboardState;
  alerts: AlertRecord[];
  locale: Locale;
  isPreview: boolean;
  busy: boolean;
  replicaStatus: ReplicaStatus | null;
  verifyingReplica: boolean;
  snapshotSummary: SnapshotSummary | null;
  doctorReport: DoctorReport | null;
  doctorLoading: boolean;
  onCloseDoctor: () => void;
  onOpenRestore: () => void;
  onOpenConflicts: () => void;
  onOpenOnboarding: () => void;
  onOpenSettings: () => void;
  onRunDoctor: () => void;
  onVerifyReplica: () => void;
  onOpenFdaSettings: () => void;
  onTogglePause: () => void;
  onToggleLocale: () => void;
  onRefresh: () => void;
  onSnapshotRoot: (root: WatchHealth) => void;
  onSnoozeRoot: (root: WatchHealth) => void;
  onRemoveRoot: (root: WatchHealth) => void;
  onAckAlert: (alertId: string) => void;
  onQuit: () => void;
}

const ROOT_COLORS = ["#0d9488", "#2563eb", "#d97706", "#7c3aed", "#db2777", "#475569"];
const THIRTY_DAYS_NS = 30 * 24 * 3600 * 1e9;

function healthVisual(state: string): {
  pillClass: string;
  labelKey: MessageKey;
  icon: preact.JSX.Element;
} {
  switch (state) {
    case "critical":
    case "disconnected":
    case "permission_denied":
      return {
        pillClass: "pill-critical",
        labelKey:
          state === "disconnected"
            ? "health.disconnected"
            : state === "permission_denied"
              ? "health.permissionDenied"
              : "health.critical",
        icon: <AlertOctagonIcon size={12} />,
      };
    case "warning":
    case "degraded":
      return {
        pillClass: "pill-warning",
        labelKey: state === "degraded" ? "health.degraded" : "health.warning",
        icon: <AlertTriangleIcon size={12} />,
      };
    case "paused":
      return {
        pillClass: "pill-paused",
        labelKey: "health.paused",
        icon: <PauseIcon size={12} />,
      };
    case "offline":
      return {
        pillClass: "pill-info",
        labelKey: "health.offline",
        icon: <CloudOffIcon size={12} />,
      };
    case "healthy":
      return {
        pillClass: "pill-healthy",
        labelKey: "health.healthy",
        icon: <CheckCircleIcon size={12} />,
      };
    default:
      return {
        pillClass: "pill-neutral",
        labelKey: "health.unknown",
        icon: <ShieldIcon size={12} />,
      };
  }
}

function alertKindLabel(locale: Locale, kind: string): string {
  const key = `alert.kind.${kind}` as MessageKey;
  const val = t(locale, key);
  return val === key ? kind : val;
}

function profileLabel(locale: Locale, profile: string): string {
  const key = `profile.${profile}` as MessageKey;
  const val = t(locale, key);
  return val === key ? profile : val;
}

export function TrayPopover({
  dashboard,
  alerts,
  locale,
  isPreview,
  busy,
  replicaStatus,
  verifyingReplica,
  snapshotSummary,
  doctorReport,
  doctorLoading,
  onCloseDoctor,
  onOpenRestore,
  onOpenConflicts,
  onOpenOnboarding,
  onOpenSettings,
  onRunDoctor,
  onVerifyReplica,
  onOpenFdaSettings,
  onTogglePause,
  onToggleLocale,
  onRefresh,
  onSnapshotRoot,
  onSnoozeRoot,
  onRemoveRoot,
  onAckAlert,
  onQuit,
}: TrayPopoverProps) {
  const [alertsExpanded, setAlertsExpanded] = useState(true);

  const aggregateState = useMemo(() => {
    if (dashboard.paused) return "paused";
    const states = dashboard.health.map((h) => h.health_state);
    if (states.some((s) => s === "critical" || s === "disconnected" || s === "permission_denied")) {
      return "critical";
    }
    if (states.some((s) => s === "warning" || s === "degraded") || dashboard.open_alerts > 0) {
      return "warning";
    }
    if (states.some((s) => s === "offline")) return "offline";
    return "healthy";
  }, [dashboard]);

  const aggVis = healthVisual(aggregateState);
  const quotaRatio =
    dashboard.total_quota_bytes > 0
      ? Math.min(100, (dashboard.total_store_bytes / dashboard.total_quota_bytes) * 100)
      : 0;
  const quotaBarClass = quotaRatio >= 90 ? "crit" : quotaRatio >= 75 ? "warn" : "";

  const openAlerts = useMemo(() => alerts.filter((a) => !a.acked_at), [alerts]);
  const rootNameById = useMemo(() => {
    const m = new Map<string, string>();
    for (const h of dashboard.health) {
      m.set(h.root_id, basename(h.path));
    }
    return m;
  }, [dashboard.health]);

  return (
    <>
      <main class="popover-shell" aria-label={t(locale, "app.name")}>
        <header class="panel-header">
          <div class="brand">
            <div class="brand-mark" aria-hidden="true">
              <ShieldIcon size={17} />
            </div>
            <div style={{ minWidth: 0 }}>
              <div class="brand-title">
                <span>{t(locale, "app.name")}</span>
                {isPreview && (
                  <span class="pill-preview" title={t(locale, "app.previewTooltip")}>
                    {t(locale, "app.previewMode")}
                  </span>
                )}
              </div>
              <div class="brand-sub">{t(locale, "app.localOnlyBadge")}</div>
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
            <span
              class={`pill ${aggVis.pillClass}`}
              aria-label={`${t(locale, "tray.aggregateLabel")}: ${t(locale, aggVis.labelKey)}`}
            >
              {aggVis.icon}
              <span>{t(locale, aggVis.labelKey)}</span>
            </span>
            <button
              type="button"
              class="btn btn-ghost btn-icon"
              onClick={onRefresh}
              disabled={busy}
              title={t(locale, "common.refresh")}
              aria-label={t(locale, "common.refresh")}
            >
              <RefreshIcon size={14} />
            </button>
          </div>
        </header>

        {dashboard.paused && (
          <div class="banner banner-paused" role="status">
            <PauseIcon size={13} />
            <span>{t(locale, "tray.pausedBanner")}</span>
          </div>
        )}

        {doctorReport && !doctorReport.trash_accessible && (
          <div
            class="banner"
            role="status"
            style={{
              background: "var(--info-soft)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: "8px",
            }}
          >
            <span style={{ fontSize: "11px" }}>{t(locale, "tray.fdaBannerTitle")}</span>
            <div style={{ display: "flex", gap: "4px" }}>
              <button type="button" class="btn btn-sm" onClick={onOpenFdaSettings}>
                {t(locale, "tray.fdaBannerOpen")}
              </button>
              <button type="button" class="btn btn-sm" onClick={onRunDoctor}>
                {t(locale, "tray.fdaBannerRecheck")}
              </button>
            </div>
          </div>
        )}

        <section class="section">
          <div class="stats-grid">
            <button
              type="button"
              class="stat-card"
              onClick={() => setAlertsExpanded((v) => !v)}
              aria-expanded={alertsExpanded}
            >
              <div>
                <div class="stat-label">{t(locale, "tray.openAlerts")}</div>
                <div
                  class="stat-val"
                  style={{ color: dashboard.open_alerts > 0 ? "var(--warn)" : "var(--ok)" }}
                >
                  {dashboard.open_alerts}
                </div>
              </div>
              {dashboard.open_alerts > 0 ? (
                <AlertTriangleIcon size={18} />
              ) : (
                <CheckCircleIcon size={18} />
              )}
            </button>

            <button type="button" class="stat-card" onClick={onOpenConflicts}>
              <div>
                <div class="stat-label">{t(locale, "tray.openConflicts")}</div>
                <div
                  class="stat-val"
                  style={{ color: dashboard.open_conflicts > 0 ? "var(--crit)" : "var(--ok)" }}
                >
                  {dashboard.open_conflicts}
                </div>
              </div>
              <GitCompareIcon size={18} />
            </button>
          </div>

          <div
            title={t(locale, "tray.quotaTooltip", {
              used: formatBytes(dashboard.total_store_bytes),
              quota: formatBytes(dashboard.total_quota_bytes),
            })}
          >
            <div class="quota-row">
              <span>{t(locale, "tray.vaultStorage")}</span>
              <span class="tabular">
                {formatBytes(dashboard.total_store_bytes)} /{" "}
                {formatBytes(dashboard.total_quota_bytes)} ({quotaRatio.toFixed(1)}%)
              </span>
            </div>
            <div class="bar-track" role="progressbar" aria-valuenow={Math.round(quotaRatio)} aria-valuemin={0} aria-valuemax={100}>
              <div class={`bar-fill ${quotaBarClass}`} style={{ width: `${Math.max(quotaRatio > 0 ? 1.5 : 0, quotaRatio)}%` }} />
            </div>
          </div>

          {snapshotSummary?.per_root_bytes && snapshotSummary.per_root_bytes.length > 0 && (
            <div style={{ marginTop: "8px" }} aria-label={t(locale, "tray.storageBreakdown")}>
              <div style={{ fontSize: "10.5px", color: "var(--text-muted)", marginBottom: "4px" }}>
                {t(locale, "tray.storageBreakdown")}
              </div>
              <div
                style={{
                  display: "flex",
                  height: "6px",
                  borderRadius: "999px",
                  overflow: "hidden",
                  background: "var(--bg-hover)",
                  gap: "1px",
                }}
              >
                {(() => {
                  const total = snapshotSummary.per_root_bytes.reduce(
                    (acc, r) => acc + Math.max(0, r.stored_bytes),
                    0,
                  );
                  if (total <= 0) return null;
                  return snapshotSummary.per_root_bytes.map((r, idx) => {
                    const pct = (Math.max(0, r.stored_bytes) / total) * 100;
                    if (pct <= 0) return null;
                    return (
                      <div
                        key={r.root_id}
                        title={`${basename(r.path)}: ${formatBytes(r.stored_bytes)} (${pct.toFixed(1)}%)`}
                        style={{
                          width: `${pct}%`,
                          background: ROOT_COLORS[idx % ROOT_COLORS.length],
                        }}
                      />
                    );
                  });
                })()}
              </div>
              <div
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  gap: "6px 10px",
                  marginTop: "5px",
                  fontSize: "10px",
                  color: "var(--text-secondary)",
                }}
              >
                {snapshotSummary.per_root_bytes.map((r, idx) => (
                  <span key={r.root_id} style={{ display: "inline-flex", alignItems: "center", gap: "4px" }}>
                    <span
                      style={{
                        width: "7px",
                        height: "7px",
                        borderRadius: "2px",
                        background: ROOT_COLORS[idx % ROOT_COLORS.length],
                        display: "inline-block",
                      }}
                    />
                    <span>{basename(r.path)}</span>
                    <span class="tabular" style={{ color: "var(--text-muted)" }}>
                      {formatBytes(r.stored_bytes)}
                    </span>
                  </span>
                ))}
              </div>
            </div>
          )}

          {replicaStatus?.configured && (() => {
            const lastTs = replicaStatus.last_verified_at ?? replicaStatus.last_verify_at;
            const nowNs = Date.now() * 1e6;
            const overdue = lastTs === null || lastTs === undefined || nowNs - lastTs > THIRTY_DAYS_NS;
            const failed = replicaStatus.last_verify_ok === false;
            const pillCls = failed ? "pill-critical" : overdue ? "pill-warning" : "pill-ok";
            const statusText = failed
              ? t(locale, "tray.replicaScrub.failed")
              : lastTs === null || lastTs === undefined
                ? t(locale, "tray.replicaScrub.never")
                : overdue
                  ? t(locale, "tray.replicaScrub.overdue")
                  : t(locale, "tray.replicaScrub.ok", { age: formatRelativeAge(locale, lastTs) });
            return (
              <div
                style={{
                  marginTop: "8px",
                  padding: "6px 8px",
                  borderRadius: "var(--radius-sm)",
                  background: "var(--bg-subtle)",
                  border: "1px solid var(--border)",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: "6px",
                }}
                aria-live="polite"
              >
                <div style={{ display: "flex", alignItems: "center", gap: "6px", minWidth: 0 }}>
                  <span style={{ fontSize: "10.5px", fontWeight: 600 }}>
                    {t(locale, "tray.replicaScrub.title")}
                  </span>
                  <span class={`pill pill-mini ${pillCls}`}>{statusText}</span>
                </div>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={verifyingReplica || busy}
                  onClick={onVerifyReplica}
                >
                  {verifyingReplica
                    ? t(locale, "tray.replicaScrub.verifying")
                    : t(locale, "tray.replicaScrub.verifyBtn")}
                </button>
              </div>
            );
          })()}
        </section>

        {openAlerts.length > 0 && alertsExpanded && (
          <section class="section" aria-label={t(locale, "tray.alertsSection")}>
            <div class="section-header">
              <span class="section-title">{t(locale, "tray.alertsSection")}</span>
              <span class="pill pill-warning pill-mini">{openAlerts.length}</span>
            </div>
            {openAlerts.map((alert) => (
              <div
                key={alert.id}
                class={`alert-item ${alert.severity === "critical" ? "critical" : ""}`}
              >
                <div class="alert-row">
                  <div style={{ display: "flex", alignItems: "center", gap: "6px", fontWeight: 600 }}>
                    {alert.severity === "critical" ? (
                      <AlertOctagonIcon size={13} />
                    ) : (
                      <AlertTriangleIcon size={13} />
                    )}
                    <span>{alertKindLabel(locale, alert.kind)}</span>
                    <span class="pill pill-neutral pill-mini">
                      {rootNameById.get(alert.root_id) ?? alert.root_id}
                    </span>
                  </div>
                  <span class="tabular" style={{ fontSize: "10.5px", color: "var(--text-secondary)" }}>
                    {formatRelativeAge(locale, alert.created_at)}
                  </span>
                </div>
                <div class="alert-row" style={{ fontSize: "11px", color: "var(--text-secondary)" }}>
                  <span>
                    {t(locale, "tray.affectedCount", { n: alert.affected_count })}
                    {alert.pinned_snapshot_id ? ` · ${t(locale, "tray.pinnedSnapshot")}` : ""}
                  </span>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => onAckAlert(alert.id)}
                    disabled={busy}
                  >
                    {t(locale, "tray.ackAlert")}
                  </button>
                </div>
              </div>
            ))}
          </section>
        )}

        <section class="section" aria-label={t(locale, "tray.watchedFolders")}>
          <div class="section-header">
            <span class="section-title">
              {t(locale, "tray.watchedFolders")} ({dashboard.health.length})
            </span>
            <button type="button" class="btn btn-ghost btn-sm" onClick={onOpenSettings}>
              <FolderIcon size={12} />
              <span>{t(locale, "tray.addFolder")}</span>
            </button>
          </div>

          {dashboard.health.length === 0 ? (
            <div class="empty-state" style={{ padding: "16px 8px" }}>
              <FolderIcon size={22} />
              <div style={{ fontWeight: 600, color: "var(--text)" }}>
                {t(locale, "tray.noFoldersTitle")}
              </div>
              <div style={{ fontSize: "11.5px" }}>{t(locale, "tray.noFoldersDesc")}</div>
              <button type="button" class="btn btn-primary btn-sm" onClick={onOpenOnboarding}>
                {t(locale, "tray.actions.onboarding")}
              </button>
            </div>
          ) : (
            <div class="root-list">
              {dashboard.health.map((root) => {
                const vis = healthVisual(root.health_state);
                const rRatio =
                  root.quota_bytes > 0
                    ? Math.min(100, (root.store_bytes / root.quota_bytes) * 100)
                    : 0;
                const rBar = rRatio >= 90 ? "crit" : rRatio >= 75 ? "warn" : "";
                return (
                  <article key={root.root_id} class="root-card">
                    <div class="root-top">
                      <div class="root-name" title={root.path}>
                        <FolderIcon size={14} />
                        <span class="ellipsis">{basename(root.path)}</span>
                        <span class="pill pill-accent pill-mini">
                          {profileLabel(locale, root.profile)}
                        </span>
                      </div>
                      <span class={`pill ${vis.pillClass} pill-mini`}>
                        {vis.icon}
                        <span>{t(locale, vis.labelKey)}</span>
                      </span>
                    </div>

                    <div class="root-meta tabular">
                      <span>
                        {t(locale, "tray.lastSnapshot", {
                          age: formatRelativeAge(locale, root.last_snapshot_at),
                        })}
                      </span>
                      <span>{t(locale, "tray.snapshotCount", { n: root.snapshot_count })}</span>
                      {root.last_heartbeat_at && (
                        <span>
                          {t(locale, "tray.heartbeatLabel", {
                            age: formatRelativeAge(locale, root.last_heartbeat_at),
                          })}
                        </span>
                      )}
                      {root.dataless_count > 0 && (
                        <span style={{ color: "var(--warn)", fontWeight: 600 }}>
                          {t(locale, "tray.datalessCount", { n: root.dataless_count })}
                        </span>
                      )}
                    </div>

                    {root.message && (
                      <div class="root-msg">
                        <AlertTriangleIcon size={12} />
                        <span>{root.message}</span>
                      </div>
                    )}

                    <div
                      class="bar-track"
                      title={t(locale, "tray.quotaTooltip", {
                        used: formatBytes(root.store_bytes),
                        quota: formatBytes(root.quota_bytes),
                      })}
                    >
                      <div
                        class={`bar-fill ${rBar}`}
                        style={{ width: `${Math.max(rRatio > 0 ? 2 : 0, rRatio)}%` }}
                      />
                    </div>

                    <div class="root-actions">
                      <span
                        class="tabular"
                        style={{ marginRight: "auto", fontSize: "10.5px", color: "var(--text-muted)" }}
                      >
                        {formatBytes(root.store_bytes)} / {formatBytes(root.quota_bytes)}
                      </span>
                      <button
                        type="button"
                        class="btn btn-sm"
                        onClick={() => onSnapshotRoot(root)}
                        disabled={busy}
                        title={t(locale, "tray.snapshotNowTooltip")}
                      >
                        <PinIcon size={11} />
                        <span>{t(locale, "tray.snapshotNow")}</span>
                      </button>
                      <button
                        type="button"
                        class="btn btn-ghost btn-icon"
                        onClick={() => onSnoozeRoot(root)}
                        disabled={busy}
                        title={t(locale, "tray.snoozeRootTooltip")}
                        aria-label={`${t(locale, "tray.snoozeRoot")} ${basename(root.path)}`}
                      >
                        <BellOffIcon size={13} />
                      </button>
                      <button
                        type="button"
                        class="btn btn-ghost btn-icon"
                        onClick={() => onRemoveRoot(root)}
                        disabled={busy}
                        title={t(locale, "tray.removeRootTooltip")}
                        aria-label={`${t(locale, "common.remove")} ${basename(root.path)}`}
                      >
                        <TrashIcon size={13} />
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </section>

        <section class="section">
          <div class="quick-grid">
            <button
              type="button"
              class="btn btn-primary"
              onClick={onOpenRestore}
              title={t(locale, "tray.actions.bulkRestoreTip")}
            >
              <HistoryIcon size={13} />
              <span>{t(locale, "tray.actions.bulkRestore")}</span>
            </button>
            <button
              type="button"
              class="btn"
              onClick={onRunDoctor}
              disabled={doctorLoading}
              title={t(locale, "tray.actions.doctorTip")}
            >
              <StethoscopeIcon size={13} />
              <span>{t(locale, "tray.actions.doctor")}</span>
            </button>
            <button
              type="button"
              class="btn"
              onClick={onOpenConflicts}
              title={t(locale, "tray.actions.conflictsTip")}
            >
              <GitCompareIcon size={13} />
              <span>{t(locale, "tray.actions.conflicts")}</span>
            </button>
          </div>

          <div class="utility-row">
            <div style={{ display: "flex", alignItems: "center", gap: "4px" }}>
              <button
                type="button"
                class="btn btn-sm"
                onClick={onTogglePause}
                disabled={busy}
                title={t(locale, "tray.actions.pauseTip")}
              >
                {dashboard.paused ? <PlayIcon size={11} /> : <PauseIcon size={11} />}
                <span>
                  {dashboard.paused
                    ? t(locale, "tray.actions.resume")
                    : t(locale, "tray.actions.pause1h")}
                </span>
              </button>
              <button
                type="button"
                class="btn btn-sm"
                onClick={onToggleLocale}
                title={t(locale, "tray.actions.localeTip")}
              >
                <GlobeIcon size={11} />
                <span>{t(locale, "tray.actions.locale")}</span>
              </button>
            </div>

            <div style={{ display: "flex", alignItems: "center", gap: "4px" }}>
              <button
                type="button"
                class="btn btn-ghost btn-icon"
                onClick={onOpenSettings}
                title={t(locale, "tray.actions.settingsTip")}
                aria-label={t(locale, "tray.actions.settings")}
              >
                <SettingsIcon size={14} />
              </button>
              <button
                type="button"
                class="btn btn-ghost btn-icon"
                onClick={onQuit}
                title={t(locale, "tray.actions.quitTip")}
                aria-label={t(locale, "tray.actions.quit")}
              >
                <PowerIcon size={14} />
              </button>
            </div>
          </div>
        </section>
      </main>

      {(doctorLoading || doctorReport) && (
        <div class="modal-backdrop" role="presentation" onClick={onCloseDoctor}>
          <div
            class="modal-card"
            role="dialog"
            aria-modal="true"
            aria-labelledby="doctor-dialog-title"
            onClick={(e) => e.stopPropagation()}
          >
            <header class="panel-header">
              <div>
                <h2 id="doctor-dialog-title" style={{ margin: 0, fontSize: "14px" }}>
                  {t(locale, "doctor.title")}
                </h2>
                <div class="brand-sub">{t(locale, "doctor.subtitle")}</div>
              </div>
              <button
                type="button"
                class="btn btn-ghost btn-icon"
                onClick={onCloseDoctor}
                aria-label={t(locale, "common.close")}
              >
                <XIcon size={15} />
              </button>
            </header>

            <div class="modal-body">
              {doctorLoading || !doctorReport ? (
                <div class="empty-state">
                  <StethoscopeIcon size={24} />
                  <span>{t(locale, "doctor.running")}</span>
                </div>
              ) : (
                <>
                  <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                    <span class={`pill ${doctorReport.ok ? "pill-ok" : "pill-warning"}`}>
                      {doctorReport.ok ? (
                        <CheckCircleIcon size={12} />
                      ) : (
                        <AlertTriangleIcon size={12} />
                      )}
                      <span>
                        {doctorReport.ok
                          ? t(locale, "doctor.okBadge")
                          : t(locale, "doctor.issuesBadge")}
                      </span>
                    </span>
                    <span class="pill pill-neutral">
                      {doctorReport.os} / {doctorReport.arch}
                    </span>
                  </div>

                  <div class="kv-grid tabular">
                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "doctor.diskFree")}
                    </span>
                    <span>
                      {formatBytes(doctorReport.disk_free_bytes)} /{" "}
                      {formatBytes(doctorReport.disk_total_bytes)}
                    </span>
                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "doctor.trashAccess")}
                    </span>
                    <span>
                      {doctorReport.trash_accessible
                        ? t(locale, "common.yes")
                        : t(locale, "common.no")}
                    </span>
                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "doctor.dbCheck")}
                    </span>
                    <span class="mono">{doctorReport.db_quick_check}</span>
                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "doctor.rootsChecked")}
                    </span>
                    <span>{doctorReport.roots_checked}</span>
                    {doctorReport.ipc_transport && (
                      <>
                        <span style={{ color: "var(--text-secondary)" }}>
                          {t(locale, "doctor.ipcTransport")}
                        </span>
                        <span class="mono">{doctorReport.ipc_transport}</span>
                      </>
                    )}
                    {doctorReport.login_item_status && (
                      <>
                        <span style={{ color: "var(--text-secondary)" }}>
                          {t(locale, "doctor.loginItem")}
                        </span>
                        <span class="mono">{doctorReport.login_item_status}</span>
                      </>
                    )}
                  </div>

                  {doctorReport.fda_hint && (
                    <div
                      style={{
                        padding: "9px 10px",
                        borderRadius: "var(--radius-md)",
                        background: "var(--info-soft)",
                        fontSize: "11.5px",
                        display: "flex",
                        flexDirection: "column",
                        gap: "6px",
                      }}
                    >
                      <strong style={{ display: "block", marginBottom: "2px" }}>
                        {t(locale, "doctor.fdaHint")}
                      </strong>
                      <span>{doctorReport.fda_hint}</span>
                      <div style={{ display: "flex", gap: "6px", flexWrap: "wrap" }}>
                        <button
                          type="button"
                          class="btn btn-sm btn-primary"
                          onClick={onOpenFdaSettings}
                        >
                          {t(locale, "doctor.openFdaSettings")}
                        </button>
                        <button
                          type="button"
                          class="btn btn-sm"
                          onClick={onRunDoctor}
                          disabled={doctorLoading}
                        >
                          {t(locale, "doctor.recheckFda")}
                        </button>
                      </div>
                    </div>
                  )}

                  <div>
                    <div class="section-title" style={{ marginBottom: "6px" }}>
                      {t(locale, "doctor.findings")}
                    </div>
                    {doctorReport.findings.length === 0 ? (
                      <div style={{ color: "var(--text-muted)", fontSize: "12px" }}>
                        {t(locale, "doctor.noFindings")}
                      </div>
                    ) : (
                      <div style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                        {doctorReport.findings.map((f, idx) => {
                          const pClass =
                            f.level === "error" || f.level === "critical"
                              ? "pill-critical"
                              : f.level === "warning"
                                ? "pill-warning"
                                : f.level === "ok"
                                  ? "pill-ok"
                                  : "pill-info";
                          return (
                            <div
                              key={`${f.code}-${idx}`}
                              style={{
                                padding: "8px 10px",
                                borderRadius: "var(--radius-sm)",
                                border: "1px solid var(--border)",
                                background: "var(--bg-subtle)",
                                fontSize: "12px",
                              }}
                            >
                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: "6px",
                                  marginBottom: "3px",
                                }}
                              >
                                <span class={`pill pill-mini ${pClass}`}>{f.level}</span>
                                <span class="mono" style={{ fontSize: "11px", fontWeight: 600 }}>
                                  {f.code}
                                </span>
                              </div>
                              <div>{f.message}</div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </>
              )}
            </div>

            <footer class="modal-footer">
              <button
                type="button"
                class="btn"
                onClick={onRunDoctor}
                disabled={doctorLoading}
              >
                <RefreshIcon size={12} />
                <span>{t(locale, "doctor.rerun")}</span>
              </button>
              <button type="button" class="btn btn-primary" onClick={onCloseDoctor}>
                {t(locale, "common.close")}
              </button>
            </footer>
          </div>
        </div>
      )}
    </>
  );
}
