import { useEffect, useState } from "preact/hooks";
import { t, type Locale, type MessageKey } from "../i18n";
import { ipc, type DoctorReport, type LoginItemStatus } from "../ipc";
import {
  CheckCircleIcon,
  FolderIcon,
  GlobeIcon,
  RefreshIcon,
  ShieldIcon,
  StethoscopeIcon,
  TrashIcon,
  XIcon,
} from "./Icons";

export interface OnboardingFolderDraft {
  path: string;
  profile: string;
  heartbeatGlob: string;
}

interface OnboardingWizardProps {
  locale: Locale;
  storeDir: string;
  onToggleLocale: () => void;
  onFinish: (folders: OnboardingFolderDraft[]) => Promise<void>;
  onSkip: () => Promise<void>;
}

const PROFILES = ["obsidian", "creative", "general", "dev"] as const;

const QUICK_PRESETS: Array<{ path: string; profile: string; heartbeatGlob: string }> = [
  { path: "~/Documents/ObsidianVault", profile: "obsidian", heartbeatGlob: ".obsidian/workspace.json" },
  { path: "~/Documents", profile: "general", heartbeatGlob: "" },
  { path: "~/OneDrive/DesignAssets", profile: "creative", heartbeatGlob: "" },
];

export function OnboardingWizard({
  locale,
  storeDir,
  onToggleLocale,
  onFinish,
  onSkip,
}: OnboardingWizardProps) {
  const [step, setStep] = useState<1 | 2 | 3>(1);
  const [mode, setMode] = useState<"free" | "vault">("vault");
  const [folders, setFolders] = useState<OnboardingFolderDraft[]>([]);
  const [draftPath, setDraftPath] = useState("");
  const [draftProfile, setDraftProfile] = useState<string>("obsidian");
  const [draftHeartbeat, setDraftHeartbeat] = useState(".obsidian/workspace.json");
  const [doctorReport, setDoctorReport] = useState<DoctorReport | null>(null);
  const [doctorLoading, setDoctorLoading] = useState(false);
  const [loginItem, setLoginItem] = useState<LoginItemStatus | null>(null);
  const [loginItemError, setLoginItemError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const runDoctorCheck = async (targetFolders = folders) => {
    setDoctorLoading(true);
    try {
      const report = await ipc.doctor_run({ paths: targetFolders.map((f) => f.path) });
      setDoctorReport(report);
    } finally {
      setDoctorLoading(false);
    }
  };

  useEffect(() => {
    void ipc.get_login_item_status().then(setLoginItem).catch(() => {});
  }, []);

  const addDraftFolder = (entry: OnboardingFolderDraft) => {
    const trimmed = entry.path.trim();
    if (!trimmed) return;
    if (folders.some((f) => f.path === trimmed)) return;
    setFolders((prev) => [...prev, { ...entry, path: trimmed }]);
  };

  const handleAddCustom = () => {
    addDraftFolder({
      path: draftPath,
      profile: draftProfile,
      heartbeatGlob: draftHeartbeat.trim(),
    });
    setDraftPath("");
  };

  const handleOpenFda = async () => {
    try {
      await ipc.open_fda_settings();
    } catch {
      // Non-macOS or sandboxed preview safely ignored.
    }
  };

  const handleToggleLoginItem = async () => {
    if (!loginItem) return;
    setLoginItemError(null);
    try {
      const updated = await ipc.set_login_item_enabled({ enabled: !loginItem.enabled });
      setLoginItem(updated);
    } catch (e) {
      setLoginItemError(String(e));
    }
  };

  const handleFinish = async () => {
    setSubmitting(true);
    try {
      await onFinish(folders);
    } finally {
      setSubmitting(false);
    }
  };

  const handleSkip = async () => {
    setSubmitting(true);
    try {
      await onSkip();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <main class="onboarding-window" aria-label={t(locale, "onboarding.title")}>
      <header class="panel-header">
        <div class="brand">
          <div class="brand-mark" aria-hidden="true">
            <ShieldIcon size={17} />
          </div>
          <div>
            <div class="brand-title">{t(locale, "onboarding.title")}</div>
            <div class="brand-sub">{t(locale, "onboarding.subtitle")}</div>
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
          <span class="pill pill-accent">
            {t(locale, "onboarding.stepIndicator", { step })}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            onClick={onToggleLocale}
            title={t(locale, "tray.actions.localeTip")}
          >
            <GlobeIcon size={11} />
            <span>{t(locale, "tray.actions.locale")}</span>
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-icon"
            onClick={() => void handleSkip()}
            disabled={submitting}
            aria-label={t(locale, "common.close")}
          >
            <XIcon size={15} />
          </button>
        </div>
      </header>

      <div style={{ paddingTop: "12px" }}>
        <div class="step-bar" aria-hidden="true">
          <div class={`step-seg ${step >= 1 ? "done" : ""}`} />
          <div class={`step-seg ${step >= 2 ? "done" : ""}`} />
          <div class={`step-seg ${step >= 3 ? "done" : ""}`} />
        </div>
      </div>

      <section class="modal-body" style={{ paddingTop: "4px" }}>
        {/* Step 1: FDA-free-first folder selection + immediate doctor check */}
        {step === 1 && (
          <>
            <div>
              <div style={{ display: "flex", alignItems: "center", gap: "8px", flexWrap: "wrap", marginBottom: "4px" }}>
                <h2 style={{ margin: 0, fontSize: "16px" }}>
                  {t(locale, "onboarding.step1.title")}
                </h2>
                <span class="pill pill-ok pill-mini">
                  {t(locale, "onboarding.step1.fdaFreeBadge")}
                </span>
              </div>
              <p style={{ margin: 0, color: "var(--text-secondary)", fontSize: "12.5px" }}>
                {t(locale, "onboarding.step1.desc")}
              </p>
            </div>

            <div class="mode-grid">
              <button
                type="button"
                class={`mode-card ${mode === "free" ? "selected" : ""}`}
                onClick={() => setMode("free")}
                aria-pressed={mode === "free"}
              >
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <strong>{t(locale, "onboarding.mode.free.title")}</strong>
                  <span class="pill pill-ok pill-mini">
                    {t(locale, "onboarding.mode.free.badge")}
                  </span>
                </div>
                <span style={{ fontSize: "12px", color: "var(--text-secondary)" }}>
                  {t(locale, "onboarding.mode.free.desc")}
                </span>
              </button>

              <button
                type="button"
                class={`mode-card ${mode === "vault" ? "selected" : ""}`}
                onClick={() => setMode("vault")}
                aria-pressed={mode === "vault"}
              >
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <strong>{t(locale, "onboarding.mode.vault.title")}</strong>
                  <span class="pill pill-accent pill-mini">
                    {t(locale, "onboarding.mode.vault.badge")}
                  </span>
                </div>
                <span style={{ fontSize: "12px", color: "var(--text-secondary)" }}>
                  {t(locale, "onboarding.mode.vault.desc")}
                </span>
              </button>
            </div>

            <div>
              <span class="label">{t(locale, "onboarding.step2.quickAdd")}</span>
              <div style={{ display: "flex", flexWrap: "wrap", gap: "6px" }}>
                {QUICK_PRESETS.map((p) => (
                  <button
                    key={p.path}
                    type="button"
                    class="chip mono"
                    onClick={() => addDraftFolder(p)}
                  >
                    + {p.path}
                  </button>
                ))}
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
                gap: "8px",
              }}
            >
              <div>
                <label class="label" htmlFor="onboard-folder-path">
                  {t(locale, "onboarding.step2.customLabel")}
                </label>
                <input
                  id="onboard-folder-path"
                  type="text"
                  class="input mono"
                  placeholder={t(locale, "settings.pathPlaceholder")}
                  value={draftPath}
                  onInput={(e) => setDraftPath((e.currentTarget as HTMLInputElement).value)}
                />
              </div>

              <div style={{ display: "grid", gridTemplateColumns: "1fr 1.4fr", gap: "8px" }}>
                <div>
                  <label class="label" htmlFor="onboard-profile">
                    {t(locale, "onboarding.step2.profileLabel")}
                  </label>
                  <select
                    id="onboard-profile"
                    class="select"
                    value={draftProfile}
                    onChange={(e) => {
                      const val = (e.currentTarget as HTMLSelectElement).value;
                      setDraftProfile(val);
                      if (val === "obsidian" && !draftHeartbeat) {
                        setDraftHeartbeat(".obsidian/workspace.json");
                      }
                    }}
                  >
                    {PROFILES.map((pr) => (
                      <option key={pr} value={pr}>
                        {t(locale, `profile.${pr}` as MessageKey)}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label class="label" htmlFor="onboard-heartbeat">
                    {t(locale, "onboarding.step2.heartbeatLabel")}
                  </label>
                  <input
                    id="onboard-heartbeat"
                    type="text"
                    class="input mono"
                    placeholder=".obsidian/workspace.json"
                    value={draftHeartbeat}
                    onInput={(e) => setDraftHeartbeat((e.currentTarget as HTMLInputElement).value)}
                  />
                </div>
              </div>

              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: "8px" }}>
                <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
                  {t(locale, `profile.${draftProfile}Desc` as MessageKey)}
                </span>
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  onClick={handleAddCustom}
                  disabled={!draftPath.trim()}
                >
                  {t(locale, "common.add")}
                </button>
              </div>
            </div>

            <div>
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: "6px" }}>
                <span class="label" style={{ margin: 0 }}>
                  {t(locale, "onboarding.step2.addedList", { n: folders.length })}
                </span>
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => void runDoctorCheck(folders)}
                  disabled={doctorLoading}
                >
                  <StethoscopeIcon size={12} />
                  <span>{t(locale, "onboarding.step1.runDoctorBtn")}</span>
                </button>
              </div>

              {folders.length === 0 ? (
                <div style={{ fontSize: "12px", color: "var(--text-muted)" }}>
                  {t(locale, "onboarding.step2.emptyHint")}
                </div>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                  {folders.map((f) => (
                    <div
                      key={f.path}
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: "8px",
                        padding: "7px 9px",
                        borderRadius: "var(--radius-sm)",
                        border: "1px solid var(--border)",
                        background: "var(--bg-elevated)",
                      }}
                    >
                      <FolderIcon size={14} />
                      <span class="mono" style={{ flex: 1, fontSize: "11.5px", overflow: "hidden", textOverflow: "ellipsis" }}>
                        {f.path}
                      </span>
                      <span class="pill pill-accent pill-mini">
                        {t(locale, `profile.${f.profile}` as MessageKey)}
                      </span>
                      <button
                        type="button"
                        class="btn btn-ghost btn-icon"
                        onClick={() => setFolders((prev) => prev.filter((x) => x.path !== f.path))}
                        aria-label={t(locale, "common.remove")}
                      >
                        <TrashIcon size={13} />
                      </button>
                    </div>
                  ))}
                </div>
              )}

              {doctorReport && (
                <div
                  style={{
                    marginTop: "8px",
                    padding: "8px 10px",
                    borderRadius: "var(--radius-sm)",
                    border: "1px solid var(--border)",
                    background: doctorReport.ok ? "var(--ok-soft, var(--bg-subtle))" : "var(--warn-soft, var(--bg-subtle))",
                    fontSize: "11.5px",
                  }}
                >
                  {t(locale, "onboarding.step1.doctorSummary", {
                    status: doctorReport.ok ? t(locale, "doctor.okBadge") : t(locale, "doctor.issuesBadge"),
                    db: doctorReport.db_quick_check,
                    trash: doctorReport.trash_accessible ? t(locale, "common.yes") : t(locale, "common.no"),
                  })}
                </div>
              )}
            </div>
          </>
        )}

        {/* Step 2: Optional Full Disk Access guide with 1-click System Settings link + live re-check */}
        {step === 2 && (
          <>
            <div>
              <h2 style={{ margin: "0 0 4px", fontSize: "16px" }}>
                {t(locale, "onboarding.step2.fdaTitle")}
              </h2>
              <p style={{ margin: 0, color: "var(--text-secondary)", fontSize: "12.5px" }}>
                {t(locale, "onboarding.step2.fdaDesc")}
              </p>
            </div>

            <div
              style={{
                padding: "12px",
                borderRadius: "var(--radius-md)",
                border: "1px solid var(--border)",
                background: "var(--bg-subtle)",
                display: "flex",
                flexDirection: "column",
                gap: "10px",
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                <span class={`pill ${doctorReport?.trash_accessible ? "pill-ok" : "pill-warning"}`}>
                  {doctorReport?.trash_accessible ? (
                    <CheckCircleIcon size={12} />
                  ) : (
                    <ShieldIcon size={12} />
                  )}
                  <span>
                    {doctorReport?.trash_accessible
                      ? t(locale, "onboarding.step2.fdaGranted")
                      : t(locale, "onboarding.step2.fdaPending")}
                  </span>
                </span>
              </div>

              <ol style={{ margin: 0, paddingLeft: "18px", fontSize: "12px", color: "var(--text-secondary)", display: "flex", flexDirection: "column", gap: "4px" }}>
                <li>{t(locale, "onboarding.step2.fdaGuide1")}</li>
                <li>{t(locale, "onboarding.step2.fdaGuide2")}</li>
                <li>{t(locale, "onboarding.step2.fdaGuide3")}</li>
              </ol>

              <div style={{ display: "flex", gap: "8px", flexWrap: "wrap" }}>
                <button
                  type="button"
                  class="btn btn-primary btn-sm"
                  onClick={() => void handleOpenFda()}
                >
                  {t(locale, "onboarding.step2.openSettingsBtn")}
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => void runDoctorCheck(folders)}
                  disabled={doctorLoading}
                >
                  <RefreshIcon size={12} />
                  <span>{t(locale, "onboarding.step2.recheckBtn")}</span>
                </button>
              </div>
            </div>
          </>
        )}

        {/* Step 3: Quota, SMAppService login item, and zero-cloud privacy promise */}
        {step === 3 && (
          <>
            <div>
              <h2 style={{ margin: "0 0 4px", fontSize: "16px" }}>
                {t(locale, "onboarding.step3.title")}
              </h2>
              <p style={{ margin: 0, color: "var(--text-secondary)", fontSize: "12.5px" }}>
                {t(locale, "onboarding.step3.desc")}
              </p>
            </div>

            <div
              style={{
                padding: "12px",
                borderRadius: "var(--radius-md)",
                border: "1px solid var(--border)",
                background: "var(--bg-subtle)",
              }}
            >
              <strong style={{ display: "block", marginBottom: "4px" }}>
                {t(locale, "onboarding.step3.quotaTitle")}
              </strong>
              <p style={{ margin: "0 0 8px", fontSize: "12px", color: "var(--text-secondary)" }}>
                {t(locale, "onboarding.step3.quotaDesc")}
              </p>
              <div style={{ fontSize: "11.5px" }}>
                <span style={{ color: "var(--text-muted)" }}>
                  {t(locale, "onboarding.step3.storeLabel")}:{" "}
                </span>
                <span class="mono">{storeDir}</span>
              </div>
            </div>

            {loginItem?.supported && (
              <div
                style={{
                  padding: "10px 12px",
                  borderRadius: "var(--radius-md)",
                  border: "1px solid var(--border)",
                  background: "var(--bg-elevated)",
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                  gap: "10px",
                }}
              >
                <div>
                  <strong style={{ display: "block", fontSize: "12.5px" }}>
                    {t(locale, "onboarding.step3.loginItemTitle")}
                  </strong>
                  <span style={{ fontSize: "11.5px", color: "var(--text-secondary)" }}>
                    {t(locale, "onboarding.step3.loginItemDesc")} (
                    {t(locale, "onboarding.step3.loginItemStatus", { status: loginItem.status })})
                  </span>
                  {loginItemError && (
                    <div style={{ fontSize: "11px", color: "var(--crit)", marginTop: "2px" }}>
                      {loginItemError}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => void handleToggleLoginItem()}
                >
                  {loginItem.enabled
                    ? t(locale, "onboarding.step3.loginItemDisable")
                    : t(locale, "onboarding.step3.loginItemEnable")}
                </button>
              </div>
            )}

            <ul class="promise-list">
              <li>
                <span style={{ color: "var(--ok)", display: "inline-flex", marginTop: "1px" }}>
                  <CheckCircleIcon size={15} />
                </span>
                <span>{t(locale, "onboarding.step3.promise1")}</span>
              </li>
              <li>
                <span style={{ color: "var(--ok)", display: "inline-flex", marginTop: "1px" }}>
                  <CheckCircleIcon size={15} />
                </span>
                <span>{t(locale, "onboarding.step3.promise2")}</span>
              </li>
              <li>
                <span style={{ color: "var(--ok)", display: "inline-flex", marginTop: "1px" }}>
                  <CheckCircleIcon size={15} />
                </span>
                <span>{t(locale, "onboarding.step3.promise3")}</span>
              </li>
            </ul>
          </>
        )}
      </section>

      <footer class="modal-footer" style={{ justifyContent: "space-between" }}>
        <button
          type="button"
          class="btn btn-ghost"
          onClick={() => void handleSkip()}
          disabled={submitting}
        >
          {t(locale, "onboarding.skip")}
        </button>

        <div style={{ display: "flex", gap: "8px" }}>
          {step > 1 && (
            <button
              type="button"
              class="btn"
              onClick={() => setStep((s) => (s === 3 ? 2 : 1))}
              disabled={submitting}
            >
              {t(locale, "common.back")}
            </button>
          )}
          {step < 3 ? (
            <button
              type="button"
              class="btn btn-primary"
              onClick={() => {
                const next = step === 1 ? 2 : 3;
                setStep(next);
                if (next === 2 && !doctorReport) {
                  void runDoctorCheck(folders);
                }
              }}
            >
              {t(locale, "common.next")}
            </button>
          ) : (
            <button
              type="button"
              class="btn btn-primary"
              onClick={() => void handleFinish()}
              disabled={submitting}
            >
              {t(locale, "onboarding.finish")}
            </button>
          )}
        </div>
      </footer>
    </main>
  );
}
