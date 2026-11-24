# Phase 4 — Proxy & IP Intelligence Stack

**Weeks 8–16 · Lead: Rust/Go systems engineer + backend/data engineer**

## Purpose

Build the IP intelligence stack that feeds pillar L1 and the echo-verification layer for L2: a free local Stage 0 pre-filter, a ToS-compliant commercial tier, a cost-saving lookup waterfall, and three unicast echo PoPs for wire-level (JA4/H2/H3/RTT/p0f) verification through the profile's own proxy.

## Entry gates

- Phase 2 cache + feature-flag infra live.
- ToS table (Phase 1.2) cleared for every vendor wired here.

## 4.1 Stage 0 open core (local, $0, <1 ms)

- IPinfo Lite MMDB (country+ASN) + IPLogs feeds: Tor exits (hourly), cloud CIDRs, FireHOL L1, 26 residential-proxy backbone ASNs, VPN ASNs.
- Local veto on DC/Tor/known-backbone **before any paid call**.
- Target: resolve ~22% of checks here.

## 4.2 Commercial tier (per the Phase 1 legal table)

- **MaxMind GeoIP Insights** (bundled, sublicensable): `anonymizer` residential confidence 1–99, `network_last_seen`, provider name, CGNAT conf=1 attenuation (~530 ISPs incl. Starlink), VPN/Tor/hosting, city geo. $0.002/query PAYG behind the differential-TTL cache.
- **ProxyCheck.io v3 BYOK** (default for users; $0 vendor COGS): 3.4M IPs/hr collection, 60s smart delisting, `operator.services[]`.
- **IPinfo Max BYOL** (optional premium: mobile tagging, ProbeNet lastseen) / **Spur** enterprise BYOK (second opinion) / **AbuseIPDB** BYOK (abuse vs benign-ISP separation).

## 4.3 Lookup waterfall

```
launch → Stage 0 local (free) → miss → Redis cache → miss →
  MaxMind (bundled) [or user BYOK vendor] → write cache (TTL by class)
```

- IP-change gate: skip all if exit IP unchanged since last check.
- Modeled savings: **82.8–89.9% fewer billable calls**; ~$0.012–0.04 per profile/month at scale.

## 4.4 Echo verification (wire-level, through the profile's proxy)

### 4.4.1 PoPs

- 3 unicast PoPs: US-East, EU-Central, APAC — Go `fingerproxy` or Rust `ja4 v0.3.0` + `tokio-quiche`.
- **Unicast, never anycast** (RTT physics require known geometry).

### 4.4.2 TLS/QUIC

- JA4 (BSD-3 only); strip GREASE incl. Chrome 2026 `signature_algorithms` GREASE.
- Full TCP/QUIC reassembly for post-quantum X25519MLKEM768 multi-segment ClientHellos.
- Alert if a Chrome ≥ 131 profile lacks `0x11ec`.
- QUIC UDP/443 listener → q-JA4 + HTTP/3 SETTINGS (catch TCP-only proxies forcing H3→H2 fallback).

### 4.4.3 H2/H3 framing

- SETTINGS, WINDOW_UPDATE increments, pseudo-header order (`m,a,s,p` vs `m,s,a,p`), RFC 9218 priorities (Chrome weight 256 vs agent 220/110).

### 4.4.4 Passive OS fingerprinting

- eBPF/p0f passive SYN sniffer (avoid FoxIO JA4T): TTL/window/MSS/options order vs claimed OS.
  - Win11: TTL 128, wsize 65535, scale 8, MSS,NOP,WSCALE,NOP,NOP,SACKPERM, no timestamps.
  - Linux: TTL 64, MSS,SACKPERM,TIMESTAMP,NOP,WSCALE.
- SOCKS5 UDP ASSOCIATE datagram TTLs; WireGuard MSS-drift detection.

### 4.4.5 RTT physics

- **BADPASS** (TLS-vs-TCP handshake RTT) + **SNITCH** (landmark ICMP LSRTT vs CSRTT, bounded confidence ∈ [-1,1]); NDSS 2025 `RTT_diff` cross-correlation.
- Respect limits: ~0 confidence < 500 km, fails < 3 ms, degrades under jitter.

### 4.4.6 One-round-trip pre-launch probe

- Wildcard DNS leak resolver (`<nonce>.dns-echo.vendor.net`) + STUN/TURN endpoint: one pre-launch round trip confirms exit IP, DNS geography, WebRTC ICE isolation, TCP OS alignment, JA4/PQ parity, H2/H3 framing, RTT inflation.

## 4.5 Testing

- Echo PoP integration tests against dev instances (all three regions).
- p0f classification fixtures: 20 OS/proxy combos.
- RTT module fixtures: synthetic-500km-direct (flag) and real-1000km-VPN (pass).
- Waterfall shadow-mode harness measuring billable-call reduction on a recorded launch trace.

## 4.6 Exit criteria

1. Echo PoPs live in 3 regions.
2. p0f correctly classifies the 20 fixture OS/proxy combos.
3. RTT module flags synthetic-500km-direct and passes real-1000km-VPN fixtures.
4. Waterfall reduces billable calls ≥ 80% in shadow mode.
5. Every vendor call site feature-flagged and ToS-table-cleared.
