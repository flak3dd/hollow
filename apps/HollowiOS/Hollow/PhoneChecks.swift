import Foundation
import Network
import WebKit
import SwiftUI

// MARK: - IP classification (port of hollow/crates/proxy/src/ip_class.rs)

nonisolated enum IpClass: String, Sendable, Equatable {
    case unknown, residentialOrIsp, mobile, cgnat, hosting, vpnOrProxy, tor, bogonOrPrivate

    var isHighRisk: Bool { self == .hosting || self == .vpnOrProxy || self == .tor }
    var isSharedCarrierNat: Bool { self == .cgnat || self == .mobile }

    var label: String {
        switch self {
        case .unknown: "unknown"
        case .residentialOrIsp: "residential/ISP"
        case .mobile: "mobile carrier"
        case .cgnat: "carrier-grade NAT"
        case .hosting: "datacenter/hosting"
        case .vpnOrProxy: "commercial VPN/proxy"
        case .tor: "Tor exit"
        case .bogonOrPrivate: "private/bogon"
        }
    }
}

nonisolated enum IpClassifier {
    static let torKeywords = ["tor-exit", "tor exit", "torproject", "zwiebelfreunde", "emerald onion",
                              "calyx institute", "artikel10", "f3 netze", "brass horn"]
    static let vpnAsns: Set<UInt32> = [9009, 39351, 147049, 209103, 212238, 60068, 206092, 62639]
    static let vpnKeywords = ["mullvad", "nordvpn", "packethub", "proton ag", "protonvpn", "surfshark", "expressvpn",
                              "private internet access", "datacamp", "m247", "bright data", "luminati", "oxylabs",
                              "smartproxy", "iproyal", "cloudflare warp"]
    static let hostingAsns: Set<UInt32> = [13335, 14061, 14618, 15169, 16276, 16509, 20473, 24940, 28753, 31898, 36352,
                                           396982, 45102, 46606, 51167, 54113, 54825, 60781, 63949, 8075, 12876,
                                           132203, 209242]
    static let hostingKeywords = ["amazon.com", "amazonaws", "aws", "google cloud", "microsoft corporation", "azure",
                                  "digitalocean", "hetzner", "ovh", "vultr", "choopa", "linode", "contabo", "scaleway",
                                  "leaseweb", "oracle corporation", "equinix", "colocrossing", "hostinger", "datacenter",
                                  "data center", "hosting", "colocation", "cloud computing", "vps", "dedibox"]
    static let mobileKeywords = ["t-mobile", "verizon wireless", "at&t mobility", "vodafone", "telstra mobile",
                                 "ee limited", "telefonica o2", "orange mobile", "jio", "airtel", "cellular",
                                 "wireless", "mobility"]

    /// Returns the class and, when a list matched, the rule that matched.
    static func classify(ip: String, asn: String?) -> (IpClass, String?) {
        if let v4 = IPv4Address(ip) {
            let b = [UInt8](v4.rawValue)
            if b[0] == 100 && (b[1] & 0xC0) == 64 { return (.cgnat, "100.64.0.0/10") }
            if isPrivateV4(b) { return (.bogonOrPrivate, "private range") }
        } else if let v6 = IPv6Address(ip) {
            let b = [UInt8](v6.rawValue)
            if b[0..<10].allSatisfy({ $0 == 0 }) && b[10] == 0xFF && b[11] == 0xFF {
                let v4 = Array(b[12..<16])
                if v4[0] == 100 && (v4[1] & 0xC0) == 64 { return (.cgnat, "100.64.0.0/10") }
                if isPrivateV4(v4) { return (.bogonOrPrivate, "private range") }
            } else {
                let allZero = b[0..<15].allSatisfy { $0 == 0 }
                if allZero && (b[15] == 0 || b[15] == 1) { return (.bogonOrPrivate, "private range") }
                if (b[0] & 0xFE) == 0xFC { return (.bogonOrPrivate, "private range") }
                if b[0] == 0xFE && (b[1] & 0xC0) == 0x80 { return (.bogonOrPrivate, "private range") }
            }
        }
        guard let asn, !asn.trimmingCharacters(in: .whitespaces).isEmpty else { return (.unknown, nil) }
        let lower = asn.lowercased()
        let number = extractAsnNumber(asn)
        if let k = torKeywords.first(where: { lower.contains($0) }) { return (.tor, k) }
        if let n = number, vpnAsns.contains(n) { return (.vpnOrProxy, "AS\(n)") }
        if let k = vpnKeywords.first(where: { lower.contains($0) }) { return (.vpnOrProxy, k) }
        if let n = number, hostingAsns.contains(n) { return (.hosting, "AS\(n)") }
        if let k = hostingKeywords.first(where: { lower.contains($0) }) { return (.hosting, k) }
        if let k = mobileKeywords.first(where: { lower.contains($0) }) { return (.mobile, k) }
        return (.residentialOrIsp, nil)
    }

    private static func isPrivateV4(_ b: [UInt8]) -> Bool {
        b[0] == 10 || (b[0] == 172 && (b[1] & 0xF0) == 16) || (b[0] == 192 && b[1] == 168)
            || b[0] == 127 || (b[0] == 169 && b[1] == 254) || b.allSatisfy { $0 == 0 }
    }

    static func extractAsnNumber(_ raw: String) -> UInt32? {
        let tokens = raw.split(whereSeparator: { !($0.isLetter || $0.isNumber) })
        for token in tokens {
            let t = String(token)
            if t.hasPrefix("AS") || t.hasPrefix("as") {
                let digits = t.dropFirst(2)
                if !digits.isEmpty, digits.allSatisfy(\.isASCIIDigit), let n = UInt32(digits) { return n }
            }
        }
        let trimmed = raw.trimmingCharacters(in: .whitespaces)
        if !trimmed.isEmpty, trimmed.allSatisfy(\.isASCIIDigit) { return UInt32(trimmed) }
        return nil
    }
}

private extension Character {
    nonisolated var isASCIIDigit: Bool { ("0"..."9").contains(self) }
}

// MARK: - Proxy probe

nonisolated enum DnsResult: Equatable, Sendable {
    case matches(resolverIp: String, place: String)
    case mismatch(resolverIp: String, place: String, exitCountryName: String)
    case unknown(String)
}

