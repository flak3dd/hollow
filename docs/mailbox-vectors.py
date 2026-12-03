#!/usr/bin/env python3
"""Fixed test values for the Hollow mailbox (spec §M).

Run with `python3 docs/mailbox-vectors.py` (needs `pip install pynacl`).
It checks a plain-Python HChaCha20 against the draft-irtf-cfrg-xchacha value,
checks that HChaCha20 + IETF ChaCha20-Poly1305 equals libsodium's
XChaCha20-Poly1305, then prints the envelope samples that the iPhone code
(`MailboxCrypto.selfTest()` in ios-hollow/Hollow/Mailbox.swift) and the
server's mailbox worker must both reproduce.
"""
import hashlib, hmac, json, struct
import nacl.bindings as b


def rotl(v, c):
    return ((v << c) & 0xFFFFFFFF) | (v >> (32 - c))


def qr(s, a, bb, c, d):
    s[a] = (s[a] + s[bb]) & 0xFFFFFFFF; s[d] = rotl(s[d] ^ s[a], 16)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF; s[bb] = rotl(s[bb] ^ s[c], 12)
    s[a] = (s[a] + s[bb]) & 0xFFFFFFFF; s[d] = rotl(s[d] ^ s[a], 8)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF; s[bb] = rotl(s[bb] ^ s[c], 7)


def hchacha20(key: bytes, nonce16: bytes) -> bytes:
    s = [0x61707865, 0x3320646E, 0x79622D32, 0x6B206574]
    s += list(struct.unpack("<8I", key)) + list(struct.unpack("<4I", nonce16))
    for _ in range(10):
        qr(s, 0, 4, 8, 12); qr(s, 1, 5, 9, 13); qr(s, 2, 6, 10, 14); qr(s, 3, 7, 11, 15)
        qr(s, 0, 5, 10, 15); qr(s, 1, 6, 11, 12); qr(s, 2, 7, 8, 13); qr(s, 3, 4, 9, 14)
    return struct.pack("<8I", *(s[0:4] + s[12:16]))


def hkdf1(salt: bytes, ikm: bytes, info: bytes) -> bytes:
    prk = hmac.new(salt, ikm, hashlib.sha256).digest()
    return hmac.new(prk, info + b"\x01", hashlib.sha256).digest()


# 1. HChaCha20 (draft-irtf-cfrg-xchacha-03 §2.2.1)
k = bytes(range(32))
n = bytes.fromhex("000000090000004a0000000031415927")
assert hchacha20(k, n).hex() == "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc"

# 2. XChaCha20-Poly1305 (draft §A.3.1) and the HChaCha construction agree with libsodium
pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it."
aad = bytes.fromhex("50515253c0c1c2c3c4c5c6c7")
key = bytes(range(0x80, 0xA0))
iv = bytes(range(0x40, 0x58))
lib = b.crypto_aead_xchacha20poly1305_ietf_encrypt(pt, aad, iv, key)
ours = b.crypto_aead_chacha20poly1305_ietf_encrypt(pt, aad, b"\0\0\0\0" + iv[16:], hchacha20(key, iv[:16]))
assert lib == ours
assert lib[-16:].hex() == "c0875924c1c7987947deafd8780acf49"

# 3. Mailbox key derivation and sample envelopes
master = bytes.fromhex("11" * 32)
mailbox_key = hkdf1(b"hollow-zk-subkey-v1", master, b"mailbox-xchacha20poly1305-v1")
tenant, node, device, seq = "t_demo", "node_mini", "ph_7f3a", 1
msg_aad = f"hollow-mailbox-v1|{tenant}|{node}|{device}|{seq}"
msg_nonce = bytes(range(24))
msg_plain = json.dumps({
    "v": 1, "action_id": "6F1D2C3B-0A4E-4F5A-9B8C-7D6E5F4A3B2C",
    "idempotency_key": "6F1D2C3B-0A4E-4F5A-9B8C-7D6E5F4A3B2C",
    "kind": "launch", "method": "POST", "path": "/profiles/p_1/launch", "body": None,
    "created_at": "2026-12-03T07:00:00Z", "device": device, "seq": seq,
}, separators=(",", ":"))
msg_ct = b.crypto_aead_xchacha20poly1305_ietf_encrypt(msg_plain.encode(), msg_aad.encode(), msg_nonce, mailbox_key)

rc_aad = f"hollow-mailbox-v1|{tenant}|phone|{device}|{node}|receipts"
rc_nonce = bytes(range(100, 124))
rc_plain = json.dumps({
    "v": 1, "node_id": node, "acked_seq": 1, "updated_at": "2026-12-03T07:05:00Z",
    "receipts": [{"action_id": "6F1D2C3B-0A4E-4F5A-9B8C-7D6E5F4A3B2C", "seq": 1, "status": "done",
                  "http_status": 200, "message": None, "at": "2026-12-03T07:05:00Z"}],
}, separators=(",", ":"))
rc_ct = b.crypto_aead_xchacha20poly1305_ietf_encrypt(rc_plain.encode(), rc_aad.encode(), rc_nonce, mailbox_key)

print(json.dumps({
    "master_key_hex": master.hex(),
    "mailbox_key_hex": mailbox_key.hex(),
    "message": {"aad": msg_aad, "nonce_hex": msg_nonce.hex(), "plaintext": msg_plain,
                "ciphertext": "v1:" + (msg_nonce + msg_ct).hex()},
    "receipts": {"aad": rc_aad, "nonce_hex": rc_nonce.hex(), "plaintext": rc_plain,
                 "ciphertext": "v1:" + (rc_nonce + rc_ct).hex()},
}, indent=2))
