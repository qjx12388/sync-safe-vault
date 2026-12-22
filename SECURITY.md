# Security Policy (`sync-safe-vault`)

## Security Architecture & Guarantees

- **Zero-network default builds:** Default `sync-safe-core`, `ssvd`, `ssv`, and `SyncSafeVault` desktop binaries contain **zero** HTTP or TLS dependencies (`ureq`, `rustls`, `hyper`, `reqwest`, `native-tls`, `openssl` are excluded and enforced in CI via `cargo tree`).
- **Owner-only local IPC:** Unix domain sockets (`0600` in `0700` dir, with macOS `SUN_LEN` fallback) and Windows Named Pipes with owner-SID DACL.
- **No fault-injection hooks in production:** `chaos-test` is strictly excluded from default and release builds; CI enforces `0` occurrences of `SSV_CHAOS_POINT` in `ssv` and `ssvd` release binaries.
- **Client-side encrypted replicas (`SSVE` v1):** `XChaCha20-Poly1305` AEAD with random 24-byte `OsRng` nonces, `20_000`-round iterated BLAKE3 KDF, domain-separated subkeys, opaque keyed remote IDs, and BLAKE3 chunk-hash AAD. See [`FORMAT_SPEC.md`](FORMAT_SPEC.md).
- **Credential hygiene:** Remote backend secrets (`s3-replica`) live exclusively in the OS keyring / `0600` fallback file — never in `manifest.sqlite`, `config.toml`, logs, or diagnostics.
- **Offline Ed25519 licensing (`SSV1`):** Verified locally with epoch `2` embedded public key. Epoch `1` (RFC 8032 test vector #1) is permanently rejected.

## Supported Versions

| Version | Security Updates |
| --- | --- |
| `1.x` | Supported (active GA line) |
| `< 1.0` | Upgrade to `1.0.0` (backward-compatible formats & `manifest.sqlite` v1→v2 additive migration) |

## Reporting a Vulnerability

Please report suspected security, cryptography, or silent data-corruption bugs privately via GitHub Security Advisories on `https://github.com/qjx12388/sync-safe-vault/security/advisories/new` (do **not** open public issues with exploit payloads or private vault contents).

**Hard Durability Stop-Ship Policy:** Any confirmed silent corruption or data-loss defect in `SSVC` v1, `SSVE` v1, chunk storage, GC, or restore halts releases immediately until a root-cause fix and regression test ship.
