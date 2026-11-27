# Footprint Antidetect Capabilities — Conceptual Reference

**Status:** conceptual · **Audience:** operators, engineers, red-team planners
**Companion surfaces:** Phase 4 (Proxy & IP Intelligence), Phase 5 (Browser Core), validator check catalog, threat ADR, Project Atlas integration doc.
**Structure:** capability map across 12 layers, with per-layer goal, core techniques, residual detection surface, and trade-offs. Where a capability is already present in Hollow, it is labelled **Hollow (present)** and tied to the relevant crate/ADR; where it is a design target, labelled **Hollow (design)**; where it is a general operator discipline, labelled **General**.

---

## 1. What "footprint antidetect" actually means

Antidetection is a collection of mutually reinforcing postures that reduce the *distinctiveness*, *correlability*, and *persistence* of an actor's traces across the surfaces a defender can observe. A useful mental model is three properties you try to defeat at every layer:

- **Uniqueness** — how many other subjects could produce the same observation? The more unique, the easier to single out.
- **Consistency** — do the observations across time, space, and surface agree? Contradictions are often more reportable than any single value.
- **Persistence** — how long does the trace survive, and where does it accumulate? Persistent traces enable retrospective correlation and profile building.

A footprint reduces its value when it is *common*, *internally coherent*, and *ephemeral*. No single technique achieves all three; the job is to compose them so that the residual is not actionable.

---

## 2. Capability domains

The major domains, in the order a defender usually fuses them:

| Domain | What it covers | Typical detection surface |
|---|---|---|
| 2.1 Network & egress | IP class, DNS geography, protocol fingerprints, wire behavior | JA4/JA3, p0f, RTT physics, H2/H3 framing, DNS/WebRTC leaks |
| 2.2 Transport & TLS | ClientHello structure, GREASE, cipher ordering, PQ | JA4, TLS fingerprinting, GREASE anomalies |
| 2.3 Browser identity (headers & JS) | UA, Client Hints, navigator, platform, locale, timezone | UA/CH mismatch, navigator contradictions |
| 2.4 Hardware & GPU | CPU, RAM, screen, WebGL, fonts, touch | WebGL strings, software renderer, hardware implausibility |
| 2.5 Entropy sources | Canvas, Audio, ClientRects, MediaDevices, fonts | Stable-vs-random canvas hashes, audio fingerprint, rect clustering |
| 2.6 Automation & instrumentation | CDP residuals, webdriver, globals, eval timing | `cdc_` globals, `navigator.webdriver`, automation DOM |
| 2.7 Geo & identity coherence | Timezone, language, GPS, locale, card/geo alignment | TZ/IP mismatch, language geography mismatch, cross-surface contradiction |
| 2.8 Cookie & storage hygiene | WAF tokens, clearance tokens, storage parity, jar provenance | Stale cross-IP WAF tokens, missing storage, jar age dispersion |
| 2.9 Session & behavioral posture | Beaconing, timing, cadence, interaction realism | Machine-timing patterns, non-human interaction rhythms |
| 2.10 Infrastructure & C2 footprint | Redirectors, fronting, resolver hygiene, log posture | Exit-IP correlation, C2 pattern repetition, observable infrastructure |
| 2.11 On-target artifact discipline | Memory-only, LoL, cleanup, timeline confusion | Disk artifacts, log entries, registry/profile residue, timeline gaps |
| 2.12 Counter-forensic & misdirection | Evidence ambiguity, plausible noise, correlation breakage | Cross-incident correlation, pattern-of-life linkage |

Each is a layer. Defenders fuse layers; you must too.

---

## 3. Domain detail

### 2.1 Network & egress

**Goal:** Make the egress point look like a plausible, ordinary endpoint for the claimed identity — a residential or mobile line in the right geography, not a datacenter, not a known anonymizer, not a contradictory geography.

**Core techniques:**

