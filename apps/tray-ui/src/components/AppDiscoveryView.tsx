import { useState } from "preact/hooks";
import { basename, t, type Locale, type MessageKey } from "../i18n";
import type { DetectedRecipe } from "../ipc";

interface Props {
  locale: Locale;
  recipes: DetectedRecipe[];
  busy: boolean;
  onRescan: () => Promise<void>;
  onTogglePath: (recipe: DetectedRecipe, path: string, enable: boolean) => Promise<void>;
  onEnableAll: () => Promise<void>;
  onPickFolder: (recipeId?: string) => Promise<void>;
}

type CatKey = "all" | "notes" | "office" | "creative" | "cloud_drive" | "custom";

function CategoryIcon({ category }: { category: string }) {
  if (category === "notes") {
    return (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
        <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z" />
        <path d="M14 2v6h6M8 13h8M8 17h5" />
      </svg>
    );
  }
  if (category === "office") {
    return (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
        <rect x="4" y="3" width="16" height="18" rx="2" />
        <path d="M8 8h8M8 12h8M8 16h4" />
      </svg>
    );
  }
  if (category === "creative") {
    return (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
        <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z" />
        <path d="m3.3 7 8.7 5 8.7-5M12 22V12" />
      </svg>
    );
  }
  if (category === "cloud_drive") {
    return (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
        <path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z" />
      </svg>
    );
  }
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">
      <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" />
    </svg>
  );
}

function catLabel(locale: Locale, cat: string): string {
  switch (cat) {
    case "notes":
      return t(locale, "desk.catNotes");
    case "office":
      return t(locale, "desk.catOffice");
    case "creative":
      return t(locale, "desk.catCreative");
    case "cloud_drive":
      return t(locale, "desk.catCloud");
    case "custom":
      return t(locale, "desk.catCustom");
    default:
      return t(locale, "desk.catAll");
  }
}

