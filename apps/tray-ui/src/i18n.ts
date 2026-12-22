export type Locale = "en" | "zh-CN";

export const en = {
  // App & brand
  "app.name": "SyncSafeVault",
  "app.tagline": "Local-only sync protection & bulk recovery",
  "app.previewMode": "Preview",
  "app.previewTooltip": "Running in browser preview with synthetic local mock data",
  "app.localOnlyBadge": "100% Local · Zero Cloud",

  // Common actions
  "common.close": "Close",
  "common.cancel": "Cancel",
  "common.confirm": "Confirm",
  "common.save": "Save",
  "common.back": "Back",
  "common.next": "Next",
  "common.done": "Done",
  "common.retry": "Retry",
  "common.refresh": "Refresh",
  "common.add": "Add",
  "common.remove": "Remove",
  "common.copy": "Copy",
  "common.copied": "Copied",
  "common.loading": "Loading…",
  "common.none": "None",
  "common.all": "All",
  "common.unknown": "Unknown",
  "common.never": "Never",
  "common.bytes": "Size",
  "common.yes": "Yes",
  "common.no": "No",
  "common.errorPrefix": "Error:",
  "common.dismiss": "Dismiss",

  // Health states
  "health.healthy": "Healthy",
  "health.warning": "Warning",
  "health.critical": "Critical",
  "health.paused": "Paused",
  "health.offline": "Offline",
  "health.degraded": "Degraded",
  "health.disconnected": "Disconnected",
  "health.permissionDenied": "Permission Needed",
  "health.unknown": "Unknown",

  // Relative time
  "time.justNow": "Just now",
  "time.secondsAgo": "{n}s ago",
  "time.minutesAgo": "{n}m ago",
  "time.hoursAgo": "{n}h ago",
  "time.daysAgo": "{n}d ago",

  // Profiles
  "profile.obsidian": "Obsidian",
  "profile.creative": "Creative",
  "profile.general": "General",
  "profile.dev": "Developer",
  "profile.obsidianDesc": "Markdown vaults, .canvas, heartbeats, fast 2s debounce",
  "profile.creativeDesc": "Design & editing assets, optional >200 MiB media opt-in",
  "profile.generalDesc": "Documents, spreadsheets, PDFs, cloud-synced folders",
  "profile.devDesc": "Notes & configs with node_modules / target / .git ignored",

  // Tray popover
  "tray.aggregateLabel": "Vault Status",
  "tray.openAlerts": "Open Alerts",
  "tray.openConflicts": "Conflicts",
  "tray.vaultStorage": "Local Vault Storage",
  "tray.quotaTooltip": "{used} of {quota} hard quota used",
  "tray.watchedFolders": "Watched Folders",
  "tray.noFoldersTitle": "No watched folders yet",
  "tray.noFoldersDesc": "Run setup or add a folder to enable local snapshots and silent-disconnect detection.",
  "tray.addFolder": "Add Folder",
  "tray.lastSnapshot": "Last snapshot: {age}",
  "tray.snapshotCount": "{n} snapshots",
  "tray.datalessCount": "{n} cloud-only",
  "tray.heartbeatLabel": "Heartbeat: {age}",
  "tray.snapshotNow": "Pin Snapshot",
  "tray.snapshotNowTooltip": "Take and pin a manual snapshot right now",
  "tray.snapshotCreated": "Pinned snapshot created for {name}",
  "tray.snoozeRoot": "Snooze 1h",
  "tray.snoozeRootTooltip": "Silence disconnect/burst alerts for this folder for 1 hour",
  "tray.snoozedToast": "Alerts snoozed for 1 hour on {name}",
  "tray.removeRootTooltip": "Stop watching this folder (existing snapshots stay restorable)",
  "tray.rootRemovedToast": "Stopped watching {name}",
  "tray.alertsSection": "Active Alerts",
  "tray.noAlerts": "No active alerts",
  "tray.ackAlert": "Acknowledge",
  "tray.alertAcked": "Alert acknowledged",
  "tray.affectedCount": "{n} files affected",
  "tray.pinnedSnapshot": "Pre-incident snapshot pinned",
  "tray.actions.bulkRestore": "Bulk Restore",
  "tray.actions.bulkRestoreTip": "Scan Trash & snapshots to restore files by time, glob, or extension",
  "tray.actions.doctor": "Health Check",
  "tray.actions.doctorTip": "Inspect disk space, Trash access, placeholders, and database integrity",
  "tray.actions.conflicts": "Conflicts",
  "tray.actions.conflictsTip": "Review quarantined sync conflicts with inline diff",
  "tray.actions.pause1h": "Pause 1h",
  "tray.actions.resume": "Resume",
  "tray.actions.pauseTip": "Temporarily pause background watching & auto-snapshots",
  "tray.actions.locale": "中文",
  "tray.actions.localeTip": "Switch interface language between English and Simplified Chinese",
  "tray.actions.settings": "Settings",
  "tray.actions.settingsTip": "Manage folders, offline license key, and setup wizard",
  "tray.actions.onboarding": "Setup Wizard",
  "tray.actions.quit": "Quit",
  "tray.actions.quitTip": "Quit SyncSafeVault tray app",
  "tray.pausedBanner": "Watching is paused — existing snapshots remain safe and restorable.",
  "tray.pausedToast": "Background protection paused",
  "tray.resumedToast": "Background protection resumed",

  // Alert kinds
  "alert.kind.silent_disconnect": "Silent disconnect",
  "alert.kind.mass_delete": "Mass delete burst",
  "alert.kind.mass_overwrite": "Mass overwrite burst",
  "alert.kind.mass_dehydration": "Cloud placeholder burst",
  "alert.kind.low_disk": "Low disk space",
  "alert.kind.quota_warning": "Quota nearing limit",
  "alert.kind.permission_denied": "Permission denied",
  "alert.severity.critical": "Critical",
  "alert.severity.warning": "Warning",
  "alert.severity.info": "Info",

  // Bulk restore window
  "restore.title": "Bulk Restore",
  "restore.subtitle": "Streaming cursor-paged index · Zero OFFSET · Atomic BLAKE3-verified recovery",
  "restore.sources": "Sources",
  "restore.source.macos_trash": "macOS Trash",
  "restore.source.windows_recycle": "Windows Recycle Bin",
  "restore.source.snapshot_diff": "Snapshot Diff",
  "restore.scanBtn": "Scan Sources",
  "restore.scanning": "Scanning…",
  "restore.scanSummary": "{items} items · {bytes}",
  "restore.filtersTitle": "Filters",
  "restore.timeRange": "Time Range",
  "restore.preset.1h": "1h",
  "restore.preset.today": "Today",
  "restore.preset.24h": "24h",
  "restore.preset.all": "All",
  "restore.preset.custom": "Custom",
  "restore.since": "From",
  "restore.until": "To",
  "restore.globLabel": "Path Glob",
  "restore.globPlaceholder": "e.g. **/Vault/**/*.md or *invoice*",
  "restore.extLabel": "Extensions",
  "restore.extCustomPlaceholder": "Add ext (.csv)",
  "restore.extAdd": "Add",
  "restore.minBytes": "Min bytes",
  "restore.maxBytes": "Max bytes",
  "restore.missingOnly": "Missing payloads only",
  "restore.destOverride": "Destination override",
  "restore.destPlaceholder": "Leave blank to restore to original paths",
  "restore.conflictPolicy": "Conflict Policy",
  "restore.policy.rename": "Rename (.restored)",
  "restore.policy.skip": "Skip existing",
  "restore.policy.quarantine": "Quarantine",
  "restore.policy.overwrite_with_backup": "Overwrite with backup",
  "restore.applyFilters": "Apply Filters",
  "restore.clearFilters": "Reset",
  "restore.previewBtn": "Dry-Run Preview",
  "restore.previewing": "Calculating…",
  "restore.table.file": "File / Path",
  "restore.table.source": "Source",
  "restore.table.confidence": "Path Status",
  "restore.table.ext": "Ext",
  "restore.table.size": "Size",
  "restore.table.deletedAt": "Deleted At",
  "restore.conf.exact": "Exact",
  "restore.conf.inferred": "Inferred",
  "restore.conf.missing": "Missing",
  "restore.cursorLoaded": "Loaded {loaded} of ~{estimate} matching items (cursor pages of 200)",
  "restore.loadMore": "Load next 200",
  "restore.noMoreRows": "End of index",
  "restore.emptyScan": "Click Scan Sources to index Trash and snapshot entries.",
  "restore.emptyMatches": "No items match the current filters.",
  "restore.keyboardHint": "Use ↑/↓ to navigate rows · Esc to close",

  // Dry-run modal
  "restore.dryRun.title": "Dry-Run Restore Summary",
  "restore.dryRun.subtitle": "No target files have been modified yet. Verify before starting atomic restore.",
  "restore.dryRun.matched": "Matched items",
  "restore.dryRun.totalBytes": "Total bytes",
  "restore.dryRun.freeSpace": "Free disk space",
  "restore.dryRun.conflicts": "Path conflicts",
  "restore.dryRun.missing": "Missing payloads",
  "restore.dryRun.policy": "Conflict policy",
  "restore.dryRun.destination": "Destination",
  "restore.dryRun.originalPaths": "Original paths",
  "restore.dryRun.lowSpaceWarning": "Insufficient free space at destination for this restore job.",
  "restore.dryRun.missingWarning": "{n} items have missing payloads and will be recorded as failed/skipped.",
  "restore.dryRun.startBtn": "Start Atomic Restore",

  // Live restore job
  "restore.job.title": "Restore Job Progress",
  "restore.job.status.preview": "Preview",
  "restore.job.status.running": "Running",
  "restore.job.status.paused": "Paused",
  "restore.job.status.completed": "Completed",
  "restore.job.status.cancelled": "Cancelled",
  "restore.job.status.failed": "Failed",
  "restore.job.counts": "{done} / {total} restored · {failed} failed",
  "restore.job.pause": "Pause",
  "restore.job.resume": "Resume",
  "restore.job.cancel": "Cancel",
  "restore.job.dismiss": "Dismiss",

  // Conflict drawer
  "conflict.title": "Conflict Quarantine",
  "conflict.subtitle": "Losing copies are always preserved in local snapshots.",
  "conflict.filterOpen": "Unresolved",
  "conflict.filterAll": "All",
  "conflict.empty": "No conflicts to review.",
  "conflict.emptyOpen": "All caught up — zero unresolved conflicts.",
  "conflict.selectPrompt": "Select a conflict from the list to inspect the diff.",
  "conflict.quarantineDir": "Quarantine folder",
  "conflict.localHash": "Local BLAKE3",
  "conflict.incomingHash": "Incoming BLAKE3",
  "conflict.localSize": "Local size",
  "conflict.incomingSize": "Incoming size",
  "conflict.binaryNotice": "Binary file — showing sizes and BLAKE3 digests instead of text diff.",
  "conflict.tooLargeNotice": "Text file exceeds 10 MiB diff threshold — showing sizes and BLAKE3 digests.",
  "conflict.noDiffText": "No textual line differences detected.",
  "conflict.resolvedBadge": "Resolved: {resolution}",
  "conflict.resolution.local": "Kept Local",
  "conflict.resolution.incoming": "Kept Incoming",
  "conflict.resolution.both": "Kept Both",
  "conflict.resolution.merged": "Merged (3-Way)",
  "conflict.keepLocal": "Keep Local",
  "conflict.keepIncoming": "Keep Incoming",
  "conflict.keepBoth": "Keep Both",
  "conflict.merge3Way": "Merge (3-Way)",
  "conflict.mergePreviewBtn": "Preview Merge",
  "conflict.mergeHidePreview": "Hide Merge",
  "conflict.mergePreviewTitle": "3-Way Merge Preview",
  "conflict.mergeCleanBadge": "Clean merge (0 collisions)",
  "conflict.mergeCollisionBadge": "{n} collision marker(s)",
  "conflict.mergeNoBaseNotice": "No prior ancestor snapshot found — merged against empty base.",
  "conflict.mergeApplyBtn": "Apply 3-Way Merge",
  "conflict.actionTip": "The displaced copy is automatically snapshotted inside the vault.",
  "conflict.resolvedToast": "Resolved {path} ({policy})",

  // Doctor dialog
  "doctor.title": "Sync-Health Check",
  "doctor.subtitle": "Local diagnostic scan — zero outbound network calls.",
  "doctor.running": "Running health checks…",
  "doctor.okBadge": "System OK",
  "doctor.issuesBadge": "Attention Needed",
  "doctor.osArch": "Platform",
  "doctor.diskFree": "Free / Total Disk",
  "doctor.trashAccess": "Trash Access",
  "doctor.dbCheck": "SQLite quick_check",
  "doctor.rootsChecked": "Roots Checked",
  "doctor.fdaHint": "Full Disk Access Tip",
  "doctor.findings": "Findings",
  "doctor.noFindings": "No issues detected.",
  "doctor.rerun": "Run Again",

  // Settings & license modal
  "settings.title": "Settings & License",
  "settings.storeDir": "Local Vault Directory",
  "settings.foldersSection": "Watched Folders",
  "settings.pathPlaceholder": "/Users/you/Documents/MyVault",
  "settings.heartbeatPlaceholder": "Optional heartbeat glob (e.g. .obsidian/workspace.json)",
  "settings.licenseSection": "Offline Ed25519 License",
  "settings.licenseActive": "Active",
  "settings.licenseFree": "Free Tier",
  "settings.licenseTier": "Tier: {tier}",
  "settings.licenseHolder": "Holder: {holder}",
  "settings.licenseMaxRoots": "Watched root limit: {limit}",
  "settings.licenseUnlimited": "Unlimited",
  "settings.licenseReadFree": "Snapshot reading, bulk restore & Health Check stay unlocked forever even without a license.",
  "settings.licenseKeyPlaceholder": "Paste offline key: SSV1.<payload>.<signature>",
  "settings.licenseActivateBtn": "Activate Key",
  "settings.licenseActivatedToast": "Offline license activated",
  "settings.licenseHint": "Verified locally via embedded Ed25519 public key — never phones home.",
  "settings.language": "Language",
  "settings.rerunOnboarding": "Re-open Setup Wizard",

  // Onboarding wizard
  "onboarding.title": "Welcome to SyncSafeVault",
  "onboarding.subtitle": "No account · No login · No cloud telemetry",
  "onboarding.stepIndicator": "Step {step} of 3",
  "onboarding.step1.title": "Choose how you want to start",
  "onboarding.step1.desc": "Both modes keep everything on your machine. You can switch or activate an offline license anytime.",
  "onboarding.mode.free.title": "Free Restorer & Health Checker",
  "onboarding.mode.free.badge": "Free Forever",
  "onboarding.mode.free.desc": "Scan Trash & snapshots, run bulk restore with dry-run previews, run Health Check diagnostics, and watch 1 folder.",
  "onboarding.mode.vault.title": "Protected Vault",
  "onboarding.mode.vault.badge": "Full Protection",
  "onboarding.mode.vault.desc": "Continuous local FastCDC snapshots, silent-disconnect alerts (suppressed offline), burst auto-pinning, and conflict quarantine.",
  "onboarding.step2.title": "Select folders & profile",
  "onboarding.step2.desc": "Pick synced folders to protect from silent disconnect, mass deletion, or cloud overwrites.",
  "onboarding.step2.quickAdd": "Quick presets",
  "onboarding.step2.customLabel": "Folder path",
  "onboarding.step2.profileLabel": "Profile",
  "onboarding.step2.heartbeatLabel": "Heartbeat glob (optional)",
  "onboarding.step2.addedList": "Folders to watch ({n})",
  "onboarding.step2.emptyHint": "You can skip adding folders now and still use Bulk Restore & Health Check immediately.",
  "onboarding.step3.title": "Quota & zero-cloud privacy promise",
  "onboarding.step3.desc": "Your local vault never grows unbounded and never leaves your computer.",
  "onboarding.step3.quotaTitle": "Automatic Hard Quota",
  "onboarding.step3.quotaDesc": "Default cap: min(10% of free disk, 20 GiB) with a 1 GiB emergency disk floor. Pinned incident snapshots are never auto-deleted.",
  "onboarding.step3.storeLabel": "Local store path",
  "onboarding.step3.promise1": "Zero cloud uploads — all chunks stay encrypted/compressed in your local store.",
  "onboarding.step3.promise2": "Zero accounts, sign-ins, or tracking telemetry — verified offline Ed25519 license only.",
  "onboarding.step3.promise3": "Reading and restoring your existing snapshots stays permanently free even if unlicensed.",
  "onboarding.skip": "Skip for now",
  "onboarding.finish": "Finish Setup",
  "onboarding.finishedToast": "Setup complete — SyncSafeVault is ready",
} as const;

