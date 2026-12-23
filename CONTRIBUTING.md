# Contributing to `sync-safe-vault`

Thank you for helping improve `sync-safe-vault` (`ssv` / `ssvd` / `SyncSafeVault`). Contributions are dual-licensed under `MIT OR Apache-2.0` ([`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)).

## Local Development & Verification

Prerequisites: Rust stable, Node.js 22 (for `apps/tray-ui` and Obsidian plugin checks). On Linux, install `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf`.

```bash
# Rust core workspace & zero-network check
cargo test --workspace
cargo tree -p sync-safe-core -e normal   # must contain zero HTTP/TLS crates

# Opt-in cloud replica feature
cargo test --workspace --features s3-replica

# Desktop tray UI (5-language parity + build)
cd apps/tray-ui && npm ci && npm run check-i18n && npm run build

# Obsidian plugin syntax check
node --check plugins/obsidian-sync-safe/main.js
```

## Pull Request Guidelines

- Preserve the frozen on-disk format contract in [`FORMAT_SPEC.md`](FORMAT_SPEC.md) and golden vectors under `crates/sync-safe-core/tests/fixtures/golden_v1/`.
- Keep the default build **zero HTTP/TLS** (network dependencies belong strictly behind `--features s3-replica`).
- Never commit `SSV_CHAOS_POINT` fault hooks outside `--features chaos-test`.
- Never commit personal vault contents, encryption keys, `.ssvlic` tokens, or real cloud credentials.
- For security vulnerabilities, follow [`SECURITY.md`](SECURITY.md) rather than opening a public issue.