nonisolated struct ProxyProbe: Equatable, Sendable {
    var ip: String
    var country: String?
    var region: String?
    var city: String?
    var timezone: String?
    var org: String?
    var ipClass: IpClass
    var matchedRule: String?
    var latencyMs: Int
    var dns: DnsResult
    var phoneIp: String?
    var expectedCountry: String?
    var proxied: Bool

    var countryMatches: Bool? {
        guard let e = expectedCountry?.trimmingCharacters(in: .whitespaces), !e.isEmpty, let c = country else { return nil }
        return e.uppercased() == c.uppercased()
    }

    /// The proxy answered, but the exit is the phone's own address.
    var passThrough: Bool { proxied && phoneIp != nil && phoneIp == ip }

    var asn: String? {
        guard let org, let n = IpClassifier.extractAsnNumber(org) else { return nil }
        return "AS\(n)"
    }

    var orgName: String? {
        guard let org else { return nil }
        if let first = org.split(separator: " ").first, first.hasPrefix("AS"), first.dropFirst(2).allSatisfy(\.isASCIIDigit) {
            let rest = org.dropFirst(first.count).trimmingCharacters(in: .whitespaces)
            return rest.isEmpty ? nil : rest
        }
        return org
    }

    var place: String {
        [city, region, country].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

nonisolated enum ProxyProber {
    private static let ipinfo = URL(string: "https://ipinfo.io/json")!
    private static let edns = URL(string: "https://edns.ip-api.com/json")!

    private static func session(_ proxy: ProxyConfiguration?) -> URLSession {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = 12
        cfg.timeoutIntervalForResource = 15
        cfg.requestCachePolicy = .reloadIgnoringLocalCacheData
        if let proxy { cfg.proxyConfigurations = [proxy] }
        return URLSession(configuration: cfg)
    }

    private static func ms(_ d: Duration) -> Int {
        Int(d.components.seconds * 1000 + d.components.attoseconds / 1_000_000_000_000_000)
    }

    private static func fetchIpinfo(_ s: URLSession) async throws -> [String: Any] {
        let (data, resp) = try await s.data(from: ipinfo)
        guard let http = resp as? HTTPURLResponse, http.statusCode == 200 else { throw URLError(.badServerResponse) }
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any], obj["ip"] is String else {
            throw URLError(.cannotParseResponse)
        }
        return obj
    }

    /// Connects through the proxy (or directly when nil) and measures where it comes out.
    static func probe(proxy: ProxyConfiguration?, expectedCountry: String?) async throws -> ProxyProbe {
        let s = session(proxy)
        defer { s.finishTasksAndInvalidate() }
        let clock = ContinuousClock()
        let start = clock.now
        let obj = try await fetchIpinfo(s)
        let latency = ms(clock.now - start)
        func str(_ k: String) -> String? {
            guard let v = obj[k] as? String, !v.isEmpty else { return nil }
            return v
        }
        let ip = str("ip") ?? ""
        let org = str("org")
        let (cls, rule) = IpClassifier.classify(ip: ip, asn: org)
        let country = str("country")
        let dns = await dnsCheck(s, exitCountry: country)
        var phoneIp: String?
        if proxy != nil {
            let direct = session(nil)
            phoneIp = (try? await fetchIpinfo(direct))?["ip"] as? String
            direct.finishTasksAndInvalidate()
        }
        return ProxyProbe(ip: ip, country: country, region: str("region"), city: str("city"), timezone: str("timezone"),
                          org: org, ipClass: cls, matchedRule: rule, latencyMs: latency, dns: dns,
                          phoneIp: phoneIp, expectedCountry: expectedCountry, proxied: proxy != nil)
    }

    /// Asks a DNS-echo service which resolver looked up its random host name.
    private static func dnsCheck(_ s: URLSession, exitCountry: String?) async -> DnsResult {
        do {
            let (data, _) = try await s.data(from: edns)
            guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let dns = obj["dns"] as? [String: Any],
                  let geo = dns["geo"] as? String, let rip = dns["ip"] as? String else {
                return .unknown("The DNS test answered in an unexpected format.")
            }
            let resolverCountry = geo.components(separatedBy: " - ").first?.trimmingCharacters(in: .whitespaces) ?? geo
            guard let code = exitCountry,
                  let exitName = Locale(identifier: "en_US").localizedString(forRegionCode: code) else {
                return .unknown("The exit country is unknown, so DNS can't be compared.")
            }
            let a = resolverCountry.lowercased(), b = exitName.lowercased()
            if a == b || a.contains(b) || b.contains(a) { return .matches(resolverIp: rip, place: geo) }
            return .mismatch(resolverIp: rip, place: geo, exitCountryName: exitName)
        } catch {
            return .unknown("The DNS test didn't answer.")
        }
    }
}

// MARK: - Coherence engine (port of hollow/crates/validator/src/coherence.rs)

nonisolated enum CoherenceEngine {
    enum Transport: Sendable { case alignedOrUnprobed, tcpOsMismatch, tlsOrPqSpoofFail }
    enum Anonymizer: Sendable { case cleanOrUnprobed, lowConfidenceCgnat, highRiskProxyOrDatacenter }
    enum GeoAlignment: Sendable { case aligned, minorDrift, mismatchOrLeak }

    struct WafToken: Equatable, Sendable {
        var name: String
        var host: String
        var vendor: String
        var staleCrossIp: Bool
    }

    struct Storage: Equatable, Sendable {
        var totalCookies = 0
        var distinctHosts = 0
        var cookieAgeSpanHours = 0.0
        var updatedCookieCount = 0
        var v20Count = 0
        var burst = false
        var localStorage = false
        var indexedDb = false
        var decoupled = false
        var wafTokens: [WafToken] = []
        var isDayZeroCold = false
        var staleWafCount: Int { wafTokens.filter(\.staleCrossIp).count }
    }

    struct Collision: Equatable, Sendable {
        var sharedEndpoint: String?
        var collidingProfiles: [String] = []
        var isCgnat = false
        var hasCollision: Bool { !isCgnat && !collidingProfiles.isEmpty }
    }

    struct Finding: Equatable, Sendable, Identifiable {
        var id: String
        var category: String
        var severity: String
        var title: String
        var detail: String
        var autoFixable = false
        var fixAction: String? = nil
    }

    struct Input: Sendable {
        var hasProxy = true
        var proxyRequired = true
        var observedEgressIp: String? = "203.0.113.7"
        var transport: Transport = .alignedOrUnprobed
        var anonymizer: Anonymizer = .cleanOrUnprobed
        var geo: GeoAlignment = .aligned
        var staticFatal = 0
        var staticWarning = 0
        var storage = Storage()
        var collision = Collision()
        var dbscDetected = false
        var billingMatchesEgress: Bool? = nil
        var recentFailedAttempts: Int? = nil
        var humanCadenceOr3ds: Bool? = nil
        var cardTermOverride: Double? = nil
        var findings: [Finding] = []
    }

    struct Gate: Equatable, Sendable, Identifiable {
        var id: String
        var name: String
        var multiplier: Double
        var status: String
        var remediationCode: String
        var summary: String
        var remedy: String?
    }

    struct Pillars: Equatable, Sendable {
        var ipNetwork: Double
        var transport: Double
        var browser: Double
        var storage: Double
    }

    struct Output: Equatable, Sendable {
        var score: Double
        var band: String
        var baseline: Double
        var pillars: Pillars
        var gateProduct: Double
        var gates: [Gate]
        var cardTerm: Double
        var findings: [Finding]
        var autoFixableCount: Int
        var shortReport: String
    }

    static func round2(_ v: Double) -> Double { (v * 100).rounded() / 100 }
    static func round4(_ v: Double) -> Double { (v * 10_000).rounded() / 10_000 }

    static func wafVendor(_ name: String) -> String? {
        switch name {
        case "cf_clearance", "__cf_bm", "_cfuvid": return "Cloudflare"
        case "_abck", "bm_sz", "ak_bmsc", "bm_sv", "sec_cpt": return "Akamai"
        case "datadome", "datadome-_zldp", "datadome-_zldt": return "DataDome"
        case "_px3", "_pxvid", "_pxhd", "_pxde": return "HUMAN / PerimeterX"
        case "reese84", "___utmvc": return "Imperva / Incapsula"
        case "aws-waf-token": return "AWS WAF"
        default: break
        }
        if name.hasPrefix("cf_chl_rc_") || name.hasPrefix("__cfseq") { return "Cloudflare" }
        if name.hasPrefix("incap_ses_") || name.hasPrefix("visid_incap_") { return "Imperva / Incapsula" }
        return nil
    }

    private static func gate(_ id: String, _ name: String, _ m: Double, _ status: String, _ code: String,
                             _ summary: String, _ remedy: String? = nil) -> Gate {
        Gate(id: id, name: name, multiplier: m, status: status, remediationCode: code, summary: summary, remedy: remedy)
    }

    static func evaluate(_ input: Input, mode: String = "Offline Pre-Launch") -> Output {
        let s = input.storage
        let staleWaf = s.staleWafCount

        var l1 = 92.0
        if !input.hasProxy { l1 -= 12 } else if !input.proxyRequired { l1 -= 4 }
        if input.hasProxy && input.observedEgressIp == nil { l1 -= 6 }
        switch input.anonymizer {
        case .cleanOrUnprobed: break
        case .lowConfidenceCgnat: l1 -= 6
        case .highRiskProxyOrDatacenter: l1 -= 35
        }
        if input.collision.hasCollision { l1 -= 10 }
        l1 = min(max(l1, 0), 100)

        let l2: Double = switch input.transport {
        case .alignedOrUnprobed: 88
        case .tcpOsMismatch: 52
        case .tlsOrPqSpoofFail: 25
        }

        let fatal = input.staticFatal, warn = input.staticWarning
        let l3 = min(max(96 - Double(fatal) * 35 - Double(warn) * 12, 0), 100)

        var l4: Double = s.isDayZeroCold ? 78 : 86
        if s.cookieAgeSpanHours >= 24 && s.updatedCookieCount > 0 { l4 += 10 }
        if s.localStorage || s.indexedDb { l4 += 4 }
        if s.burst { l4 -= 24 }
        if s.decoupled { l4 -= 20 }
        if s.v20Count > 0 { l4 -= 15 }
        if staleWaf > 0 { l4 -= 28 }
        l4 = min(max(l4, 0), 100)

        let baseline = round2(0.30 * l1 + 0.20 * l2 + 0.25 * l3 + 0.25 * l4)

        let g1: Gate = switch input.transport {
        case .alignedOrUnprobed: gate("G1", "Transport ↔ OS/TLS", 1, "pass", "ok", "No transport-vs-OS contradictions detected.")
        case .tcpOsMismatch: gate("G1", "Transport ↔ OS/TLS", 0.55, "veto", "tcp_os_mismatch",
                                  "Proxy TCP/SYN stack disagrees with the claimed browser OS.",
                                  "Use a proxy whose TCP stack matches the claimed OS.")
        case .tlsOrPqSpoofFail: gate("G1", "Transport ↔ OS/TLS", 0.15, "veto", "tls_pq_mismatch",
                                     "TLS JA4 or post-quantum X25519MLKEM768 handshake contradicts claimed browser.",
                                     "Verify browser kernel build and proxy TLS/QUIC passthrough.")
        }
        let g2: Gate = switch input.anonymizer {
        case .cleanOrUnprobed: gate("G2", "Anonymizer & CGNAT", 1, "pass", "ok", "No high-confidence datacenter, Tor, or burned proxy flags.")
        case .lowConfidenceCgnat: gate("G2", "Anonymizer & CGNAT", 0.95, "pass", "cgnat_attenuated",
                                       "Shared carrier CGNAT exit detected (attenuated to avoid false veto).")
        case .highRiskProxyOrDatacenter: gate("G2", "Anonymizer & CGNAT", 0.35, "veto", "high_risk_exit_ip",
                                              "Exit IP flagged as datacenter, Tor, or high-confidence abused proxy.",
                                              "Rotate to a clean residential or ISP proxy exit before launch.")
        }
        let g3: Gate = switch input.geo {
        case .aligned: gate("G3", "Geo / Locale / WebRTC", 1, "pass", "ok", "Timezone, Accept-Language, and proxy geo settings are aligned.")
        case .minorDrift: gate("G3", "Geo / Locale / WebRTC", 0.85, "caution", "locale_minor_drift",
                               "Proxy country or IANA timezone is unset or only partially matched.",
                               "Attach a Geo Identity or enable 'Match language & timezone to proxy country'.")
        case .mismatchOrLeak: gate("G3", "Geo / Locale / WebRTC", 0.60, "veto", "geo_timezone_mismatch",
                                   "Profile timezone or locale contradicts the attached proxy country/identity.",
                                   "Align named IANA timezone and Accept-Language with the observed proxy exit country.")
        }
        let g4: Gate
        if fatal > 0 {
            g4 = gate("G4", "Tamper & Hardware Parity", 0.20, "veto", "fatal_browser_contradiction",
                      "\(fatal) fatal browser/hardware contradiction(s) detected (UA/platform/GPU/automation).",
                      "Resolve all fatal findings on the Browser and Fingerprint tabs before launch.")
        } else if warn > 0 {
            g4 = gate("G4", "Tamper & Hardware Parity", 0.70, "caution", "browser_warning_drift",
                      "\(warn) browser/hardware warning(s) reported by consistency checks.",
                      "Review the warnings below and apply a coherent Hardware & WebGL Blueprint.")
        } else {
            g4 = gate("G4", "Tamper & Hardware Parity", 1, "pass", "ok", "Browser UA, Client Hints, platform, and WebGL renderer agree.")
        }
        let g5: Gate
        if staleWaf > 0 {
            g5 = gate("G5", "Storage & WAF Token Parity", 0.30, "veto", "stale_waf_tokens",
                      "\(staleWaf) WAF clearance token(s) appear bound to a prior IP route and risk replay detection.",
                      "Run 'Purge Stale WAF Tokens' to clear cf_clearance/_abck/datadome/_px3 without touching login cookies.")
        } else if s.burst || s.decoupled {
            g5 = gate("G5", "Storage & WAF Token Parity", 0.70, "caution", "synthetic_storage_pattern",
                      s.burst ? "Cookie creation timestamps cluster in a <30 min burst (Cookie Robot pattern)."
                              : "Large cookie jar present with empty Local Storage and IndexedDB (import decoupling).",
                      "Warm the profile organically over multiple sessions so DOM storage and update timestamps mature naturally.")
        } else if s.v20Count > 0 {
            g5 = gate("G5", "Storage & WAF Token Parity", 0.75, "caution", "windows_abe_v20_cookies",
                      "\(s.v20Count) Windows App-Bound Encryption (v20) cookie(s) detected; cross-host decryption may fail.",
                      "Re-export cookies via CDP JSON/Netscape format rather than copying raw Windows v20 SQLite files.")
        } else if s.isDayZeroCold {
            g5 = gate("G5", "Storage & WAF Token Parity", 0.90, "pass", "day_zero_cold", "Day-0 cold profile (no cookies or DOM storage yet).")
        } else {
            g5 = gate("G5", "Storage & WAF Token Parity", 1, "pass", "ok",
                      "Storage healthy (\(s.totalCookies) cookies across \(s.distinctHosts) hosts, \(String(format: "%.1f", s.cookieAgeSpanHours))h age span).")
        }
        let ep = input.collision.sharedEndpoint ?? "shared exit"
        let others = input.collision.collidingProfiles.joined(separator: ", ")
        let g6: Gate = input.collision.hasCollision
            ? gate("G6", "Workspace IP Collision", 0.40, "veto", "workspace_ip_collision",
                   "Dedicated exit (\(ep)) is shared with \(input.collision.collidingProfiles.count) other profile(s): \(others).",
                   "Assign a dedicated 1:1 proxy/exit IP to this profile so isolated accounts are not linked.")
            : gate("G6", "Workspace IP Collision", 1, "pass", "ok", "No dedicated exit IP collisions across workspace profiles.")
        let g7: Gate = input.dbscDetected
            ? gate("G7", "DBSC Hardware Portability", 0.85, "caution", "dbsc_non_portable",
                   "DBSC hardware-bound session detected; TPM/Secure Enclave keys do not roam across machines.",
                   "Expect re-authentication on DBSC-enforced sites (~10 min refresh) if launching on a different host.")
            : gate("G7", "DBSC Hardware Portability", 1, "pass", "ok", "No cross-host DBSC hardware-key portability conflicts detected.")
        let g8: Gate = switch input.billingMatchesEgress {
        case .some(false): gate("G8", "Billing–Egress Geo Alignment", 0.45, "veto", "billing_geo_mismatch",
                                "Billing address geo does not match the current egress IP region.",
                                "Use a proxy exit in the billing address region.")
        case .some(true): gate("G8", "Billing–Egress Geo Alignment", 1, "pass", "ok", "Billing address region aligns with the proxy egress geo.")
        case .none: gate("G8", "Billing–Egress Geo Alignment", 1, "pass", "ok", "No card context; billing geo not evaluated.")
        }
        let g9: Gate
        switch input.recentFailedAttempts {
        case .some(let n) where n >= 3:
            g9 = gate("G9", "Attempt Velocity / Cooldown", 0.35, "veto", "attempt_velocity_exceeded",
                      "\(n) consecutive unrecovered failed attempts; exceeds safe velocity threshold.",
                      "Resolve the underlying launch/route failure, then run Auto-Fix Coherence (or launch cleanly) to clear the velocity cooldown.")
        case .some(let n) where n >= 1:
            g9 = gate("G9", "Attempt Velocity / Cooldown", 0.70, "caution", "elevated_attempt_velocity",
                      "\(n) unrecovered failed attempt(s); velocity cooldown dampening active.",
                      "Launch cleanly or click Auto-Fix Coherence to clear the transient velocity cooldown flag.")
        case .some:
            g9 = gate("G9", "Attempt Velocity / Cooldown", 1, "pass", "ok", "No unrecovered failed attempts inside the cooldown window.")
        case .none:
            g9 = gate("G9", "Attempt Velocity / Cooldown", 1, "pass", "ok", "No active velocity cooldown or unrecovered failed attempts.")
        }
        let g10: Gate = switch input.humanCadenceOr3ds {
        case .some(false): gate("G10", "3DS / Human Cadence", 0.55, "caution", "machine_like_cadence_or_3ds_fail",
                                "Machine-like cadence or a failed/challenged 3D Secure step-up.",
                                "Slow the submission rhythm and complete the 3DS challenge before submitting.")
        case .some(true): gate("G10", "3DS / Human Cadence", 1, "pass", "ok", "Step-up passed under a human-looking cadence.")
        case .none: gate("G10", "3DS / Human Cadence", 1, "pass", "ok", "No card context; 3DS/cadence not evaluated.")
        }

        let gates = [g1, g2, g3, g4, g5, g6, g7, g8, g9, g10]
        let product = round4(gates.reduce(1.0) { $0 * $1.multiplier })
        let cardTerm = min(max(input.cardTermOverride ?? 1, 0), 1)
        let score = round2(min(max(baseline * product * cardTerm, 0), 100))
        let band = score >= 75 ? "ready" : score >= 50 ? "caution" : "veto"

        var findings = input.findings
        var seen = Set(findings.map(\.id))
        if staleWaf > 0 && seen.insert("stale_waf_tokens").inserted {
            findings.append(Finding(id: "stale_waf_tokens", category: "storage", severity: "fatal",
                                    title: "Stale cross-IP WAF clearance tokens",
                                    detail: "\(staleWaf) WAF clearance cookie(s) appear bound to a prior egress IP and risk replay blocks.",
                                    autoFixable: true,
                                    fixAction: "Selectively purge stale WAF clearance tokens while preserving site login cookies."))
        }
        if input.collision.hasCollision && seen.insert("workspace_ip_collision").inserted {
            findings.append(Finding(id: "workspace_ip_collision", category: "network", severity: "fatal",
                                    title: "Workspace exit IP collision", detail: "Exit (\(ep)) is shared with: \(others)."))
        }
        func rank(_ s: String) -> Int { s == "fatal" ? 0 : s == "warning" ? 1 : 2 }
        findings = findings.enumerated().sorted {
            rank($0.element.severity) != rank($1.element.severity) ? rank($0.element.severity) < rank($1.element.severity) : $0.offset < $1.offset
        }.map(\.element)

        let autoFix = findings.filter(\.autoFixable).count
        let fCount = findings.filter { $0.severity == "fatal" }.count
        let wCount = findings.filter { $0.severity == "warning" }.count
        let vetoes = gates.filter { $0.status == "veto" }.count
        let cautions = gates.filter { $0.status == "caution" }.count
        var report = "\(String(format: "%.1f", score))/100 (\(band.uppercased()) · \(mode)) — "
        if fCount == 0 && wCount == 0 && vetoes == 0 && cautions == 0 {
            report += "All 10 coherence gates passed with no configuration or hygiene contradictions detected."
        } else {
            report += "\(fCount) fatal, \(wCount) warning(s) across \(vetoes) veto / \(cautions) caution gate(s)."
            let top = findings.filter { $0.severity != "info" }.prefix(3).map(\.title)
            if !top.isEmpty { report += " Top issues: \(top.joined(separator: "; "))." }
            if autoFix > 0 { report += " \(autoFix) issue(s) can be repaired automatically with Quick Fix." }
        }

        return Output(score: score, band: band, baseline: baseline,
                      pillars: Pillars(ipNetwork: round2(l1), transport: round2(l2), browser: round2(l3), storage: round2(l4)),
                      gateProduct: product, gates: gates, cardTerm: cardTerm, findings: findings,
                      autoFixableCount: autoFix, shortReport: report)
    }

    // MARK: Self-test (values from the validator's own test cases)

    static func selfTest() -> [String] {
        var failures: [String] = []
        func expect(_ ok: Bool, _ label: String) { if !ok { failures.append(label) } }
        func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 0.006 }
        func g(_ o: Output, _ id: String) -> Gate? { o.gates.first { $0.id == id } }

        var aged = Storage()
        aged.totalCookies = 40; aged.distinctHosts = 8; aged.cookieAgeSpanHours = 96
        aged.updatedCookieCount = 6; aged.localStorage = true; aged.indexedDb = true
        var clean = Input(); clean.storage = aged

        let a = evaluate(clean)
        expect(near(a.score, 94.2) && a.band == "ready" && a.gateProduct == 1 && a.gates.count == 10
               && a.gates.allSatisfy { $0.remediationCode == "ok" }, "clean_aged")

        var card = clean
        card.billingMatchesEgress = false; card.recentFailedAttempts = 3; card.humanCadenceOr3ds = false
        let b = evaluate(card)
        expect(g(b, "G8")?.multiplier == 0.45 && g(b, "G8")?.status == "veto"
               && g(b, "G9")?.multiplier == 0.35 && g(b, "G9")?.status == "veto"
               && g(b, "G10")?.multiplier == 0.55 && g(b, "G10")?.status == "caution"
               && b.gateProduct == 0.0866, "card_gates")

        var zero = clean; zero.cardTermOverride = 0
        let c = evaluate(zero)
        expect(c.score == 0 && c.band == "veto", "card_term_zero")

        expect(a.cardTerm == 1, "no_card_term")

        var coll = clean
        coll.collision = Collision(sharedEndpoint: "203.0.113.7", collidingProfiles: ["Other"], isCgnat: false)
        let d = evaluate(coll)
        expect(near(d.baseline, 91.2) && near(d.score, 36.48) && d.band == "veto" && g(d, "G6")?.multiplier == 0.40, "collision")

        var waf = clean
        waf.storage.wafTokens = [WafToken(name: "cf_clearance", host: ".example.com", vendor: "Cloudflare", staleCrossIp: true)]
        let e = evaluate(waf)
        expect(g(e, "G5")?.multiplier == 0.30 && near(e.baseline, 87.2) && near(e.score, 26.16) && e.band == "veto"
               && e.findings.first?.id == "stale_waf_tokens", "stale_waf")

        var cg = clean; cg.anonymizer = .lowConfidenceCgnat
        cg.collision = Collision(sharedEndpoint: "100.64.1.1", collidingProfiles: ["Other"], isCgnat: true)
        let f = evaluate(cg)
        expect(near(f.score, 87.78) && f.band == "ready", "cgnat")

        var dbsc = clean; dbsc.dbscDetected = true
        let h = evaluate(dbsc)
        expect(g(h, "G7")?.multiplier == 0.85 && g(h, "G7")?.status == "caution", "dbsc")

        let cases: [(String, String?, IpClass)] = [
            ("104.16.1.1", "AS13335 Cloudflare, Inc.", .hosting),
            ("185.1.1.1", "AS9009 M247 Europe SRL", .vpnOrProxy),
            ("185.2.2.2", "AS60068 Datacamp Limited", .vpnOrProxy),
            ("73.1.1.1", "AS7922 Comcast Cable Communications, LLC", .residentialOrIsp),
            ("172.58.1.1", "AS21928 T-Mobile USA, Inc.", .mobile),
            ("100.64.12.8", "AS7922 Comcast", .cgnat),
            ("10.0.0.1", "AS7922 Comcast", .bogonOrPrivate),
            ("8.8.8.8", nil, .unknown),
        ]
        for (ip, asn, want) in cases {
            let got = IpClassifier.classify(ip: ip, asn: asn).0
            expect(got == want, "classify \(ip) \(asn ?? "-") → \(got.rawValue)")
        }
        expect(wafVendor("cf_clearance") == "Cloudflare", "waf_cf")
        expect(wafVendor("incap_ses_123_456") == "Imperva / Incapsula", "waf_incap")
        expect(wafVendor("session") == nil, "waf_none")
        return failures
    }
}

