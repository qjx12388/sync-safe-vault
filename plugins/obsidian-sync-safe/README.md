# SyncSafeVault Obsidian Companion Plugin (`obsidian-sync-safe` v1.0.0)

Zero-dependency, offline-only desktop companion plugin for Obsidian (`isDesktopOnly: true`).

## English

### What It Does
- Writes `.obsidian/ssv-heartbeat.json` on load and every **30 seconds** (via `registerInterval`) with vault name, ISO timestamp, active file path, and open conflict count so `ssvd` accurately detects silent sync disconnects.
- Counts unresolved quarantined conflicts inside `.ssv-conflicts/` and shows the count in Obsidian's status bar (`SSV: OK` or `SSV: <n> conflict(s)`).
- Clicking the status bar (or running the merge command) launches `sync-safe-vault://conflicts/<conflict_id>` to open SyncSafeVault **directly to that conflict's 3-way merge view** (falling back to `sync-safe-vault://conflicts` when no specific ID is present).
- Provides four commands:
  - `Write SyncSafeVault heartbeat now`
  - `Check SyncSafeVault conflicts`
  - `Open SyncSafeVault conflict quarantine`
  - `Open latest conflict in SyncSafeVault 3-way merge`
- **Zero network requests, zero telemetry, zero npm runtime dependencies.**

### Install
1. Copy `main.js`, `manifest.json`, and `versions.json` into `<your-vault>/.obsidian/plugins/obsidian-sync-safe/`.
2. Open **Settings → Community plugins**, reload, and enable **SyncSafeVault Companion**.
3. Pair with `ssv`:
   ```bash
   ssv recipe apply obsidian --path "/path/to/your/vault"
   ```

---

## 简体中文

### 功能简介
- 启动时及每隔 **30 秒**（使用 `registerInterval`）向 `.obsidian/ssv-heartbeat.json` 写入本地心跳（库名称、时间戳、当前文件、未解决冲突数量），供 `ssvd` 准确识别静默断连。
- 自动统计 `.ssv-conflicts/` 中尚未处理的隔离冲突，并在 Obsidian 状态栏显示（`SSV: OK` 或 `SSV: <n> conflict(s)`）。
- 当存在冲突时，点击状态栏将唤起深链 `sync-safe-vault://conflicts/<conflict_id>`，直达 SyncSafeVault 中对应冲突的三方合并视图。
- 提供四个命令：立即写入心跳、检查冲突数、打开冲突隔离区、在三方合并中打开最新冲突。
- **零出站网络请求、零遥测、零外部依赖。**

### 安装与配对
1. 将 `main.js`、`manifest.json`、`versions.json` 复制到 `<你的笔记库>/.obsidian/plugins/obsidian-sync-safe/`。
2. 在 Obsidian **设置 → 第三方插件** 中重新加载并启用 **SyncSafeVault Companion**。
3. 运行 `ssv recipe apply obsidian --path "/你的笔记库路径"` 完成配对。
