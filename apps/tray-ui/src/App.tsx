import { useCallback, useEffect, useState } from "preact/hooks";
import {
  basename,
  formatRelativeAge,
  normalizeLocale,
  t,
  type Locale,
  type MessageKey,
} from "./i18n";
import {
  ipc,
  isTauriRuntime,
  type AlertRecord,
  type DashboardState,
  type DoctorReport,
  type ReplicaStatus,
  type SnapshotSummary,
  type WatchHealth,
} from "./ipc";
import { BulkRestoreWindow } from "./components/BulkRestoreWindow";
import { CloudWizardModal } from "./components/CloudWizardModal";
import { ConflictDrawer } from "./components/ConflictDrawer";
import { CheckCircleIcon, KeyIcon, ShieldIcon, XIcon } from "./components/Icons";
import {
  OnboardingWizard,
  type OnboardingFolderDraft,
} from "./components/OnboardingWizard";
import { TrayPopover } from "./components/TrayPopover";

type View = "popover" | "restore" | "conflicts" | "onboarding";

function parseConflictDeepLink(raw: string | null | undefined): string | null | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim();
  const match = trimmed.match(/^(?:sync-safe-vault:\/\/|#)?conflicts(?:\/([^/?#]+))?/i);
  if (!match) return undefined;
  return match[1] ? decodeURIComponent(match[1]) : null;
}

export function App() {
  const [dashboard, setDashboard] = useState<DashboardState | null>(null);
  const [alerts, setAlerts] = useState<AlertRecord[]>([]);
  const [locale, setLocale] = useState<Locale>("en");
  const [view, setView] = useState<View>("popover");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const [doctorReport, setDoctorReport] = useState<DoctorReport | null>(null);
  const [doctorLoading, setDoctorLoading] = useState(false);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [cloudWizardOpen, setCloudWizardOpen] = useState(false);
  const [replicaStatus, setReplicaStatus] = useState<ReplicaStatus | null>(null);
  const [verifyingReplica, setVerifyingReplica] = useState(false);
  const [snapshotSummary, setSnapshotSummary] = useState<SnapshotSummary | null>(null);
  const [deepLinkConflictId, setDeepLinkConflictId] = useState<string | null>(null);
  const [newPath, setNewPath] = useState("");
  const [newProfile, setNewProfile] = useState("obsidian");
  const [newHeartbeat, setNewHeartbeat] = useState("");
  const [licenseKey, setLicenseKey] = useState("");

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => {
      setToast((curr) => (curr === msg ? null : curr));
    }, 2800);
  }, []);

  const applyDeepLink = useCallback((raw: string | null | undefined) => {
    const parsed = parseConflictDeepLink(raw);
    if (parsed === undefined) return;
    setDeepLinkConflictId(parsed);
    setView("conflicts");
  }, []);

  const refreshState = useCallback(async (isInitial = false) => {
    try {
      const [dash, alertList, rep, snapStat] = await Promise.all([
        ipc.get_dashboard_state(),
        ipc.list_alerts({ openOnly: true }),
        ipc.replica_status().catch(() => null),
        ipc.snapshot_status().catch(() => null),
      ]);
      setDashboard(dash);
      setAlerts(alertList);
      setReplicaStatus(rep);
      setSnapshotSummary(snapStat);
      if (isInitial) {
        const norm = normalizeLocale(dash.locale);
        setLocale(norm);
        document.documentElement.lang = norm;
        if (!dash.onboarding_done) {
          setView("onboarding");
        }
        const qsLink = new URLSearchParams(window.location.search).get("deep_link");
        const hashLink = window.location.hash.startsWith("#sync-safe-vault://")
          ? window.location.hash.slice(1)
          : window.location.hash.startsWith("#conflicts")
            ? window.location.hash
            : null;
        if (qsLink || hashLink) {
          applyDeepLink(qsLink ?? hashLink);
        } else {
          const initLink = await ipc.consume_initial_deep_link().catch(() => null);
          if (initLink) applyDeepLink(initLink);
        }
      }
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [applyDeepLink]);

  useEffect(() => {
    void refreshState(true);
    const interval = window.setInterval(() => {
      void refreshState(false);
    }, 15_000);
    const onDeepLink = (ev: Event) => {
      const detail = (ev as CustomEvent<string>).detail;
      applyDeepLink(detail);
    };
    const onHashChange = () => {
      const h = window.location.hash;
      if (h.startsWith("#sync-safe-vault://")) {
        applyDeepLink(h.slice(1));
      } else if (h.startsWith("#conflicts")) {
        applyDeepLink(h);
      }
    };
    window.addEventListener("ssv-deep-link", onDeepLink);
    window.addEventListener("hashchange", onHashChange);
    return () => {
      window.clearInterval(interval);
      window.removeEventListener("ssv-deep-link", onDeepLink);
      window.removeEventListener("hashchange", onHashChange);
    };
  }, [refreshState, applyDeepLink]);

  // Global Escape handler for sub-views and dialogs
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (cloudWizardOpen) setCloudWizardOpen(false);
      else if (settingsOpen) setSettingsOpen(false);
      else if (doctorReport || doctorLoading) {
        setDoctorReport(null);
        setDoctorLoading(false);
      } else if (view !== "popover") {
        setView("popover");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [cloudWizardOpen, settingsOpen, doctorReport, doctorLoading, view]);

  const handleVerifyReplica = async () => {
    setVerifyingReplica(true);
    try {
      const rep = await ipc.replica_verify();
      await refreshState(false);
      if (rep.ok) {
        showToast(t(locale, "settings.replicaVerifiedToast", { checked: rep.chunks_ok }));
      } else {
        showToast(
          t(locale, "settings.replicaVerifyFailToast", {
            error: rep.error ?? `${rep.corrupted_chunks.length} corrupted`,
          }),
        );
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setVerifyingReplica(false);
    }
  };

  const handleToggleLocale = async () => {
    const next: Locale = locale === "en" ? "zh-CN" : "en";
    setLocale(next);
    document.documentElement.lang = next;
    try {
      await ipc.set_locale({ locale: next });
    } catch (e) {
      setError(String(e));
    }
  };

  const handleTogglePause = async () => {
    if (!dashboard) return;
    setBusy(true);
    try {
      const next = !dashboard.paused;
      await ipc.set_paused({ paused: next });
      await refreshState(false);
      showToast(t(locale, next ? "tray.pausedToast" : "tray.resumedToast"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleSnapshotRoot = async (root: WatchHealth) => {
    setBusy(true);
    try {
      await ipc.create_snapshot({ rootId: root.root_id, reason: "manual", pin: true });
      await refreshState(false);
      showToast(t(locale, "tray.snapshotCreated", { name: basename(root.path) }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleSnoozeRoot = async (root: WatchHealth) => {
    setBusy(true);
    try {
      await ipc.snooze_root({ rootId: root.root_id, seconds: 3600 });
      await refreshState(false);
      showToast(t(locale, "tray.snoozedToast", { name: basename(root.path) }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveRoot = async (root: WatchHealth) => {
    setBusy(true);
    try {
      await ipc.remove_watch_root({ id: root.root_id });
      await refreshState(false);
      showToast(t(locale, "tray.rootRemovedToast", { name: basename(root.path) }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleAckAlert = async (alertId: string) => {
    setBusy(true);
    try {
      await ipc.ack_alert({ id: alertId });
      await refreshState(false);
      showToast(t(locale, "tray.alertAcked"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRunDoctor = async () => {
    setDoctorLoading(true);
    try {
      const paths = dashboard?.health.map((h) => h.path) ?? [];
      const report = await ipc.doctor_run({ paths });
      setDoctorReport(report);
    } catch (e) {
      setError(String(e));
      setDoctorReport(null);
    } finally {
      setDoctorLoading(false);
    }
  };

  const handleOpenFdaSettings = async () => {
    try {
      await ipc.open_fda_settings();
    } catch (e) {
      setError(String(e));
    }
  };

  const handleAddFolderFromSettings = async () => {
    const trimmed = newPath.trim();
    if (!trimmed) return;
    setBusy(true);
    try {
      await ipc.add_watch_root({
        path: trimmed,
        profile: newProfile,
        heartbeatGlob: newHeartbeat.trim() || null,
      });
      setNewPath("");
      setNewHeartbeat("");
      await refreshState(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleActivateLicense = async () => {
    const trimmed = licenseKey.trim();
    if (!trimmed) return;
    setBusy(true);
    try {
      await ipc.license_activate({ key: trimmed });
      setLicenseKey("");
      await refreshState(false);
      showToast(t(locale, "settings.licenseActivatedToast"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleFinishOnboarding = async (folders: OnboardingFolderDraft[]) => {
    setBusy(true);
    try {
      for (const f of folders) {
        await ipc.add_watch_root({
          path: f.path,
          profile: f.profile,
          heartbeatGlob: f.heartbeatGlob || null,
        });
      }
      await ipc.set_onboarding_done({ done: true });
      await refreshState(false);
      setView("popover");
      showToast(t(locale, "onboarding.finishedToast"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleSkipOnboarding = async () => {
    try {
      await ipc.set_onboarding_done({ done: true });
      await refreshState(false);
      setView("popover");
    } catch (e) {
      setError(String(e));
    }
  };

  const handleQuit = async () => {
    try {
      await ipc.quit_app();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!dashboard) {
    return (
      <div class="app-shell" style={{ justifyContent: "center" }}>
        <div class="empty-state">
          <ShieldIcon size={28} />
          <span>{error ?? t(locale, "common.loading")}</span>
          {error && (
            <button type="button" class="btn btn-sm" onClick={() => void refreshState(true)}>
              {t(locale, "common.retry")}
            </button>
          )}
        </div>
      </div>
    );
  }

  return (
    <div class="app-shell">
      {error && view === "popover" && (
        <div
          class="banner banner-error"
          style={{ width: "100%", maxWidth: "440px", marginBottom: "8px", borderRadius: "var(--radius-sm)" }}
          role="alert"
        >
          <span style={{ flex: 1 }}>
            {t(locale, "common.errorPrefix")} {error}
          </span>
          <button type="button" class="btn btn-ghost btn-sm" onClick={() => setError(null)}>
            {t(locale, "common.dismiss")}
          </button>
        </div>
      )}

      {view === "popover" && (
        <TrayPopover
          dashboard={dashboard}
          alerts={alerts}
          locale={locale}
          isPreview={!isTauriRuntime()}
          busy={busy}
          replicaStatus={replicaStatus}
          verifyingReplica={verifyingReplica}
          snapshotSummary={snapshotSummary}
          doctorReport={doctorReport}
          doctorLoading={doctorLoading}
          onCloseDoctor={() => {
            setDoctorReport(null);
            setDoctorLoading(false);
          }}
          onOpenRestore={() => setView("restore")}
          onOpenConflicts={() => setView("conflicts")}
          onOpenOnboarding={() => setView("onboarding")}
          onOpenSettings={() => setSettingsOpen(true)}
          onRunDoctor={() => void handleRunDoctor()}
          onVerifyReplica={() => void handleVerifyReplica()}
          onOpenFdaSettings={() => void handleOpenFdaSettings()}
          onTogglePause={() => void handleTogglePause()}
          onToggleLocale={() => void handleToggleLocale()}
          onRefresh={() => void refreshState(false)}
          onSnapshotRoot={(root) => void handleSnapshotRoot(root)}
          onSnoozeRoot={(root) => void handleSnoozeRoot(root)}
          onRemoveRoot={(root) => void handleRemoveRoot(root)}
          onAckAlert={(id) => void handleAckAlert(id)}
          onQuit={() => void handleQuit()}
        />
      )}

      {view === "restore" && (
        <BulkRestoreWindow
          locale={locale}
          onClose={() => setView("popover")}
          onToast={showToast}
        />
      )}

      {view === "conflicts" && (
        <ConflictDrawer
          locale={locale}
          initialConflictId={deepLinkConflictId}
          onConsumeInitialConflict={() => setDeepLinkConflictId(null)}
          onClose={() => setView("popover")}
          onResolved={() => void refreshState(false)}
          onToast={showToast}
        />
      )}

      {view === "onboarding" && (
        <OnboardingWizard
          locale={locale}
          storeDir={dashboard.store_dir}
          onToggleLocale={() => void handleToggleLocale()}
          onFinish={handleFinishOnboarding}
          onSkip={handleSkipOnboarding}
        />
      )}

      {settingsOpen && (
        <div
          class="modal-backdrop"
          role="presentation"
          onClick={() => setSettingsOpen(false)}
        >
          <div
            class="modal-card"
            role="dialog"
            aria-modal="true"
            aria-labelledby="settings-title"
            onClick={(e) => e.stopPropagation()}
          >
            <header class="panel-header">
              <h2 id="settings-title" style={{ margin: 0, fontSize: "14px" }}>
                {t(locale, "settings.title")}
              </h2>
              <button
                type="button"
                class="btn btn-ghost btn-icon"
                onClick={() => setSettingsOpen(false)}
                aria-label={t(locale, "common.close")}
              >
                <XIcon size={15} />
              </button>
            </header>

            <div class="modal-body">
              <div>
                <div class="section-title" style={{ marginBottom: "4px" }}>
                  {t(locale, "settings.storeDir")}
                </div>
                <div
                  class="mono"
                  style={{
                    fontSize: "11px",
                    padding: "6px 9px",
                    borderRadius: "var(--radius-sm)",
                    background: "var(--bg-subtle)",
                    border: "1px solid var(--border)",
                    wordBreak: "break-all",
                  }}
                >
                  {dashboard.store_dir}
                </div>
              </div>

              <div>
                <div class="section-title" style={{ marginBottom: "6px" }}>
                  {t(locale, "settings.foldersSection")}
                </div>
                <div style={{ display: "flex", flexDirection: "column", gap: "7px" }}>
                  <input
                    type="text"
                    class="input mono"
                    placeholder={t(locale, "settings.pathPlaceholder")}
                    value={newPath}
                    onInput={(e) => setNewPath((e.currentTarget as HTMLInputElement).value)}
                  />
                  <div style={{ display: "grid", gridTemplateColumns: "130px 1fr", gap: "6px" }}>
                    <select
                      class="select"
                      value={newProfile}
                      onChange={(e) =>
                        setNewProfile((e.currentTarget as HTMLSelectElement).value)
                      }
                    >
                      {(["obsidian", "creative", "general", "dev"] as const).map((pr) => (
                        <option key={pr} value={pr}>
                          {t(locale, `profile.${pr}` as MessageKey)}
                        </option>
                      ))}
                    </select>
                    <input
                      type="text"
                      class="input mono"
                      placeholder={t(locale, "settings.heartbeatPlaceholder")}
                      value={newHeartbeat}
                      onInput={(e) => setNewHeartbeat((e.currentTarget as HTMLInputElement).value)}
                    />
                  </div>
                  <div style={{ display: "flex", justifyContent: "flex-end" }}>
                    <button
                      type="button"
                      class="btn btn-primary btn-sm"
                      onClick={() => void handleAddFolderFromSettings()}
                      disabled={!newPath.trim() || busy}
                    >
                      {t(locale, "tray.addFolder")}
                    </button>
                  </div>
                </div>
              </div>

              <div
                style={{
                  padding: "10px",
                  borderRadius: "var(--radius-md)",
                  border: "1px solid var(--border)",
                  background: "var(--bg-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: "7px",
                }}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                  <span class="section-title" style={{ display: "inline-flex", alignItems: "center", gap: "5px" }}>
                    <KeyIcon size={12} />
                    <span>{t(locale, "settings.licenseSection")}</span>
                  </span>
                  <span class={`pill pill-mini ${dashboard.license.active ? "pill-ok" : "pill-neutral"}`}>
                    {dashboard.license.active
                      ? t(locale, "settings.licenseActive")
                      : t(locale, "settings.licenseFree")}
                  </span>
                </div>

                <div style={{ fontSize: "11.5px", color: "var(--text-secondary)" }}>
                  <div>{t(locale, "settings.licenseTier", { tier: dashboard.license.tier })}</div>
                  {dashboard.license.holder && (
                    <div>{t(locale, "settings.licenseHolder", { holder: dashboard.license.holder })}</div>
                  )}
                  <div>
                    {t(locale, "settings.licenseMaxRoots", {
                      limit:
                        dashboard.license.max_watched_roots === null
                          ? t(locale, "settings.licenseUnlimited")
                          : dashboard.license.max_watched_roots,
                    })}
                  </div>
                </div>

                <div style={{ fontSize: "11px", color: "var(--text-muted)" }}>
                  {t(locale, "settings.licenseReadFree")}
                </div>

                <div style={{ display: "flex", gap: "6px" }}>
                  <input
                    type="text"
                    class="input mono"
                    placeholder={t(locale, "settings.licenseKeyPlaceholder")}
                    value={licenseKey}
                    onInput={(e) => setLicenseKey((e.currentTarget as HTMLInputElement).value)}
                  />
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => void handleActivateLicense()}
                    disabled={!licenseKey.trim() || busy}
                  >
                    {t(locale, "settings.licenseActivateBtn")}
                  </button>
                </div>
                <div style={{ fontSize: "10.5px", color: "var(--text-muted)" }}>
                  {t(locale, "settings.licenseHint")}
                </div>
                {!dashboard.license.active && (
                  <div
                    style={{
                      marginTop: "4px",
                      padding: "8px 9px",
                      borderRadius: "var(--radius-sm)",
                      border: "1px solid var(--border)",
                      background: "var(--bg-panel)",
                      fontSize: "11px",
                      display: "flex",
                      flexDirection: "column",
                      gap: "3px",
                    }}
                  >
                    <strong style={{ fontSize: "11.5px" }}>{t(locale, "settings.upgradeTitle")}</strong>
                    <span style={{ color: "var(--text-secondary)" }}>{t(locale, "settings.upgradeDesc")}</span>
                    <span style={{ color: "var(--text-muted)" }}>{t(locale, "settings.upgradeFreeForever")}</span>
                  </div>
                )}
              </div>

              <div
                style={{
                  padding: "10px",
                  borderRadius: "var(--radius-md)",
                  border: "1px solid var(--border)",
                  background: "var(--bg-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: "6px",
                }}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                  <span class="section-title">{t(locale, "settings.replicaSection")}</span>
                  <span
                    class={`pill pill-mini ${replicaStatus?.remote_feature_enabled ? "pill-ok" : "pill-neutral"}`}
                  >
                    {replicaStatus?.remote_feature_enabled
                      ? t(locale, "settings.replicaFeatureOn")
                      : t(locale, "settings.replicaFeatureOff")}
                  </span>
                </div>
                <div style={{ fontSize: "11.5px", color: "var(--text-secondary)" }}>
                  {replicaStatus?.configured
                    ? t(locale, "settings.replicaConfigured", {
                        backend: replicaStatus.backend ?? "local_dir",
                        target: replicaStatus.target_path ?? "",
                      })
                    : t(locale, "settings.replicaNotConfigured")}
                </div>
                {replicaStatus?.configured && (
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: "6px" }}>
                    <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
                      {(replicaStatus.last_verified_at ?? replicaStatus.last_verify_at)
                        ? t(locale, "settings.replicaLastVerified", {
                            age: formatRelativeAge(
                              locale,
                              replicaStatus.last_verified_at ?? replicaStatus.last_verify_at,
                            ),
                          })
                        : t(locale, "settings.replicaNeverVerified")}
                    </span>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={verifyingReplica || busy}
                      onClick={() => void handleVerifyReplica()}
                    >
                      {verifyingReplica
                        ? t(locale, "tray.replicaScrub.verifying")
                        : t(locale, "settings.replicaVerifyBtn")}
                    </button>
                  </div>
                )}
                <div style={{ fontSize: "10.5px", color: "var(--text-muted)" }}>
                  {t(locale, "settings.replicaOptInNote")}
                </div>
                <div class="mono" style={{ fontSize: "10px", color: "var(--text-muted)" }}>
                  {t(locale, "settings.replicaCliHint")}
                </div>
                <div style={{ display: "flex", justifyContent: "flex-end" }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => setCloudWizardOpen(true)}
                  >
                    {t(locale, "settings.cloudWizardBtn")}
                  </button>
                </div>
              </div>

              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                <span class="label" style={{ margin: 0 }}>
                  {t(locale, "settings.language")}
                </span>
                <button type="button" class="btn btn-sm" onClick={() => void handleToggleLocale()}>
                  {locale === "en" ? "English → 简体中文" : "简体中文 → English"}
                </button>
              </div>
            </div>

            <footer class="modal-footer" style={{ justifyContent: "space-between" }}>
              <button
                type="button"
                class="btn btn-ghost btn-sm"
                onClick={() => {
                  setSettingsOpen(false);
                  setView("onboarding");
                }}
              >
                {t(locale, "settings.rerunOnboarding")}
              </button>
              <button type="button" class="btn btn-primary" onClick={() => setSettingsOpen(false)}>
                {t(locale, "common.done")}
              </button>
            </footer>
          </div>
        </div>
      )}

      {cloudWizardOpen && (
        <CloudWizardModal
          locale={locale}
          onClose={() => setCloudWizardOpen(false)}
          onToast={showToast}
        />
      )}

      {toast && (
        <div class="toast" role="status" aria-live="polite">
          <CheckCircleIcon size={14} />
          <span>{toast}</span>
        </div>
      )}
    </div>
  );
}