- **IP class selection.** Residential/mobile vs hosting vs CGNAT vs Tor vs VPN. Each class carries a different trust signature; the wrong class for the claimed persona is a contradiction. Stage 0 local veto (Tor exits, cloud CIDRs, known proxy backbone ASNs) is the cheapest first gate and catches gross mismatches before any paid intelligence call. **Hollow (design): Phase 4 Stage 0 local veto.**
- **DNS geography alignment.** The resolver used for the browser must agree with the claimed geo. Remote DNS (SOCKS5h) keeps DNS out of the local network's view and ties resolution to the exit. **Hollow (present):** per-profile SOCKS5h and HTTP CONNECT proxies with encrypted credentials.
- **WebRTC / ICE & QUIC leakage.** WebRTC can reveal local IPs and the real LAN topology even behind a proxy. QUIC can carry transport data outside the proxied TCP path. Suppressing or gating these is basic hygiene. **Hollow (present):** WebRTC UDP & QUIC suppression is part of the network-surface claim.
- **One-round-trip pre-launch verification.** Before trusting a profile's identity, verify the exit actually matches what the profile claims — IP, DNS geography, WebRTC isolation, TCP OS alignment, TLS/QUIC parity. A wildcard DNS leak resolver + STUN/TURN probe can confirm a lot in one round trip. **Hollow (design): Phase 4.4.6 pre-launch probe.**
- **Egress isolation per identity.** Two profiles sharing the same dedicated exit IP is itself a correlation signal. Workspace exit-IP collision checks prevent accidental cross-identity linkage. **Hollow (design): Phase 3.3 workspace collision module (G6).**

**Residual detection surface:** the exit IP itself, the proxy provider's ASN, timing on the wire, any protocol the browser emits that the proxy does not rewrite. Even a perfect browser identity is handed to the target over a wire the target can inspect.

**Trade-offs:** Residential/mobile exit IPs are expensive, rate-limited, and still fingerprintable. CGNAT attenuates but introduces its own signature. Tor is high-anonymity but high-friction and low-throughput.

---

### 2.2 Transport & TLS

**Goal:** Make the TLS/QUIC handshake look like it came from the claimed browser on the claimed OS, not from a script, a scanner, or a mismatched TLS library.

**Core techniques:**

- **JA4/JA3 coherence.** The ClientHello's cipher order, extension set, and GREASE behavior are a strong fingerprint. The claimed browser version must produce a ClientHello consistent with that browser on that OS. Chrome ≥ 131 lacking `0x11ec` is a concrete red flag. **Hollow (design): Phase 4.4.2 JA4 + GREASE stripping.**
- **GREASE and post-quantum.** Modern Chrome adds GREASE bytes and post-quantum key exchange (X25519MLKEM768). A client that omits these when claiming a modern Chrome version is immediately suspicious. Multi-segment ClientHellos must be fully reassembled for correct JA4. **Hollow (design): Phase 4.4.2 full TCP/QUIC reassembly.**
- **QUIC vs TCP parity.** Some proxies or networks force H3→H2 fallback. QUIC UDP/443 reachability confirms whether the path is genuinely HTTP/3 capable; a claimed modern Chrome behind a TCP-only path is a contradiction. **Hollow (design): Phase 4.4.2 q-JA4 + H3 SETTINGS.**
- **H2/H3 framing behavior.** SETTINGS, WINDOW_UPDATE increments, pseudo-header order, and RFC 9218 priorities are subtle but instrumentable. Chrome's weight (256) differs from many agents. **Hollow (design): Phase 4.4.3 H2/H3 framing.**
- **GREASE stripping correctness.** Stripping GREASE naively is worse than not stripping — an order or structure that Chrome would not emit is itself a signal. **Hollow (design note):** Phase 4 explicitly flags "strip GREASE incl. Chrome 2026 `signature_algorithms` GREASE."

**Residual detection surface:** the handshake is observable to the server and to passive observers on the path. Even a correct JA4 leaves a record; the target is *plausible*, not invisible.

**Trade-offs:** Matching Chrome's TLS behavior exactly often requires using Chrome (or a close fork) rather than a generic HTTP stack. Custom TLS stacks are high-risk for fingerprint mismatch.

---

### 2.3 Browser identity (headers & JS)

**Goal:** The browser's claimed identity (UA, platform, locale, timezone, client hints) must be internally coherent and consistent with the hardware and geo layers.

**Core techniques:**

- **User-Agent choice.** Crowd-blending (high-frequency, high-trust) UAs hide in the bulk; fully custom UAs can stand out. The right choice depends on the target's model. **Hollow (present):** custom or crowd-blending UA per profile.
- **Client Hints coherence.** `Sec-CH-UA` (`brands`, `platform`, `platformVersion`, `architecture`, `model`) must agree with the UA and with `navigator.platform`. A UA swap that does not update client hints is a classic contradiction. **Hollow (present):** automatic high-entropy Client Hints alignment; **Hollow (validator):** `os.client_hints_ua_mismatch` is a fatal check.
- **`navigator.platform` alignment.** Must match the UA's claimed OS. **Hollow (validator):** `os.platform_ua_mismatch` fatal.
- **`Accept-Language` & locale.** Language tags with q-weights must be plausible for the claimed geo; locale override must match. **Hollow (present):** per-profile locale + accept languages; **Hollow (auto-fix):** aligns Accept-Language to Geo Identity.
- **Timezone alignment.** Timezone must match geo, and geo must match the exit. A European proxy with a US timezone is an instant contradiction. **Hollow (present):** per-profile timezone override; **Hollow (auto-fix):** aligns timezone to Geo Identity or enables proxy-geo sync.