export function AppDiscoveryView({
  locale,
  recipes,
  busy,
  onRescan,
  onTogglePath,
  onEnableAll,
  onPickFolder,
}: Props) {
  const [cat, setCat] = useState<CatKey>("all");
  const [showMissing, setShowMissing] = useState(false);

  const installedCount = recipes.filter((r) => r.app_installed).length;
  const monitoredCount = recipes.reduce((acc, r) => acc + r.enabled_paths.length, 0);

  const counts: Record<CatKey, number> = {
    all: recipes.length,
    notes: recipes.filter((r) => r.category === "notes").length,
    office: recipes.filter((r) => r.category === "office").length,
    creative: recipes.filter((r) => r.category === "creative").length,
    cloud_drive: recipes.filter((r) => r.category === "cloud_drive").length,
    custom: recipes.filter((r) => r.category === "custom").length,
  };

  const filtered = recipes.filter((r) => cat === "all" || r.category === cat);
  const detectedCards = filtered.filter((r) => r.app_installed);
  const missingCards = filtered.filter((r) => !r.app_installed);

  const cats: CatKey[] = ["all", "notes", "office", "creative", "cloud_drive", "custom"];

  return (
    <div class="ssv-page">
      <div class="ssv-page-header">
        <div>
          <h1 class="ssv-h1">{t(locale, "desk.appsTitle")}</h1>
          <p class="ssv-sub">
            {t(locale, "desk.appsSub", {
              installed: installedCount,
              monitored: monitoredCount,
            })}
          </p>
        </div>
        <div class="ssv-actions">
          <button type="button" class="ssv-btn" disabled={busy} onClick={() => void onRescan()}>
            {t(locale, "desk.rescan")}
          </button>
          <button type="button" class="ssv-btn" disabled={busy} onClick={() => void onPickFolder()}>
            + {t(locale, "desk.addFolder")}
          </button>
          <button type="button" class="ssv-btn ssv-btn-primary" disabled={busy} onClick={() => void onEnableAll()}>
            {t(locale, "desk.enableAll")}
          </button>
        </div>
      </div>

      <div class="ssv-filter-row" role="tablist" aria-label="App categories">
        {cats.map((c) => (
          <button
            type="button"
            key={c}
            role="tab"
            aria-selected={cat === c}
            class={`ssv-filter-pill ${cat === c ? "active" : ""}`}
            onClick={() => setCat(c)}
          >
            {catLabel(locale, c)} <span class="mono">({counts[c]})</span>
          </button>
        ))}
      </div>

      <div class="ssv-app-list">
        {detectedCards.map((recipe) => {
          const singlePath = recipe.detected_paths.length === 1 ? recipe.detected_paths[0] : null;
          const singleEnabled = singlePath ? recipe.enabled_paths.includes(singlePath) : false;

          return (
            <article class="ssv-app-card" key={recipe.recipe_id}>
              <div class="ssv-app-top">
                <div class="ssv-app-icon">
                  <CategoryIcon category={recipe.category} />
                </div>
                <div class="ssv-app-info">
                  <div class="ssv-app-title-row">
                    <h2 class="ssv-app-name">{recipe.name}</h2>
                    <span class="ssv-chip">{catLabel(locale, recipe.category)}</span>
                    <span class="ssv-chip ssv-chip-teal">{t(locale, "desk.statusInstalled")}</span>
                    {recipe.enabled_paths.length > 0 && (
                      <span class="ssv-chip ssv-chip-teal">
                        {t(locale, "desk.statusMonitoring")} ({recipe.enabled_paths.length})
                      </span>
                    )}
                  </div>
                  {singlePath ? (
                    <div class="ssv-path mono">{singlePath}</div>
                  ) : recipe.detected_paths.length === 0 ? (
                    <div class="ssv-sub" style="font-size: 12px; margin-top: 2px;">
                      {t(locale, "desk.noPathDetected")}
                    </div>
                  ) : (
                    <div class="ssv-sub" style="font-size: 12px; margin-top: 2px;">
                      {recipe.description}
                    </div>
                  )}
                </div>

                {singlePath ? (
                  <button
                    type="button"
                    role="switch"
                    aria-checked={singleEnabled}
                    aria-label={`${recipe.name} monitoring`}
                    class={`ssv-switch ${singleEnabled ? "on" : ""}`}
                    disabled={busy}
                    onClick={() => void onTogglePath(recipe, singlePath, !singleEnabled)}
                  >
                    <span class="ssv-switch-thumb" />
                  </button>
                ) : recipe.detected_paths.length === 0 ? (
                  <button
                    type="button"
                    class="ssv-btn ssv-btn-sm"
                    disabled={busy}
                    onClick={() => void onPickFolder(recipe.recipe_id)}
                  >
                    {t(locale, "desk.chooseFolder")}
                  </button>
                ) : null}
              </div>

              {recipe.detected_paths.length > 1 && (
                <div class="ssv-nested-paths">
                  {recipe.detected_paths.map((p) => {
                    const isOn = recipe.enabled_paths.includes(p);
                    const isPaused = recipe.disabled_paths.includes(p);
                    return (
                      <div class="ssv-nested-row" key={p}>
                        <div style="min-width: 0; flex: 1;">
                          <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap;">
                            <span style="font-weight: 600; font-size: 13px;">{basename(p)}</span>
                            <span class={`ssv-chip ${isOn ? "ssv-chip-teal" : isPaused ? "ssv-chip-warn" : ""}`}>
                              {isOn
                                ? t(locale, "desk.statusMonitoring")
                                : isPaused
                                  ? t(locale, "desk.statusPaused")
                                  : t(locale, "desk.statusInstalled")}
                            </span>
                          </div>
                          <div class="ssv-path mono">{p}</div>
                        </div>
                        <button
                          type="button"
                          role="switch"
                          aria-checked={isOn}
                          aria-label={`${basename(p)} monitoring`}
                          class={`ssv-switch ${isOn ? "on" : ""}`}
                          disabled={busy}
                          onClick={() => void onTogglePath(recipe, p, !isOn)}
                        >
                          <span class="ssv-switch-thumb" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </article>
          );
        })}
      </div>

      {missingCards.length > 0 && (
        <div style="margin-top: 14px;">
          <button
            type="button"
            class="ssv-collapse-btn"
            onClick={() => setShowMissing((v) => !v)}
          >
            <span>
              {t(locale, "desk.statusMissing" as MessageKey)} ({missingCards.length}) —{" "}
              {missingCards.map((m) => m.name).join(", ")}
            </span>
            <span class="mono">{showMissing ? "−" : "+"}</span>
          </button>
          {showMissing && (
            <div class="ssv-app-list" style="margin-top: 10px;">
              {missingCards.map((recipe) => (
                <article class="ssv-app-card" style="opacity: 0.78;" key={recipe.recipe_id}>
                  <div class="ssv-app-top">
                    <div class="ssv-app-icon">
                      <CategoryIcon category={recipe.category} />
                    </div>
                    <div class="ssv-app-info">
                      <div class="ssv-app-title-row">
                        <h2 class="ssv-app-name">{recipe.name}</h2>
                        <span class="ssv-chip">{catLabel(locale, recipe.category)}</span>
                        <span class="ssv-chip">{t(locale, "desk.statusMissing")}</span>
                      </div>
                      <div class="ssv-sub" style="font-size: 12px; margin-top: 2px;">
                        {recipe.description}
                      </div>
                    </div>
                    <button
                      type="button"
                      class="ssv-btn ssv-btn-sm"
                      disabled={busy}
                      onClick={() => void onPickFolder(recipe.recipe_id)}
                    >
                      {t(locale, "desk.chooseFolder")}
                    </button>
                  </div>
                </article>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
