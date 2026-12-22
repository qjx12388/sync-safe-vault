# SyncSafeVault Obsidian Companion Plugin (`obsidian-sync-safe`)

Zero-dependency, offline-only desktop companion plugin for Obsidian.

## What It Does
- Writes `.obsidian/ssv-heartbeat.json` on load and every **30 seconds** with vault name, timestamp, active file path, and open conflict count so `ssvd` can accurately detect silent sync disconnects.
- Counts unresolved quarantined conflicts inside `.ssv-conflicts/` and surfaces the count in Obsidian's bottom status bar (`SSV: OK` or `SSV: <n> conflict(s)`).
- Adds two manual commands:
  - `Write SyncSafeVault heartbeat now`
  - `Check SyncSafeVault conflicts`
- Makes **zero** outbound network requests and requires **no** build step or npm dependencies.

## Install
1. Copy this folder (`obsidian-sync-safe/`) into `<your-vault>/.obsidian/plugins/obsidian-sync-safe/`.
2. In Obsidian, open **Settings → Community plugins**, reload plugins, and enable **SyncSafeVault Companion**.
3. Pair with `ssv`:
   ```bash
   ssv recipe apply obsidian --path "/path/to/your/vault"
   ```
   The `obsidian` recipe automatically watches `.obsidian/ssv-heartbeat.json` and ignores transient workspace/cache churn.
