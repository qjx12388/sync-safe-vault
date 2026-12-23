# Distribution & Store Publishing Checklist (`sync-safe-vault`)

## 1. Homebrew Tap (`qjx12388/homebrew-tap`)

Canonical cask and Linux CLI formula live in [`https://github.com/qjx12388/homebrew-tap`](https://github.com/qjx12388/homebrew-tap):

- **macOS Desktop App + `ssv` CLI:** `brew install --cask qjx12388/tap/sync-safe-vault` (`Casks/sync-safe-vault.rb`)
- **Linux x86_64 CLI (`ssv` + `ssvd`):** `brew install qjx12388/tap/ssv` (`Formula/ssv.rb`)

On each new release `vX.Y.Z`:
1. Download `SHA256SUMS.txt` from the GitHub Release.
2. Update `version` and `sha256` digests in `packaging/homebrew/sync-safe-vault.rb` and in `qjx12388/homebrew-tap`.
3. Verify locally with `ruby -c` and `brew info --cask qjx12388/tap/sync-safe-vault`.

## 2. Winget (`packaging/winget/`)

1. Update `PackageVersion`, `InstallerUrl`, and `InstallerSha256` across:
   - `packaging/winget/SyncSafeVault.SyncSafeVault.yaml`
   - `packaging/winget/SyncSafeVault.SyncSafeVault.installer.yaml`
   - `packaging/winget/SyncSafeVault.SyncSafeVault.locale.en-US.yaml`
2. Validate with `winget validate --manifest packaging/winget` on Windows.
3. Submit PR to `microsoft/winget-pkgs` under `manifests/s/SyncSafeVault/SyncSafeVault/<version>/`.

## 3. Obsidian Community Plugins (`plugins/obsidian-sync-safe/`)

Plugin manifest (`plugins/obsidian-sync-safe/manifest.json`):
- `id`: `"obsidian-sync-safe"`
- `name`: `"SyncSafeVault Companion"`
- `version`: `"1.0.0"` (`minAppVersion`: `"1.4.0"`, `isDesktopOnly`: `true`)
- Required GitHub Release assets on the plugin repo tag: `manifest.json`, `main.js` (and `styles.css` if present).

Submission snippet for `obsidianmd/obsidian-releases` `community-plugins.json`:
```json
{
  "id": "obsidian-sync-safe",
  "name": "SyncSafeVault Companion",
  "author": "SyncSafeVault",
  "description": "Writes .obsidian/ssv-heartbeat.json every 30s, displays unresolved .ssv-conflicts/ count, and deep-links sync-safe-vault://conflicts/<conflict_id> into SyncSafeVault.",
  "repo": "qjx12388/sync-safe-vault"
}
```
Note: Obsidian reviews expect the plugin's `manifest.json`, `main.js`, and optional `styles.css` attached as assets on the matching tag release (or hosted in a dedicated plugin repo if separating version tags from the desktop app).

## 4. macOS & Windows Code Signing Secrets

| Platform | Secret(s) | Effect When Absent |
| :--- | :--- | :--- |
| macOS `.dmg` | `APPLE_DEVELOPER_ID`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | Ad-hoc signed; users may need right-click → Open |
| Windows `.exe` / `.msi` | EV/OV Authenticode certificate + signing step | SmartScreen prompt for unsigned installers |