// MARK: - Running the checks on this iPhone

nonisolated struct PhoneStorageMeasure: Equatable, Sendable {
    var cookies: Int
    var hosts: Int
    var localStorage: Bool
    var indexedDb: Bool
    var wafTokens: [CoherenceEngine.WafToken]
    var comparedWith: String?
}

struct PhoneCheckResult: Equatable {
    var output: CoherenceEngine.Output
    /// Gate id → why the phone couldn't measure it.
    var unmeasured: [String: String]
    var probe: ProxyProbe?
    var probeNote: String?
    var route: String
    var storage: PhoneStorageMeasure
    var measuredAt: Date
    /// Pillars the phone measured (L1..L4) vs left at the validator default.
    var pillarSource: [String: String]
}

@MainActor
enum PhoneCoherenceCheck {
    static func lastExitKey(_ scope: String, _ profileId: String) -> String { "hollow.phone.lastExit.\(scope)|\(profileId)" }

    private enum Plan {
        case probe(ProxyConfiguration?, proxied: Bool, expected: String?, note: String?)
        case blocked(String)
    }

    static func run(profile: Profile, store: WorkspaceStore) async -> PhoneCheckResult {
        let scope = store.phoneScope
        let route = PhoneRoute.saved(scope: scope, profileId: profile.id) ?? (profile.proxyId != nil ? .server : .direct)

        var routeLabel = "Direct"
        var plan: Plan
        var representative = true
        var serverProxy: ProxyView?
        switch route {
        case .phone(let id):
            if let p = PhoneProxyStore.shared.proxy(id) {
                routeLabel = "iPhone proxy · \(p.name)"
                if let problem = PhoneBrowserEngine.phoneProblem(for: p) {
                    plan = .blocked(problem)
                } else if let cfg = PhoneBrowserEngine.configuration(for: p, credential: PhoneProxyStore.shared.credential(for: p.id)) {
                    plan = .probe(cfg, proxied: true, expected: p.expectedCountry, note: nil)
                } else {
                    plan = .blocked("This proxy's address or port isn't valid.")
                }
            } else {
                routeLabel = "iPhone proxy (deleted)"
                plan = .blocked("The iPhone proxy this profile used has been deleted.")
            }
        case .server:
            let p = store.proxy(profile.proxyId)
            serverProxy = p
            if let p {
                routeLabel = "Server proxy · \(p.name)"
                if store.isSample {
                    representative = false
                    plan = .probe(nil, proxied: false, expected: nil,
                                  note: "Sample proxies aren't real, so this measured the iPhone's own connection and left it out of the gates.")
                } else if let problem = PhoneBrowserEngine.phoneProblem(for: p) {
                    plan = .blocked(problem)
                } else if p.hasCredentials && ProxyCredentialStore.read(proxyId: p.id, scope: scope) == nil {
                    plan = .blocked("Enter this proxy's username and password on the iPhone (Browse tab) to test it from here.")
                } else if let cfg = PhoneBrowserEngine.configuration(for: p, credential: ProxyCredentialStore.read(proxyId: p.id, scope: scope)) {
                    plan = .probe(cfg, proxied: true, expected: p.expectedCountry, note: nil)
                } else {
                    plan = .blocked("This proxy's address or port isn't valid.")
                }
            } else {
                plan = .probe(nil, proxied: false, expected: nil, note: "No proxy is attached, so this measured the iPhone's own connection.")
            }
        case .direct:
            plan = .probe(nil, proxied: false, expected: nil, note: "This profile browses directly on this iPhone.")
        }

        var probe: ProxyProbe?
        var probeNote: String?
        var hasProxy = false
        switch plan {
        case .blocked(let why):
            probeNote = why
            hasProxy = true
        case .probe(let cfg, let proxied, let expected, let note):
            hasProxy = proxied
            probeNote = note
            do {
                probe = try await ProxyProber.probe(proxy: cfg, expectedCountry: expected)
            } catch {
                probeNote = "The connection test failed: \(describe(error))"
            }
        }
        // In sample mode the phone's own connection stands in for a fake proxy:
        // show it, but don't judge the profile's gates with it.
        let measured: ProxyProbe? = representative ? probe : nil

        var unmeasured: [String: String] = [
            "G1": "TCP and TLS fingerprints are read by the machine's validator.",
            "G4": "Browser and hardware consistency checks run on the machine.",
            "G7": "DBSC sessions are seen by the machine's browser.",
            "G9": "Failed-attempt history is kept on the machine.",
        ]
        var findings: [CoherenceEngine.Finding] = []
        var input = CoherenceEngine.Input()
        input.hasProxy = hasProxy
        input.proxyRequired = profile.proxyRequired
        input.observedEgressIp = hasProxy ? measured?.ip : nil

        // G2 · anonymizer / CGNAT
        if let measured {
            if measured.ipClass.isSharedCarrierNat {
                input.anonymizer = .lowConfidenceCgnat
                input.collision.isCgnat = true
            } else if measured.ipClass.isHighRisk {
                input.anonymizer = .highRiskProxyOrDatacenter
                findings.append(.init(id: "egress_hosting_or_anonymizer", category: "network", severity: "warning",
                                      title: "Exit IP classified as \(measured.ipClass.label)",
                                      detail: "Stage-0 offline IP/ASN classification marked this exit as \(measured.ipClass.label). Strict anti-bot surfaces score datacenter, VPN, and Tor ASNs lower than residential or mobile exits."))
            }
        } else {
            unmeasured["G2"] = representative ? "The exit couldn't be reached from the iPhone." : "The sample proxy can't be reached, so its exit wasn't classified."
        }

        // G3 · geo / locale
        let identity = store.identity(profile.identityId)
        let override = PhoneIdentityOverride.load(scope: scope, profileId: profile.id).flatMap { $0.enabled ? $0 : nil }
        let overrideTz = override.map { $0.timezone.trimmingCharacters(in: .whitespaces) }
            .flatMap { TimeZone(identifier: $0) != nil ? $0 : nil }
        let profileTz = overrideTz ?? profile.settings.timezone
        let effectiveTz = profileTz ?? identity?.timezone
        let profileLang = override.flatMap { $0.languageList.isEmpty ? nil : $0.languageList.joined(separator: ",") }
            ?? profile.settings.acceptLanguages
        var geo = CoherenceEngine.GeoAlignment.aligned
        if let probedTz = measured?.timezone, TimeZone(identifier: probedTz) != nil,
           let cur = effectiveTz?.trimmingCharacters(in: .whitespaces), !cur.isEmpty,
           cur.lowercased() != probedTz.lowercased() {
            geo = .mismatchOrLeak
        } else if let ident = identity, let pt = profileTz, !pt.trimmingCharacters(in: .whitespaces).isEmpty, pt != ident.timezone {
            geo = .mismatchOrLeak
        } else if let ident = identity, let pl = profileLang, !pl.trimmingCharacters(in: .whitespaces).isEmpty,
                  !pl.lowercased().hasPrefix(ident.language.lowercased()) {
            geo = .minorDrift
        } else if hasProxy && effectiveTz == nil && !profile.settings.autoAdjustFromProxyGeo {
            geo = .minorDrift
        }
        if let measured, case .mismatch(let rip, let place, let exitName) = measured.dns {
            geo = .mismatchOrLeak
            findings.append(.init(id: "dns_resolver_country_mismatch", category: "network", severity: "warning",
                                  title: "DNS resolver outside the exit country",
                                  detail: "Lookups were answered by \(rip) (\(place)) while the exit is in \(exitName). Sites can see this as a possible DNS leak."))
        }
        input.geo = geo
        if measured == nil { unmeasured["G3"] = "Settings were compared, but the exit's timezone couldn't be read." }

        if let measured {
            if measured.countryMatches == false, let exp = measured.expectedCountry {
                findings.append(.init(id: "egress_country_unexpected", category: "network", severity: "warning",
                                      title: "Exit country is \(measured.country ?? "?"), expected \(exp.uppercased())",
                                      detail: "The proxy came out in \(measured.place.isEmpty ? "another country" : measured.place) instead of the country set on the proxy."))
            }
            if measured.passThrough {
                findings.append(.init(id: "proxy_pass_through", category: "network", severity: "fatal",
                                      title: "Proxy shows the iPhone's own IP",
                                      detail: "The exit address \(measured.ip) is the same as this iPhone's direct address, so the proxy isn't hiding it."))
            }
        }

        // G5 · storage measured from this profile's WebKit store
        let ds = PhoneBrowserEngine.dataStore(profileId: profile.id, scope: scope)
        let cookies = await ds.httpCookieStore.allCookies()
        let records = await ds.dataRecords(ofTypes: [WKWebsiteDataTypeLocalStorage, WKWebsiteDataTypeIndexedDBDatabases])
        let hasLS = records.contains { $0.dataTypes.contains(WKWebsiteDataTypeLocalStorage) }
        let hasIDB = records.contains { $0.dataTypes.contains(WKWebsiteDataTypeIndexedDBDatabases) }
        let key = lastExitKey(scope, profile.id)
        let previousExit = UserDefaults.standard.string(forKey: key)
        let reference = previousExit ?? serverProxy?.expectedIp
        let ipChanged = reference != nil && measured != nil && reference != measured?.ip
        let waf = cookies.compactMap { c -> CoherenceEngine.WafToken? in
            guard let v = CoherenceEngine.wafVendor(c.name) else { return nil }
            return .init(name: c.name, host: c.domain, vendor: v, staleCrossIp: ipChanged)
        }
        var st = CoherenceEngine.Storage()
        st.totalCookies = cookies.count
        st.distinctHosts = Set(cookies.map { $0.domain.trimmingCharacters(in: CharacterSet(charactersIn: ".")) }).count
        st.localStorage = hasLS
        st.indexedDb = hasIDB
        st.isDayZeroCold = cookies.isEmpty && records.isEmpty
        st.decoupled = cookies.count >= 20 && !hasLS && !hasIDB
        st.wafTokens = waf
        input.storage = st
        if let ip = measured?.ip { UserDefaults.standard.set(ip, forKey: key) }

        // G6 · collisions with other profiles of this workspace
        var colliding: [String] = []
        var endpoint: String?
        for other in store.profiles where other.id != profile.id {
            let otherRoute = PhoneRoute.saved(scope: scope, profileId: other.id) ?? (other.proxyId != nil ? .server : .direct)
            if let ip = measured?.ip, other.observedEgressIp == ip {
                colliding.append(other.name); endpoint = ip
            } else if case .server = route, case .server = otherRoute, let pid = profile.proxyId, other.proxyId == pid, !store.isSample || serverProxy != nil {
                colliding.append(other.name); endpoint = endpoint ?? serverProxy.map { "\($0.host):\($0.port)" }
            } else if case .phone(let a) = route, case .phone(let b) = otherRoute, a == b {
                colliding.append(other.name); endpoint = endpoint ?? PhoneProxyStore.shared.proxy(a).map { "\($0.host):\($0.port)" }
            }
        }
        if hasProxy || measured != nil {
            input.collision.collidingProfiles = colliding
            input.collision.sharedEndpoint = endpoint
        }
        if !hasProxy { input.collision.collidingProfiles = [] }

        input.findings = findings
        let output = CoherenceEngine.evaluate(input, mode: "Measured on this iPhone")
        let measure = PhoneStorageMeasure(cookies: cookies.count, hosts: st.distinctHosts, localStorage: hasLS, indexedDb: hasIDB,
                                          wafTokens: waf, comparedWith: reference)
        return PhoneCheckResult(output: output, unmeasured: unmeasured, probe: probe, probeNote: probeNote,
                                route: routeLabel, storage: measure, measuredAt: .now,
                                pillarSource: ["L1": measured == nil ? "partly measured" : "measured",
                                               "L2": "validator default",
                                               "L3": "validator default",
                                               "L4": "partly measured"])
    }
}