**The tab-contradiction trap.** A CDP override applied only to the launch target leaves every tab opened later reporting the *host's* real identity. A browser that contradicts itself across tabs is exactly what fingerprinting pages look for. The profile's identity must be enforced on *every* target, including those opened after launch. **Hollow (present):** `supervise_overrides` watches for new targets and applies the same set; `waitForDebuggerOnStart` ensures overrides land before first navigation. The design doc is explicit about this failure mode.

**Residual detection surface:** headers in every request, JS-exposed navigator properties on every page, any mismatch between the override and what Chrome actually exposes. The overrides are per-renderer and re-applied per new target; if the watcher misses a target, the browser contradicts itself.

---

### 2.4 Hardware & GPU

**Goal:** The reported hardware must be plausible for the claimed OS/browser and must not contradict the WebGL, screen, and UA layers.

**Core techniques:**

- **Logical CPU cores (`hardwareConcurrency`).** Must be plausible. Very high values are rare and themselves a signal. Crowd-blending picks the most common value for the claimed OS. **Hollow (present):** per-profile `hardwareConcurrency`; **Hollow (identity core):** `default_hardware_concurrency` picks 8 for the most common desktop value; **Hollow (validator):** `os.hardware_concurrency_zero` / `absurd`.
- **Device memory (`deviceMemory`).** Chromium clamps to 8 GB max; reporting higher is rare and reportable. **Hollow (present):** per-profile `deviceMemory`; **Hollow (identity core):** `default_device_memory` caps at 8; **Hollow (validator):** `os.device_memory`.
- **WebGL vendor/renderer.** `UNMASKED_VENDOR_WEBGL` and `UNMASKED_RENDERER_WEBGL` must match the claimed OS. A Windows UA with an Apple Metal renderer is an instant giveaway. Software renderers (SwiftShader) are themselves a detection signal. **Hollow (present):** custom WebGL strings; **Hollow (identity core):** `default_webgl_vendor/renderer` per OS; **Hollow (validator):** `gpu.software_renderer` fatal unless expected, `gpu.no_renderer`, `gpu.no_debug_renderer_info`.
- **Screen & window bounds.** Reported screen dimensions must be plausible and consistent with window bounds. Zero or absurd sizes are reportable. **Hollow (present):** per-profile screen width/height; **Hollow (validator):** `os.no_screen`, `os.zero_screen`, `os.avail_wider_than_screen`.
- **Touch emulation for mobile UAs.** A mobile UA should report touch capability. **Hollow (present):** `setTouchEmulationEnabled` when the UA is mobile.

**The OS/GPU parity rule.** The single most common fatal contradiction is an OS/UA claim with a mismatched GPU family. This is why the identity core ships canonical WebGL strings per OS and why auto-fix selects the coherent target OS family. **Hollow (auto-fix):** "OS-matched UA/WebGL parity."

**Residual detection surface:** every WebGL-capable page sees the GPU strings; screen size is readable widely; hardware concurrency and device memory are readable widely. The target is *plausible and coherent*, not absent.

---

### 2.5 Entropy sources

**Goal:** Canvas, Audio, ClientRects, and MediaDevices fingerprinting rely on producing a stable but distinctive hash. The antidetect move is to make the entropy *deterministic per profile* (same profile → same noise → same hash across reloads) while being *unique across profiles* (each profile has its own seed), without introducing contradictions like a headless renderer.

**Core techniques:**

