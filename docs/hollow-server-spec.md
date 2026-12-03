# Hollow server spec for the iPhone app

Written for `hollow-api` (Rust). The iPhone app already sends and reads everything described here (§1–3). §4–5 (`hollow-node`, Docker) are new server pieces the phone only depends on through §2–3. §6 lists the shared test values.

Contents: §1 Idempotency-Key · §2 Encrypted mailbox and wake · §3 `POST /companion/pair` additions · §4 `hollow-node` · §5 Docker · §6 Test values.

## 1. `Idempotency-Key` (needed for Phase 1: offline queue)

When the iPhone can't reach the server, it saves the action in a queue and sends it again later, possibly more than once (timeouts, the app being killed mid-request, the network dropping after the server already acted). Every write request now carries a header:

```
Idempotency-Key: 6F1C2A4E-9B0D-4C55-8E1F-2D7A3B9C0E11
```

The key is a UUID created when the user taps the button. The first attempt and every replay use the same key.

### Required behaviour

1. Applies to every non-GET request that carries the header. Requests without it behave exactly as today.
2. Cache key = `(token id, key, method, path)`. The same key with a different method or path is a client bug: answer `422` with `{"error":"idempotency_key_reused"}`.
3. First request with a key: record it as *in flight*, run the handler, then store the status code and the response body.
4. Duplicate while the first is still in flight: answer `409` with `{"error":"idempotency_in_flight"}`. The app treats 409 as "retry later" for queued actions.
5. Duplicate after completion: return the stored status and body unchanged, and add `Idempotent-Replay: true`. Do not run the handler again.
6. Keep entries for at least 24 hours. The app gives up on (blocks) any queued action older than 24 hours, so a longer window is never needed.
7. Store 2xx and 4xx results. Do **not** store 5xx results: drop the entry so the next replay runs the handler again (the app retries on 5xx, 408 and 429).
8. Survive a server restart if possible (SQLite table next to the store). An in-memory map is acceptable for a first version, at the cost of a possible double-run across a restart.

### Endpoints the app replays

- `PATCH /profiles/{id}` (edit profile)
- `DELETE /profiles/{id}`: only after the user confirms it on the phone
- `POST /profiles/{id}/launch` with `{"themed":false}`
- `POST /profiles/{id}/stop`
- `POST /profiles/{id}/coherence/fix`
- `POST /profiles/{id}/cookies/purge-waf`: only after the user confirms it on the phone
- `POST /profiles/{id}/task` (start routine; never queued when it includes site credentials)
- `POST /tasks/{id}/cancel`, `/approve`, `/skip`, `/pause`
- `POST /tasks/{id}/max-steps` with `{"max_steps":n}`
- `PUT /agent/schedules/{id}/active` with `{"active":bool}`

### How the app reads the answers

- Network error, 5xx, 408, 429, 409 in-flight: stays queued, retried on the next sync.
- 401 / 403: marked "blocked" (token problem), shown to the user, never retried on its own.
- Any other 4xx: marked "failed", shown with the server's message, with Retry / Remove.
- 2xx: marked "sent", removed after 10 minutes. The next full refresh replaces local data: the server always wins.

### Manual retry uses a new key

Because 4xx answers are stored for 24 h (rule 7), replaying the same key after a definite failure would only return the old failure. So when the user taps **Retry** on an action marked *failed* (a non-401/403 4xx), the phone sends it with a **new** `Idempotency-Key` but the **same** `action_id` (the mailbox plaintext keeps `action_id`; only `idempotency_key` changes).

Actions that may already have run keep their key on every retry: network errors, 5xx, 408, 429, 409, and anything held back as *blocked*. Nothing on the server needs to change for this; it is listed so the server team knows two keys can share one `action_id`.

### Suggested shape (axum)