// MARK: - Views

struct ProxyProbeDetail: View {
    let probe: ProxyProbe

    private var classTint: Color {
        if probe.ipClass.isHighRisk { return Palette.failed }
        if probe.ipClass.isSharedCarrierNat { return Palette.starting }
        if probe.ipClass == .residentialOrIsp { return Palette.live }
        return Palette.textSecondary
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            line("arrow.up.right.circle", "Exit \(probe.ip)", probe.place.isEmpty ? nil : probe.place)
            HStack(spacing: 8) {
                Image(systemName: "building.2").font(.system(size: 12)).foregroundStyle(Palette.textTertiary).frame(width: 16)
                Text([probe.asn, probe.orgName].compactMap { $0 }.joined(separator: " · ").ifEmpty("Network unknown"))
                    .font(Typo.monoSmall).foregroundStyle(Palette.textSecondary).lineLimit(1)
                Spacer(minLength: 4)
                PillBadge(text: probe.ipClass.label.uppercased(), tint: classTint)
            }
            line("timer", "\(probe.latencyMs) ms", probe.timezone)
            switch probe.dns {
            case .matches(let rip, let place):
                line("checkmark.shield", "DNS via \(rip)", place, tint: Palette.live)
            case .mismatch(let rip, let place, let exitName):
                line("exclamationmark.shield", "DNS via \(rip) · \(place)", "Possible leak: exit is in \(exitName)", tint: Palette.starting)
            case .unknown(let why):
                line("questionmark.circle", "DNS not checked", why)
            }
            if let ok = probe.countryMatches, let exp = probe.expectedCountry {
                line(ok ? "mappin.circle" : "exclamationmark.triangle", ok ? "In the expected country (\(exp.uppercased()))" : "Expected \(exp.uppercased()), came out in \(probe.country ?? "?")",
                     nil, tint: ok ? Palette.live : Palette.starting)
            }
            if probe.passThrough {
                line("exclamationmark.octagon", "Same IP as this iPhone", "The proxy isn't hiding the phone's address.", tint: Palette.failed)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func line(_ icon: String, _ title: String, _ detail: String?, tint: Color = Palette.textTertiary) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: icon).font(.system(size: 12)).foregroundStyle(tint).frame(width: 16)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(Typo.monoSmall).foregroundStyle(Palette.text).lineLimit(1)
                if let detail { Text(detail).font(Typo.caption).foregroundStyle(Palette.textSecondary).lineLimit(2) }
            }
        }
    }
}