- **64-bit per-profile noise seed.** Each profile gets its own deterministic seed; the same seed across reloads means the same fingerprint inside that profile (stable, as a real browser is stable), while different profiles have different seeds. **Hollow (present):** customisable 64-bit `noiseSeed` per profile driving Canvas 2D, Web Audio, DOM ClientRects, and MediaDevices spoofing.
- **Cross-context application.** Noise must apply across pages, out-of-process iframes, and Web Workers — not just the main frame. A fingerprint test that runs in a worker or an iframe must see the same noise. **Hollow (design):** noise applied across pages, iframes, and Web Workers.
- **`Function.prototype.toString` cloaking.** Automation frameworks often leave a recognizable `toString` on injected functions; cloaking it is basic automation-hiding hygiene. **Hollow (marketing claim):** native `Function.prototype.toString` cloaking.
- **Deterministic vs random.** Random noise per reload makes the browser look unstable (a real device is usually stable), which itself is suspicious. Deterministic per-profile noise avoids this while still being unique across profiles. **Hollow (design principle):** "deterministic entropy."
- **MediaDevices spoofing.** `navigator.mediaDevices` enumeration can reveal device counts and labels; spoofing keeps the profile's device picture coherent. **Hollow (present):** `media_devices_spoof`.

**Residual detection surface:** the entropy sources are still queried; the hash is still produced. The posture is that the hash is *plausibly stable and plausibly unique*, not that the canvas is unexposable. Headless or software-renderer environments are themselves signals regardless of noise.

**Trade-offs:** Noise that is too aggressive can look artificial. Noise that is absent or unstable is itself a signal.

### 2.6 Automation & instrumentation

**Goal:** Remove or hide the markers that identify the browser as automated. This is the layer that turns a "browser" into one that does not read as a bot.

**Core techniques:**

- **Remove automation globals.** `cdc_`-prefixed properties, Playwright/Selenium residuals, and similar window globals are direct automation markers. **Hollow (validator):** `automation.globals` fatal.
- **`navigator.webdriver`.** `true` is fatal; `undefined` is a warning; `false` is the expected state. **Hollow (validator):** `automation.webdriver` fatal/warning depending on value.
- **Document-level webdriver attribute.** Some instrumentation leaves a `webdriver` attribute on the document element. **Hollow (validator):** `automation.webdriver_attribute` fatal.
- **Iframe CDP instrumentation.** A fresh same-origin iframe that exposes `cdc_` properties is itself a strong signal. **Hollow (validator):** `automation.iframe_cdc` fatal.
- **Headless UA suppression.** `Headless` in the UA or in `userAgentData` brands is a fatal signal unless headless is expected. **Hollow (validator):** `os.headless_user_agent`, `os.headless_ua_brands` fatal.
- **Hide automation toggle.** A profile-level `hide_automation` setting that applies the concealment suite on launch. **Hollow (present):** `hide_automation` per profile; **Hollow (auto-fix):** enables it when absent.

**Product posture.** The current shipped product's automation concealment is the CDP-level suite plus the hide_automation toggle, not a full fork. The Phase 5 browser-core fork is where deeper, native stealth masking is planned to live (browser-process-only, additive patches). The Phase 6 validator measures coherence; the Phase 5 fork carries the native stealth surface. **Hollow (design): Phase 5 fork strategy for native stealth masking + passive observers.**

**Residual detection surface:** any automation marker not covered by the suite; any CDP footprint beyond what the validator can see; timing side channels; behavioral differences that fingerprinting pages infer from interaction.

---

### 2.7 Geo & identity coherence

**Goal:** A geo identity is the expensive-to-construct part: timezone, coordinates, language, locale, and claimed OS must all agree with each other and with the exit. Reusing a coherent geo identity across profiles is cheaper than inventing one per profile, which is why it is its own entity.

**Core techniques:**

- **GeoIdentity as a reusable entity.** Timezone, language, GPS, and claimed OS are bundled so they travel together. **Hollow (present):** `GeoIdentity` with timezone, language, languages, lat/long, accuracy, claimed OS; reusable across profiles.
- **Cross-surface agreement.** Timezone must match the exit geography; Accept-Language must match the geo; the claimed OS must match the platform and WebGL. **Hollow (auto-fix):** aligns timezone and Accept-Language to the GeoIdentity; resolves a coherent target OS family for UA/WebGL parity.
- **Accuracy radius realism.** A GPS coordinate with implausible precision or implausible radius is a signal. **Hollow (identity core):** `accuracy_metres` with a sensible default.
- **Locale/timezone propagation to all targets.** Same tab-contradiction problem as UA: every target must receive the geo/locale overrides, not just the launch target. **Hollow (present):** `supervise_overrides` covers this.

**Residual detection surface:** the exit IP's real geography is still observable to the server; WebRTC can leak local topology; the claimed GPS is still claimable by JS. Coherence reduces contradictions; it does not make the exit anonymous.

---

### 2.8 Cookie & storage hygiene

**Goal:** Session state (especially WAF clearance tokens) must be coherent with the current exit identity. A stale clearance token from a different IP is a common trigger for challenge loops.

