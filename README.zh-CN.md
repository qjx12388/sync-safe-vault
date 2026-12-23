# `sync-safe-vault` (v1.0.0)

> **语言：** [English](./README.md) · **简体中文** · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md)

本地优先、零订阅费的桌面守护进程（`ssvd`）、CLI（`ssv`）、Rust 核心库（`sync-safe-core`）、可嵌入 C-ABI SDK（`sync-safe-ffi`）、Obsidian 伴侣插件（`obsidian-sync-safe` v1.0.0）与 Tauri v2 托盘应用（`SyncSafeVault`）。用于保护 Obsidian 知识库、WPS/Office 草稿、剪映/CapCut 桌面工程、扫描 PDF 与云同步目录，防止静默断连、编辑崩溃及批量误删。

**零云端账号 · 零托管凭证 · 默认 `sync-safe-core`/`ssvd`/`ssv` 零 HTTP/TLS 依赖。**

## 项目目的

网盘同步客户端（iCloud、OneDrive、Dropbox）经常出现静默断连、离线覆盖笔记、大文件失败或批量误删后难以在废纸篓中检索恢复。**`sync-safe-vault`** 提供面向长期留存的本地防线：流式 FastCDC + BLAKE3 + zstd 快照（`SSVC` v1）、带三方合并的冲突隔离、游标分页批量恢复废纸篓以及可选加密异地副本（`SSVE` v1），在无 GUI、无厂商服务器的情况下也永久可离线读取与恢复。

## 使用场景

1. **及时发现 Obsidian 与文档目录静默断连：** 监测心跳文件与仅云端占位文件（dataless），异常时自动钉住事故前快照并推送本地告警。
2. **无损解决同步冲突：** 将冲突副本隔离到 `.ssv-conflicts/`，支持从 Obsidian 一键深链打开（`sync-safe-vault://conflicts/<id>`）进行统一差异对比与三方 Markdown 合并。
3. **批量检索恢复海量误删文件：** 使用游标分页扫描 macOS 废纸篓、Windows 回收站、Linux FreeDesktop 废纸篓与快照差异（`15,000+` 条零 `OFFSET`），支持保存可复用恢复预设并做 BLAKE3 校验。
4. **零知识异地加密备份：** 将 `XChaCha20-Poly1305`（`SSVE` v1）副本推送至本地/NAS/USB 目录（默认零网络构建），或通过可选 `--features s3-replica` 推送至 Cloudflare R2 / Backblaze B2 / AWS S3 / WebDAV（支持 `5 MiB` 断点续传分片上传）。
5. **脱离厂商的独立灾难恢复：** 仅凭 `ssv recover-standalone`（或零第三方依赖的 [`scripts/verify_ssve_standalone.py`](scripts/verify_ssve_standalone.py)）与 `replica.key`（或口令 + `replica.salt`）即可完整校验并恢复全部数据。

## 截图

| 托盘弹窗：告警、存储占比、副本校验提醒与快捷操作 | 冲突隔离（Obsidian 深链直达三方合并视图） |
| :---: | :---: |
| ![SyncSafeVault 托盘弹窗截图](docs/screenshots/tray-popover.png) | ![SyncSafeVault 冲突隔离与三方合并截图](docs/screenshots/conflict-quarantine.png) |

| 批量恢复窗口：保存的预设、扩展名/来源过滤与游标分页废纸篓索引 |
| :---: |
| ![SyncSafeVault 批量恢复窗口截图](docs/screenshots/bulk-restore-presets.png) |

## 使用示例

### 1. 监听目录、创建快照并保存恢复预设
```bash
ssv --store /tmp/ssv-demo/store doctor
WID=$(ssv --store /tmp/ssv-demo/store --json watch add ~/Obsidian/MainVault --profile obsidian | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')
SID=$(ssv --store /tmp/ssv-demo/store --json snapshot create "$WID" --pin | node -e 'console.log(JSON.parse(require("fs").readFileSync(0,"utf8")).id)')

ssv --store /tmp/ssv-demo/store restore --source "snapshot:$SID" --ext md --dry-run --save-preset "quick-md"
ssv --store /tmp/ssv-demo/store restore presets
```

### 2. 本地/NAS 加密副本与离线灾难恢复
```bash
ssv --store /tmp/ssv-demo/store replica configure --backend local --path /Volumes/NAS/ssv-backup --passphrase "..."
ssv --store /tmp/ssv-demo/store replica push
ssv --store /tmp/ssv-demo/store replica verify

# 独立恢复（无需 GUI、无需 manifest.sqlite、无需守护进程、无需授权码）
ssv recover-standalone \
  --replica /Volumes/NAS/ssv-backup \
  --key-file /tmp/ssv-demo/store/replica.key \
  --verify-all \
  --dest /tmp/ssv-demo/recovered

# 使用纯 Python 标准库独立校验 golden 向量或真实副本
python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1
python3 scripts/verify_ssve_standalone.py --replica /Volumes/NAS/ssv-backup --key-file /tmp/ssv-demo/store/replica.key
```

### 3. 自建对象存储加密副本（可选 `--features s3-replica`）
```bash
SSV_S3_ACCESS_KEY_ID="..." SSV_S3_SECRET_ACCESS_KEY="..." SSV_REPLICA_PASSPHRASE="..." \
  ssv replica configure --backend r2 --endpoint "https://<account>.r2.cloudflarestorage.com" \
  --bucket my-vault --prefix macbook

ssv replica push
ssv replica verify
ssv replica pull --restore-to /path/to/recovered
```

## 验证与核心文档

```bash
cargo test --workspace                                                  # 默认零网络测试
cargo tree -p sync-safe-core -e normal                                  # 验证零 HTTP/TLS 依赖
cargo test --workspace --features s3-replica                            # 可选云副本测试
cargo test -p sync-safe-core --features chaos-test --test chaos_50pt    # 50 点 SIGKILL 混沌测试
cargo build --release --workspace
strings target/release/ssv target/release/ssvd | grep -c SSV_CHAOS_POINT || true  # 必须为 0
```

- 格式冻结与灾备手册：[`FORMAT_SPEC.md`](FORMAT_SPEC.md) · [`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md)
- 安全与支持：[`SECURITY.md`](SECURITY.md) · [`SUPPORT.md`](SUPPORT.md) · [`CHANGELOG.md`](CHANGELOG.md) · [`docs/v0.5-conversion-gate.md`](docs/v0.5-conversion-gate.md)
