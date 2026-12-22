import { useCallback, useEffect, useState } from "preact/hooks";
import {
  formatBytes,
  formatIsoShort,
  t,
  type Locale,
  type MessageKey,
} from "../i18n";
import {
  ipc,
  type ConflictDiff,
  type ConflictMergePreview,
  type ConflictRecord,
  type ConflictResolution,
} from "../ipc";
import {
  AlertTriangleIcon,
  CheckCircleIcon,
  GitCompareIcon,
  RefreshIcon,
  XIcon,
} from "./Icons";

interface ConflictDrawerProps {
  locale: Locale;
  initialConflictId?: string | null;
  onConsumeInitialConflict?: () => void;
  onClose: () => void;
  onResolved: () => void;
  onToast: (message: string) => void;
}

function parseDiffLines(unified: string): Array<{
  kind: "add" | "del" | "hunk" | "meta" | "ctx";
  marker: string;
  text: string;
}> {
  return unified.split("\n").map((line) => {
    if (line.startsWith("@@")) {
      return { kind: "hunk", marker: "@", text: line };
    }
    if (line.startsWith("+++") || line.startsWith("---")) {
      return { kind: "meta", marker: " ", text: line };
    }
    if (line.startsWith("+")) {
      return { kind: "add", marker: "+", text: line.slice(1) };
    }
    if (line.startsWith("-")) {
      return { kind: "del", marker: "-", text: line.slice(1) };
    }
    return { kind: "ctx", marker: " ", text: line.startsWith(" ") ? line.slice(1) : line };
  });
}