**Core techniques:**

- **Stale WAF token purge.** Rotating proxies without purging `cf_clearance`, `_abck`, `datadome`, `_px3` etc. causes instant challenge loops. Purge only WAF clearance tokens — not login cookies. **Hollow (present):** selective WAF clearance cookie purge (Phase 8 + auto-fix); **Hollow (design):** Phase 7 import lifecycle and WAF hygiene.
- **Storage parity.** A profile that presents itself as a real browser should have plausible DOM storage; absent or empty storage is reportable. **Hollow (validator):** storage maturity is part of L4; **Hollow (design):** Phase 6 aggregate trust matrix includes storage maturity.
- **Cookie jar provenance & containment.** Cookie operations attach only to the running profile's CDP port and never cross profiles. Import assigns a new profile id; archives are unsigned and treated as untrusted input. **Hollow (present):** per-profile cookie isolation; **Hollow (threat ADR):** cookie isolation, import bounds, unsigned archive treatment.

**Residual detection surface:** the cookie jar itself; any token not purged; any storage the browser exposes. Hygiene reduces contradictions and replay risk; it does not erase the jar.

---

### 2.9 Session & behavioral posture

**Goal:** Even a perfect static fingerprint is betrayed by non-human timing, rigid beaconing, and machine-like interaction rhythms. Behavioral posture is the layer that makes activity look like it came from a person (or at least from something plausible).

**Core techniques:**

- **Beaconing randomization.** Fixed-interval beacons are easy to detect. Jitter, randomized intervals, and plausible sleep windows reduce the signature. **General capability (not Hollow-specific today).**
- **Interaction realism.** Human-like timing on input, scroll, and navigation; avoiding machine-timing patterns that fingerprinting pages infer. **General capability;** the Phase 5 fork explicitly avoids `Runtime.enable` / `Console.enable` in live navigation because those create V8 serialization + timing side channels detectable at r² 0.35–0.80. **Hollow (design):** Phase 5.2 "Never: Runtime.enable / Console.enable CDP domains in live navigation."
- **Cadence discipline.** Activity should be sparse enough to look human and varied enough to avoid a rigid pattern. Over-automation is itself a footprint.
- **Timing resolution considerations.** `hasInconsistentTimingResolution` and related timing side channels are instrumentable; the fork's CDP-bisection suite targets zero page-visible leaks with r² < 0.1. **Hollow (design):** Phase 5.4 CDP-bisection leak suite.

**Residual detection surface:** timing on the wire; interaction sequences; any automation that the behavioral model catches. This is the hardest layer to perfect because it requires the activity itself to be plausible, not just the browser.

---

### 2.10 Infrastructure & C2 footprint

**Goal:** The infrastructure that hosts and routes activity must not itself become the identifying fingerprint. Exit-IP correlation, C2 pattern repetition, and observable infrastructure are the failure modes.

**Core techniques:**

- **Redirectors / proxy chains.** The visible endpoint should not be the actual operator's infrastructure. Redirectors break the direct link between activity and origin.
- **Domain fronting / cover channels (where viable).** Use legitimate-looking traffic patterns and destinations to hide intent. Viability depends heavily on the target's network visibility and the providers involved.
- **Resolver & DNS hygiene.** DNS queries must not leak the real topology or contradict the claimed geo. Remote DNS and DNS leak resistance are basic. **Hollow (present):** host-resolver rules so host DNS does not see browsed names; fail-closed proxy/DNS.
- **Log posture on infrastructure.** The operator's own infrastructure should not retain logs that create a persistent, correlable record. Memory-only, short TTL, and no-log where viable.
- **Exit-IP collision avoidance.** Two identities sharing an exit IP is a correlation signal. **Hollow (design):** Phase 3.3 workspace collision module; G6 penalizes shared dedicated exit IPs.
- **C2 pattern variation.** Command intervals, payload sizes, and channel use should not repeat rigidly. Pattern repetition across campaigns is a strong correlator.

**Residual detection surface:** the visible endpoint, the ASN, the timing, any immutable infrastructure log, the pattern of activity over time. Infrastructure footprint is often the most durable and the hardest to erase retroactively.

---

### 2.11 On-target artifact discipline

**Goal:** Once on target, minimize what persists — on disk, in logs, in the registry, in timelines — and maximize what is ephemeral or recoverable only with difficulty.

**Core techniques:**

