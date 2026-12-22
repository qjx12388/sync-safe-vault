#!/usr/bin/env python3
"""Independent minimal SSVC v1 / SSVE v1 format verifier following FORMAT_SPEC.md.

Proves long-term format independence without requiring the `ssv` binary.

Optional runtime dependencies (standard open-source libraries):
  pip install blake3 cryptography zstandard

Usage:
  python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1
  python3 scripts/verify_ssve_standalone.py --replica /path/to/replica --key-file ./replica.key
"""

from __future__ import annotations

import argparse
import json
import struct
import sys
from pathlib import Path

SSVC_MAGIC = b"SSVC"
SSVC_VERSION = 1
SSVC_HEADER_LEN = 10
CODEC_RAW = 0
CODEC_ZSTD = 1

SSVE_MAGIC = b"SSVE"
SSVE_VERSION = 1
SSVE_NONCE_LEN = 24
SSVE_HEADER_LEN = 29

KDF_CONTEXT = "sync-safe-vault/v0.2/replica-kdf-v1"
KDF_ROUNDS = 20_000
SUBKEY_CHUNK = b"ssv/v2/chunk-aead"
SUBKEY_MANIFEST = b"ssv/v2/manifest-aead"
SUBKEY_ID = b"ssv/v2/remote-id"
MANIFEST_AAD_DOMAIN = b"ssv-replica-manifest-v1"


def require_deps():
    try:
        import blake3  # type: ignore
    except ImportError:
        sys.exit("ERROR: missing dependency 'blake3' (pip install blake3)")
    try:
        from cryptography.hazmat.primitives.ciphers.aead import XChaCha20Poly1305  # type: ignore
    except ImportError:
        sys.exit(
            "ERROR: missing dependency 'cryptography' with XChaCha20Poly1305 "
            "(pip install cryptography)"
        )
    try:
        import zstandard  # type: ignore
    except ImportError:
        zstandard = None
    return blake3, XChaCha20Poly1305, zstandard


def derive_master_key(blake3_mod, passphrase: str, salt: bytes) -> bytes:
    if len(salt) != 32:
        raise ValueError(f"replica.salt must be 32 bytes, got {len(salt)}")
    base_key = blake3_mod.blake3(
        passphrase.encode("utf-8"), derive_key_context=KDF_CONTEXT
    ).digest()
    state = blake3_mod.blake3(salt, key=base_key).digest()
    for r in range(KDF_ROUNDS):
        inp = state + salt + struct.pack("<Q", r)
        state = blake3_mod.blake3(inp, key=base_key).digest()
    return state


def derive_subkeys(blake3_mod, master_key: bytes) -> dict[str, bytes]:
    return {
        "chunk_key": blake3_mod.blake3(SUBKEY_CHUNK, key=master_key).digest(),
        "manifest_key": blake3_mod.blake3(SUBKEY_MANIFEST, key=master_key).digest(),
        "id_key": blake3_mod.blake3(SUBKEY_ID, key=master_key).digest(),
    }


def decrypt_ssve(aead_cls, key: bytes, aad: bytes, envelope: bytes) -> bytes:
    if len(envelope) < SSVE_HEADER_LEN + 16:
        raise ValueError("SSVE envelope truncated")
    if envelope[:4] != SSVE_MAGIC:
        raise ValueError(f"bad SSVE magic: {envelope[:4]!r}")
    if envelope[4] != SSVE_VERSION:
        raise ValueError(f"unsupported SSVE version: {envelope[4]}")
    nonce = envelope[5:SSVE_HEADER_LEN]
    ct = envelope[SSVE_HEADER_LEN:]
    cipher = aead_cls(key)
    return cipher.decrypt(nonce, ct, aad)


def decode_ssvc(blake3_mod, zstd_mod, encoded: bytes, expected_hash: bytes | None = None) -> tuple[int, bytes]:
    if len(encoded) < SSVC_HEADER_LEN:
        raise ValueError("truncated SSVC header")
    if encoded[:4] != SSVC_MAGIC:
        raise ValueError(f"bad SSVC magic: {encoded[:4]!r}")
    if encoded[4] != SSVC_VERSION:
        raise ValueError(f"unsupported SSVC version: {encoded[4]}")
    codec = encoded[5]
    (raw_len,) = struct.unpack("<I", encoded[6:10])
    payload = encoded[SSVC_HEADER_LEN:]
    if codec == CODEC_RAW:
        raw = payload
    elif codec == CODEC_ZSTD:
        if zstd_mod is None:
            raise RuntimeError("zstandard package required to decode codec=1 (pip install zstandard)")
        dctx = zstd_mod.ZstdDecompressor()
        raw = dctx.decompress(payload, max_output_size=max(raw_len, 1024 * 1024))
    else:
        raise ValueError(f"unknown SSVC codec: {codec}")
    if len(raw) != raw_len:
        raise ValueError(f"SSVC raw_len mismatch: header={raw_len}, decoded={len(raw)}")
    actual = blake3_mod.blake3(raw).digest()
    if expected_hash is not None and actual != expected_hash:
        raise ValueError(
            f"SSVC BLAKE3 mismatch: expected={expected_hash.hex()}, actual={actual.hex()}"
        )
    return codec, raw


