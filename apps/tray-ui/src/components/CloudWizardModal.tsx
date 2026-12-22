import { useMemo, useState } from "preact/hooks";
import { t, type Locale, type MessageKey } from "../i18n";
import { CheckCircleIcon, XIcon } from "./Icons";

type CloudProvider = "r2" | "b2" | "s3" | "webdav";

interface CloudWizardModalProps {
  locale: Locale;
  onClose: () => void;
  onToast: (msg: string) => void;
}

const PROVIDER_DEFAULTS: Record<
  CloudProvider,
  {
    backend: "r2" | "s3" | "webdav";
    endpoint: string;
    bucket: string;
    region: string;
    prefix: string;
    pathStyle: boolean;
  }
> = {
  r2: {
    backend: "r2",
    endpoint: "https://<ACCOUNT_ID>.r2.cloudflarestorage.com",
    bucket: "my-ssv-vault",
    region: "auto",
    prefix: "desktop",
    pathStyle: false,
  },
  b2: {
    backend: "s3",
    endpoint: "https://s3.us-west-004.backblazeb2.com",
    bucket: "my-ssv-vault",
    region: "us-west-004",
    prefix: "desktop",
    pathStyle: false,
  },
  s3: {
    backend: "s3",
    endpoint: "https://s3.us-east-1.amazonaws.com",
    bucket: "my-ssv-vault",
    region: "us-east-1",
    prefix: "desktop",
    pathStyle: false,
  },
  webdav: {
    backend: "webdav",
    endpoint: "https://nas.example.com/dav/ssv-vault",
    bucket: "",
    region: "",
    prefix: "desktop",
    pathStyle: false,
  },
};