- **Memory-only / fileless where viable.** Prefer in-memory execution and avoid writing to disk. Where disk writes are unavoidable, minimize scope and clean up.
- **Living-off-the-land.** Use tools already on the target to reduce introduced artifacts. LoL reduces the "new binary" signal but introduces its own usage patterns.
- **Cleanup with discipline.** Remove files, clear relevant logs where possible, and avoid leaving a tidy "nothing here" scene that itself looks engineered. Over-cleaning is a signal.
- **Timeline confusion.** Activity that spans and blurs timelines is harder to reconstruct than a clean, isolated burst. Planting plausible prior/later activity is a misdirection technique (see 2.12).
- **Profile & registry residue.** Browser profile dirt, registry keys, scheduled tasks, services, and startup entries all persist. Each must be accounted for in the exfiltration/cleanup plan.

**Residual detection surface:** forensic artifacts are durable and often findable even after cleanup. The target is to reduce and obscure, not to guarantee invisibility. Over-cleaning is itself a forensic signal.

---

### 2.12 Counter-forensic & misdirection

**Goal:** Make activity hard to attribute, hard to correlate across incidents, and hard to reconstruct into a clean narrative. This is the meta-layer that sits above the others.

**Core techniques:**

- **Correlation breakage.** Ensure that fragments of activity across time, space, and surface cannot be linked back to a single origin. This means exit-IP rotation, identity separation, and avoiding reused distinctive values.
- **Plausible noise.** Blending into legitimate background traffic and activity is better than standing out as "nothing." A profile that looks like an ordinary user is harder to single out than one that looks carefully sanitized.
- **Evidence ambiguity.** Leave room for alternative explanations. Ambiguous artifacts are harder to act on than clean ones.
- **Pattern-of-life disruption.** Avoid repeating distinctive behavioral patterns across campaigns. Pattern-of-life analysis is a powerful correlator.
- **Misdirection without destruction.** Plant plausible but non-incriminating noise rather than destroying evidence (which is itself a signal). Never destroy what you can use.

**Residual detection surface:** misdirection is hardest to prove and easiest to get wrong. Poor misdirection is more damaging than none.

---

## 4. Cross-cutting failure modes

Footprint antidetect fails in ways that cut across layers. These are the patterns to watch regardless of which technique you apply.

### 4.1 Contradiction is detectable, not invisible

A browser that lies about the GPU but tells the truth about the platform contradicts itself; a UA swap that leaves stale client hints contradicts itself; a residential exit in one country paired with a US timezone contradicts itself. **Hollow (auto-fix):** `audit_coherence` resolves these by adjusting the profile to a self-consistent target OS family and forcing cross-surface agreement. **Hollow (validator):** cross-surface fatal checks (`os.platform_ua_mismatch`, `os.client_hints_ua_mismatch`, `os.override_conflicts`, `geo.*_mismatch`) exist precisely because contradictions are the most reportable surface.

The design lesson in `supervise_overrides` is concrete: a partial tab override applied only to the launch target leaves every later tab reporting the host's real identity. The browser then contradicts itself across tabs — which is exactly what fingerprinting pages test for. The trap is that a partial override *creates* the contradiction it was meant to prevent.

### 4.2 Uniqueness amplification vs. platitude

Over-customization is its own trap. A "stealth" browser with a unique UA, a unique GPU string, a unique screen size, and a unique entropy seed is more detectable than a crowd-blended one with these properties set to common values. The goal is not to be *special*; it is to be *common and coherent*. **Hollow (identity core):** `default_*` values (e.g. `default_hardware_concurrency` → 8, `default_device_memory` → 8, OS-matched default WebGL) are chosen for crowd-platitude, not uniqueness. `noiseSeed` gives per-profile uniqueness *within* a plausible envelope.

### 4.3 Persistence accumulation

Cookies, storage, DNS cache, proxy logs, and activity history accumulate over time. A single clean session is cheap; accumulated state becomes a correlable record. Cookie isolation, WAF purge, memory-first posture, and log hygiene on the operator's own infrastructure are the mitigations. Each has limits: you cannot purge what you do not control.

### 4.4 The invisible automation footprint

Even when static markers are hidden, behavioral and timing side channels remain. The Phase 5 fork's design is explicit: `Runtime.enable` / `Console.enable` in live navigation create V8 serialization + timing side channels detectable at r² 0.35–0.80, so those CDP domains are excluded from live navigation and replaced by page-visible-only instrumentation with r² < 0.1 leakage targets. **Hollow (design): Phase 5.2, Phase 5.4.**

### 4.5 Behavioral betrayal

