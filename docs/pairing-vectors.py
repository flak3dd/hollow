#!/usr/bin/env python3
"""Fixed test values for pairing, scopes and mailbox sequence numbers (spec §3, §6).

Run with `python3 docs/pairing-vectors.py` (standard library only). It prints
docs/pairing-vectors.json. Each case mirrors the iPhone code exactly:

- derived node ids: `Machine.derivedId(url:cert:)` in ios-hollow/Hollow/Machines.swift
- scope lists:      `Capability.parseList(_:)`        in ios-hollow/Hollow/Machines.swift
- phone seq:        `MailboxRelay.nextSeq`              in ios-hollow/Hollow/Mailbox.swift
- worker cursor:    spec §2.4 / §2.8 (the server side)
"""
import hashlib, json
from urllib.parse import urlsplit

CAPABILITIES = [
    "observe", "session_act", "run_tasks", "run_playbooks", "run_batches",
    "manage_profiles", "delete_profiles", "manage_proxies", "manage_cookies",
    "manage_vault", "fingerprint", "appearance",
]


def normalize(raw: str) -> str:
    """WorkspaceStore.normalize: trim, default to http://, drop trailing slashes."""
    s = raw.strip()
    if not s.lower().startswith(("http://", "https://")):
        s = "http://" + s
    while s.endswith("/"):
        s = s[:-1]
    return s


def derived_id(raw_url: str, cert):
    u = urlsplit(normalize(raw_url))
    port = str(u.port) if u.port else ("443" if u.scheme == "https" else "80")
    seed = f"{(u.hostname or '').lower()}:{port}|{(cert or '').lower()}"
    return "n-" + hashlib.sha256(seed.encode()).digest()[:6].hex(), seed


def parse_scopes(raw: str):
    out = set()
    for part in raw.replace(",", " ").replace("+", " ").split():
        s = part.lower().replace("-", "_")
        if s in ("all", "*"):
            return list(CAPABILITIES)
        if s in CAPABILITIES:
            out.add(s)
            continue
        for c in CAPABILITIES:
            if c.replace("_", "") == s:
                out.add(c)
                break
    return [c for c in CAPABILITIES if c in out]


def phone_next_seq(saved: int, acked: int) -> int:
    return max(saved, acked) + 1


def worker_start_cursor(local, receipts_acked):
    """§2.8: a machine that lost its cursor resumes from its own receipts."""
    return max(local or 0, receipts_acked or 0)


derived = []
for url, cert in [
    ("http://192.168.1.20:8787", None),
    ("192.168.1.20:8787/", None),
    ("https://mac-studio.tailnet.ts.net", None),
    ("https://Mac-Studio.tailnet.ts.net:443", None),
    ("https://abc-def.trycloudflare.com", "AB12CD34EF56"),
    ("http://nas.local", None),
]:
    nid, seed = derived_id(url, cert)
    derived.append({"url": url, "cert_sha256": cert, "seed": seed, "node_id": nid})

scopes = [{"raw": raw, "capabilities": parse_scopes(raw)} for raw in [
    "observe,session_act,run_tasks",
    "run-tasks runTasks",
    "observe+manage_vault+bogus",
    "sessionAct, FINGERPRINT",
    "all",
    "*",
    "nothing_known",
]]

phone_seq = [
    {"case": "first message", "saved": 0, "acked": 0, "next": phone_next_seq(0, 0)},
    {"case": "after three PUTs", "saved": 3, "acked": 1, "next": phone_next_seq(3, 1)},
    {"case": "phone reinstalled, machine had read 7", "saved": 0, "acked": 7, "next": phone_next_seq(0, 7)},
    {"case": "PUT 4 failed, retry reuses 4", "saved": 3, "acked": 3, "next": phone_next_seq(3, 3)},
    {"case": "machine behind the phone", "saved": 5, "acked": 2, "next": phone_next_seq(5, 2)},
]

worker = [
    {"case": "normal start", "local_cursor": 4, "receipts_acked": 4, "start": worker_start_cursor(4, 4), "reads": "seq 5"},
    {"case": "machine reinstalled", "local_cursor": None, "receipts_acked": 9, "start": worker_start_cursor(None, 9), "reads": "seq 10"},
    {"case": "no receipts yet", "local_cursor": None, "receipts_acked": None, "start": worker_start_cursor(None, None), "reads": "seq 1"},
    {"case": "receipts write lost after a crash", "local_cursor": 6, "receipts_acked": 5, "start": worker_start_cursor(6, 5), "reads": "seq 7; rewrite receipts with acked_seq 6 first"},
]

print(json.dumps({
    "derived_node_ids": derived,
    "scope_lists": scopes,
    "phone_next_seq": phone_seq,
    "worker_start_cursor": worker,
}, indent=2))