A `tower` layer in front of the router: read the header, look up `(token, key)`, and either short-circuit with the stored response, return 409, or call the inner service and buffer the body to store it. Keep the stored body under 1 MB; larger bodies are not stored (the app doesn't need them back).

## 2. Encrypted mailbox and wake (needed for Part 3)

When a machine can't be reached directly, the iPhone encrypts each waiting action and leaves it in Hollow Cloud (`vault.hollowbrowser.com`). The machine reads its mailbox when it is up, runs each action through the normal handler, and writes back receipts. Hollow Cloud only ever stores ciphertext.

The iPhone side is built and ships off until a pairing link carries the `mailbox=` block below.

**Check first:** this assumes Hollow Cloud stores arbitrary object keys under `/v1/vaults/{tenant}/…` with GET / PUT / DELETE and a 404 for missing keys, as it already does for `snapshot` and `leases/{profile_id}` (`crates/api/src/cloud_sync.rs`). If it only accepts known keys, add `mailbox/**` to its allow-list.

### 2.1 Mailbox key

The phone never receives the vault key. The machine derives a mailbox-only key from its cloud encryption key and sends only that:

```
mailbox_key = hkdf_sha256(salt = "hollow-zk-subkey-v1",
                          ikm  = <32-byte encryption key from derive_cloud_vault_keys>,
                          info = "mailbox-xchacha20poly1305-v1")
```

`hkdf_sha256` is the existing single-block helper in `crates/store/src/crypto.rs`. Every machine in the same tenant derives the same mailbox key, so any of them can read receipts it wrote earlier after a reinstall.

### 2.2 Pairing link: `mailbox=`

`POST /companion/pair` adds `mailbox=<base64url(JSON)>` (no padding) to the `hollow://pair` URI when the machine is signed in to Hollow Cloud:

```json
{
  "v": 1,
  "endpoint": "https://vault.hollowbrowser.com",
  "tenant": "t_demo",
  "token": "<Hollow Cloud token limited to this tenant's mailbox/ keys>",
  "key": "<64 hex chars: mailbox_key>",
  "node": "node_mini",
  "device": "ph_7f3a",
  "always_on": true,
  "wake": { "mac": "a4:83:e7:12:34:56", "broadcast": "192.168.1.255" }
}
```

- `node`: this machine's `node_id` from `<data>/node.json` (§3.3). It equals the Hollow Cloud `device_id`, so cloud leases map straight to machines.
- `device`: an id the machine assigns to this phone at pairing (`[A-Za-z0-9._-]`, ≤128 chars). Store it with the companion token: the worker runs this phone's messages with that token's scopes.
- `token`: a new Hollow Cloud token kind that can only GET/PUT/DELETE `mailbox/{node}/{device}-*` and GET `mailbox/phone/{device}/*` in this tenant. Never the account's sync token.
- `always_on`: set by `hollow-node` and Docker installs (they can relay wake requests). Omit on laptops.
- `wake`: this machine's own wired MAC and LAN broadcast address, so another machine can wake it. Omit if Wake-on-LAN is off.
- The phone rejects the block (mailbox stays off) unless `v == 1`, `endpoint` is https and `key` is 32 bytes.

### 2.3 Messages from the phone

Object key: `mailbox/{node}/{device}-{seq}`, i.e. `PUT {endpoint}/v1/vaults/{tenant}/mailbox/{node}/{device}-{seq}`, `Content-Type: application/octet-stream`, bearer `token`.

`seq` starts at 1 per `(node, device)` and only goes up after a successful PUT, so there are no gaps. After a reinstall the phone resumes from `max(saved seq, receipts.acked_seq) + 1`.

Body (JSON envelope):

```json
{"format":"hollow-mailbox-v1","tenant_id":"t_demo","node_id":"node_mini","device_id":"ph_7f3a",
 "seq":1,"sent_at":"2026-12-03T07:00:02Z","ciphertext":"v1:<hex(nonce24 || ciphertext || tag16)>"}
```

`ciphertext` is exactly `SecretBox::seal` output (XChaCha20-Poly1305, random 24-byte nonce) with:

```
AAD = "hollow-mailbox-v1|{tenant}|{node}|{device}|{seq}"
```

Plaintext:

```json
{"v":1,"action_id":"6F1D…","idempotency_key":"6F1D…","kind":"launch","method":"POST",
 "path":"/profiles/p_1/launch","body":null,"created_at":"2026-12-03T07:00:00Z","device":"ph_7f3a","seq":1}
```

- `body`: standard base64 of the request body, or null.
- `kind`: one of the queue kinds (`launch`, `stop`, `fixCoherence`, `updateProfile`, `startTask`, `approve`, `skip`, `pause`, `cancelTask`, `setMaxSteps`, `toggleSchedule`, `deleteProfile`, `purgeWaf`) or `wake`. Delete and purge only arrive after the user confirmed them on the phone.
- The phone never mails a routine start that includes site credentials (those are never queued).

### 2.4 Mailbox worker (on each machine)

Runs every 30–60 s while the machine is signed in to Hollow Cloud, plus once at startup and after wake:

1. For each paired phone `device` with a mailbox: GET `mailbox/{node}/{device}-{cursor+1}`. On 404, stop for this device. Otherwise:
2. Check `format`, `tenant_id == tenant`, `node_id == node`, `device_id == device`, `seq == cursor+1`, then open with the AAD above. If it fails to open, write a `failed` receipt with message `unreadable` and advance.
3. Check the plaintext `device`/`seq` match the envelope. If `created_at` is more than 24 h old, write `expired` and don't run it.
4. Run it **through the normal router** as that device's companion token, with `Idempotency-Key: idempotency_key`. Because the phone also replays directly with the same key once the machine is reachable, §1 guarantees it runs once whichever arrives first.
5. Map the result: 2xx → `done`; a §1 replay (`Idempotent-Replay: true`) that returned **2xx** → `duplicate`; 401/403 → `refused`; 5xx/408/429 → leave it and retry on the next pass (don't advance); other 4xx → `failed` with the server's message. A replay that returned a stored 4xx maps like any other 4xx (`failed`), never `duplicate`, because the phone treats `duplicate` as success.
6. Update receipts, persist `cursor`, then DELETE the message object. The exact order and crash rules are in §2.8.

`wake` messages run `POST /node/wake` like any other action.

### 2.5 Receipts

One object per (phone, machine), so machines never overwrite each other: `mailbox/phone/{device}/{node}`. Same envelope (`seq` may be omitted), AAD:

```
AAD = "hollow-mailbox-v1|{tenant}|phone|{device}|{node}|receipts"
```

Plaintext:

```json
{"v":1,"node_id":"node_mini","acked_seq":1,"updated_at":"2026-12-03T07:05:00Z",
 "receipts":[{"action_id":"6F1D…","seq":1,"status":"done","http_status":200,"message":null,"at":"2026-12-03T07:05:00Z"}]}
```

- `status`: `done` | `duplicate` | `failed` | `refused` | `expired`.
- Keep the newest 200 receipts. `acked_seq` = the cursor.
- The phone reads it every ~30 s while it has mailed actions, and before draining directly.

### 2.6 `POST /node/wake`

Body: `{"mac":"a4:83:e7:12:34:56","broadcast":"192.168.1.255","node_id":"node_mbp"}` (`broadcast` optional, default `255.255.255.255`).

- Sends a standard magic packet (6×`0xFF` + 16× MAC) over UDP to ports 9 and 7 of `broadcast`.
- Requires `session_act`. Answers `202 {"sent":true}`. 400 for a malformed MAC.
- **Machines that can't relay answer 404** `{"error":"wake_relay_disabled"}`: when `wake_relay` is false in `node.json` (§3.3), e.g. a VPS or a Docker container on a bridge network, where a broadcast never reaches the LAN. Use 404 and nothing else: the phone moves on to the next machine only on 404/405 or no answer. Any other error stops it and shows "couldn't send it".
- The phone calls it directly on any reachable machine first (always-on ones first), falling back to a `wake` message in an always-on machine's mailbox. iOS can't send broadcast packets itself without an Apple-approved multicast entitlement.
- A mailboxed `wake` that reaches a machine with `wake_relay` false gets a `failed` receipt with message `wake_relay_disabled`; the phone shows it on the queue screen.

### 2.7 Test values

`docs/mailbox-vectors.py` (needs `pynacl`) checks HChaCha20 and XChaCha20-Poly1305 against draft-irtf-cfrg-xchacha, then prints `docs/mailbox-vectors.json`: a fixed master key → mailbox key, and one message and one receipts envelope with fixed nonces. The iPhone app reproduces the message sample byte for byte at launch (`MailboxCrypto.selfTestPassed`). Add a Rust test that:

- derives `mailbox_key` from 32×`0x11` and gets `4a4d8f0f…3a4e`;
- opens both sample ciphertexts with their AADs and gets the exact plaintexts;
- fails to open them with any other AAD.

### 2.8 Mailbox worker: storage, ordering and crashes

The worker must never run an action twice and never lose one, even if the process dies at any point. The phone helps with two rules of its own (both built):

- A receipt only counts for its exact `(action_id, seq)`. An old receipt for an earlier attempt never settles a retry.
- Once `acked_seq` passes a message's `seq` and no receipt for that `(action_id, seq)` exists, the phone puts the action back in its queue (it treats the message as lost). So the receipts object must always contain a receipt for every seq up to `acked_seq` that is still in the newest 200.

**Tables** (SQLite, in the store's database):

```sql
CREATE TABLE companion_devices (
  device_id  TEXT PRIMARY KEY,          -- the `device` in the mailbox block, [A-Za-z0-9._-]{1,128}
  token_id   TEXT NOT NULL,             -- the scoped token minted at pairing
  name       TEXT NOT NULL,
  created_at TEXT NOT NULL,
  revoked    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE mailbox_cursors (
  device_id  TEXT PRIMARY KEY REFERENCES companion_devices(device_id),
  cursor     INTEGER NOT NULL DEFAULT 0,  -- last seq fully handled
  updated_at TEXT NOT NULL
);
CREATE TABLE mailbox_done (
  action_id  TEXT PRIMARY KEY,          -- actions that finished with `done` or `duplicate`
  device_id  TEXT NOT NULL,
  done_at    TEXT NOT NULL              -- rows older than 7 days are pruned
);
```

**Start cursor:** at startup, GET this machine's receipts object first. Start at `max(local cursor, receipts.acked_seq)`, then read `cursor + 1`. This covers a crash after the receipts PUT but before the local cursor was saved, and a reinstall with an empty database. Then DELETE `{device}-{cursor}` once more (404 is fine) to clear an object left by a crash between steps 4 and 5 below.

**Order for each message** (do not reorder):

1. GET and open it (§2.4 steps 1–3).
2. If `action_id` is in `mailbox_done`: don't run it; the result is `duplicate` with the stored `http_status`. This catches a re-queued action that ran the first time but whose receipt was lost, even after the §1 idempotency store was cleared.
3. Otherwise run it through the router with its `Idempotency-Key` and map the result (§2.4 step 5). On 5xx/408/429 stop here and retry on the next pass. On `done`, insert into `mailbox_done`.
4. PUT the receipts object with the new receipt and `acked_seq = seq`. If this PUT fails, stop and retry the whole message on the next pass; steps 2–3 make the rerun safe.
5. Save `cursor = seq` locally.
6. DELETE `mailbox/{node}/{device}-{seq}`. A failed DELETE is harmless (the next start clears it).

**Other rules:**

- **Clock skew:** treat `created_at` up to 5 minutes in the future as now. Expiry is `created_at + 24 h` measured on the machine's clock.
- **Revoked or expired tokens:** still open the message and write a `refused` receipt so the phone stops waiting. Skip revoked devices only after their mailbox is empty.
- **When to poll:** every 30 s, once at startup, and right after the machine wakes. On macOS use `NSWorkspace.didWakeNotification`. On Linux, treat a wall-clock jump of more than 2× the poll interval between ticks as a wake. Back off to 5 minutes after 10 straight network failures, and reset after any success.
- **One worker per data dir:** take an exclusive lock file `<data>/mailbox.lock` and don't start the worker if another process holds it. Two processes on the same data dir would race the cursor.
- **Pairing a new phone** writes the `companion_devices` row in the same transaction that mints the token. Revoking the token sets `revoked = 1`.

## 3. `POST /companion/pair` additions (needed for Part 1)

Today's handler (`pair_companion_device`, `crates/api/src/http/mod.rs`) mints `ios-companion:{device_name}` with a fixed capability set and returns `hollow://pair?v=1&url&token&host[&pin][&exp]`. Everything below is additive: an old phone still pairs, and a new phone still reads an old server's link (it derives a node id from host and certificate, see §6).

### 3.1 Request

```json
{
  "device_name": "Alex's iPhone",
  "base_url": null, "host_name": null, "cert_sha256": null,
  "ttl_seconds": 2592000, "allowed_profiles": [],
  "node_name": "Mac mini",
  "scopes": ["observe", "session_act", "run_tasks", "manage_profiles"],
  "include_mailbox": true
}
```

- `node_name` (optional): overrides the machine's display name for this link. Default `node.json`'s `node_name`, else the OS host name.
- `scopes` (optional): names map one-to-one onto `ScopedTokenCapabilitiesInput` fields: `observe`, `session_act`, `run_tasks`, `run_playbooks`, `run_batches`, `manage_profiles`, `delete_profiles`, `manage_proxies`, `manage_cookies`, `manage_vault`, `fingerprint`, `appearance`.
  - Absent: today's companion set (observe, session_act, run_tasks, run_playbooks, run_batches, manage_profiles, manage_proxies, fingerprint).
  - Present: exactly those, plus `observe`, which is always added because the phone's health check reads `/running`.
  - Unknown name → `400 {"error":"unknown_scope","scope":"<name>"}`. Empty list → `400 {"error":"empty_scopes"}`. Accept `snake_case` only; the phone already normalises.
- `include_mailbox` (default true): add the `mailbox=` block (§2.2) when the machine is signed in to Hollow Cloud. Set false to pair a phone that should only talk directly.
- Keep the existing limits: root `api.token` only, `rate_limit_per_min` 180, `ttl_seconds` clamped to 300 s … 90 days.

### 3.2 Response and link

New fields are `node_id`, `node_name`, `scopes` and `mailbox`; the rest is today's response.

```json
{
  "v": 1, "token_id": "tok_…", "token": "hlw_tok_…", "device_name": "Alex's iPhone",
  "base_url": "https://mac-mini.tailnet.ts.net", "host_name": "Mac mini",
  "expires_at": "2027-01-02T08:00:00Z", "tunnel_active": true,
  "node_id": "5b0d2c8e-…", "node_name": "Mac mini",
  "scopes": ["observe", "manage_profiles", "run_tasks", "session_act"],
  "mailbox": true,
  "pairing_uri": "hollow://pair?v=1&url=…&token=…&host=Mac%20mini&node_id=5b0d2c8e-…&node_name=Mac%20mini&scopes=observe,manage_profiles,run_tasks,session_act&pin=…&exp=1798876800&mailbox=…"
}
```

- `scopes` in both the JSON and the URI lists the token's **actual** capabilities after minting, comma-separated in the URI, not the request echoed back. The phone hides or greys out buttons from this list.
- `host` stays in the URI for old app versions. New keys: `node_id`, `node_name`, `scopes`, `pin` (unchanged), `exp` (unchanged, unix seconds), `mailbox` (§2.2, only when included).
- `mailbox` in the JSON is a bool saying whether the block was added. When `include_mailbox` is true but the machine isn't signed in to Hollow Cloud, answer 200 with `"mailbox": false` and a `"mailbox_reason": "cloud_not_configured"`; don't fail pairing.
- Percent-encode every value. The phone also accepts `node`, `scope`, `cert_sha256`/`cert`, `mbx` and `expires_at` as aliases, but the server should only emit the names above.

### 3.3 Node identity: `<data>/node.json`

```json
{"v":1,"node_id":"5b0d2c8e-0f6a-4c1e-9d55-3e2a7b1c9f00","node_name":"Mac mini","always_on":true,"wake_relay":true,
 "wake":{"mac":"a4:83:e7:12:34:56","broadcast":"192.168.1.255"}}
```

- Created on first start. `node_id` adopts the Hollow Cloud `device_id` if cloud sync is already configured, otherwise a new UUID v4. From then on cloud sync uses `node_id` as its `device_id`, so leases, the mailbox path and the phone all name the machine the same way.
- Allowed characters `[A-Za-z0-9._-]`, at most 128. Never changes after creation, even if the host name, the port or the tunnel URL changes. This matters for cloudflared quick tunnels, whose URL changes on every start: the phone matches the machine by `node_id` and only updates its URL.
- `always_on`: true for `hollow-node` and Docker installs, false for the desktop app. `wake_relay`: whether `/node/wake` may send packets (§2.6). `wake`: this machine's own wake address, copied into the mailbox block. Omit it when Wake-on-LAN is off.
- Re-pairing the same phone to the same machine returns the same `node_id`; the phone keeps the machine and replaces its token.

## 4. `hollow-node` (new binary for always-on machines)

`crates/api/src/bin/hollow-node.rs`. It is a thin wrapper around what `hollow-api` already does, made to run unattended on a Mac mini, a NAS, a mini-PC or a VPS. The API still binds only `127.0.0.1`; phones reach it through a tunnel, or through a reverse proxy on a LAN.

### 4.1 Commands

- `hollow-node run [--tunnel <provider>] [--tunnel-url <url>] [--display auto|:N|none] [--headless] [--name <name>] [--wake-relay on|off]`
  - Starts the API exactly like `hollow-api` (same data dir, master key sources, `api.token`, port).
  - Starts the mailbox worker (§2.4, §2.8) when signed in to Hollow Cloud.
  - Starts the tunnel when asked. Providers are the existing ones: `cloudflared_quick`, `cloudflared_token` (`HOLLOW_TUNNEL_TOKEN`), `tailscale_serve`, `tailscale_funnel`, `custom_https` (`--tunnel-url` or `HOLLOW_TUNNEL_URL`, e.g. a Tailscale sidecar or Caddy in front). The tunnel host is admitted for companion tokens as today.
  - `--display auto` (default on Linux): if `DISPLAY` is unset, start `Xvfb :99 -screen 0 1920x1080x24 -nolisten tcp`, set `DISPLAY=:99`, and restart Xvfb if it dies. Profiles run headful by default because `BrowserSettings.headless` defaults to false, and headless changes how pages render and fingerprint. `--headless` is opt-in and sets that default for new launches.
  - Writes `always_on: true` into `node.json`. `--wake-relay` defaults to `on` unless the container is on a Docker bridge network (no LAN broadcast), where it defaults to `off`.
  - Handles SIGTERM: stop accepting requests, let the mailbox worker finish the message in hand, stop browsers, exit within 20 s.
- `hollow-node pair --name "<phone name>" [--scopes observe,run_tasks,…] [--ttl 30d] [--no-mailbox]`
  - Reads `<data>/api.token` and calls `POST http://127.0.0.1:{port}/companion/pair` on the running node (§3.1).
  - Prints a QR code of `pairing_uri` in the terminal (Unicode half blocks, quiet zone of 2), the URI itself, the granted scopes, the expiry, and whether the mailbox was included. `--json` prints the response only.
  - Fails with a clear message when the node isn't running, or when no tunnel or companion host is set (the link would point at loopback, which a phone can't reach).
- `hollow-node status [--json|--quiet]`: node id and name, version, API up, tunnel URL, mailbox (last poll, per-device cursor, last error), wake relay, browser binary, display. Exit 0 when healthy, 1 otherwise; `--quiet` prints nothing. Docker uses `status --quiet` as the health check.
- `hollow-node doctor`: checks the data dir is writable, the master key loads, the browser starts on the display (`about:blank`, then quit), `/dev/shm` is at least 1 GB, a user namespace is available for the Chromium sandbox, the tunnel binary exists, Hollow Cloud answers, and UDP broadcast works when wake relay is on. Prints one line per check with a fix.

### 4.2 Environment

- `HOLLOW_DATA_DIR` (required; `/data` in Docker), `HOLLOW_API_PORT` (default 8787).
- `HOLLOW_MASTER_KEY` or `HOLLOW_MASTER_KEY_FILE` (new: read the hex key from a file such as a Docker secret, trimming whitespace).
- `HOLLOW_TUNNEL` set to a provider that needs a value (`cloudflared_token` without `HOLLOW_TUNNEL_TOKEN`, `custom_https` without a URL) is a startup error with a one-line message, not a silent fallback. Without either, the existing default sources apply, which persist `master.key` in the data dir. Note that this means the volume alone unlocks the vault.
- `HOLLOW_TUNNEL`, `HOLLOW_TUNNEL_URL`, `HOLLOW_TUNNEL_TOKEN`, `HOLLOW_CLOUDFLARED_BIN`, `HOLLOW_TAILSCALE_BIN`, `HOLLOW_COMPANION_HOSTS` (all existing).
- New: `HOLLOW_NODE_NAME`, `HOLLOW_WAKE_RELAY` (`on`/`off`), `HOLLOW_DISPLAY` (`auto`/`:N`/`none`), `HOLLOW_HEADLESS` (`1` for opt-in headless).

### 4.3 Browser on Linux

- Chrome for Testing has no linux-arm64 build, so the Linux image uses Debian's `chromium` package (`/usr/bin/chromium`), which `Engine::discover_system` already finds, on both amd64 and arm64.
- Don't add `--no-sandbox`. Run as a non-root user and let Chromium use unprivileged user namespaces. If `doctor` reports none, the fix is on the host (`sysctl kernel.unprivileged_userns_clone=1` on older Debian kernels, or an AppArmor profile on Ubuntu 24.04+), not a weaker browser.
- Give the container about 2 GB of `/dev/shm` (`shm_size`); the 64 MB default crashes tabs.

## 5. Docker

Two ready files sit next to this spec. Copy both into the `hollow` repository as `deploy/docker/`:

- `docs/docker/Dockerfile`: multi-arch (linux/amd64, linux/arm64). A Rust build stage, then Debian bookworm-slim with `chromium`, `xvfb`, fonts, `cloudflared` and `tini`. Runs as user `hollow` (uid 10001) with the volume `/data` and `hollow-node status` as the health check.
- `docs/docker/docker-compose.yml`: three profiles.
  - `lan` (NAS, mini-PC, Mac mini running Docker): `network_mode: host`, which is required for Wake-on-LAN broadcast and lets a LAN reverse proxy or `tailscale serve` on the host reach `127.0.0.1:8787`. Wake relay on.
  - `vps`: bridge network, nothing published, a cloudflared tunnel out. Wake relay off (no LAN to broadcast into).
  - `vps-tailscale`: same, but through a Tailscale sidecar that shares the node's network namespace and serves HTTPS on the tailnet (`custom_https`). Its serve config is `docs/docker/tailscale-serve.json`.
  - Secrets and tokens go in a `.env` file and a `hollow_master_key` file next to the compose file, never in the compose file itself.

Build: `docker buildx build --platform linux/amd64,linux/arm64 -f deploy/docker/Dockerfile -t ghcr.io/<you>/hollow-node:latest --push .` from the repo root. The arm64 half builds under QEMU and is slow; a native arm64 runner is much faster.

Docker Desktop on a Mac runs Linux in a VM, so `network_mode: host` there doesn't reach the LAN and wake won't work. On a Mac mini, run `hollow-node` directly, as a launchd service, instead.

First run:

```
docker compose --profile lan up -d
docker compose exec node-lan hollow-node doctor
docker compose exec node-lan hollow-node pair --name "Alex's iPhone" --scopes observe,session_act,run_tasks
```

Scan the QR code from the iPhone app (Settings › Machines › Add machine).

## 6. Test values

The phone and the server must agree byte for byte on the following. All of these are produced by standard-library Python scripts next to this spec, and the iPhone app checks the same cases at launch in DEBUG builds.

- **Mailbox crypto:** `docs/mailbox-vectors.py` → `docs/mailbox-vectors.json` (§2.7). Swift: `MailboxCrypto.selfTestPassed`.
- **Pairing and sequences:** `docs/pairing-vectors.py` → `docs/pairing-vectors.json`. Swift: `PairingSelfTest.run()` (prints `pairing_selftest passed=…`).
  - `derived_node_ids`: the id an old link (no `node_id`) gets, `"n-" + hex(sha256(lowercase("host:port|cert"))[0..6])`, with the default port filled in. Example: `http://192.168.1.20:8787` → `n-f8f2e356ca40`; `https://Mac-Studio.tailnet.ts.net:443` and `https://mac-studio.tailnet.ts.net` both → `n-ba7d725727db`. The server doesn't compute these, but `node_id` must never collide with this `n-` form (UUIDs don't).
  - `scope_lists`: raw `scopes=` strings and the capabilities they mean.
  - `phone_next_seq`: `next = max(saved, acked) + 1`.
  - `worker_start_cursor`: `start = max(local_cursor, receipts_acked)`, and which seq is read first.

**Rust tests to add:**

1. `mailbox_key` derivation and opening both §2.7 samples (and failing with any other AAD).
2. Pair request: `scopes` absent → today's set; `["run_tasks"]` → `observe` + `run_tasks`; `["bogus"]` → 400 `unknown_scope`; `[]` → 400 `empty_scopes`; the URI's `scopes` equals the minted token's capabilities.
3. `node.json`: created once, adopts an existing cloud `device_id`, and is unchanged after a restart with a different tunnel URL.
4. Worker start cursor for every `worker_start_cursor` case.
5. Worker crash points: kill after step 3, 4 and 5 of §2.8 and restart. Each action runs exactly once, and the receipts end up with one receipt per `(action_id, seq)`.
6. Replay mapping: a stored 2xx replay → `duplicate`; a stored 422 replay → `failed`.
7. Manual retry: the same `action_id` with a new `idempotency_key` after a `failed` receipt runs again and gets a receipt for the new seq.
8. `/node/wake` answers 404 `wake_relay_disabled` when `wake_relay` is false, and builds a 102-byte magic packet otherwise.