A perfect static fingerprint is still betrayed by rigid beaconing, machine-timing, and non-human interaction rhythms. This is the layer least amenable to a product feature and most dependent on operational discipline. Exit-IP rotation, identity separation, cadence variation, and interaction realism are the work; none is a toggle.

### 4.6 Infrastructure as the durable fingerprint

The most durable footprint is often not the browser's but the operator's: the exit IP, the ASN, the proxy provider, the C2 channel, the pattern of infrastructure over time. Browser-level antidetect means little if the infrastructure is uniquely identifiable or logs are retained. This is why redirectors, resolver hygiene, exit-IP collision avoidance, and no-log posture are core, not optional.

---

## 5. Coherence vs. stealth: the structural tension

There is a structural tension between making a profile *internally coherent* and making it *undetectable*.

Coherence is about the profile's own surfaces agreeing: UA with platform, platform with GPU, timezone with geo, geo with exit, client hints with UA, storage with expectation, automation markers with state. A coherent profile contradicts itself as little as possible. This is the core of the drift model and the validator: each check is a potential contradiction being tested.

Stealth is about whether the profile is *detectable at all* by an external adversary with proprietary techniques — anti-bot systems, ML-based bot scoring, passive fingerprinting at scale. Coherence is necessary for stealth but not sufficient. You can be perfectly coherent and still be flagged by a system whose signals you cannot see.

The antidetect move against that is the observable-correlation-matrix: feed only the signals a defender can actually see — exit IP, TLS/QUIC, JS-exposed properties, timing, infrastructure logs — into the coherence model and minimize them, both individually and in how they correlate with each other and across time. Enforced friction (challenges, CAPTCHAs, token rotations) and timeouts are observable and feedable; silent shadow scores and backend ML verdicts are not. This is the ceiling: the posture can optimize the observable; it cannot optimize the unobservable. Working the observable hard is the capability; pretending to optimize the unobservable is not.

This is the Phase 5 boundary captured in the Project Atlas integration doc: Browser Core is the fork where native stealth depth lives (browser-process-only patches, passive-observer cross-tab consistency, memory-only mode, closed-source, verified match to live Chrome internal state); the shipped product is CDP-level concealment plus the diagnostic validator measuring coherence.

---

## 6. Composition in practice

A mature posture composes the layers, not in isolation. A representative composition:

1. **Establish the geo identity first.** Choose a GeoIdentity (timezone, language, GPS, claimed OS) that is coherent and reusable. This is the expensive-to-construct axis; reuse it.
2. **Pick an exit that matches the geo.** Residential/mobile in the right geography, not a datacenter, not a contradictory ASN. Stage 0 local veto catches gross mismatches; the pre-launch echo probe confirms the exit actually matches.
3. **Lock the route and verify.** Remote DNS, WebRTC/QUIC suppression, and the one-round-trip probe (IP/DNS/WebRTC/TCP OS/JA4/H2/H3/RTT) confirm the exit is what the profile claims before the browser runs.
4. **Build the browser identity for the claimed OS.** UA, platform, client hints, WebGL, screen, hardwareConcurrency, deviceMemory, locale, timezone — all chosen to be coherent with the GeoIdentity's claimed OS and with each other. Auto-fix drives this selection when absent.
5. **Verify coherence before activity.** Run the validator's cross-surface checks; let auto-fix resolve contradictions (proxy lock, automation concealment, geo/locale sync, OS-matched UA/WebGL parity, entropy seed, WAF purge). **Hollow (present):** `auto_fix_coherence`.
6. **Purge stale WAF/authentication tokens.** Selective WAF clearance purge on proxy rotation; keep login/auth cookies. **Hollow (present):** selective purge.
7. **Run with plausible behavior.** Randomized beaconing, human-like interaction timing, sparse and varied cadence. Over-automation is a footprint.
8. **Keep infrastructure disjoint and ephemeral.** Exit-IP rotation, identity separation, no-log or short-TTL infrastructure, redirectors where viable. Never let one identity's exit be another's.

Each step reduces a surface; the residual is the sum of the uncleansed surfaces, not any one.

---

## 7. Capability map: Hollow and above

