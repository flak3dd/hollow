import Foundation
import Network
import WebKit
import CryptoKit
import Security

/// Everything a profile needs to browse on this iPhone with WebKit:
/// its own persistent website data store, its proxy and its identity.
enum PhoneBrowserEngine {

    // MARK: Separate storage per profile

    /// A stable UUID per (server, profile) so each profile gets its own
    /// cookies, local storage, cache and logins on the phone.
    static func storeIdentifier(profileId: String, scope: String) -> UUID {
        let digest = SHA256.hash(data: Data("hollow.phone|\(scope)|\(profileId)".utf8))
        var bytes = Array(digest.prefix(16))
        bytes[6] = (bytes[6] & 0x0F) | 0x50 // version 5 style
        bytes[8] = (bytes[8] & 0x3F) | 0x80
        let t = (bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                 bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15])
        return UUID(uuid: t)
    }

    static func dataStore(profileId: String, scope: String) -> WKWebsiteDataStore {
        WKWebsiteDataStore(forIdentifier: storeIdentifier(profileId: profileId, scope: scope))
    }

    /// Removes every cookie and stored item this profile has on the phone.
    static func forget(profileId: String, scope: String) async {
        try? await WKWebsiteDataStore.remove(forIdentifier: storeIdentifier(profileId: profileId, scope: scope))
    }

    // MARK: Proxy

    enum ProxyPlan {
        case direct
        case proxied(ProxyConfiguration, ProxyView)
        case blocked(String)
    }

    static func isLoopback(_ host: String) -> Bool {
        let h = host.lowercased()
        return h == "localhost" || h.hasPrefix("127.") || h == "::1" || h == "0.0.0.0"
    }

    /// Why this proxy can't be used from the phone, if it can't.
    static func phoneProblem(for proxy: ProxyView) -> String? {
        if proxy.kind == .wireGuard { return "WireGuard proxies can't be used by the iPhone browser." }
        if isLoopback(proxy.host) { return "\(proxy.host) only exists on the server machine, so the phone can't reach it." }
        return nil
    }

    static func configuration(for proxy: ProxyView, credential: ProxyCredential?) -> ProxyConfiguration? {
        guard let port = NWEndpoint.Port(rawValue: UInt16(clamping: proxy.port)), proxy.port > 0 else { return nil }
        let endpoint = NWEndpoint.hostPort(host: NWEndpoint.Host(proxy.host), port: port)
        var config: ProxyConfiguration
        switch proxy.kind {
        case .http: config = ProxyConfiguration(httpCONNECTProxy: endpoint, tlsOptions: nil)
        case .socks5: config = ProxyConfiguration(socksv5Proxy: endpoint)
        case .wireGuard: return nil
        }
        if let credential, !credential.username.isEmpty {
            config.applyCredential(username: credential.username, password: credential.password)
        }
        config.allowFailover = false
        return config
    }

    // MARK: Exit IP check (through the same proxy)

    struct Egress: Equatable {
        let ip: String
        let country: String?
    }

    static func checkEgress(proxy: ProxyConfiguration?) async throws -> Egress {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = 12
        cfg.timeoutIntervalForResource = 15
        if let proxy { cfg.proxyConfigurations = [proxy] }
        let session = URLSession(configuration: cfg)
        defer { session.finishTasksAndInvalidate() }
        let (data, _) = try await session.data(from: URL(string: "https://ipinfo.io/json")!)
        let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        guard let ip = obj?["ip"] as? String else { throw URLError(.cannotParseResponse) }
        return Egress(ip: ip, country: obj?["country"] as? String)
    }

    // MARK: Identity

    struct Identity {
        var userAgent: String?
        var desktop: Bool
        var languages: [String]
        var timezone: String?
        var latitude: Double?
        var longitude: Double?
        var accuracy: Double
        var platform: String?
        var hardwareConcurrency: Int?
        var deviceMemory: Int?
        var homepage: URL

        var acceptLanguage: String? {
            guard !languages.isEmpty else { return nil }
            return languages.enumerated().map { i, l in i == 0 ? l : "\(l);q=\(String(format: "%.1f", max(0.1, 1 - Double(i) * 0.1)))" }
                .joined(separator: ",")
        }
    }

    static func identity(for profile: Profile, geo: GeoIdentity?) -> Identity {
        let s = profile.settings
        var ua = s.userAgent?.trimmingCharacters(in: .whitespaces).nilIfEmpty
        if ua == nil, let geo { ua = desktopUserAgent(for: geo.claimedOs) }
        let desktop = ua.map { !$0.contains("iPhone") && !$0.contains("Mobile") } ?? false

        var languages = geo?.languages ?? []
        if languages.isEmpty, let accept = s.acceptLanguages {
            languages = accept.split(separator: ",").map { $0.split(separator: ";")[0].trimmingCharacters(in: .whitespaces) }
        }
        let platform: String? = {
            guard desktop, let ua else { return nil }
            if ua.contains("Windows") { return "Win32" }
            if ua.contains("Macintosh") { return "MacIntel" }
            if ua.contains("Linux") { return "Linux x86_64" }
            return nil
        }()
        let home = s.homepage.flatMap { URL(string: $0) }.flatMap { $0.scheme == nil ? nil : $0 }
            ?? URL(string: "https://duckduckgo.com")!
        return Identity(
            userAgent: ua, desktop: desktop, languages: languages,
            timezone: s.timezone?.nilIfEmpty ?? geo?.timezone,
            latitude: geo?.latitude, longitude: geo?.longitude,
            accuracy: Double(geo?.accuracyMetres ?? 100),
            platform: platform,
            hardwareConcurrency: desktop ? s.hardwareConcurrency : nil,
            deviceMemory: desktop ? s.deviceMemory : nil,
            homepage: home)
    }

    /// The profile's identity with the per-profile iPhone override applied on
    /// top. Only fields the override actually fills win; the rest come from
    /// the server identity.
    static func identity(for profile: Profile, geo: GeoIdentity?, override: PhoneIdentityOverride?) -> Identity {
        var id = identity(for: profile, geo: geo)
        guard let o = override, o.enabled else { return id }
        let customUA = o.userAgent.trimmingCharacters(in: .whitespaces).nilIfEmpty
        if let customUA {
            id.userAgent = customUA
            id.desktop = !customUA.contains("iPhone") && !customUA.contains("Mobile")
        }
        if !o.languageList.isEmpty { id.languages = o.languageList }
        let tz = o.timezone.trimmingCharacters(in: .whitespaces).nilIfEmpty
        if let tz, TimeZone(identifier: tz) != nil { id.timezone = tz }
        if let lat = Double(o.latitude.trimmingCharacters(in: .whitespaces)) { id.latitude = lat }
        if let lon = Double(o.longitude.trimmingCharacters(in: .whitespaces)) { id.longitude = lon }
        if let home = URL(string: o.homepage.trimmingCharacters(in: .whitespaces)), home.scheme != nil { id.homepage = home }
        return id
    }

    static func desktopUserAgent(for os: ClaimedOs) -> String {
        switch os {
        case .macos:
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15"
        case .windows:
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        case .linux:
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        }
    }

    /// JavaScript injected at document start in every frame: languages,
    /// time zone, location, platform and hardware hints.
    static func identityScript(_ id: Identity) -> String {
        var cfg: [String: Any] = [:]
        if !id.languages.isEmpty { cfg["languages"] = id.languages }
        if let tz = id.timezone, TimeZone(identifier: tz) != nil { cfg["timezone"] = tz }
        if let lat = id.latitude, let lon = id.longitude { cfg["geo"] = ["lat": lat, "lon": lon, "acc": id.accuracy] }
        if let p = id.platform { cfg["platform"] = p }
        if let h = id.hardwareConcurrency { cfg["hardwareConcurrency"] = h }
        if let m = id.deviceMemory { cfg["deviceMemory"] = m }
        let json = (try? JSONSerialization.data(withJSONObject: cfg)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        return """
        (() => {
          const C = \(json);
          const def = (o, k, v) => { try { Object.defineProperty(o, k, { get: () => v, configurable: true }); } catch (e) {} };
          const N = Navigator.prototype;
          if (C.languages) { def(N, 'languages', Object.freeze(C.languages.slice())); def(N, 'language', C.languages[0]); }
          if (C.platform) def(N, 'platform', C.platform);
          if (C.hardwareConcurrency) def(N, 'hardwareConcurrency', C.hardwareConcurrency);
          if (C.deviceMemory) def(N, 'deviceMemory', C.deviceMemory);
          if (C.timezone) {
            const tz = C.timezone, DTF = Intl.DateTimeFormat;
            const fmt = new DTF('en-US', { timeZone: tz, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' });
            const offset = (d) => {
              const t = d.getTime(); if (isNaN(t)) return NaN;
              const p = {}; for (const x of fmt.formatToParts(d)) p[x.type] = x.value;
              const asUTC = Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour % 24, +p.minute, +p.second);
              return -Math.round((asUTC - Math.floor(t / 1000) * 1000) / 60000);
            };
            Date.prototype.getTimezoneOffset = function () { return offset(this); };
            const P = function (l, o) { o = Object.assign({}, o); if (!o.timeZone) o.timeZone = tz; return new DTF(l, o); };
            P.prototype = DTF.prototype; P.supportedLocalesOf = DTF.supportedLocalesOf.bind(DTF);
            Intl.DateTimeFormat = P;
            for (const m of ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString']) {
              const f = Date.prototype[m];
              Date.prototype[m] = function (l, o) { return f.call(this, l, Object.assign({ timeZone: tz }, o)); };
            }
          }
          if (C.geo && navigator.geolocation) {
            const pos = () => ({ coords: { latitude: C.geo.lat, longitude: C.geo.lon, accuracy: C.geo.acc, altitude: null, altitudeAccuracy: null, heading: null, speed: null }, timestamp: Date.now() });
            const g = navigator.geolocation;
            g.getCurrentPosition = function (ok) { setTimeout(() => ok && ok(pos()), 40); };
            g.watchPosition = function (ok) { setTimeout(() => ok && ok(pos()), 40); return 1; };
            g.clearWatch = function () {};
          }
        })();
        """
    }
}

// MARK: - Proxy sign-in kept on the phone

/// The server never sends proxy passwords back, so the phone keeps its own
/// copy in the Keychain, entered once per proxy.
struct ProxyCredential {
    var username: String
    var password: String
}

nonisolated enum ProxyCredentialStore {
    private static let service = "com.hollowbrowser.ios.proxy-credential"

    private static func account(_ proxyId: String, scope: String) -> String { "\(scope)|\(proxyId)" }

    static func read(proxyId: String, scope: String) -> ProxyCredential? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account(proxyId, scope: scope),
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data,
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: String],
              let u = obj["u"], let p = obj["p"] else { return nil }
        return ProxyCredential(username: u, password: p)
    }

    static func write(_ credential: ProxyCredential, proxyId: String, scope: String) {
        delete(proxyId: proxyId, scope: scope)
        guard let data = try? JSONSerialization.data(withJSONObject: ["u": credential.username, "p": credential.password]) else { return }
        let attributes: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account(proxyId, scope: scope),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: data,
        ]
        SecItemAdd(attributes as CFDictionary, nil)
    }

    static func delete(proxyId: String, scope: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account(proxyId, scope: scope),
        ]
        SecItemDelete(query as CFDictionary)
    }
}
