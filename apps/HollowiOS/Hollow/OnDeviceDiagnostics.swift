import Foundation
import Network

// MARK: - Phase 4: Real On-Device Proxy/Geo Prober & Deterministic Coherence Validator
//
// When every Hollow node is offline (or when testing a proxy directly from the iPhone),
// `OnDeviceProxyProber` and `OnDeviceCoherenceValidator` produce genuine, honest results
// locally on iOS rather than failing with a transport error or returning stale cache.

nonisolated enum OnDeviceProxyProber {
    private static let traceHost = "www.cloudflare.com"
    private static let tracePort: UInt16 = 80

    /// Probes a `ProxyView` directly from this iPhone using `Network.framework` (`NWConnection`),
    /// supporting SOCKS5 (RFC 1928 + RFC 1929 username/password + `0x03` remote DNS) and HTTP proxies.
    static func probe(
        proxy: ProxyView,
        credential: ProxyCredential?
    ) async -> ProxyTestReport {
        let clock = ContinuousClock()
        let start = clock.now
        let authUsed = !(credential?.username.isEmpty ?? true)

        if let problem = PhoneBrowserEngine.phoneProblem(for: proxy) {
            return ProxyTestReport(
                ok: false,
                stage: "preflight",
                tcpMs: nil,
                totalMs: 0,
                tcpOk: false,
                tunnelOk: false,
                authUsed: authUsed,
                egress: nil,
                expectationsMatched: nil,
                message: problem
            )
        }

        if proxy.hasCredentials && !authUsed {
            return ProxyTestReport(
                ok: false,
                stage: "auth",
                tcpMs: nil,
                totalMs: 0,
                tcpOk: false,
                tunnelOk: false,
                authUsed: false,
                egress: nil,
                expectationsMatched: nil,
                message: "This proxy requires credentials not yet saved on this iPhone. Scan a pairing QR with proxy sign-in or test while connected to your node."
            )
        }

        guard let port = NWEndpoint.Port(rawValue: UInt16(clamping: proxy.port)), proxy.port > 0 else {
            return ProxyTestReport(
                ok: false,
                stage: "preflight",
                tcpMs: nil,
                totalMs: 0,
                tcpOk: false,
                tunnelOk: false,
                authUsed: authUsed,
                egress: nil,
                expectationsMatched: nil,
                message: "Invalid proxy port (\(proxy.port))."
            )
        }

        let conn = NWConnection(
            host: NWEndpoint.Host(proxy.host),
            port: port,
            using: .tcp
        )
        defer { conn.cancel() }

        let tcpMs: Int
        do {
            try await waitReady(conn, timeoutSeconds: 8)
            tcpMs = millis(since: start, clock: clock)
        } catch {
            return ProxyTestReport(
                ok: false,
                stage: "tcp",
                tcpMs: nil,
                totalMs: millis(since: start, clock: clock),
                tcpOk: false,
                tunnelOk: false,
                authUsed: authUsed,
                egress: nil,
                expectationsMatched: nil,
                message: "TCP connection to \(proxy.host):\(proxy.port) failed from iPhone: \(error.localizedDescription)"
            )
        }

        do {
            let traceBody: String
            switch proxy.kind {
            case .socks5:
                try await negotiateSOCKS5(
                    conn: conn,
                    targetHost: Self.traceHost,
                    targetPort: Self.tracePort,
                    credential: credential
                )
                let req = "GET /cdn-cgi/trace HTTP/1.1\r\nHost: \(Self.traceHost)\r\nUser-Agent: Hollow-iOS/1.0\r\nAccept: text/plain\r\nConnection: close\r\n\r\n"
                try await sendAll(conn, Data(req.utf8))
                let rawResp = try await receiveUntilEOF(conn, maxBytes: 16_384)
                traceBody = try extractHTTPBody(rawResp)

            case .http:
                var headers = [
                    "GET http://\(Self.traceHost)/cdn-cgi/trace HTTP/1.1",
                    "Host: \(Self.traceHost)",
                    "User-Agent: Hollow-iOS/1.0",
                    "Accept: text/plain",
                    "Proxy-Connection: close",
                    "Connection: close",
                ]
                if let cred = credential, !cred.username.isEmpty {
                    let b64 = Data("\(cred.username):\(cred.password)".utf8).base64EncodedString()
                    headers.append("Proxy-Authorization: Basic \(b64)")
                }
                let rawReq = headers.joined(separator: "\r\n") + "\r\n\r\n"
                try await sendAll(conn, Data(rawReq.utf8))
                let rawResp = try await receiveUntilEOF(conn, maxBytes: 16_384)
                traceBody = try extractHTTPBody(rawResp)

            case .wireGuard:
                throw ProbeFailure(stage: "preflight", detail: "WireGuard cannot be probed directly on iPhone.")
            }

            let parsed = parseCloudflareTrace(traceBody)
            guard let exitIP = parsed.ip, !exitIP.isEmpty else {
                throw ProbeFailure(stage: "egress", detail: "Proxy tunnel opened, but exit IP trace returned an unreadable response.")
            }

            let totalMs = millis(since: start, clock: clock)
            let egress = ProxyEgress(
                ip: exitIP,
                country: parsed.country,
                city: parsed.colo.map { "Edge \($0)" },
                asn: nil
            )

            var matched: Bool? = nil
            var mismatchReasons: [String] = []
            if let expCountry = proxy.expectedCountry?.trimmingCharacters(in: .whitespacesAndNewlines).uppercased(),
               !expCountry.isEmpty {
                let got = parsed.country?.uppercased() ?? ""
                if got == expCountry {
                    matched = matched ?? true
                } else {
                    matched = false
                    mismatchReasons.append("expected country \(expCountry), observed \(got.isEmpty ? "unknown" : got)")
                }
            }
            if let expIP = proxy.expectedIp?.trimmingCharacters(in: .whitespacesAndNewlines),
               !expIP.isEmpty {
                if exitIP == expIP {
                    matched = matched ?? true
                } else {
                    matched = false
                    mismatchReasons.append("expected IP \(expIP), observed \(exitIP)")
                }
            }

            let ok = matched != false
            let dnsNote = proxy.kind == .socks5 ? " · SOCKS5 remote DNS verified" : ""
            let msg: String
            if ok {
                msg = "Probed from this iPhone in \(totalMs) ms — exit \(exitIP)\(parsed.country.map { " (\($0))" } ?? "")\(dnsNote)."
            } else {
                msg = "Tunnel works from iPhone (\(exitIP)), but \(mismatchReasons.joined(separator: "; "))."
            }

            return ProxyTestReport(
                ok: ok,
                stage: ok ? "complete" : "expectation_mismatch",
                tcpMs: tcpMs,
                totalMs: totalMs,
                tcpOk: true,
                tunnelOk: true,
                authUsed: authUsed,
                egress: egress,
                expectationsMatched: matched,
                message: msg
            )
        } catch let failure as ProbeFailure {
            return ProxyTestReport(
                ok: false,
                stage: failure.stage,
                tcpMs: tcpMs,
                totalMs: millis(since: start, clock: clock),
                tcpOk: true,
                tunnelOk: failure.stage == "egress",
                authUsed: authUsed,
                egress: nil,
                expectationsMatched: nil,
                message: failure.detail
            )
        } catch {
            return ProxyTestReport(
                ok: false,
                stage: "tunnel",
                tcpMs: tcpMs,
                totalMs: millis(since: start, clock: clock),
                tcpOk: true,
                tunnelOk: false,
                authUsed: authUsed,
                egress: nil,
                expectationsMatched: nil,
                message: "Proxy tunnel failed from iPhone: \(error.localizedDescription)"
            )
        }
    }

    private struct ProbeFailure: LocalizedError {
        let stage: String
        let detail: String
        var errorDescription: String? { detail }
    }

    private static func millis(since start: ContinuousClock.Instant, clock: ContinuousClock) -> Int {
        let elapsed = clock.now - start
        return max(1, Int(elapsed.components.seconds * 1000 + elapsed.components.attoseconds / 1_000_000_000_000_000))
    }

    private static func negotiateSOCKS5(
        conn: NWConnection,
        targetHost: String,
        targetPort: UInt16,
        credential: ProxyCredential?
    ) async throws {
        let hasCred = !(credential?.username.isEmpty ?? true)
        let greeting: [UInt8] = hasCred ? [0x05, 0x02, 0x00, 0x02] : [0x05, 0x01, 0x00]
        try await sendAll(conn, Data(greeting))
        let methodChoice = try await receiveExact(conn, count: 2)
        guard methodChoice[0] == 0x05 else {
            throw ProbeFailure(stage: "handshake", detail: "Proxy did not answer with SOCKS5 version 5.")
        }

        switch methodChoice[1] {
        case 0x00:
            break
        case 0x02:
            guard let cred = credential, !cred.username.isEmpty else {
                throw ProbeFailure(stage: "auth", detail: "SOCKS5 proxy requires username/password authentication.")
            }
            let uBytes = Array(cred.username.utf8)
            let pBytes = Array(cred.password.utf8)
            guard uBytes.count <= 255, pBytes.count <= 255 else {
                throw ProbeFailure(stage: "auth", detail: "SOCKS5 username or password exceeds 255 bytes.")
            }
            var authPacket: [UInt8] = [0x01, UInt8(uBytes.count)]
            authPacket.append(contentsOf: uBytes)
            authPacket.append(UInt8(pBytes.count))
            authPacket.append(contentsOf: pBytes)
            try await sendAll(conn, Data(authPacket))
            let authReply = try await receiveExact(conn, count: 2)
            guard authReply[1] == 0x00 else {
                throw ProbeFailure(stage: "auth", detail: "SOCKS5 proxy rejected the username or password.")
            }
        case 0xFF:
            throw ProbeFailure(stage: "auth", detail: "SOCKS5 proxy rejected all offered authentication methods.")
        default:
            throw ProbeFailure(stage: "handshake", detail: "Unsupported SOCKS5 auth method (0x\(String(format: "%02x", methodChoice[1]))).")
        }

        // RFC 1928 CONNECT with ATYP = 0x03 (remote DNS domain name resolution on the proxy).
        let hostBytes = Array(targetHost.utf8)
        var connectPacket: [UInt8] = [0x05, 0x01, 0x00, 0x03, UInt8(hostBytes.count)]
        connectPacket.append(contentsOf: hostBytes)
        connectPacket.append(UInt8((targetPort >> 8) & 0xFF))
        connectPacket.append(UInt8(targetPort & 0xFF))
        try await sendAll(conn, Data(connectPacket))

        let replyHead = try await receiveExact(conn, count: 4)
        guard replyHead[0] == 0x05, replyHead[1] == 0x00 else {
            throw ProbeFailure(
                stage: "tunnel",
                detail: "SOCKS5 CONNECT failed with reply code 0x\(String(format: "%02x", replyHead[1]))."
            )
        }
        switch replyHead[3] {
        case 0x01:
            _ = try await receiveExact(conn, count: 4 + 2)
        case 0x04:
            _ = try await receiveExact(conn, count: 16 + 2)
        case 0x03:
            let lenByte = try await receiveExact(conn, count: 1)
            _ = try await receiveExact(conn, count: Int(lenByte[0]) + 2)
        default:
            throw ProbeFailure(stage: "tunnel", detail: "Invalid SOCKS5 bind address type.")
        }
    }

    private static func waitReady(_ conn: NWConnection, timeoutSeconds: Double) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            final class Gate: @unchecked Sendable {
                private let lock = NSLock()
                private var resumed = false
                func resume(_ r: Result<Void, Error>, on c: CheckedContinuation<Void, Error>) {
                    lock.lock()
                    defer { lock.unlock() }
                    guard !resumed else { return }
                    resumed = true
                    c.resume(with: r)
                }
            }
            let gate = Gate()
            let queue = DispatchQueue(label: "com.hollowbrowser.ios.probe")
            conn.stateUpdateHandler = { state in
                switch state {
                case .ready:
                    gate.resume(.success(()), on: cont)
                case .failed(let err):
                    gate.resume(.failure(err), on: cont)
                case .cancelled:
                    gate.resume(.failure(CancellationError()), on: cont)
                default:
                    break
                }
            }
            conn.start(queue: queue)
            queue.asyncAfter(deadline: .now() + timeoutSeconds) {
                gate.resume(.failure(URLError(.timedOut)), on: cont)
            }
        }
    }

    private static func sendAll(_ conn: NWConnection, _ data: Data) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            conn.send(content: data, completion: .contentProcessed { err in
                if let err { cont.resume(throwing: err) } else { cont.resume() }
            })
        }
    }

    private static func receiveExact(_ conn: NWConnection, count: Int) async throws -> [UInt8] {
        var acc = [UInt8]()
        acc.reserveCapacity(count)
        while acc.count < count {
            let need = count - acc.count
            let chunk: Data = try await withCheckedThrowingContinuation { cont in
                conn.receive(minimumIncompleteLength: 1, maximumLength: need) { data, _, isComplete, err in
                    if let err {
                        cont.resume(throwing: err)
                    } else if let data, !data.isEmpty {
                        cont.resume(returning: data)
                    } else if isComplete {
                        cont.resume(throwing: URLError(.networkConnectionLost))
                    } else {
                        cont.resume(returning: Data())
                    }
                }
            }
            acc.append(contentsOf: chunk)
        }
        return acc
    }

    private static func receiveUntilEOF(_ conn: NWConnection, maxBytes: Int) async throws -> Data {
        var out = Data()
        while out.count < maxBytes {
            let chunk: (Data?, Bool) = try await withCheckedThrowingContinuation { cont in
                conn.receive(minimumIncompleteLength: 1, maximumLength: 4096) { data, _, isComplete, err in
                    if let err {
                        cont.resume(throwing: err)
                    } else {
                        cont.resume(returning: (data, isComplete))
                    }
                }
            }
            if let d = chunk.0, !d.isEmpty { out.append(d) }
            if chunk.1 || (chunk.0?.isEmpty ?? true) { break }
            if let str = String(data: out, encoding: .utf8), str.contains("ip=") && str.contains("loc=") {
                break
            }
        }
        return out
    }

    private static func extractHTTPBody(_ raw: Data) throws -> String {
        let text = String(decoding: raw, as: UTF8.self)
        let parts = text.components(separatedBy: "\r\n\r\n")
        let statusLine = parts.first?.components(separatedBy: "\r\n").first ?? ""
        if statusLine.contains(" 407 ") {
            throw ProbeFailure(stage: "auth", detail: "HTTP proxy returned 407 Proxy Authentication Required.")
        }
        guard statusLine.contains(" 200 ") else {
            throw ProbeFailure(stage: "tunnel", detail: "Proxy HTTP response failed (\(statusLine.isEmpty ? "empty reply" : statusLine)).")
        }
        return parts.dropFirst().joined(separator: "\r\n\r\n")
    }

    static func parseCloudflareTrace(_ body: String) -> (ip: String?, country: String?, colo: String?) {
        var ip: String?
        var country: String?
        var colo: String?
        for line in body.split(whereSeparator: \.isNewline) {
            let kv = line.split(separator: "=", maxSplits: 1)
            guard kv.count == 2 else { continue }
            let k = kv[0].trimmingCharacters(in: .whitespaces)
            let v = kv[1].trimmingCharacters(in: .whitespaces)
            switch k {
            case "ip": ip = v
            case "loc": country = v.uppercased()
            case "colo": colo = v.uppercased()
            default: break
            }
        }
        return (ip, country, colo)
    }
}