| Capability | Status in Hollow | Where |
|---|---|---|
| Custom/override UA + client hints | Present | profile settings |
| Supervise overrides (live-recoverable, tab-contradiction-safe) | Present | `supervise_overrides` (`crates/gateway/src/overrides.rs`) |
| Per-profile locale + accept languages | Present | profile settings |
| Per-profile timezone override + proxy-geo sync | Present | profile settings; auto-fix |
| Per-profile screen width/height | Present | profile settings; validator |
| GeoIdentity as a reusable entity (timezone, language, GPS, accuracy, claimed OS) | Present | `GeoIdentity`; `ClaimedOs` (core identity.rs) |
| ClaimedOs defaults: WebGL strings, UA, navigator.* parity per OS | Present | `core/identity.rs` defaults |
| Per-profile hardwareConcurrency + deviceMemory | Present | profile settings; identity core options |
| Custom WebGL vendor/renderer per profile | Present | profile settings |
| Client hints (`Sec-CH-UA-*`) coverage + browser-surface UA override | Present (design/marketing) | webdriver masking suite |
| Canvas/Audio/ClientRects/MediaDevices noise via 64-bit `noiseSeed` | Present | overrides; identity core |
| Deterministic entropy across pages/iframes/workers | Claim (design/marketing) | overrides + identity core |
| `Function.prototype.toString` cloaking | Claim (design/marketing) | overrides; fork is the native depth home |
| `media_devices_spoof` | Present | overrides |
| Touch emulation for mobile (`setTouchEmulationEnabled`) | Present | overrides |
| `navigator.webdriver` = `false`; document `webdriver` attribute cleared | Present (design/marketing) | webdriver masking suite |
| `cdc_` global property mutation removal | Present (design/marketing) | webdriver masking suite |
| Automation globals/properties wipe | Present (design/marketing) | webdriver masking suite |
| Headless flag suppression in UA + UA-brands | Present (design/marketing) | webdriver masking suite |
| WebRTC UDP & QUIC suppression | Present (claim) | network-surface claim in marketing + proxy design |
| Audio spoofing via per-profile noise seed (Canvas 2D/Audio/ClientRects drift) | Present (design/marketing) | overrides; identity core; 64-bit noiseSeed |
| WebRTC host-resolver rules (host DNS does not see browsed names); fail-closed proxy/DNS | Present | proxy crate; geo.rs; host-resolver rules; threat ADR |
| Per-profile SOCKS5h / HTTP CONNECT proxies; encrypted creds | Present | proxy crate; geo.rs |
| Pre-launch echo probe (IP/DNS/WebRTC/TCP OS/JA4/H2/H3/RTT) | Design (Phase 4.4.6) | Phase 4 proxy/IP intelligence |
| JA4/GREASE/PQ/H2-H3 framing/p0f/RTT physics verification | Design (Phase 4.4) | Phase 4 echo verification |
| Stage 0 local veto (Tor exits, cloud CIDRs, known proxy ASNs) | Design (Phase 4) | Phase 4 Stage 0 local veto |
| Workspace exit-IP collision checks | Design (Phase 3.3) | collision module G6 |
| Browser-core fork for native stealth masking + passive observers | Design (Phase 5) | Phase 5 fork strategy; not shipped today |
| Behavioral/posture discipline, C2/infrastructure footprint discipline | General (not product-specific) | operator discipline; not a Hollow feature |

---

## 8. What good looks like, and what it isn't

**Good:** a profile whose every observable surface is plausible for the claimed identity, internally coherent, and consistent with the exit and with the activity's behavior and infrastructure. Contradictions are minimized; uniqueness is crowd-blended where it matters; persistence is minimized where it can be; activity looks plausible.

**Not good:** a profile with a perfect UA but a mismatched GPU, a residential exit with a torrent of rigid beacons, a coherent browser whose infrastructure logs everything, or a "stealth-certified" claim that the validator never made. None of those is antidetect; all of them are footprint.

**The ceiling:** enforced friction (challenges, CAPTCHAs, token rotations) is observable; silent shadow scores and backend ML verdicts are not. Feed only what's observable into the matrix. This is the Phase 5 boundary captured explicitly: "enforced friction is observable; silent shadow scores ... are NOT."

---

## 9. Appendix: the honest inventory of what any antidetect posture always leaves

- The exit IP and its ASN, observable to every server you contact.
- The TLS/QUIC handshake, observable to the server and passive observers on the path.
- The browser's JS-exposed properties on every page that queries them.
- Timing on the wire and in interaction, observable to behavioral models.
- The infrastructure's own logs and patterns, if any are kept.
- Any cookie/token/storage state not cleaned, which persists and can be replayed.
- The activity pattern over time, which correlates across incidents.

The posture reduces, obscures, and breaks correlation. It does not erase. Treating it as erasure is the most common and most damaging mistake.