private extension String {
    func ifEmpty(_ fallback: String) -> String { isEmpty ? fallback : self }
}

struct PhoneChecksSection: View {
    let profileId: String
    @Environment(WorkspaceStore.self) private var store
    @State private var result: PhoneCheckResult?
    @State private var running = false

    private var profile: Profile? { store.profiles.first { $0.id == profileId } }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Measured on this iPhone", trailing: result.map { relativeTime($0.measuredAt) })
            if let result {
                summaryCard(result)
                connectionCard(result)
                gatesCard(result)
                if !result.output.findings.isEmpty { findingsCard(result) }
                pillarsCard(result)
            } else {
                emptyCard
            }
        }
        .sensoryFeedback(.success, trigger: result?.measuredAt)
    }

    private func relativeTime(_ d: Date) -> String {
        let s = Date.now.timeIntervalSince(d)
        if s < 5 { return "now" }
        return d.formatted(.relative(presentation: .named))
    }

    private var emptyCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Image(systemName: "iphone.radiowaves.left.and.right").font(.system(size: 20)).foregroundStyle(Palette.accent)
                Text("Check from this iPhone").font(Typo.headline).foregroundStyle(Palette.text)
            }
            Text("Tests the exit IP, data-centre and VPN flags, DNS, timezone and this phone's own cookies for the profile. Fingerprint and TLS checks still need the machine.")
                .font(Typo.small).foregroundStyle(Palette.textSecondary)
            Button { run() } label: {
                HStack { if running { ProgressView().controlSize(.small) }; Text(running ? "Checking…" : "Check on this iPhone") }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: false, fullWidth: true))
            .disabled(running || profile == nil)
        }
        .card()
    }

    private func bandTint(_ band: String) -> Color {
        band == "ready" ? Palette.live : band == "caution" ? Palette.starting : Palette.failed
    }

    private func summaryCard(_ r: PhoneCheckResult) -> some View {
        let tint = bandTint(r.output.band)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 14) {
                ZStack {
                    Circle().stroke(Palette.stroke, lineWidth: 6)
                    Circle().trim(from: 0, to: r.output.score / 100)
                        .stroke(tint, style: StrokeStyle(lineWidth: 6, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                    Text(String(format: "%.0f", r.output.score)).font(Typo.headline.monospacedDigit()).foregroundStyle(Palette.text)
                        .contentTransition(.numericText())
                }
                .frame(width: 58, height: 58)
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 6) {
                        PillBadge(text: r.output.band.uppercased(), tint: tint, filled: true)
                        PillBadge(text: "MEASURED ON THIS IPHONE", tint: Palette.accent)
                    }
                    Text("\(r.unmeasured.count) of 10 gates need the machine").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                }
                Spacer(minLength: 0)
            }
            Text(r.output.shortReport).font(Typo.small).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
            Button { run() } label: {
                HStack { if running { ProgressView().controlSize(.small) }; Text(running ? "Checking…" : "Re-run on this iPhone") }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: false, compact: true, fullWidth: false))
            .disabled(running)
        }
        .card()
        .animation(.snappy, value: r.output.score)
    }

    private func connectionCard(_ r: PhoneCheckResult) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Connection").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                Spacer()
                Text(r.route).font(Typo.caption).foregroundStyle(Palette.textSecondary).lineLimit(1)
            }
            if let p = r.probe { ProxyProbeDetail(probe: p) }
            if let note = r.probeNote {
                Label(note, systemImage: r.probe == nil ? "exclamationmark.triangle" : "info.circle")
                    .font(Typo.caption).foregroundStyle(r.probe == nil ? Palette.starting : Palette.textTertiary)
            }
            Divider().overlay(Palette.stroke)
            let s = r.storage
            Text("\(s.cookies) cookies across \(s.hosts) hosts · Local Storage \(s.localStorage ? "yes" : "no") · IndexedDB \(s.indexedDb ? "yes" : "no")")
                .font(Typo.caption).foregroundStyle(Palette.textSecondary)
            if !s.wafTokens.isEmpty {
                Text("WAF tokens: " + s.wafTokens.map { "\($0.name) (\($0.vendor))" }.joined(separator: ", ")
                     + (s.comparedWith.map { " · last exit \($0)" } ?? ""))
                    .font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
            Text("Cookie ages and creation bursts can't be read on iPhone.").font(Typo.caption).foregroundStyle(Palette.textTertiary)
        }
        .card()
    }

    private func gatesCard(_ r: PhoneCheckResult) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(r.output.gates.enumerated()), id: \.element.id) { i, gate in
                if i > 0 { Divider().overlay(Palette.stroke) }
                gateRow(gate, unmeasured: r.unmeasured[gate.id])
            }
        }
        .card(padding: 12)
    }

    private func gateRow(_ gate: CoherenceEngine.Gate, unmeasured: String?) -> some View {
        let (icon, tint): (String, Color) = if unmeasured != nil && gate.id != "G3" {
            ("minus.circle", Palette.textTertiary)
        } else {
            switch gate.status {
            case "veto": ("xmark.octagon.fill", Palette.failed)
            case "caution": ("exclamationmark.triangle.fill", Palette.starting)
            default: ("checkmark.circle.fill", Palette.live)
            }
        }
        let fullyUnmeasured = unmeasured != nil && gate.id != "G3"
        return HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon).foregroundStyle(tint).frame(width: 18).padding(.top, 1)
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text("\(gate.id) · \(gate.name)").font(Typo.small.weight(.semibold))
                        .foregroundStyle(fullyUnmeasured ? Palette.textTertiary : Palette.text).lineLimit(1)
                    Spacer(minLength: 4)
                    Text(fullyUnmeasured ? "—" : String(format: "×%.2f", gate.multiplier))
                        .font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                }
                if fullyUnmeasured {
                    Text("Not measured on phone").font(Typo.caption.weight(.semibold)).foregroundStyle(Palette.textTertiary)
                    if let unmeasured { Text(unmeasured).font(Typo.caption).foregroundStyle(Palette.textTertiary) }
                } else {
                    Text(gate.summary).font(Typo.caption).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
                    if let unmeasured { Text(unmeasured).font(Typo.caption).foregroundStyle(Palette.textTertiary) }
                    if let remedy = gate.remedy, gate.status != "pass" {
                        Text(remedy).font(Typo.caption).foregroundStyle(Palette.textTertiary).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        .padding(.vertical, 8)
        .accessibilityElement(children: .combine)
    }

    private func findingsCard(_ r: PhoneCheckResult) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(r.output.findings) { f in
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: f.severity == "fatal" ? "xmark.octagon.fill" : f.severity == "warning" ? "exclamationmark.triangle.fill" : "info.circle")
                        .foregroundStyle(f.severity == "fatal" ? Palette.failed : f.severity == "warning" ? Palette.starting : Palette.textTertiary)
                        .frame(width: 18)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.title).font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                        Text(f.detail).font(Typo.caption).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
                        if let fix = f.fixAction { Text(fix).font(Typo.caption).foregroundStyle(Palette.textTertiary) }
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
        .card()
    }

    private func pillarsCard(_ r: PhoneCheckResult) -> some View {
        let p = r.output.pillars
        let items: [(String, String, Double)] = [("L1", "Network", p.ipNetwork), ("L2", "Transport", p.transport),
                                                 ("L3", "Browser", p.browser), ("L4", "Storage", p.storage)]
        return HStack(spacing: 8) {
            ForEach(items, id: \.0) { id, name, value in
                let source = r.pillarSource[id] ?? ""
                VStack(alignment: .leading, spacing: 3) {
                    Text(name.uppercased()).font(Typo.label).foregroundStyle(Palette.textTertiary)
                    Text(String(format: "%.0f", value)).font(Typo.headline.monospacedDigit())
                        .foregroundStyle(source == "validator default" ? Palette.textTertiary : Palette.text)
                    Text(source).font(.system(size: 9, weight: .medium)).foregroundStyle(Palette.textTertiary).lineLimit(2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .card(padding: 12)
    }

    private func run() {
        guard let profile, !running else { return }
        running = true
        Task {
            let r = await PhoneCoherenceCheck.run(profile: profile, store: store)
            withAnimation(.snappy) { result = r }
            running = false
        }
    }
}