export function CloudWizardModal({ locale, onClose, onToast }: CloudWizardModalProps) {
  const [provider, setProvider] = useState<CloudProvider>("r2");
  const [endpoint, setEndpoint] = useState(PROVIDER_DEFAULTS.r2.endpoint);
  const [bucket, setBucket] = useState(PROVIDER_DEFAULTS.r2.bucket);
  const [region, setRegion] = useState(PROVIDER_DEFAULTS.r2.region);
  const [prefix, setPrefix] = useState(PROVIDER_DEFAULTS.r2.prefix);
  const [pathStyle, setPathStyle] = useState(PROVIDER_DEFAULTS.r2.pathStyle);
  const [copied, setCopied] = useState(false);

  const selectProvider = (next: CloudProvider) => {
    setProvider(next);
    const d = PROVIDER_DEFAULTS[next];
    setEndpoint(d.endpoint);
    setBucket(d.bucket);
    setRegion(d.region);
    setPrefix(d.prefix);
    setPathStyle(d.pathStyle);
  };

  const isWebDav = provider === "webdav";
  const backend = PROVIDER_DEFAULTS[provider].backend;

  const commands = useMemo(() => {
    const ep = endpoint.trim() || PROVIDER_DEFAULTS[provider].endpoint;
    const pfx = prefix.trim();
    const lines: string[] = [];

    if (isWebDav) {
      lines.push(
        `SSV_WEBDAV_USER="<USER>" \\`,
        `SSV_WEBDAV_PASSWORD="<APP_PASSWORD>" \\`,
        `SSV_REPLICA_PASSPHRASE="<STRONG_PASSPHRASE>" \\`,
        `ssv replica configure --backend webdav \\`,
        `  --endpoint "${ep}"${pfx ? ` \\\n  --prefix "${pfx}"` : ""}`,
        ``,
        `ssv replica push`,
        `ssv replica verify`,
        ``,
        `# Standalone DR (zero DB / GUI / license):`,
        `SSV_WEBDAV_USER="<USER>" SSV_WEBDAV_PASSWORD="<APP_PASSWORD>" \\`,
        `  ssv recover-standalone --replica "${ep}" --key-file ./replica.key --verify-all --dest ./Recovered`,
      );
    } else {
      const bkt = bucket.trim() || "my-ssv-vault";
      const reg = region.trim() || PROVIDER_DEFAULTS[provider].region;
      const flags = [
        `  --backend ${backend}`,
        `  --endpoint "${ep}"`,
        `  --bucket "${bkt}"`,
        `  --region "${reg}"`,
        pfx ? `  --prefix "${pfx}"` : null,
        pathStyle ? `  --path-style` : null,
      ]
        .filter(Boolean)
        .join(" \\\n");
      const scheme = backend === "r2" ? "r2" : "s3";
      const drUri = `${scheme}://${bkt}${pfx ? `/${pfx}` : ""}`;
      lines.push(
        `SSV_S3_ACCESS_KEY_ID="<ACCESS_KEY_ID>" \\`,
        `SSV_S3_SECRET_ACCESS_KEY="<SECRET_ACCESS_KEY>" \\`,
        `SSV_REPLICA_PASSPHRASE="<STRONG_PASSPHRASE>" \\`,
        `ssv replica configure \\`,
        flags,
        ``,
        `ssv replica push`,
        `ssv replica verify`,
        ``,
        `# Standalone DR (zero DB / GUI / license):`,
        `SSV_S3_ACCESS_KEY_ID="<ACCESS_KEY_ID>" SSV_S3_SECRET_ACCESS_KEY="<SECRET_ACCESS_KEY>" \\`,
        `  ssv recover-standalone --replica "${drUri}" --endpoint "${ep}" --region "${reg}"${pathStyle ? " --path-style" : ""} --key-file ./replica.key --verify-all --dest ./Recovered`,
      );
    }
    return lines.join("\n");
  }, [provider, isWebDav, backend, endpoint, bucket, region, prefix, pathStyle]);

  const configPreview = useMemo(() => {
    const obj: Record<string, unknown> = {
      backend,
      endpoint: endpoint.trim(),
      prefix: prefix.trim() || null,
      encryption: "SSVE v1 (XChaCha20-Poly1305, BLAKE3 KDF 20000 rounds)",
      secrets_stored_in: "OS keyring / 0600 replica.creds (never SQLite)",
    };
    if (!isWebDav) {
      obj.bucket = bucket.trim();
      obj.region = region.trim();
      obj.path_style = pathStyle;
    }
    return JSON.stringify(obj, null, 2);
  }, [backend, endpoint, prefix, isWebDav, bucket, region, pathStyle]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(commands);
      setCopied(true);
      onToast(t(locale, "cloudWizard.copiedToast"));
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard may be restricted in headless contexts
    }
  };

  return (
    <div class="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        class="modal-card"
        style={{ maxWidth: "600px", width: "95%" }}
        role="dialog"
        aria-modal="true"
        aria-labelledby="cloud-wizard-title"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="panel-header">
          <div>
            <h2 id="cloud-wizard-title" style={{ margin: 0, fontSize: "14px" }}>
              {t(locale, "cloudWizard.title")}
            </h2>
            <div class="brand-sub">{t(locale, "cloudWizard.subtitle")}</div>
          </div>
          <button
            type="button"
            class="btn btn-ghost btn-icon"
            onClick={onClose}
            aria-label={t(locale, "common.close")}
          >
            <XIcon size={15} />
          </button>
        </header>

        <div class="modal-body" style={{ gap: "10px" }}>
          <div>
            <div class="label">{t(locale, "cloudWizard.provider")}</div>
            <div style={{ display: "flex", gap: "6px", flexWrap: "wrap" }} role="tablist">
              {(["r2", "b2", "s3", "webdav"] as CloudProvider[]).map((p) => (
                <button
                  key={p}
                  type="button"
                  role="tab"
                  aria-selected={provider === p}
                  class={`chip ${provider === p ? "active" : ""}`}
                  onClick={() => selectProvider(p)}
                >
                  {t(locale, `cloudWizard.provider.${p}` as MessageKey)}
                </button>
              ))}
            </div>
          </div>

          <div style={{ display: "grid", gridTemplateColumns: isWebDav ? "1fr" : "1fr 140px", gap: "8px" }}>
            <label>
              <span class="label">{t(locale, "cloudWizard.endpoint")}</span>
              <input
                type="text"
                class="input mono"
                value={endpoint}
                onInput={(e) => setEndpoint((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
            {!isWebDav && (
              <label>
                <span class="label">{t(locale, "cloudWizard.region")}</span>
                <input
                  type="text"
                  class="input mono"
                  value={region}
                  onInput={(e) => setRegion((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
          </div>

          <div style={{ display: "grid", gridTemplateColumns: isWebDav ? "1fr" : "1fr 1fr", gap: "8px" }}>
            {!isWebDav && (
              <label>
                <span class="label">{t(locale, "cloudWizard.bucket")}</span>
                <input
                  type="text"
                  class="input mono"
                  value={bucket}
                  onInput={(e) => setBucket((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
            <label>
              <span class="label">{t(locale, "cloudWizard.prefix")}</span>
              <input
                type="text"
                class="input mono"
                value={prefix}
                onInput={(e) => setPrefix((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
          </div>

          {!isWebDav && (
            <label class="checkbox-label">
              <input
                type="checkbox"
                checked={pathStyle}
                onChange={(e) => setPathStyle((e.currentTarget as HTMLInputElement).checked)}
              />
              <span>{t(locale, "cloudWizard.pathStyle")}</span>
            </label>
          )}

          <div
            style={{
              padding: "8px 10px",
              borderRadius: "var(--radius-sm)",
              background: "var(--info-soft)",
              fontSize: "11px",
              color: "var(--text-secondary)",
            }}
          >
            {t(locale, "cloudWizard.offlineNote")}
          </div>

          <div>
            <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: "4px" }}>
              <span class="label" style={{ margin: 0 }}>{t(locale, "cloudWizard.generatedCli")}</span>
              <button type="button" class="btn btn-sm" onClick={() => void handleCopy()}>
                {copied ? <CheckCircleIcon size={11} /> : null}
                <span>{copied ? t(locale, "common.copied") : t(locale, "cloudWizard.copyCmd")}</span>
              </button>
            </div>
            <pre
              class="mono"
              style={{
                margin: 0,
                padding: "9px 10px",
                borderRadius: "var(--radius-sm)",
                background: "var(--bg-subtle)",
                border: "1px solid var(--border)",
                fontSize: "10.5px",
                overflowX: "auto",
                whiteSpace: "pre-wrap",
                wordBreak: "break-all",
              }}
            >
              {commands}
            </pre>
          </div>

          <details>
            <summary class="label" style={{ cursor: "pointer" }}>
              {t(locale, "cloudWizard.configPreview")}
            </summary>
            <pre
              class="mono"
              style={{
                margin: "6px 0 0",
                padding: "8px",
                borderRadius: "var(--radius-sm)",
                background: "var(--bg-subtle)",
                border: "1px solid var(--border)",
                fontSize: "10.5px",
                overflowX: "auto",
              }}
            >
              {configPreview}
            </pre>
          </details>
        </div>

        <footer class="modal-footer">
          <button type="button" class="btn btn-primary" onClick={onClose}>
            {t(locale, "common.done")}
          </button>
        </footer>
      </div>
    </div>
  );
}
