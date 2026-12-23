# `sync-safe-vault` (v1.1.0)

> **Languages:** [English](./README.md) · [简体中文](./README.zh-CN.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · **Español**

**Aplicación de escritorio (`SyncSafeVault`, Tauri v2 + Preact/Vite)**, demonio local (`ssvd`), CLI (`ssv`), núcleo en Rust (`sync-safe-core`), SDK C-ABI incrustable (`sync-safe-ffi`) y plugin de Obsidian (`v1.0.0`) sin suscripción, diseñada para proteger bóvedas de Obsidian, borradores de Office, proyectos de CapCut, PDFs escaneados y carpetas sincronizadas en la nube contra desconexiones silenciosas, fallos durante la edición y borrados masivos.

- **Detección automática y control por carpeta:** Descubre **13 recetas seleccionadas** más carpetas personalizadas, con enlace rápido **`ssv` en `PATH`** desde Ajustes.
- **5 idiomas y 5 temas visuales:** `English`, `简体中文`, `日本語`, `한국어`, `Español` · `Follow System`, `Warm Stone`, `Archival Slate`, `Manuscript Sepia`, `Evergreen Night`.
- **Sin cuentas en la nube · Sin credenciales alojadas · Cero dependencias HTTP/TLS o permisos de red en la compilación por defecto.**

## Propósito

Los clientes de sincronización (iCloud, OneDrive, Dropbox) pueden fallar silenciosamente, sobrescribir notas sin conexión o dificultar la recuperación tras borrados masivos. **`sync-safe-vault`** añade una red local duradera con instantáneas FastCDC + BLAKE3 + zstd (`SSVC` v1), cuarentena de conflictos con fusión de 3 vías, restauración masiva paginada por cursor y réplicas cifradas opcionales (`SSVE` v1), recuperables sin conexión incluso sin interfaz gráfica ni servidor del proveedor.

## Casos de uso

1. **Autodetectar y proteger carpetas en segundos:** Escanea 13 recetas de notas, oficina, creatividad y nubes para activar o desactivar cada ruta fácilmente.
2. **Detectar desconexiones silenciosas:** Vigila archivos heartbeat y archivos solo en la nube (dataless), fijando automáticamente instantáneas previas al incidente.
3. **Resolver conflictos sin perder cambios:** Aísla copias en `.ssv-conflicts/`, abre directamente desde Obsidian (`sync-safe-vault://conflicts/<id>`) y ofrece diff unificado y fusión de 3 vías.
4. **Restaurar miles de archivos borrados:** Explora con cursor (cero `OFFSET`) la papelera de macOS, Windows Recycle Bin, Linux FreeDesktop Trash y diferencias de instantáneas (`15,000+` elementos) con presets reutilizables y verificación BLAKE3.
5. **Copias cifradas de conocimiento cero:** Envía réplicas `XChaCha20-Poly1305` (`SSVE` v1) a unidades locales/NAS/USB (compilación base) o a R2/B2/S3/WebDAV (`--features s3-replica`, carga multiparte reanudable de `5 MiB`).
6. **Recuperación ante desastres sin proveedor:** Restaura con `ssv recover-standalone` o verifica con [`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py) (sin dependencias pip) usando solo `replica.key`.

## Recetas de aplicaciones (13 detectadas + personalizada)

| Categoría | IDs de receta | Apps / Carpetas |
| :--- | :--- | :--- |
| **Notas** (4) | `obsidian`, `notion-local`, `logseq`, `typora` | Obsidian Vault, Notion Local Exports, Logseq Graph, Typora Markdown |
| **Oficina** (2) | `wps-office`, `ms-office` | WPS Office Recovery & Drafts, Microsoft Office AutoRecovery |
| **Creativo** (2) | `capcut-cn`, `blender` | CapCut CN / 剪映专业版, Blender Projects & Autosaves |
| **Nubes** (4) | `icloud-drive`, `google-drive`, `onedrive`, `dropbox` | iCloud Drive, Google Drive, OneDrive, Dropbox |
| **Personalizada** (1) | `scan-folder` | Carpeta de PDFs escaneados y documentos (más rutas propias) |

## Capturas de pantalla

| App de escritorio (`SyncSafeVault` v1.1.0): apps detectadas y controles por carpeta | App de escritorio: resumen, salud, almacenamiento y alertas |
| :---: | :---: |
| ![Vista Apps & Folders de SyncSafeVault](docs/screenshots/desktop-apps.png) | ![Vista Overview & Health de SyncSafeVault](docs/screenshots/desktop-overview.png) |

| Bandeja: alertas, almacenamiento, recordatorio y acciones rápidas | Cuarentena de conflictos (enlace profundo Obsidian → fusión de 3 vías) |
| :---: | :---: |
| ![Ventana de bandeja SyncSafeVault](docs/screenshots/tray-popover.png) | ![Cuarentena de conflictos en SyncSafeVault](docs/screenshots/conflict-quarantine.png) |

| Restauración masiva: presets guardados, filtros e índice de 15,000 elementos |
| :---: |
| ![Ventana de restauración masiva en SyncSafeVault](docs/screenshots/bulk-restore-presets.png) |

## Ejemplos

```bash
# 1. Listar, detectar y aplicar recetas de aplicaciones
ssv recipe list
ssv recipe detect
ssv recipe apply obsidian

# 2. Vigilar carpeta, crear instantánea y guardar preset de restauración
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"

# 3. Réplica cifrada local/NAS y recuperación independiente
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify
ssv recover-standalone --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key --verify-all --dest /tmp/ssv-demo/recovered

# 4. Verificación independiente en Python estándar (sin pip)
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1

# 5. Réplica opcional S3/R2 (--features s3-replica)
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" --bucket my-vault --prefix macbook
```

## Descargas (`v1.1.0`)

Descarga `SyncSafeVault-1.1.0-arm64.dmg`, `x86_64.dmg`, `windows-x64.zip`, `linux-x86_64.tar.gz` y `SHA256SUMS.txt` desde [GitHub Releases](https://github.com/qjx12388/sync-safe-vault/releases).

## Verificación y documentación

```bash
cargo test --workspace
cargo tree -p sync-safe-core -e normal
cargo test --workspace --features s3-replica
cargo test -p sync-safe-core --features chaos-test --test chaos_50pt
cargo build --release --workspace
strings target/release/ssv target/release/ssvd | grep -c SSV_CHAOS_POINT || true
```

- Formato congelado y recuperación: [`FORMAT_SPEC.md`](FORMAT_SPEC.md) · [`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)
- Seguridad y soporte: [`SECURITY.md`](SECURITY.md) · [`SUPPORT.md`](SUPPORT.md) · [`CHANGELOG.md`](CHANGELOG.md)