export function ConflictDrawer({
  locale,
  initialConflictId,
  onConsumeInitialConflict,
  onClose,
  onResolved,
  onToast,
}: ConflictDrawerProps) {
  const [openOnly, setOpenOnly] = useState(true);
  const [items, setItems] = useState<ConflictRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(initialConflictId ?? null);
  const [autoMergePendingFor, setAutoMergePendingFor] = useState<string | null>(
    initialConflictId ?? null,
  );
  const [diff, setDiff] = useState<ConflictDiff | null>(null);
  const [mergePreview, setMergePreview] = useState<ConflictMergePreview | null>(null);
  const [loadingMerge, setLoadingMerge] = useState(false);
  const [loadingList, setLoadingList] = useState(false);
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [resolving, setResolving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copiedField, setCopiedField] = useState<string | null>(null);

  const loadList = useCallback(async () => {
    setLoadingList(true);
    setError(null);
    try {
      const list = await ipc.conflicts_list({ openOnly });
      setItems(list);
      if (initialConflictId) {
        const hit = list.find((c) => c.id === initialConflictId);
        if (hit) {
          setSelectedId(hit.id);
          setAutoMergePendingFor(hit.id);
          onToast(t(locale, "conflict.deepLinkOpened", { id: hit.id }));
        } else {
          setSelectedId((prev) => {
            if (prev && list.some((c) => c.id === prev)) return prev;
            return list[0]?.id ?? null;
          });
          onToast(t(locale, "conflict.deepLinkNotFound", { id: initialConflictId }));
        }
        onConsumeInitialConflict?.();
      } else {
        setSelectedId((prev) => {
          if (prev && list.some((c) => c.id === prev)) return prev;
          return list[0]?.id ?? null;
        });
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingList(false);
    }
  }, [openOnly, initialConflictId, onConsumeInitialConflict, onToast, locale]);

  useEffect(() => {
    void loadList();
  }, [loadList]);

  useEffect(() => {
    setMergePreview(null);
    if (!selectedId) {
      setDiff(null);
      return;
    }
    let cancelled = false;
    setLoadingDiff(true);
    setError(null);
    ipc
      .conflicts_diff({ id: selectedId })
      .then((d) => {
        if (cancelled) return;
        setDiff(d);
        if (autoMergePendingFor === selectedId && !d.is_binary && !d.too_large) {
          setAutoMergePendingFor(null);
          setLoadingMerge(true);
          ipc
            .conflicts_merge_preview({ id: selectedId })
            .then((mp) => {
              if (!cancelled) setMergePreview(mp);
            })
            .catch((e) => {
              if (!cancelled) setError(String(e));
            })
            .finally(() => {
              if (!cancelled) setLoadingMerge(false);
            });
        }
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingDiff(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId, autoMergePendingFor]);

  const selectedRecord = items.find((c) => c.id === selectedId) ?? null;

  const handleResolve = async (policy: ConflictResolution) => {
    if (!selectedRecord) return;
    setResolving(true);
    setError(null);
    try {
      const updated = await ipc.conflicts_resolve({ id: selectedRecord.id, policy });
      onToast(
        t(locale, "conflict.resolvedToast", {
          path: selectedRecord.rel_path,
          policy: t(locale, `conflict.resolution.${policy}` as MessageKey),
        }),
      );
      setItems((prev) =>
        openOnly
          ? prev.filter((c) => c.id !== updated.id)
          : prev.map((c) => (c.id === updated.id ? updated : c)),
      );
      if (openOnly) {
        const remaining = items.filter((c) => c.id !== updated.id);
        setSelectedId(remaining[0]?.id ?? null);
      }
      onResolved();
    } catch (e) {
      setError(String(e));
    } finally {
      setResolving(false);
    }
  };

  const handleToggleMergePreview = async () => {
    if (!selectedRecord) return;
    if (mergePreview) {
      setMergePreview(null);
      return;
    }
    setLoadingMerge(true);
    setError(null);
    try {
      const mp = await ipc.conflicts_merge_preview({ id: selectedRecord.id });
      setMergePreview(mp);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingMerge(false);
    }
  };

  const handleCopy = async (label: string, val: string) => {
    try {
      await navigator.clipboard.writeText(val);
      setCopiedField(label);
      window.setTimeout(() => setCopiedField(null), 1500);
    } catch {
      // Clipboard may be restricted in headless contexts
    }
  };

  return (
    <main class="full-window" aria-label={t(locale, "conflict.title")}>
      <header class="panel-header">
        <div class="brand">
          <div class="brand-mark" aria-hidden="true">
            <GitCompareIcon size={17} />
          </div>
          <div>
            <div class="brand-title">{t(locale, "conflict.title")}</div>
            <div class="brand-sub">{t(locale, "conflict.subtitle")}</div>
          </div>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
          <button
            type="button"
            class={`chip ${openOnly ? "active" : ""}`}
            onClick={() => setOpenOnly(true)}
          >
            {t(locale, "conflict.filterOpen")}
          </button>
          <button
            type="button"
            class={`chip ${!openOnly ? "active" : ""}`}
            onClick={() => setOpenOnly(false)}
          >
            {t(locale, "conflict.filterAll")}
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-icon"
            onClick={() => void loadList()}
            disabled={loadingList}
            aria-label={t(locale, "common.refresh")}
          >
            <RefreshIcon size={14} />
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
          <span>
            {t(locale, "common.errorPrefix")} {error}
          </span>
        </div>
      )}

      <div class="conflict-body">
        <aside class="conflict-list" aria-label={t(locale, "conflict.title")}>
          {loadingList && items.length === 0 ? (
            <div class="empty-state">{t(locale, "common.loading")}</div>
          ) : items.length === 0 ? (
            <div class="empty-state">
              <CheckCircleIcon size={24} />
              <span>
                {openOnly ? t(locale, "conflict.emptyOpen") : t(locale, "conflict.empty")}
              </span>
            </div>
          ) : (
            items.map((c) => {
              const active = c.id === selectedId;
              return (
                <button
                  key={c.id}
                  type="button"
                  class={`conflict-item ${active ? "active" : ""}`}
                  onClick={() => setSelectedId(c.id)}
                >
                  <div
                    class="mono"
                    style={{
                      fontSize: "11.5px",
                      fontWeight: 600,
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                    title={c.rel_path}
                  >
                    {c.rel_path}
                  </div>
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      fontSize: "10.5px",
                      color: "var(--text-muted)",
                    }}
                  >
                    <span class="tabular">{formatIsoShort(locale, c.created_at)}</span>
                    {c.resolution ? (
                      <span class="pill pill-ok pill-mini">
                        {t(locale, `conflict.resolution.${c.resolution}` as MessageKey)}
                      </span>
                    ) : (
                      <span class="pill pill-warning pill-mini">
                        {t(locale, "conflict.filterOpen")}
                      </span>
                    )}
                  </div>
                </button>
              );
            })
          )}
        </aside>

        <section class="conflict-detail">
          {!selectedRecord ? (
            <div class="empty-state" style={{ marginTop: "60px" }}>
              <GitCompareIcon size={26} />
              <span>{t(locale, "conflict.selectPrompt")}</span>
            </div>
          ) : (
            <>
              <div
                class="section"
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: "10px",
                  background: "var(--bg-subtle)",
                }}
              >
                <div style={{ minWidth: 0 }}>
                  <div class="mono" style={{ fontWeight: 700, fontSize: "12.5px" }}>
                    {selectedRecord.rel_path}
                  </div>
                  <div class="mono" style={{ fontSize: "10.5px", color: "var(--text-muted)" }}>
                    {t(locale, "conflict.quarantineDir")}: {selectedRecord.quarantine_dir}
                  </div>
                </div>

                {selectedRecord.resolution ? (
                  <span class="pill pill-ok">
                    <CheckCircleIcon size={12} />
                    <span>
                      {t(locale, "conflict.resolvedBadge", {
                        resolution: t(
                          locale,
                          `conflict.resolution.${selectedRecord.resolution}` as MessageKey,
                        ),
                      })}
                    </span>
                  </span>
                ) : (
                  <div style={{ display: "flex", gap: "6px", flexWrap: "wrap" }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={resolving}
                      onClick={() => void handleResolve("local")}
                      title={t(locale, "conflict.actionTip")}
                    >
                      {t(locale, "conflict.keepLocal")}
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={resolving}
                      onClick={() => void handleResolve("incoming")}
                      title={t(locale, "conflict.actionTip")}
                    >
                      {t(locale, "conflict.keepIncoming")}
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={resolving}
                      onClick={() => void handleResolve("both")}
                      title={t(locale, "conflict.actionTip")}
                    >
                      {t(locale, "conflict.keepBoth")}
                    </button>
                    {diff && !diff.is_binary && !diff.too_large && (
                      <>
                        <button
                          type="button"
                          class="btn btn-sm"
                          disabled={loadingMerge || resolving}
                          onClick={() => void handleToggleMergePreview()}
                        >
                          {mergePreview
                            ? t(locale, "conflict.mergeHidePreview")
                            : t(locale, "conflict.mergePreviewBtn")}
                        </button>
                        <button
                          type="button"
                          class="btn btn-sm btn-primary"
                          disabled={resolving}
                          onClick={() => void handleResolve("merged")}
                          title={t(locale, "conflict.actionTip")}
                        >
                          {t(locale, "conflict.merge3Way")}
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>

              {mergePreview && !mergePreview.is_binary && !mergePreview.too_large && (
                <div
                  class="section"
                  style={{
                    borderBottom: "1px solid var(--border)",
                    background: "var(--bg-elevated)",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: "8px",
                      marginBottom: "6px",
                      flexWrap: "wrap",
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                      <strong style={{ fontSize: "12px" }}>
                        {t(locale, "conflict.mergePreviewTitle")}
                      </strong>
                      <span
                        class={`pill pill-mini ${
                          mergePreview.clean_merge ? "pill-ok" : "pill-warning"
                        }`}
                      >
                        {mergePreview.clean_merge
                          ? t(locale, "conflict.mergeCleanBadge")
                          : t(locale, "conflict.mergeCollisionBadge", {
                              n: mergePreview.conflict_count,
                            })}
                      </span>
                    </div>
                    {!selectedRecord.resolution && (
                      <button
                        type="button"
                        class="btn btn-sm btn-primary"
                        disabled={resolving}
                        onClick={() => void handleResolve("merged")}
                      >
                        {t(locale, "conflict.mergeApplyBtn")}
                      </button>
                    )}
                  </div>
                  {!mergePreview.base_found && (
                    <div
                      style={{
                        fontSize: "11px",
                        color: "var(--text-muted)",
                        marginBottom: "6px",
                      }}
                    >
                      {t(locale, "conflict.mergeNoBaseNotice")}
                    </div>
                  )}
                  <div class="diff-pane" style={{ maxHeight: "220px", overflow: "auto" }}>
                    {(mergePreview.merged_text ?? "").split("\n").map((line, idx) => {
                      const isMarker =
                        line.startsWith("<<<<<<<") ||
                        line === "=======" ||
                        line.startsWith(">>>>>>>");
                      return (
                        <div
                          key={idx}
                          class={`diff-line ${isMarker ? "diff-line-hunk" : ""}`}
                        >
                          <span class="diff-gutter" aria-hidden="true">
                            {isMarker ? "!" : " "}
                          </span>
                          <span>{line || " "}</span>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              {loadingDiff || !diff ? (
                <div class="empty-state" style={{ marginTop: "40px" }}>
                  {t(locale, "common.loading")}
                </div>
              ) : diff.is_binary || diff.too_large || !diff.unified_diff ? (
                <div class="binary-card">
                  <div style={{ display: "flex", alignItems: "center", gap: "7px", fontWeight: 600 }}>
                    <AlertTriangleIcon size={15} />
                    <span>
                      {diff.is_binary
                        ? t(locale, "conflict.binaryNotice")
                        : diff.too_large
                          ? t(locale, "conflict.tooLargeNotice")
                          : t(locale, "conflict.noDiffText")}
                    </span>
                  </div>
                  <div class="kv-grid tabular">
                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "conflict.localSize")}
                    </span>
                    <strong>{formatBytes(diff.local_size)}</strong>

                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "conflict.incomingSize")}
                    </span>
                    <strong>{formatBytes(diff.incoming_size)}</strong>

                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "conflict.localHash")}
                    </span>
                    <div class="hash-box">
                      <span class="hash-text" title={diff.local_blake3}>
                        {diff.local_blake3}
                      </span>
                      <button
                        type="button"
                        class="btn btn-sm"
                        onClick={() => void handleCopy("local", diff.local_blake3)}
                      >
                        {copiedField === "local"
                          ? t(locale, "common.copied")
                          : t(locale, "common.copy")}
                      </button>
                    </div>

                    <span style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "conflict.incomingHash")}
                    </span>
                    <div class="hash-box">
                      <span class="hash-text" title={diff.incoming_blake3}>
                        {diff.incoming_blake3}
                      </span>
                      <button
                        type="button"
                        class="btn btn-sm"
                        onClick={() => void handleCopy("incoming", diff.incoming_blake3)}
                      >
                        {copiedField === "incoming"
                          ? t(locale, "common.copied")
                          : t(locale, "common.copy")}
                      </button>
                    </div>
                  </div>
                </div>
              ) : (
                <div class="diff-pane" role="region" aria-label={diff.rel_path}>
                  {parseDiffLines(diff.unified_diff).map((line, i) => (
                    <div
                      key={i}
                      class={`diff-line ${
                        line.kind === "add"
                          ? "diff-line-add"
                          : line.kind === "del"
                            ? "diff-line-del"
                            : line.kind === "hunk"
                              ? "diff-line-hunk"
                              : ""
                      }`}
                    >
                      <span class="diff-gutter" aria-hidden="true">
                        {line.marker}
                      </span>
                      <span>{line.text || " "}</span>
                    </div>
                  ))}
                </div>
              )}
            </>
          )}
        </section>
      </div>
    </main>
  );
}
