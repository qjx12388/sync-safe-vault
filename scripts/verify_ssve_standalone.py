#!/usr/bin/env python3
"""Independent minimal SSVC v1 / SSVE v1 format verifier following FORMAT_SPEC.md.

Proves long-term format independence without requiring the `ssv` binary.

Uses `blake3` / `cryptography` / `zstandard` when installed; automatically falls
back to self-contained pure-Python stdlib implementations of BLAKE3,
XChaCha20-Poly1305 (RFC 8439 + HChaCha20), and Python 3.14 `compression.zstd`
(or `zstd -d` CLI) when optional pip packages are unavailable.

Usage:
  python3 scripts/verify_ssve_standalone.py --fixtures crates/sync-safe-core/tests/fixtures/golden_v1
  python3 scripts/verify_ssve_standalone.py --replica /path/to/replica --key-file ./replica.key
"""

from __future__ import annotations

import argparse
import hmac
import json
import shutil
import struct
import subprocess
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

# --- Pure-Python stdlib BLAKE3 fallback (reference spec) ---
_M32 = 0xFFFFFFFF
_B3_IV = (
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A,
    0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
)
_B3_MSG_PERM = (2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8)
_B3_CHUNK_START = 1
_B3_CHUNK_END = 2
_B3_PARENT = 4
_B3_ROOT = 8
_B3_KEYED_HASH = 16
_B3_DERIVE_KEY_CONTEXT = 32
_B3_DERIVE_KEY_MATERIAL = 64


def _rotr32(x: int, n: int) -> int:
    return ((x >> n) | (x << (32 - n))) & _M32


def _rotl32(x: int, n: int) -> int:
    return ((x << n) | (x >> (32 - n))) & _M32


def _b3_g(st: list[int], a: int, b: int, c: int, d: int, mx: int, my: int) -> None:
    st[a] = (st[a] + st[b] + mx) & _M32
    st[d] = _rotr32(st[d] ^ st[a], 16)
    st[c] = (st[c] + st[d]) & _M32
    st[b] = _rotr32(st[b] ^ st[c], 12)
    st[a] = (st[a] + st[b] + my) & _M32
    st[d] = _rotr32(st[d] ^ st[a], 8)
    st[c] = (st[c] + st[d]) & _M32
    st[b] = _rotr32(st[b] ^ st[c], 7)


def _b3_compress(cv: list[int], block: bytes, counter: int, block_len: int, flags: int) -> list[int]:
    m = list(struct.unpack("<16I", block.ljust(64, b"\x00")))
    st = [
        cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7],
        _B3_IV[0], _B3_IV[1], _B3_IV[2], _B3_IV[3],
        counter & _M32, (counter >> 32) & _M32, block_len, flags,
    ]
    for r in range(7):
        _b3_g(st, 0, 4, 8, 12, m[0], m[1])
        _b3_g(st, 1, 5, 9, 13, m[2], m[3])
        _b3_g(st, 2, 6, 10, 14, m[4], m[5])
        _b3_g(st, 3, 7, 11, 15, m[6], m[7])
        _b3_g(st, 0, 5, 10, 15, m[8], m[9])
        _b3_g(st, 1, 6, 11, 12, m[10], m[11])
        _b3_g(st, 2, 7, 8, 13, m[12], m[13])
        _b3_g(st, 3, 4, 9, 14, m[14], m[15])
        if r < 6:
            m = [m[i] for i in _B3_MSG_PERM]
    for i in range(8):
        st[i] ^= st[i + 8]
        st[i + 8] ^= cv[i]
    return st


