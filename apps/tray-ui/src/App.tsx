import { useCallback, useEffect, useState } from "preact/hooks";
import {
  basename,
  formatRelativeAge,
  normalizeLocale,
  SUPPORTED_LOCALES,
  t,
  type Locale,
  type MessageKey,
} from "./i18n";
import {
  ipc,
  isTauriRuntime,
  type AlertRecord,
  type CliInstallStatus,
  type DashboardState,
  type DetectedRecipe,
  type DoctorReport,
  type ReplicaStatus,
  type SnapshotSummary,
  type WatchHealth,
} from "./ipc";
import { AppDiscoveryView } from "./components/AppDiscoveryView";
import { BulkRestoreWindow } from "./components/BulkRestoreWindow";
import { CloudWizardModal } from "./components/CloudWizardModal";
import { ConflictDrawer } from "./components/ConflictDrawer";
import { CheckCircleIcon, KeyIcon, ShieldIcon } from "./components/Icons";
import {
  OnboardingWizard,
  type OnboardingFolderDraft,
} from "./components/OnboardingWizard";
import { TrayPopover } from "./components/TrayPopover";

type View = "apps" | "popover" | "restore" | "conflicts" | "settings" | "onboarding";
type ThemeMode = "system" | "light" | "dark" | "sepia" | "forest";

const VALID_THEMES: ThemeMode[] = ["system", "light", "dark", "sepia", "forest"];

const THEME_SWATCHES: { id: ThemeMode; labelKey: MessageKey; dots: [string, string, string] }[] = [
  { id: "system", labelKey: "desk.themeSystem", dots: ["#f6f5f0", "#10141b", "#0d9488"] },
  { id: "light", labelKey: "desk.lightLabel", dots: ["#f6f5f0", "#ffffff", "#0d9488"] },
  { id: "dark", labelKey: "desk.darkLabel", dots: ["#10141b", "#171d27", "#14b8a6"] },
  { id: "sepia", labelKey: "desk.sepiaLabel", dots: ["#f4ecd8", "#fbf7ec", "#0f6b5b"] },
  { id: "forest", labelKey: "desk.forestLabel", dots: ["#0e1514", "#15201e", "#2dd4bf"] },
];

function initialTheme(): ThemeMode {
  try {
    const q = new URLSearchParams(window.location.search).get("theme");
    if (q && VALID_THEMES.includes(q as ThemeMode)) return q as ThemeMode;
    const saved = window.localStorage.getItem("ssv.theme");
    if (saved && VALID_THEMES.includes(saved as ThemeMode)) return saved as ThemeMode;
  } catch {}
  return "light";
}