export type MessageKey = keyof typeof en;

export const zhCN: Record<MessageKey, string> = {
  // App & brand
  "app.name": "SyncSafeVault",
  "app.tagline": "纯本地同步防护与批量恢复工具",
  "app.previewMode": "预览",
  "app.previewTooltip": "当前为浏览器预览模式，使用本地模拟数据",
  "app.localOnlyBadge": "100% 本地 · 零云端",

  // Common actions
  "common.close": "关闭",
  "common.cancel": "取消",
  "common.confirm": "确认",
  "common.save": "保存",
  "common.back": "上一步",
  "common.next": "下一步",
  "common.done": "完成",
  "common.retry": "重试",
  "common.refresh": "刷新",
  "common.add": "添加",
  "common.remove": "移除",
  "common.copy": "复制",
  "common.copied": "已复制",
  "common.loading": "加载中…",
  "common.none": "无",
  "common.all": "全部",
  "common.unknown": "未知",
  "common.never": "从未",
  "common.bytes": "大小",
  "common.yes": "是",
  "common.no": "否",
  "common.errorPrefix": "错误：",
  "common.dismiss": "关闭",

  // Health states
  "health.healthy": "健康",
  "health.warning": "警告",
  "health.critical": "严重",
  "health.paused": "已暂停",
  "health.offline": "离线",
  "health.degraded": "降级",
  "health.disconnected": "已断开",
  "health.permissionDenied": "需要权限",
  "health.unknown": "未知",

  // Relative time
  "time.justNow": "刚刚",
  "time.secondsAgo": "{n} 秒前",
  "time.minutesAgo": "{n} 分钟前",
  "time.hoursAgo": "{n} 小时前",
  "time.daysAgo": "{n} 天前",

  // Profiles
  "profile.obsidian": "Obsidian",
  "profile.creative": "创作素材",
  "profile.general": "通用文档",
  "profile.dev": "开发目录",
  "profile.obsidianDesc": "Markdown 笔记库、.canvas、心跳检测与 2 秒快速防抖",
  "profile.creativeDesc": "设计与剪辑资产，支持按需纳入 >200 MiB 大媒体",
  "profile.generalDesc": "文档、表格、PDF 及云盘同步目录",
  "profile.devDesc": "笔记与配置，自动忽略 node_modules / target / .git",

  // Tray popover
  "tray.aggregateLabel": "保险库状态",
  "tray.openAlerts": "未处理告警",
  "tray.openConflicts": "同步冲突",
  "tray.vaultStorage": "本地保险库空间",
  "tray.quotaTooltip": "已使用 {used} / 硬配额 {quota}",
  "tray.watchedFolders": "监控文件夹",
  "tray.noFoldersTitle": "暂无监控文件夹",
  "tray.noFoldersDesc": "运行引导或添加文件夹，以启用本地快照和静默断连检测。",
  "tray.addFolder": "添加文件夹",
  "tray.lastSnapshot": "最近快照：{age}",
  "tray.snapshotCount": "{n} 个快照",
  "tray.datalessCount": "{n} 个仅云端占位",
  "tray.heartbeatLabel": "心跳：{age}",
  "tray.snapshotNow": "固定快照",
  "tray.snapshotNowTooltip": "立即创建并固定一份手动快照",
  "tray.snapshotCreated": "已为 {name} 创建并固定快照",
  "tray.snoozeRoot": "免打扰 1h",
  "tray.snoozeRootTooltip": "暂停该文件夹的断连与突发告警 1 小时",
  "tray.snoozedToast": "已将 {name} 告警静音 1 小时",
  "tray.removeRootTooltip": "停止监控此文件夹（已有快照仍可随时恢复）",
  "tray.rootRemovedToast": "已停止监控 {name}",
  "tray.alertsSection": "当前告警",
  "tray.noAlerts": "当前无告警",
  "tray.ackAlert": "确认已知",
  "tray.alertAcked": "告警已确认",
  "tray.affectedCount": "影响 {n} 个文件",
  "tray.pinnedSnapshot": "已自动固定事发前快照",
  "tray.actions.bulkRestore": "批量恢复",
  "tray.actions.bulkRestoreTip": "扫描废纸篓与快照，按时间、通配符或扩展名批量恢复",
  "tray.actions.doctor": "健康检查",
  "tray.actions.doctorTip": "检查磁盘空间、废纸篓权限、云占位文件及数据库完整性",
  "tray.actions.conflicts": "冲突处理",
  "tray.actions.conflictsTip": "查看隔离区的同步冲突与行级差异对比",
  "tray.actions.pause1h": "暂停 1h",
  "tray.actions.resume": "恢复监控",
  "tray.actions.pauseTip": "临时暂停后台监控与自动快照",
  "tray.actions.locale": "EN",
  "tray.actions.localeTip": "在英文与简体中文之间即时切换界面语言",
  "tray.actions.settings": "设置",
  "tray.actions.settingsTip": "管理监控目录、离线许可证及引导向导",
  "tray.actions.onboarding": "设置向导",
  "tray.actions.quit": "退出",
  "tray.actions.quitTip": "退出 SyncSafeVault 托盘应用",
  "tray.pausedBanner": "后台监控已暂停——已有快照依然安全且随时可恢复。",
  "tray.pausedToast": "后台防护已暂停",
  "tray.resumedToast": "后台防护已恢复",

  // Alert kinds
  "alert.kind.silent_disconnect": "静默断连",
  "alert.kind.mass_delete": "批量删除突发",
  "alert.kind.mass_overwrite": "批量覆盖突发",
  "alert.kind.mass_dehydration": "云占位脱水突发",
  "alert.kind.low_disk": "磁盘空间不足",
  "alert.kind.quota_warning": "配额接近上限",
  "alert.kind.permission_denied": "权限不足",
  "alert.severity.critical": "严重",
  "alert.severity.warning": "警告",
  "alert.severity.info": "提示",

  // Bulk restore window
  "restore.title": "批量恢复",
  "restore.subtitle": "流式游标分页索引 · 零 OFFSET · 原子化 BLAKE3 校验恢复",
  "restore.sources": "扫描来源",
  "restore.source.macos_trash": "macOS 废纸篓",
  "restore.source.windows_recycle": "Windows 回收站",
  "restore.source.snapshot_diff": "快照差异",
  "restore.scanBtn": "扫描来源",
  "restore.scanning": "扫描中…",
  "restore.scanSummary": "{items} 项 · {bytes}",
  "restore.filtersTitle": "筛选条件",
  "restore.timeRange": "时间范围",
  "restore.preset.1h": "1小时",
  "restore.preset.today": "今天",
  "restore.preset.24h": "24小时",
  "restore.preset.all": "全部",
  "restore.preset.custom": "自定义",
  "restore.since": "开始时间",
  "restore.until": "结束时间",
  "restore.globLabel": "路径通配符",
  "restore.globPlaceholder": "例如 **/Vault/**/*.md 或 *invoice*",
  "restore.extLabel": "扩展名",
  "restore.extCustomPlaceholder": "添加扩展名 (.csv)",
  "restore.extAdd": "添加",
  "restore.minBytes": "最小字节",
  "restore.maxBytes": "最大字节",
  "restore.missingOnly": "仅显示缺失载荷",
  "restore.destOverride": "自定义恢复目录",
  "restore.destPlaceholder": "留空则恢复到原始路径",
  "restore.conflictPolicy": "冲突策略",
  "restore.policy.rename": "重命名 (.restored)",
  "restore.policy.skip": "跳过已存在",
  "restore.policy.quarantine": "隔离冲突",
  "restore.policy.overwrite_with_backup": "备份后覆盖",
  "restore.applyFilters": "应用筛选",
  "restore.clearFilters": "重置",
  "restore.previewBtn": "演练预览",
  "restore.previewing": "统计中…",
  "restore.table.file": "文件 / 路径",
  "restore.table.source": "来源",
  "restore.table.confidence": "路径可信度",
  "restore.table.ext": "扩展名",
  "restore.table.size": "大小",
  "restore.table.deletedAt": "删除时间",
  "restore.conf.exact": "精确",
  "restore.conf.inferred": "推断",
  "restore.conf.missing": "缺失",
  "restore.cursorLoaded": "已加载 {loaded} / 约 {estimate} 个匹配项（每页 200 条游标分页）",
  "restore.loadMore": "再加载 200 条",
  "restore.noMoreRows": "已到索引末尾",
  "restore.emptyScan": "点击“扫描来源”以索引废纸篓与快照条目。",
  "restore.emptyMatches": "当前筛选条件下无匹配文件。",
  "restore.keyboardHint": "↑/↓ 方向键切换行 · Esc 关闭",

  // Dry-run modal
  "restore.dryRun.title": "恢复演练摘要",
  "restore.dryRun.subtitle": "尚未修改任何目标文件。请确认信息后再开始原子恢复。",
  "restore.dryRun.matched": "匹配数量",
  "restore.dryRun.totalBytes": "总字节数",
  "restore.dryRun.freeSpace": "目标可用空间",
  "restore.dryRun.conflicts": "路径冲突",
  "restore.dryRun.missing": "缺失载荷",
  "restore.dryRun.policy": "冲突策略",
  "restore.dryRun.destination": "目标路径",
  "restore.dryRun.originalPaths": "原始路径",
  "restore.dryRun.lowSpaceWarning": "目标磁盘剩余空间不足以容纳本次恢复任务。",
  "restore.dryRun.missingWarning": "有 {n} 项载荷缺失，将被记录为失败/跳过。",
  "restore.dryRun.startBtn": "开始原子恢复",

  // Live restore job
  "restore.job.title": "恢复任务进度",
  "restore.job.status.preview": "预览",
  "restore.job.status.running": "执行中",
  "restore.job.status.paused": "已暂停",
  "restore.job.status.completed": "已完成",
  "restore.job.status.cancelled": "已取消",
  "restore.job.status.failed": "失败",
  "restore.job.counts": "已恢复 {done} / {total} · 失败 {failed}",
  "restore.job.pause": "暂停",
  "restore.job.resume": "继续",
  "restore.job.cancel": "取消",
  "restore.job.dismiss": "收起",

  // Conflict drawer
  "conflict.title": "冲突隔离区",
  "conflict.subtitle": "被替换的另一份副本始终保留在本地快照中。",
  "conflict.filterOpen": "未解决",
  "conflict.filterAll": "全部",
  "conflict.empty": "暂无冲突记录。",
  "conflict.emptyOpen": "一切正常——当前没有未解决的冲突。",
  "conflict.selectPrompt": "从左侧选择一条冲突以查看差异。",
  "conflict.quarantineDir": "隔离目录",
  "conflict.localHash": "本地 BLAKE3",
  "conflict.incomingHash": "传入 BLAKE3",
  "conflict.localSize": "本地大小",
  "conflict.incomingSize": "传入大小",
  "conflict.binaryNotice": "二进制文件——展示文件大小与 BLAKE3 摘要而非文本差异。",
  "conflict.tooLargeNotice": "文本文件超过 10 MiB 差异阈值——仅展示大小与 BLAKE3 摘要。",
  "conflict.noDiffText": "未检测到文本行差异。",
  "conflict.resolvedBadge": "已解决：{resolution}",
  "conflict.resolution.local": "保留本地",
  "conflict.resolution.incoming": "保留传入",
  "conflict.resolution.both": "两者保留",
  "conflict.resolution.merged": "三方合并",
  "conflict.keepLocal": "保留本地",
  "conflict.keepIncoming": "保留传入",
  "conflict.keepBoth": "两者保留",
  "conflict.merge3Way": "三方合并 (3-Way)",
  "conflict.mergePreviewBtn": "预览合并",
  "conflict.mergeHidePreview": "收起合并预览",
  "conflict.mergePreviewTitle": "三方合并预览",
  "conflict.mergeCleanBadge": "无冲突自动合并（0 处碰撞）",
  "conflict.mergeCollisionBadge": "{n} 处碰撞标记",
  "conflict.mergeNoBaseNotice": "未找到共同祖先快照——基于空基准执行三方合并。",
  "conflict.mergeApplyBtn": "应用三方合并",
  "conflict.actionTip": "被放弃的副本会自动归档进本地快照。",
  "conflict.resolvedToast": "已解决 {path}（{policy}）",

  // Doctor dialog
  "doctor.title": "同步健康检查",
  "doctor.subtitle": "本地诊断扫描——零出站网络请求。",
  "doctor.running": "正在执行健康检查…",
  "doctor.okBadge": "系统正常",
  "doctor.issuesBadge": "需要关注",
  "doctor.osArch": "平台信息",
  "doctor.diskFree": "可用 / 总磁盘",
  "doctor.trashAccess": "废纸篓访问",
  "doctor.dbCheck": "SQLite quick_check",
  "doctor.rootsChecked": "已检查目录",
  "doctor.fdaHint": "完全磁盘访问提示",
  "doctor.findings": "检查发现",
  "doctor.noFindings": "未发现异常。",
  "doctor.rerun": "重新检查",

  // Settings & license modal
  "settings.title": "设置与许可证",
  "settings.storeDir": "本地保险库目录",
  "settings.foldersSection": "监控文件夹",
  "settings.pathPlaceholder": "/Users/you/Documents/MyVault",
  "settings.heartbeatPlaceholder": "可选心跳通配符（如 .obsidian/workspace.json）",
  "settings.licenseSection": "离线 Ed25519 许可证",
  "settings.licenseActive": "已激活",
  "settings.licenseFree": "免费版",
  "settings.licenseTier": "等级：{tier}",
  "settings.licenseHolder": "授权对象：{holder}",
  "settings.licenseMaxRoots": "监控目录上限：{limit}",
  "settings.licenseUnlimited": "无限制",
  "settings.licenseReadFree": "即使没有许可证，快照读取、批量恢复与健康检查也永久免费可用。",
  "settings.licenseKeyPlaceholder": "粘贴离线密钥：SSV1.<payload>.<signature>",
  "settings.licenseActivateBtn": "激活密钥",
  "settings.licenseActivatedToast": "离线许可证已激活",
  "settings.licenseHint": "通过内置 Ed25519 公钥纯本地验证——永不联网回传。",
  "settings.language": "界面语言",
  "settings.rerunOnboarding": "重新打开设置向导",

  // Onboarding wizard
  "onboarding.title": "欢迎使用 SyncSafeVault",
  "onboarding.subtitle": "无需账号 · 无需登录 · 零云端遥测",
  "onboarding.stepIndicator": "第 {step} 步，共 3 步",
  "onboarding.step1.title": "选择开始模式",
  "onboarding.step1.desc": "两种模式均纯本地运行。你可随时切换或激活离线许可证。",
  "onboarding.mode.free.title": "免费恢复与健康检查",
  "onboarding.mode.free.badge": "永久免费",
  "onboarding.mode.free.desc": "扫描废纸篓与快照、演练并批量恢复、执行健康诊断，并可监控 1 个目录。",
  "onboarding.mode.vault.title": "完整保险库防护",
  "onboarding.mode.vault.badge": "主动防护",
  "onboarding.mode.vault.desc": "持续本地 FastCDC 快照、静默断连告警（离线自动抑制）、突发事件自动固定快照及冲突隔离。",
  "onboarding.step2.title": "选择文件夹与预设配置",
  "onboarding.step2.desc": "选择需要防护静默断连、误删或云端覆盖的同步目录。",
  "onboarding.step2.quickAdd": "快捷预设",
  "onboarding.step2.customLabel": "文件夹路径",
  "onboarding.step2.profileLabel": "配置预设",
  "onboarding.step2.heartbeatLabel": "心跳文件通配符（可选）",
  "onboarding.step2.addedList": "待监控文件夹（{n}）",
  "onboarding.step2.emptyHint": "你也可以先跳过添加文件夹，立即使用批量恢复与健康检查。",
  "onboarding.step3.title": "配额与零云端隐私承诺",
  "onboarding.step3.desc": "本地保险库严格受配额约束，绝不离开你的设备。",
  "onboarding.step3.quotaTitle": "自动硬配额",
  "onboarding.step3.quotaDesc": "默认上限：min(可用磁盘的 10%, 20 GiB)，并保留 1 GiB 紧急磁盘下限。固定快照永不自动清理。",
  "onboarding.step3.storeLabel": "本地存储路径",
  "onboarding.step3.promise1": "零云端上传——所有分块仅保存在你的本地存储目录。",
  "onboarding.step3.promise2": "零账号、零登录、零跟踪遥测——仅支持纯离线 Ed25519 许可证。",
  "onboarding.step3.promise3": "即使未激活许可证，读取和恢复已有快照也永久免费。",
  "onboarding.skip": "暂时跳过",
  "onboarding.finish": "完成设置",
  "onboarding.finishedToast": "设置已完成——SyncSafeVault 已就绪",
};