def _b3_hash_words(data: bytes, key_words: list[int], base_flags: int) -> bytes:
    chunk_len = 1024
    block_len = 64
    num_chunks = max(1, (len(data) + chunk_len - 1) // chunk_len)
    cv_stack: list[list[int]] = []

    def push_cv(new_cv: list[int], total_chunks: int) -> None:
        while total_chunks & 1 == 0:
            left = cv_stack.pop()
            parent_block = struct.pack("<8I8I", *left, *new_cv)
            new_cv = _b3_compress(key_words, parent_block, 0, block_len, base_flags | _B3_PARENT)[:8]
            total_chunks >>= 1
        cv_stack.append(new_cv)

    for chunk_idx in range(num_chunks):
        chunk = data[chunk_idx * chunk_len : (chunk_idx + 1) * chunk_len]
        cv = list(key_words)
        num_blocks = max(1, (len(chunk) + block_len - 1) // block_len)
        for bi in range(num_blocks):
            blk = chunk[bi * block_len : (bi + 1) * block_len]
            fl = base_flags
            if bi == 0:
                fl |= _B3_CHUNK_START
            if bi == num_blocks - 1:
                fl |= _B3_CHUNK_END
                if num_chunks == 1:
                    out = _b3_compress(cv, blk, chunk_idx, len(blk), fl | _B3_ROOT)
                    return struct.pack("<8I", *out[:8])
                cv = _b3_compress(cv, blk, chunk_idx, len(blk), fl)[:8]
            else:
                cv = _b3_compress(cv, blk, chunk_idx, len(blk), fl)[:8]
        if chunk_idx + 1 < num_chunks:
            push_cv(cv, chunk_idx + 1)
        else:
            cv_stack.append(cv)

    while len(cv_stack) > 1:
        right = cv_stack.pop()
        left = cv_stack.pop()
        parent_block = struct.pack("<8I8I", *left, *right)
        fl = base_flags | _B3_PARENT | (_B3_ROOT if not cv_stack else 0)
        out = _b3_compress(key_words, parent_block, 0, block_len, fl)
        if not cv_stack:
            return struct.pack("<8I", *out[:8])
        cv_stack.append(out[:8])
    return struct.pack("<8I", *cv_stack[0])


class _StdlibBlake3Digest:
    def __init__(self, digest_bytes: bytes) -> None:
        self._digest = digest_bytes

    def digest(self) -> bytes:
        return self._digest

    def hexdigest(self) -> str:
        return self._digest.hex()


class _StdlibBlake3Mod:
    @staticmethod
    def blake3(data: bytes, *, key: bytes | None = None, derive_key_context: str | None = None) -> _StdlibBlake3Digest:
        if derive_key_context is not None:
            ctx_hash = _b3_hash_words(derive_key_context.encode("utf-8"), list(_B3_IV), _B3_DERIVE_KEY_CONTEXT)
            ctx_words = list(struct.unpack("<8I", ctx_hash))
            return _StdlibBlake3Digest(_b3_hash_words(data, ctx_words, _B3_DERIVE_KEY_MATERIAL))
        if key is not None:
            if len(key) != 32:
                raise ValueError(f"BLAKE3 key must be 32 bytes, got {len(key)}")
            return _StdlibBlake3Digest(_b3_hash_words(data, list(struct.unpack("<8I", key)), _B3_KEYED_HASH))
        return _StdlibBlake3Digest(_b3_hash_words(data, list(_B3_IV), 0))


# --- Pure-Python stdlib XChaCha20-Poly1305 fallback (RFC 8439 + HChaCha20) ---
def _cc_qr(st: list[int], a: int, b: int, c: int, d: int) -> None:
    st[a] = (st[a] + st[b]) & _M32; st[d] = _rotl32(st[d] ^ st[a], 16)
    st[c] = (st[c] + st[d]) & _M32; st[b] = _rotl32(st[b] ^ st[c], 12)
    st[a] = (st[a] + st[b]) & _M32; st[d] = _rotl32(st[d] ^ st[a], 8)
    st[c] = (st[c] + st[d]) & _M32; st[b] = _rotl32(st[b] ^ st[c], 7)


def _cc_rounds(st: list[int]) -> None:
    for _ in range(10):
        _cc_qr(st, 0, 4, 8, 12); _cc_qr(st, 1, 5, 9, 13)
        _cc_qr(st, 2, 6, 10, 14); _cc_qr(st, 3, 7, 11, 15)
        _cc_qr(st, 0, 5, 10, 15); _cc_qr(st, 1, 6, 11, 12)
        _cc_qr(st, 2, 7, 8, 13); _cc_qr(st, 3, 4, 9, 14)


def _hchacha20(key: bytes, nonce16: bytes) -> bytes:
    st = [0x61707865, 0x3320646E, 0x79622D32, 0x6B206574]
    st.extend(struct.unpack("<8I", key))
    st.extend(struct.unpack("<4I", nonce16))
    _cc_rounds(st)
    return struct.pack("<8I", st[0], st[1], st[2], st[3], st[12], st[13], st[14], st[15])


def _chacha20_block(key: bytes, counter: int, nonce12: bytes) -> bytes:
    init = [0x61707865, 0x3320646E, 0x79622D32, 0x6B206574]
    init.extend(struct.unpack("<8I", key))
    init.append(counter & _M32)
    init.extend(struct.unpack("<3I", nonce12))
    st = list(init)
    _cc_rounds(st)
    return struct.pack("<16I", *((st[i] + init[i]) & _M32 for i in range(16)))


def _poly1305_mac(otk: bytes, msg: bytes) -> bytes:
    r = int.from_bytes(otk[:16], "little") & 0x0FFFFFFC0FFFFFFC0FFFFFFC0FFFFFFF
    s = int.from_bytes(otk[16:32], "little")
    p = (1 << 130) - 5
    acc = 0
    for i in range(0, len(msg), 16):
        n = int.from_bytes(msg[i : i + 16] + b"\x01", "little")
        acc = ((acc + n) * r) % p
    return ((acc + s) & ((1 << 128) - 1)).to_bytes(16, "little")


def _pad16(data: bytes) -> bytes:
    rem = len(data) % 16
    return b"" if rem == 0 else b"\x00" * (16 - rem)


class _StdlibXChaCha20Poly1305:
    def __init__(self, key: bytes) -> None:
        if len(key) != 32:
            raise ValueError(f"XChaCha20-Poly1305 key must be 32 bytes, got {len(key)}")
        self._key = key

    def decrypt(self, nonce: bytes, data: bytes, aad: bytes) -> bytes:
        if len(nonce) != 24 or len(data) < 16:
            raise ValueError("invalid XChaCha20-Poly1305 nonce or ciphertext length")
        ct, tag = data[:-16], data[-16:]
        subkey = _hchacha20(self._key, nonce[:16])
        subnonce = b"\x00\x00\x00\x00" + nonce[16:24]
        otk = _chacha20_block(subkey, 0, subnonce)[:32]
        mac_input = aad + _pad16(aad) + ct + _pad16(ct) + struct.pack("<QQ", len(aad), len(ct))
        if not hmac.compare_digest(_poly1305_mac(otk, mac_input), tag):
            raise ValueError("XChaCha20-Poly1305 authentication failed")
        out = bytearray(len(ct))
        for blk_idx in range((len(ct) + 63) // 64):
            ks = _chacha20_block(subkey, blk_idx + 1, subnonce)
            start = blk_idx * 64
            end = min(len(ct), start + 64)
            for j in range(start, end):
                out[j] = ct[j] ^ ks[j - start]
        return bytes(out)


def _decompress_zstd(payload: bytes, max_len: int, zstd_mod) -> bytes:
    if zstd_mod is not None:
        return zstd_mod.ZstdDecompressor().decompress(payload, max_output_size=max(max_len, 1024 * 1024))
    try:
        from compression import zstd as std_zstd  # type: ignore  # Python 3.14+ stdlib
        return std_zstd.decompress(payload)
    except ImportError:
        pass
    zstd_bin = shutil.which("zstd")
    if zstd_bin:
        proc = subprocess.run([zstd_bin, "-d", "-c"], input=payload, capture_output=True, check=True)
        return proc.stdout
    raise RuntimeError("zstd decoder unavailable (install 'zstandard', Python 3.14+, or 'zstd' CLI)")


def require_deps():
    try:
        import blake3  # type: ignore
    except ImportError:
        blake3 = _StdlibBlake3Mod
    try:
        from cryptography.hazmat.primitives.ciphers.aead import XChaCha20Poly1305  # type: ignore
    except ImportError:
        XChaCha20Poly1305 = _StdlibXChaCha20Poly1305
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
        raw = _decompress_zstd(payload, raw_len, zstd_mod)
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