function resolveTheme(mode: ThemeMode): Exclude<ThemeMode, "system"> {
  if (mode !== "system") return mode;
  return typeof window !== "undefined" && window.matchMedia?.("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

function parseConflictDeepLink(raw: string | null | undefined): string | null | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim();
  const match = trimmed.match(/^(?:sync-safe-vault:\/\/|#)?conflicts(?:\/([^/?#]+))?/i);
  if (!match) return undefined;
  return match[1] ? decodeURIComponent(match[1]) : null;
}

function parseInitialView(): View {
  const h = window.location.hash.replace(/^#\/?/, "").toLowerCase();
  if (h.startsWith("conflicts") || h.startsWith("sync-safe-vault://conflicts")) return "conflicts";
  if (h === "restore") return "restore";
  if (h === "overview" || h === "popover") return "popover";
  if (h === "settings") return "settings";
  return "apps";
}

export function App() {
  const [dashboard, setDashboard] = useState<DashboardState | null>(null);
  const [alerts, setAlerts] = useState<AlertRecord[]>([]);
  const [recipes, setRecipes] = useState<DetectedRecipe[]>([]);
  const [locale, setLocale] = useState<Locale>("en");
  const [theme, setTheme] = useState<ThemeMode>(initialTheme);
  const [view, setView] = useState<View>(parseInitialView);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const [doctorReport, setDoctorReport] = useState<DoctorReport | null>(null);
  const [doctorLoading, setDoctorLoading] = useState(false);

  const [cloudWizardOpen, setCloudWizardOpen] = useState(false);
  const [replicaStatus, setReplicaStatus] = useState<ReplicaStatus | null>(null);
  const [verifyingReplica, setVerifyingReplica] = useState(false);
  const [snapshotSummary, setSnapshotSummary] = useState<SnapshotSummary | null>(null);
  const [cliStatus, setCliStatus] = useState<CliInstallStatus | null>(null);
  const [deepLinkConflictId, setDeepLinkConflictId] = useState<string | null>(null);
  const [newPath, setNewPath] = useState("");
  const [newProfile, setNewProfile] = useState("obsidian");
  const [newHeartbeat, setNewHeartbeat] = useState("");
  const [licenseKey, setLicenseKey] = useState("");

  useEffect(() => {
    const apply = () => document.documentElement.setAttribute("data-theme", resolveTheme(theme));
    apply();
    try {
      window.localStorage.setItem("ssv.theme", theme);
    } catch {}
    if (theme !== "system" || !window.matchMedia) return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [theme]);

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

  const navigate = useCallback((next: View) => {
    setView(next);
    window.location.hash = next === "popover" ? "overview" : next;
  }, []);

  const refreshState = useCallback(async (isInitial = false) => {
    try {
      const [dash, alertList, rep, snapStat, detRecipes, cli] = await Promise.all([
        ipc.get_dashboard_state(),
        ipc.list_alerts({ openOnly: true }),
        ipc.replica_status().catch(() => null),
        ipc.snapshot_status().catch(() => null),
        ipc.recipes_detect().catch(() => []),
        ipc.get_cli_install_status().catch(() => null),
      ]);
      setDashboard(dash);
      setAlerts(alertList);
      setReplicaStatus(rep);
      setSnapshotSummary(snapStat);
      setRecipes(detRecipes);
      setCliStatus(cli);
      if (isInitial) {
        const norm = normalizeLocale(dash.locale);
        setLocale(norm);
        document.documentElement.lang = norm;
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
      if (h.startsWith("#sync-safe-vault://") || h.startsWith("#conflicts")) {
        applyDeepLink(h.startsWith("#sync-safe-vault://") ? h.slice(1) : h);
      } else {
        setView(parseInitialView());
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

  const handleTogglePath = async (recipe: DetectedRecipe, path: string, enable: boolean) => {
    setBusy(true);
    try {
      if (enable) {
        await ipc.recipes_apply({ recipeId: recipe.recipe_id, path });
        showToast(t(locale, "desk.enabledToast", { name: basename(path) }));
      } else {
        await ipc.watch_set_enabled({ idOrPath: path, enabled: false });
        showToast(t(locale, "desk.disabledToast", { name: basename(path) }));
      }
      await refreshState(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleEnableAllDetected = async () => {
    setBusy(true);
    let enabled = 0;
    try {
      for (const r of recipes) {
        if (!r.app_installed) continue;
        for (const p of r.detected_paths) {
          if (!r.enabled_paths.includes(p)) {
            await ipc.recipes_apply({ recipeId: r.recipe_id, path: p });
            enabled++;
          }
        }
      }
      await refreshState(false);
      showToast(t(locale, "desk.enableAllToast", { n: enabled }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handlePickFolder = async (recipeId?: string) => {
    try {
      const picked = await ipc.pick_folder();
      if (!picked) return;
      setBusy(true);
      await ipc.recipes_apply({ recipeId: recipeId ?? "scan-folder", path: picked });
      await refreshState(false);
      showToast(t(locale, "desk.enabledToast", { name: basename(picked) }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleInstallCli = async () => {
    setBusy(true);
    try {
      const next = await ipc.install_cli_symlink();
      setCliStatus(next);
      showToast(t(locale, "desk.cliLinkedToast", { path: next.target_path }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleVerifyReplica = async () => {
    setVerifyingReplica(true);
    try {
      const rep = await ipc.replica_verify();
      await refreshState(false);
      showToast(
        rep.ok
          ? t(locale, "settings.replicaVerifiedToast", { checked: rep.chunks_ok })
          : t(locale, "settings.replicaVerifyFailToast", {
              error: rep.error ?? `${rep.corrupted_chunks.length} corrupted`,
            }),
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setVerifyingReplica(false);
    }
  };

  const handleSelectLocale = async (next: Locale) => {
    setLocale(next);
    document.documentElement.lang = next;
    try {
      await ipc.set_locale({ locale: next });
    } catch (e) {
      setError(String(e));
    }
  };

  const handleToggleLocale = async () => {
    const idx = SUPPORTED_LOCALES.findIndex((o) => o.code === locale);
    const next = SUPPORTED_LOCALES[(idx + 1) % SUPPORTED_LOCALES.length]?.code ?? "en";
    await handleSelectLocale(next);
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
      setDoctorReport(await ipc.doctor_run({ paths }));
    } catch (e) {
      setError(String(e));
      setDoctorReport(null);
    } finally {
      setDoctorLoading(false);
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
      navigate("apps");
      showToast(t(locale, "onboarding.finishedToast"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!dashboard) {
    return (
      <div class="ssv-desktop" style="display: grid; place-items: center; grid-template-columns: 1fr;">
        <div class="empty-state">
          <ShieldIcon size={28} />
          <span>{error ?? t(locale, "common.loading")}</span>
          {error && (
            <button type="button" class="ssv-btn ssv-btn-sm" onClick={() => void refreshState(true)}>
              {t(locale, "common.retry")}
            </button>
          )}
        </div>
      </div>
    );
  }

  return (
    <div class="ssv-desktop">
      <aside class="ssv-sidebar">
        <div class="ssv-brand">
          <div class="ssv-brand-mark"><ShieldIcon size={17} /></div>
          <div>
            <div class="ssv-brand-name">SyncSafeVault</div>
            <div class="ssv-brand-sub">{t(locale, "app.localOnlyBadge")}</div>
          </div>
        </div>

        <nav class="ssv-nav" aria-label="Primary navigation">
          <button type="button" class={`ssv-nav-item ${view === "popover" ? "active" : ""}`} onClick={() => navigate("popover")}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z" /><path d="m9 12 2 2 4-4" /></svg>
            <span>{t(locale, "desk.navOverview")}</span>
          </button>
          <button type="button" class={`ssv-nav-item ${view === "apps" ? "active" : ""}`} onClick={() => navigate("apps")}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="14" width="7" height="7" rx="1.5" /><rect x="3" y="14" width="7" height="7" rx="1.5" /></svg>
            <span>{t(locale, "desk.navApps")}</span>
          </button>
          <button type="button" class={`ssv-nav-item ${view === "restore" ? "active" : ""}`} onClick={() => navigate("restore")}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8" /><path d="M3 3v5h5" /></svg>
            <span>{t(locale, "desk.navRestore")}</span>
          </button>
          <button type="button" class={`ssv-nav-item ${view === "conflicts" ? "active" : ""}`} onClick={() => navigate("conflicts")}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M12 9v4M12 17h.01" /><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z" /></svg>
            <span>{t(locale, "desk.navConflicts")}</span>
            {dashboard.open_conflicts > 0 && <span class="ssv-nav-badge">{dashboard.open_conflicts}</span>}
          </button>
          <button type="button" class={`ssv-nav-item ${view === "settings" ? "active" : ""}`} onClick={() => navigate("settings")}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3" /><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z" /></svg>
            <span>{t(locale, "desk.navSettings")}</span>
          </button>
        </nav>

        <div class="ssv-sidebar-foot">
          <span>v1.1.0</span>
          <span style="color: var(--accent-text); font-weight: 600;">
            {dashboard.paused ? t(locale, "health.paused") : t(locale, "health.healthy")}
          </span>
        </div>
      </aside>

      <div class="ssv-main">
        <header class="ssv-topbar">
          <span class="ssv-shield-pill">
            <ShieldIcon size={13} />
            {t(locale, "desk.zeroNetPill")}
          </span>
          <div class="ssv-topbar-right">
            <button type="button" class="ssv-btn ssv-btn-sm" disabled={busy} onClick={() => void handleTogglePause()}>
              {dashboard.paused ? t(locale, "desk.resumeBtn") : t(locale, "desk.pauseBtn")}
            </button>
            <select
              class="ssv-lang-select"
              aria-label={t(locale, "desk.themeToggle")}
              value={theme}
              onChange={(e) => setTheme((e.currentTarget as HTMLSelectElement).value as ThemeMode)}
            >
              <option value="system">{t(locale, "desk.themeSystem")}</option>
              <option value="light">{t(locale, "desk.lightLabel")}</option>
              <option value="dark">{t(locale, "desk.darkLabel")}</option>
              <option value="sepia">{t(locale, "desk.sepiaLabel")}</option>
              <option value="forest">{t(locale, "desk.forestLabel")}</option>
            </select>
            <select
              class="ssv-lang-select"
              aria-label={t(locale, "settings.language")}
              value={locale}
              onChange={(e) => void handleSelectLocale(normalizeLocale((e.currentTarget as HTMLSelectElement).value))}
            >
              {SUPPORTED_LOCALES.map((opt) => (
                <option key={opt.code} value={opt.code}>
                  {opt.label}
                </option>
              ))}
            </select>
          </div>
        </header>

        <main class="ssv-scroll">
          {error && (
            <div class="banner banner-error" style="margin-bottom: 14px; border-radius: 10px;" role="alert">
              <span style="flex: 1;">{t(locale, "common.errorPrefix")} {error}</span>
              <button type="button" class="ssv-btn ssv-btn-sm" onClick={() => setError(null)}>
                {t(locale, "common.dismiss")}
              </button>
            </div>
          )}

          {view === "apps" && (
            <AppDiscoveryView
              locale={locale}
              recipes={recipes}
              busy={busy}
              onRescan={() => refreshState(false)}
              onTogglePath={handleTogglePath}
              onEnableAll={handleEnableAllDetected}
              onPickFolder={handlePickFolder}
            />
          )}

          {view === "popover" && (
            <div class="ssv-embed">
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
                onOpenRestore={() => navigate("restore")}
                onOpenConflicts={() => navigate("conflicts")}
                onOpenOnboarding={() => navigate("onboarding")}
                onOpenSettings={() => navigate("settings")}
                onRunDoctor={() => void handleRunDoctor()}
                onVerifyReplica={() => void handleVerifyReplica()}
                onOpenFdaSettings={() => void ipc.open_fda_settings()}
                onTogglePause={() => void handleTogglePause()}
                onToggleLocale={() => void handleToggleLocale()}
                onRefresh={() => void refreshState(false)}
                onSnapshotRoot={(root) => void handleSnapshotRoot(root)}
                onSnoozeRoot={(root) => void handleSnoozeRoot(root)}
                onRemoveRoot={(root) => void handleRemoveRoot(root)}
                onAckAlert={(id) => void handleAckAlert(id)}
                onQuit={() => void ipc.quit_app()}
              />
            </div>
          )}

          {view === "restore" && (
            <div class="ssv-embed">
              <BulkRestoreWindow locale={locale} onClose={() => navigate("popover")} onToast={showToast} />
            </div>
          )}

          {view === "conflicts" && (
            <div class="ssv-embed">
              <ConflictDrawer
                locale={locale}
                initialConflictId={deepLinkConflictId}
                onConsumeInitialConflict={() => setDeepLinkConflictId(null)}
                onClose={() => navigate("popover")}
                onResolved={() => void refreshState(false)}
                onToast={showToast}
              />
            </div>
          )}

          {view === "onboarding" && (
            <div class="ssv-embed">
              <OnboardingWizard
                locale={locale}
                storeDir={dashboard.store_dir}
                onToggleLocale={() => void handleToggleLocale()}
                onFinish={handleFinishOnboarding}
                onSkip={async () => {
                  await ipc.set_onboarding_done({ done: true });
                  navigate("apps");
                }}
              />
            </div>
          )}

          {view === "settings" && (
            <div class="ssv-page">
              <div class="ssv-page-header">
                <div>
                  <h1 class="ssv-h1">{t(locale, "settings.title")}</h1>
                  <p class="ssv-sub mono" style="font-size: 12px;">{dashboard.store_dir}</p>
                </div>
              </div>

              <div class="ssv-settings-grid">
                <section class="ssv-panel">
                  <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;">
                    <h2 class="ssv-app-name">{t(locale, "desk.cliTitle")}</h2>
                    <span class={`ssv-chip ${cliStatus?.installed ? "ssv-chip-teal" : ""}`}>
                      {cliStatus?.installed ? t(locale, "desk.cliInstalled") : t(locale, "desk.cliMissing")}
                    </span>
                  </div>
                  <p class="ssv-sub" style="margin-bottom: 12px;">{t(locale, "desk.cliSub")}</p>
                  {cliStatus && <div class="ssv-path mono" style="margin-bottom: 12px;">{cliStatus.target_path}</div>}
                  <button type="button" class="ssv-btn ssv-btn-primary ssv-btn-sm" disabled={busy} onClick={() => void handleInstallCli()}>
                    {t(locale, "desk.cliInstallBtn")}
                  </button>
                </section>

                <section class="ssv-panel">
                  <h2 class="ssv-app-name" style="margin-bottom: 10px;">{t(locale, "desk.themeToggle")} & {t(locale, "settings.language")}</h2>
                  <div class="ssv-theme-grid" role="radiogroup" aria-label={t(locale, "desk.themeToggle")}>
                    {THEME_SWATCHES.map((sw) => (
                      <button
                        type="button"
                        key={sw.id}
                        role="radio"
                        aria-checked={theme === sw.id}
                        class={`ssv-theme-swatch ${theme === sw.id ? "active" : ""}`}
                        onClick={() => setTheme(sw.id)}
                      >
                        <span class="ssv-swatch-dots" aria-hidden="true">
                          <span class="ssv-swatch-dot" style={`background:${sw.dots[0]}`} />
                          <span class="ssv-swatch-dot" style={`background:${sw.dots[1]}`} />
                          <span class="ssv-swatch-dot" style={`background:${sw.dots[2]}`} />
                        </span>
                        <span>{t(locale, sw.labelKey)}</span>
                      </button>
                    ))}
                  </div>
                  <div class="ssv-actions" style="flex-wrap: wrap;">
                    {SUPPORTED_LOCALES.map((opt) => (
                      <button
                        type="button"
                        key={opt.code}
                        class={`ssv-btn ssv-btn-sm ${locale === opt.code ? "ssv-btn-primary" : ""}`}
                        onClick={() => void handleSelectLocale(opt.code)}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </section>

                <section class="ssv-panel">
                  <h2 class="ssv-app-name" style="margin-bottom: 10px;">{t(locale, "settings.foldersSection")}</h2>
                  <div style="display: flex; flex-direction: column; gap: 8px;">
                    <input
                      type="text"
                      class="input mono"
                      placeholder={t(locale, "settings.pathPlaceholder")}
                      value={newPath}
                      onInput={(e) => setNewPath((e.currentTarget as HTMLInputElement).value)}
                    />
                    <div style="display: grid; grid-template-columns: 120px 1fr; gap: 8px;">
                      <select class="select" value={newProfile} onChange={(e) => setNewProfile((e.currentTarget as HTMLSelectElement).value)}>
                        {(["obsidian", "creative", "general", "dev"] as const).map((pr) => (
                          <option key={pr} value={pr}>{t(locale, `profile.${pr}` as MessageKey)}</option>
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
                    <button type="button" class="ssv-btn ssv-btn-primary ssv-btn-sm" disabled={!newPath.trim() || busy} onClick={() => void handleAddFolderFromSettings()}>
                      {t(locale, "tray.addFolder")}
                    </button>
                  </div>
                </section>

                <section class="ssv-panel">
                  <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;">
                    <h2 class="ssv-app-name" style="display: flex; align-items: center; gap: 6px;">
                      <KeyIcon size={14} /> {t(locale, "settings.licenseSection")}
                    </h2>
                    <span class={`ssv-chip ${dashboard.license.active ? "ssv-chip-teal" : ""}`}>
                      {dashboard.license.active ? t(locale, "settings.licenseActive") : t(locale, "settings.licenseFree")}
                    </span>
                  </div>
                  <div style="display: flex; gap: 6px; margin-bottom: 10px;">
                    <input
                      type="text"
                      class="input mono"
                      placeholder={t(locale, "settings.licenseKeyPlaceholder")}
                      value={licenseKey}
                      onInput={(e) => setLicenseKey((e.currentTarget as HTMLInputElement).value)}
                    />
                    <button type="button" class="ssv-btn ssv-btn-sm" disabled={!licenseKey.trim() || busy} onClick={() => void handleActivateLicense()}>
                      {t(locale, "settings.licenseActivateBtn")}
                    </button>
                  </div>
                  <div style="border-top: 1px solid var(--border); padding-top: 10px; display: flex; justify-content: space-between; align-items: center; gap: 8px;">
                    <span style="font-size: 12px; color: var(--text-muted);">
                      {replicaStatus?.configured
                        ? t(locale, "settings.replicaLastVerified", {
                            age: formatRelativeAge(locale, replicaStatus.last_verified_at ?? replicaStatus.last_verify_at),
                          })
                        : t(locale, "settings.replicaNotConfigured")}
                    </span>
                    <div class="ssv-actions">
                      {replicaStatus?.configured && (
                        <button type="button" class="ssv-btn ssv-btn-sm" disabled={verifyingReplica} onClick={() => void handleVerifyReplica()}>
                          {t(locale, "settings.replicaVerifyBtn")}
                        </button>
                      )}
                      <button type="button" class="ssv-btn ssv-btn-sm" onClick={() => setCloudWizardOpen(true)}>
                        {t(locale, "settings.cloudWizardBtn")}
                      </button>
                    </div>
                  </div>
                </section>
              </div>
            </div>
          )}
        </main>
      </div>

      {cloudWizardOpen && (
        <CloudWizardModal locale={locale} onClose={() => setCloudWizardOpen(false)} onToast={showToast} />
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