def verify_fixtures(fixtures_dir: Path) -> None:
    blake3_mod, aead_cls, zstd_mod = require_deps()
    vectors = json.loads((fixtures_dir / "vectors.json").read_text("utf-8"))
    salt = (fixtures_dir / "replica.salt").read_bytes()
    assert salt.hex() == vectors["salt_hex"], "salt mismatch"

    master_from_pw = derive_master_key(blake3_mod, vectors["passphrase"], salt)
    master_from_file = bytes.fromhex((fixtures_dir / "replica_test.key").read_text("utf-8").strip())
    assert master_from_pw == master_from_file, "master key mismatch"
    assert master_from_pw.hex() == vectors["master_key_hex"], "vectors master_key_hex mismatch"

    keys = derive_subkeys(blake3_mod, master_from_pw)
    assert keys["chunk_key"].hex() == vectors["chunk_key_hex"]
    assert keys["manifest_key"].hex() == vectors["manifest_key_hex"]
    assert keys["id_key"].hex() == vectors["id_key_hex"]

    raw_env = (fixtures_dir / "ssvc_raw.chunk").read_bytes()
    raw_codec, raw_plain = decode_ssvc(
        blake3_mod, zstd_mod, raw_env, bytes.fromhex(vectors["ssvc_raw"]["blake3_hex"])
    )
    assert raw_codec == CODEC_RAW and len(raw_plain) == vectors["ssvc_raw"]["raw_len"]

    zstd_env = (fixtures_dir / "ssvc_zstd.chunk").read_bytes()
    zstd_hash = bytes.fromhex(vectors["ssvc_zstd"]["blake3_hex"])
    zstd_codec, zstd_plain = decode_ssvc(blake3_mod, zstd_mod, zstd_env, zstd_hash)
    assert zstd_codec == CODEC_ZSTD and len(zstd_plain) == vectors["ssvc_zstd"]["raw_len"]

    chunk_ssve = (fixtures_dir / "ssve_chunk.ssve").read_bytes()
    dec_ssvc = decrypt_ssve(aead_cls, keys["chunk_key"], zstd_hash, chunk_ssve)
    assert dec_ssvc == zstd_env, "decrypted ssve_chunk.ssve does not match ssvc_zstd.chunk"

    m_aad = blake3_mod.blake3(MANIFEST_AAD_DOMAIN).digest()
    m_ssve = (fixtures_dir / "ssve_manifest.ssve").read_bytes()
    m_plain = decrypt_ssve(aead_cls, keys["manifest_key"], m_aad, m_ssve)
    manifest = json.loads(m_plain.decode("utf-8"))
    assert manifest["version"] == 1
    assert len(manifest["chunks"]) >= 1

    print(
        f"OK: verified golden_v1 fixtures in {fixtures_dir} "
        f"(raw={len(raw_plain)}B, zstd={len(zstd_plain)}B, manifest_chunks={len(manifest['chunks'])})"
    )


def verify_replica(replica_dir: Path, key_file: Path) -> None:
    blake3_mod, aead_cls, zstd_mod = require_deps()
    master_key = bytes.fromhex(key_file.read_text("utf-8").strip())
    keys = derive_subkeys(blake3_mod, master_key)
    m_aad = blake3_mod.blake3(MANIFEST_AAD_DOMAIN).digest()
    m_ssve = (replica_dir / "manifests" / "latest.ssve").read_bytes()
    manifest = json.loads(decrypt_ssve(aead_cls, keys["manifest_key"], m_aad, m_ssve).decode("utf-8"))

    checked = 0
    for ch in manifest["chunks"]:
        h = bytes.fromhex(ch["hash_hex"])
        expected_rid = blake3_mod.blake3(h, key=keys["id_key"]).hexdigest()
        rid = ch["remote_id"]
        assert rid == expected_rid, f"remote_id mismatch for {ch['hash_hex']}"
        obj_path = replica_dir / "chunks" / rid[:2] / rid[2:4] / f"{rid}.ssve"
        env = obj_path.read_bytes()
        ssvc = decrypt_ssve(aead_cls, keys["chunk_key"], h, env)
        decode_ssvc(blake3_mod, zstd_mod, ssvc, h)
        checked += 1

    print(
        f"OK: independently verified replica {replica_dir} "
        f"(snapshots={len(manifest['snapshots'])}, chunks={checked})"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Independent SSVC v1 / SSVE v1 verifier")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--fixtures", type=Path, help="Path to golden_v1 fixtures directory")
    group.add_argument("--replica", type=Path, help="Path to SSVE v1 replica directory")
    parser.add_argument("--key-file", type=Path, help="Path to hex-encoded replica.key (for --replica)")
    args = parser.parse_args()

    if args.fixtures:
        verify_fixtures(args.fixtures)
    else:
        if not args.key_file:
            parser.error("--key-file is required with --replica")
        verify_replica(args.replica, args.key_file)


if __name__ == "__main__":
    main()
