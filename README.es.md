# `sync-safe-vault` (v1.0.0)

> **Languages:** [English](./README.md) · [简体中文](./README.zh-CN.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · **Español**

Demonio de escritorio local (`ssvd`), CLI (`ssv`), núcleo en Rust (`sync-safe-core`), SDK C-ABI incrustable (`sync-safe-ffi`), plugin de Obsidian (`v1.0.0`) y aplicación de bandeja Tauri v2 (`SyncSafeVault`) sin suscripción, diseñado para proteger bóvedas de Obsidian, borradores de Office, proyectos de CapCut, PDFs escaneados y carpetas sincronizadas en la nube contra desconexiones silenciosas, fallos durante la edición y borrados masivos.

**Sin cuentas en la nube · Sin credenciales alojadas · Cero dependencias HTTP/TLS en la compilación por defecto.**

## Propósito

Los clientes de sincronización (iCloud, OneDrive, Dropbox) pueden fallar silenciosamente, sobrescribir notas sin conexión o dificultar la recuperación tras borrados masivos. **`sync-safe-vault`** añade una red local duradera con instantáneas FastCDC + BLAKE3 + zstd (`SSVC` v1), cuarentena de conflictos con fusión de 3 vías, restauración masiva paginada por cursor y réplicas cifradas opcionales (`SSVE` v1), recuperables sin conexión incluso sin interfaz gráfica ni servidor del proveedor.

## Casos de uso

1. **Detectar desconexiones silenciosas:** Vigila archivos heartbeat y archivos solo en la nube (dataless), fijando automáticamente instantáneas previas al incidente.
2. **Resolver conflictos sin perder cambios:** Aísla copias en `.ssv-conflicts/`, abre directamente desde Obsidian (`sync-safe-vault://conflicts/<id>`) y ofrece diff unificado y fusión de 3 vías.
3. **Restaurar miles de archivos borrados:** Explora con cursor (cero `OFFSET`) la papelera de macOS, Windows Recycle Bin, Linux FreeDesktop Trash y diferencias de instantáneas (`15,000+` elementos) con presets reutilizables y verificación BLAKE3.
4. **Copias cifradas de conocimiento cero:** Envía réplicas `XChaCha20-Poly1305` (`SSVE` v1) a unidades locales/NAS/USB (compilación base) o a R2/B2/S3/WebDAV (`--features s3-replica`, carga multiparte reanudable de `5 MiB`).
5. **Recuperación ante desastres sin proveedor:** Restaura con `ssv recover-standalone` o verifica con [`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py) (sin dependencias pip) usando solo `replica.key`.

## Capturas de pantalla

| Bandeja: alertas, almacenamiento, recordatorio y acciones rápidas | Cuarentena de conflictos (enlace profundo Obsidian → fusión de 3 vías) |
| :---: | :---: |
| ![Ventana de bandeja SyncSafeVault](docs/screenshots/tray-popover.png) | ![Cuarentena de conflictos en SyncSafeVault](docs/screenshots/conflict-quarantine.png) |

| Restauración masiva: presets guardados, filtros e índice de 15,000 elementos |
| :---: |
| ![Ventana de restauración masiva en SyncSafeVault](docs/screenshots/bulk-restore-presets.png) |

## Ejemplos

```bash
# 1. Vigilar carpeta, crear instantánea y guardar preset de restauración
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"

# 2. Réplica cifrada local/NAS y recuperación independiente
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify
ssv recover-standalone --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key --verify-all --dest /tmp/ssv-demo/recovered

# 3. Verificación independiente en Python estándar (sin pip)
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1

# 4. Réplica opcional S3/R2 (--features s3-replica)
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" --bucket my-vault --prefix macbook
```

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
