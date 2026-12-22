# Support Policy (`sync-safe-vault` v1.0.0)

## Permanent Offline & Recovery Guarantees

- **Zero accounts, zero telemetry, zero phone-home.** SyncSafeVault operates 100% locally unless you explicitly install an opt-in `--features s3-replica` build and configure your own cloud bucket/WebDAV server.
- **Permanent free read & restore:** Snapshot reading, bulk Trash/Recycle Bin restore, `ssv doctor`, and `ssv recover-standalone` stay unlocked permanently even without a license key.
- **Open frozen format:** `FORMAT_SPEC.md` and `scripts/verify_ssve_standalone.py` remain permanently MIT OR Apache-2.0 licensed so your archives stay recoverable for decades independent of any desktop app or vendor.

## Self-Service Diagnostics (Privacy-Safe)

Before filing a bug report, generate a redacted JSON bundle (file contents are **never** included; filesystem paths are omitted unless `--include-paths` is passed):

```bash
ssv doctor
ssv export-diagnostics --out ./ssv-diagnostics.json
```

## `$29` Personal Lifetime License Policy

- One-time purchase; verified offline via `SSV1.<payload>.<signature>` (Ed25519 epoch `2`).
- Valid for all `1.x` desktop releases on your personal machines with zero subscription or activation server.
- If you lose your license key, restore/read access to your data is **never** locked out.

## Disaster Recovery

See [`docs/DISASTER_RECOVERY.md`](docs/DISASTER_RECOVERY.md) for step-by-step standalone recovery using only `ssv` + `replica.key` (or passphrase + `replica.salt`).

## Filing Issues

Open bugs or feature requests at `https://github.com/qjx12388/sync-safe-vault/issues`, attaching:
- OS & architecture (`macos-arm64`, `macos-x86_64`, `windows-x64`, `linux-x64`)
- `ssv --version`
- Redacted `ssv-diagnostics.json` (no sensitive paths or contents)
- Reproduction steps
