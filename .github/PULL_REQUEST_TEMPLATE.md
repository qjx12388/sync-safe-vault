## Summary
<!-- Briefly describe what changed and why. -->

## Verification
- [ ] `cargo test --workspace` passes (0 ignored)
- [ ] `cargo tree -p sync-safe-core -e normal` contains zero HTTP/TLS crates
- [ ] `npm run check-i18n && npm run build` pass in `apps/tray-ui` (if desktop UI changed)
- [ ] `node --check plugins/obsidian-sync-safe/main.js` passes (if plugin changed)

## Security & Format Checklist
- [ ] No `SSV_CHAOS_POINT` symbols leaked into default release builds
- [ ] `FORMAT_SPEC.md` and `golden_v1` vectors remain compatible (additive-only v1.x)
- [ ] No personal files, keys, `.ssvlic` tokens, or credentials committed