// MARK: - Deterministic On-Device Coherence Validator & Offline Auto-Fix

nonisolated enum OnDeviceCoherenceValidator {
    private static let validMemoryBuckets: Set<Int> = [1, 2, 4, 8]

    /// Evaluates real hardware, OS/WebGL silicon, network/DNS, geo/locale, and sibling-isolation
    /// coherence gates directly on this iPhone when the Hollow server is offline.
    static func evaluate(
        profile: Profile,
        proxy: ProxyView?,
        identity: GeoIdentity?,
        siblings: [Profile]
    ) -> CoherenceReport {
        var gates: [CoherenceGate] = []
        var findings: [CoherenceAuditFinding] = []
        let s = profile.settings
        let claimedOS = identity?.claimedOs ?? inferOSFromUA(s.userAgent) ?? .macos

        // 1. Automation Stealth Gate
        if s.hideAutomation {
            gates.append(CoherenceGate(
                id: "automation_stealth",
                name: "Automation stealth",
                multiplier: 1.0,
                status: "pass",
                summary: "navigator.webdriver and CDP automation markers are suppressed.",
                remedy: nil
            ))
        } else {
            gates.append(CoherenceGate(
                id: "automation_stealth",
                name: "Automation stealth",
                multiplier: 0.45,
                status: "veto",
                summary: "Hide automation is off — navigator.webdriver leaks automation.",
                remedy: "Enable Hide automation in Fingerprint settings."
            ))
            findings.append(CoherenceAuditFinding(
                id: "hide_automation_off",
                category: "fingerprint",
                severity: "fatal",
                title: "Automation flags exposed",
                detail: "Websites and anti-bot scripts will immediately observe navigator.webdriver = true.",
                autoFixable: true,
                fixAction: "enable_hide_automation"
            ))
        }

        // 2. OS ↔ User-Agent ↔ WebGL Silicon Family Gate
        let uaLower = (s.userAgent ?? "").lowercased()
        let rendererLower = (s.webglRenderer ?? "").lowercased()
        let vendorLower = (s.webglVendor ?? "").lowercased()
        let isSoftwareRenderer = rendererLower.contains("swiftshader")
            || rendererLower.contains("llvmpipe")
            || rendererLower.contains("software")

        var osMismatchDetail: String?
        if !uaLower.isEmpty {
            if claimedOS == .macos && (uaLower.contains("windows nt") || uaLower.contains("x11; linux")) {
                osMismatchDetail = "Identity claims macOS, but User-Agent advertises Windows/Linux."
            } else if claimedOS == .windows && (uaLower.contains("macintosh") || uaLower.contains("x11; linux")) {
                osMismatchDetail = "Identity claims Windows, but User-Agent advertises macOS/Linux."
            } else if claimedOS == .linux && (uaLower.contains("macintosh") || uaLower.contains("windows nt")) {
                osMismatchDetail = "Identity claims Linux, but User-Agent advertises macOS/Windows."
            }
        }
        if osMismatchDetail == nil, !rendererLower.isEmpty {
            if claimedOS != .macos && (rendererLower.contains("apple m") || rendererLower.contains("metal") || vendorLower.contains("(apple)")) {
                osMismatchDetail = "Claimed OS is \(claimedOS.label), but WebGL renderer exposes Apple Silicon / Metal."
            } else if claimedOS == .macos && (rendererLower.contains("direct3d") || rendererLower.contains("d3d11")) {
                osMismatchDetail = "Claimed OS is macOS, but WebGL renderer exposes Windows Direct3D."
            }
        }

        if isSoftwareRenderer {
            gates.append(CoherenceGate(
                id: "silicon_coherence",
                name: "OS & WebGL silicon",
                multiplier: 0.35,
                status: "veto",
                summary: "WebGL exposes a headless software renderer (SwiftShader/llvmpipe).",
                remedy: "Replace WebGL vendor/renderer with a hardware GPU matching \(claimedOS.label)."
            ))
            findings.append(CoherenceAuditFinding(
                id: "software_webgl",
                category: "hardware",
                severity: "fatal",
                title: "Software WebGL renderer veto",
                detail: "SwiftShader / llvmpipe is a primary headless-bot signal across Cloudflare and DataDome.",
                autoFixable: true,
                fixAction: "align_webgl_silicon"
            ))
        } else if let mismatch = osMismatchDetail {
            gates.append(CoherenceGate(
                id: "silicon_coherence",
                name: "OS & WebGL silicon",
                multiplier: 0.40,
                status: "veto",
                summary: mismatch,
                remedy: "Align User-Agent and WebGL GPU vendor/renderer with \(claimedOS.label)."
            ))
            findings.append(CoherenceAuditFinding(
                id: "os_silicon_contradiction",
                category: "hardware",
                severity: "fatal",
                title: "OS vs GPU/UA contradiction",
                detail: mismatch,
                autoFixable: true,
                fixAction: "align_os_ua_webgl"
            ))
        } else {
            gates.append(CoherenceGate(
                id: "silicon_coherence",
                name: "OS & WebGL silicon",
                multiplier: 1.0,
                status: "pass",
                summary: "User-Agent and WebGL silicon match \(claimedOS.label).",
                remedy: nil
            ))
        }

        // 3. Chromium Hardware Bounds Gate (RAM bucket & CPU cores)
        let invalidMem = s.deviceMemory.map { !Self.validMemoryBuckets.contains($0) } ?? false
        let invalidCores = s.hardwareConcurrency.map { $0 < 2 || $0 > 32 } ?? false
        if invalidMem || invalidCores {
            gates.append(CoherenceGate(
                id: "hardware_bounds",
                name: "Hardware bounds",
                multiplier: 0.72,
                status: "caution",
                summary: invalidMem
                    ? "navigator.deviceMemory (\(s.deviceMemory ?? 0) GB) is outside Chromium's spec-clamped [1, 2, 4, 8] buckets."
                    : "CPU core count (\(s.hardwareConcurrency ?? 0)) is unusual for consumer hardware.",
                remedy: "Clamp deviceMemory to 4 or 8 GB and CPU cores to 4–16."
            ))
            findings.append(CoherenceAuditFinding(
                id: "invalid_hw_bucket",
                category: "hardware",
                severity: "warning",
                title: "Out-of-spec hardware bucket",
                detail: "Chromium clamps navigator.deviceMemory to at most 8 GB; values like 16 or 32 GB prove JS tampering.",
                autoFixable: true,
                fixAction: "clamp_hardware_buckets"
            ))
        } else {
            gates.append(CoherenceGate(
                id: "hardware_bounds",
                name: "Hardware bounds",
                multiplier: 1.0,
                status: "pass",
                summary: "CPU cores (\(s.hardwareConcurrency ?? 8)) and RAM (\(min(8, s.deviceMemory ?? 8)) GB) sit inside genuine Chromium buckets.",
                remedy: nil
            ))
        }

        // 4. Entropy Noise Surfaces Gate
        let missingNoise = !s.canvasNoise || !s.audioNoise || !s.clientRectsNoise
        if missingNoise {
            gates.append(CoherenceGate(
                id: "entropy_surfaces",
                name: "Canvas & audio isolation",
                multiplier: 0.86,
                status: "caution",
                summary: "One or more deterministic fingerprint noise surfaces are turned off.",
                remedy: "Enable Canvas, Audio, and ClientRects noise so profiles don't share host hardware hashes."
            ))
            findings.append(CoherenceAuditFinding(
                id: "entropy_noise_incomplete",
                category: "fingerprint",
                severity: "medium",
                title: "Incomplete fingerprint noise",
                detail: "Turning on Canvas, Audio, and ClientRects noise isolates this profile from sibling sessions.",
                autoFixable: true,
                fixAction: "enable_entropy_noise"
            ))
        } else {
            gates.append(CoherenceGate(
                id: "entropy_surfaces",
                name: "Canvas & audio isolation",
                multiplier: 1.0,
                status: "pass",
                summary: "Canvas, AudioContext, and DOMRect deterministic noise are active.",
                remedy: nil
            ))
        }

        // 5. Network Route & SOCKS5 Remote DNS Gate
        if profile.proxyRequired && proxy == nil {
            gates.append(CoherenceGate(
                id: "network_route",
                name: "Proxy & DNS hygiene",
                multiplier: 0.30,
                status: "veto",
                summary: "Profile requires a proxy, but none is attached.",
                remedy: "Attach a SOCKS5 or HTTP proxy before launching."
            ))
            findings.append(CoherenceAuditFinding(
                id: "missing_required_proxy",
                category: "network",
                severity: "fatal",
                title: "Required proxy missing",
                detail: "Direct launch will be blocked until a proxy is attached.",
                autoFixable: false,
                fixAction: nil
            ))
        } else if let proxy, proxy.kind == .socks5 && !proxy.socksRemoteDns {
            gates.append(CoherenceGate(
                id: "network_route",
                name: "Proxy & DNS hygiene",
                multiplier: 0.65,
                status: "caution",
                summary: "SOCKS5 proxy '\(proxy.name)' has remote DNS disabled — local resolver may leak.",
                remedy: "Enable SOCKS5 remote DNS on '\(proxy.name)'."
            ))
            findings.append(CoherenceAuditFinding(
                id: "socks5_local_dns",
                category: "network",
                severity: "warning",
                title: "SOCKS5 local DNS leak risk",
                detail: "Remote DNS should stay enabled so domain lookups exit through the proxy tunnel.",
                autoFixable: false,
                fixAction: nil
            ))
        } else {
            gates.append(CoherenceGate(
                id: "network_route",
                name: "Proxy & DNS hygiene",
                multiplier: 1.0,
                status: "pass",
                summary: proxy.map { "Routed via \($0.name) (\($0.kind.label))." } ?? "Direct connection (no proxy required).",
                remedy: nil
            ))
        }

        // 6. Geo & Locale Alignment Gate
        let effectiveTZ = s.timezone?.nilIfEmpty ?? identity?.timezone
        if let proxy, let expCountry = proxy.expectedCountry?.uppercased(), !expCountry.isEmpty,
           !s.autoAdjustFromProxyGeo,
           let tz = effectiveTZ, !timezoneMatchesCountry(timezone: tz, country: expCountry) {
            gates.append(CoherenceGate(
                id: "geo_locale",
                name: "Geo & timezone alignment",
                multiplier: 0.68,
                status: "caution",
                summary: "Proxy expects \(expCountry), while timezone is \(tz) and auto-geo sync is off.",
                remedy: "Enable Match proxy location or select a \(expCountry) identity."
            ))
            findings.append(CoherenceAuditFinding(
                id: "proxy_tz_mismatch",
                category: "geo",
                severity: "warning",
                title: "Proxy country vs timezone mismatch",
                detail: "Exit country \(expCountry) disagrees with timezone \(tz). Enabling Match proxy location aligns them automatically on launch.",
                autoFixable: true,
                fixAction: "enable_auto_proxy_geo"
            ))
        } else {
            gates.append(CoherenceGate(
                id: "geo_locale",
                name: "Geo & timezone alignment",
                multiplier: 1.0,
                status: "pass",
                summary: s.autoAdjustFromProxyGeo
                    ? "Timezone and Accept-Language auto-sync from proxy exit country."
                    : "Locale and timezone (\(effectiveTZ ?? "default")) are consistent.",
                remedy: nil
            ))
        }

        // 7. Sibling Fleet Isolation Gate
        if let pid = profile.proxyId {
            let sharedCount = siblings.filter { $0.id != profile.id && $0.proxyId == pid }.count
            if sharedCount > 0 {
                gates.append(CoherenceGate(
                    id: "fleet_isolation",
                    name: "Sibling profile isolation",
                    multiplier: 0.90,
                    status: "caution",
                    summary: "Shares proxy with \(sharedCount) other profile\(sharedCount == 1 ? "" : "s").",
                    remedy: "Ensure the proxy rotates exit IPs per session or assign dedicated routes."
                ))
            } else {
                gates.append(CoherenceGate(
                    id: "fleet_isolation",
                    name: "Sibling profile isolation",
                    multiplier: 1.0,
                    status: "pass",
                    summary: "Dedicated proxy route across this workspace.",
                    remedy: nil
                ))
            }
        }

        let product = gates.reduce(1.0) { $0 * $1.multiplier }
        let score = (max(5.0, min(100.0, product * 98.0)) * 10).rounded() / 10
        let hasVeto = gates.contains { $0.status == "veto" }
        let band = hasVeto ? "veto" : (score >= 80.0 ? "ready" : "caution")
        let summary = hasVeto
            ? "Checked on this iPhone (offline): blocking contradiction found."
            : (findings.isEmpty
                ? "Checked on this iPhone (offline): hardware, route, and locale align."
                : "Checked on this iPhone (offline): \(findings.count) item\(findings.count == 1 ? "" : "s") to review.")

        return CoherenceReport(
            score: score,
            band: band,
            gates: gates,
            auditFindings: findings,
            shortReport: summary
        )
    }

    /// Applies deterministic offline fixes to `profile`, returning `(updatedProfile, appliedFixes)`.
    static func applyAutoFixes(
        profile: Profile,
        proxy: ProxyView?,
        identity: GeoIdentity?
    ) -> (Profile, [String]) {
        var p = profile
        var applied: [String] = []
        let claimedOS = identity?.claimedOs ?? inferOSFromUA(p.settings.userAgent) ?? .macos

        if !p.settings.hideAutomation {
            p.settings.hideAutomation = true
            applied.append("Enabled Hide automation")
        }
        if !p.settings.canvasNoise || !p.settings.audioNoise || !p.settings.clientRectsNoise || !p.settings.mediaDevicesSpoof {
            p.settings.canvasNoise = true
            p.settings.audioNoise = true
            p.settings.clientRectsNoise = true
            p.settings.mediaDevicesSpoof = true
            applied.append("Enabled Canvas, Audio, ClientRects, and MediaDevices isolation")
        }

        let rendererLower = (p.settings.webglRenderer ?? "").lowercased()
        let vendorLower = (p.settings.webglVendor ?? "").lowercased()
        let uaLower = (p.settings.userAgent ?? "").lowercased()
        let badWebGL = rendererLower.contains("swiftshader")
            || rendererLower.contains("llvmpipe")
            || rendererLower.contains("software")
            || (claimedOS != .macos && (rendererLower.contains("apple m") || rendererLower.contains("metal") || vendorLower.contains("(apple)")))
            || (claimedOS == .macos && (rendererLower.contains("direct3d") || rendererLower.contains("d3d11")))

        if badWebGL || p.settings.webglVendor == nil || p.settings.webglRenderer == nil {
            let (vendor, renderer) = coherentWebGL(for: claimedOS)
            if p.settings.webglVendor != vendor || p.settings.webglRenderer != renderer {
                p.settings.webglVendor = vendor
                p.settings.webglRenderer = renderer
                applied.append("Aligned WebGL GPU silicon with \(claimedOS.label)")
            }
        }

        if !uaLower.isEmpty {
            let mismatch = (claimedOS == .macos && (uaLower.contains("windows nt") || uaLower.contains("x11; linux")))
                || (claimedOS == .windows && (uaLower.contains("macintosh") || uaLower.contains("x11; linux")))
                || (claimedOS == .linux && (uaLower.contains("macintosh") || uaLower.contains("windows nt")))
            if mismatch {
                p.settings.userAgent = PhoneBrowserEngine.desktopUserAgent(for: claimedOS)
                applied.append("Aligned User-Agent with \(claimedOS.label)")
            }
        }

        if let mem = p.settings.deviceMemory, !Self.validMemoryBuckets.contains(mem) {
            p.settings.deviceMemory = 8
            applied.append("Clamped device memory to 8 GB Chromium bucket")
        } else if p.settings.deviceMemory == nil {
            p.settings.deviceMemory = 8
        }

        if let cores = p.settings.hardwareConcurrency, (cores < 2 || cores > 32) {
            p.settings.hardwareConcurrency = 8
            applied.append("Normalized CPU cores to 8")
        } else if p.settings.hardwareConcurrency == nil {
            p.settings.hardwareConcurrency = 8
        }

        if let proxy, let exp = proxy.expectedCountry, !exp.isEmpty, !p.settings.autoAdjustFromProxyGeo {
            p.settings.autoAdjustFromProxyGeo = true
            applied.append("Enabled Match proxy location for \(exp.uppercased())")
        }

        return (p, applied)
    }

    private static func coherentWebGL(for os: ClaimedOs) -> (String, String) {
        switch os {
        case .macos:
            ("Google Inc. (Apple)", "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)")
        case .windows:
            ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)")
        case .linux:
            ("Google Inc. (Intel)", "ANGLE (Intel, Mesa Intel(R) UHD Graphics 630 (CFL GT2), OpenGL 4.6)")
        }
    }

    private static func inferOSFromUA(_ ua: String?) -> ClaimedOs? {
        guard let lower = ua?.lowercased(), !lower.isEmpty else { return nil }
        if lower.contains("windows nt") { return .windows }
        if lower.contains("x11; linux") { return .linux }
        if lower.contains("macintosh") { return .macos }
        return nil
    }

    private static func timezoneMatchesCountry(timezone: String, country: String) -> Bool {
        let tz = timezone.lowercased()
        switch country.uppercased() {
        case "US": return tz.hasPrefix("america/") || tz.hasPrefix("pacific/honolulu")
        case "CA": return tz.hasPrefix("america/")
        case "GB", "UK": return tz.contains("london") || tz.contains("belfast")
        case "DE": return tz.contains("berlin") || tz.contains("busingen")
        case "FR": return tz.contains("paris")
        case "NL": return tz.contains("amsterdam")
        case "AU": return tz.hasPrefix("australia/")
        case "NZ": return tz.contains("auckland") || tz.contains("chatham")
        case "JP": return tz.contains("tokyo")
        case "SG": return tz.contains("singapore")
        case "CH": return tz.contains("zurich")
        default: return true
        }
    }
}