const catalogs: Record<Locale, Record<MessageKey, string>> = {
  en,
  "zh-CN": zhCN,
};

export function normalizeLocale(raw?: string | null): Locale {
  if (!raw) return "en";
  return raw.toLowerCase().startsWith("zh") ? "zh-CN" : "en";
}

export function t(
  locale: Locale,
  key: MessageKey,
  params?: Record<string, string | number>,
): string {
  const dict = catalogs[locale] ?? en;
  let text = dict[key] ?? en[key] ?? key;
  if (params) {
    for (const [k, v] of Object.entries(params)) {
      text = text.split(`{${k}}`).join(String(v));
    }
  }
  return text;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  const decimals = idx === 0 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(decimals)} ${units[idx]}`;
}

export function formatRelativeAge(
  locale: Locale,
  timestamp: string | number | null | undefined,
): string {
  if (timestamp === null || timestamp === undefined || timestamp === "") {
    return t(locale, "common.never");
  }
  const ms =
    typeof timestamp === "number"
      ? timestamp > 1e15
        ? timestamp / 1e6
        : timestamp > 1e12
          ? timestamp
          : timestamp * 1000
      : Date.parse(timestamp);
  if (!Number.isFinite(ms)) return t(locale, "common.unknown");
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 10) return t(locale, "time.justNow");
  if (diffSec < 60) return t(locale, "time.secondsAgo", { n: diffSec });
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return t(locale, "time.minutesAgo", { n: diffMin });
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 48) return t(locale, "time.hoursAgo", { n: diffHr });
  return t(locale, "time.daysAgo", { n: Math.floor(diffHr / 24) });
}

export function formatTimestampNs(locale: Locale, ns: number): string {
  const ms = Math.floor(ns / 1e6);
  const d = new Date(ms);
  if (!Number.isFinite(d.getTime())) return "—";
  return new Intl.DateTimeFormat(locale === "zh-CN" ? "zh-CN" : "en-US", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).format(d);
}

export function formatIsoShort(locale: Locale, iso: string | number | null | undefined): string {
  if (iso === null || iso === undefined || iso === "") return t(locale, "common.unknown");
  const ms =
    typeof iso === "number"
      ? iso > 1e15
        ? iso / 1e6
        : iso > 1e12
          ? iso
          : iso * 1000
      : Date.parse(iso);
  const d = new Date(ms);
  if (!Number.isFinite(d.getTime())) return String(iso);
  return new Intl.DateTimeFormat(locale === "zh-CN" ? "zh-CN" : "en-US", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(d);
}

export function basename(path: string): string {
  const cleaned = path.replace(/[\\/]+$/, "");
  const parts = cleaned.split(/[\\/]/);
  return parts[parts.length - 1] || cleaned;
}
