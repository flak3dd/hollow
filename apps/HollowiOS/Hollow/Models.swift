import Foundation

// Wire types for the Hollow HTTP API. The server speaks snake_case; the client
// converts keys both ways, so these use plain camelCase property names.
// Decoders are lenient (missing keys fall back to defaults) so an older or
// newer server does not break the whole screen.

// MARK: - Profiles

nonisolated struct WindowGeometry: Codable, Hashable, Sendable {
    var maxWidth: Int?
    var maxHeight: Int?
    var minWidth: Int?
    var minHeight: Int?
}

nonisolated struct BrowserSettings: Codable, Hashable, Sendable {
    var headless = false
    var userAgent: String?
    var acceptLanguages: String?
    var timezone: String?
    var homepage: String?
    var autoAdjustFromProxyGeo = false
    var hideAutomation = true
    var hardwareConcurrency: Int?
    var deviceMemory: Int?
    var webglVendor: String?
    var webglRenderer: String?
    var canvasNoise = true
    var audioNoise = true
    var clientRectsNoise = true
    var mediaDevicesSpoof = true
    var noiseSeed: UInt64?
    var screenWidth: Int?
    var screenHeight: Int?
    var extraArgs: [String] = []
    var extensions: [String] = []

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        headless = try c.decodeIfPresent(Bool.self, forKey: .headless) ?? false
        userAgent = try c.decodeIfPresent(String.self, forKey: .userAgent)
        acceptLanguages = try c.decodeIfPresent(String.self, forKey: .acceptLanguages)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone)
        homepage = try c.decodeIfPresent(String.self, forKey: .homepage)
        autoAdjustFromProxyGeo = try c.decodeIfPresent(Bool.self, forKey: .autoAdjustFromProxyGeo) ?? false
        hideAutomation = try c.decodeIfPresent(Bool.self, forKey: .hideAutomation) ?? true
        hardwareConcurrency = try c.decodeIfPresent(Int.self, forKey: .hardwareConcurrency)
        deviceMemory = try c.decodeIfPresent(Int.self, forKey: .deviceMemory)
        webglVendor = try c.decodeIfPresent(String.self, forKey: .webglVendor)
        webglRenderer = try c.decodeIfPresent(String.self, forKey: .webglRenderer)
        canvasNoise = try c.decodeIfPresent(Bool.self, forKey: .canvasNoise) ?? true
        audioNoise = try c.decodeIfPresent(Bool.self, forKey: .audioNoise) ?? true
        clientRectsNoise = try c.decodeIfPresent(Bool.self, forKey: .clientRectsNoise) ?? true
        mediaDevicesSpoof = try c.decodeIfPresent(Bool.self, forKey: .mediaDevicesSpoof) ?? true
        noiseSeed = try c.decodeIfPresent(UInt64.self, forKey: .noiseSeed)
        screenWidth = try c.decodeIfPresent(Int.self, forKey: .screenWidth)
        screenHeight = try c.decodeIfPresent(Int.self, forKey: .screenHeight)
        extraArgs = try c.decodeIfPresent([String].self, forKey: .extraArgs) ?? []
        extensions = try c.decodeIfPresent([String].self, forKey: .extensions) ?? []
    }
}

nonisolated struct Profile: Codable, Identifiable, Hashable, Sendable {
    var id: String
    var name: String
    var identityId: String?
    var proxyId: String?
    var proxyRequired: Bool
    var color: String
    var geometry: WindowGeometry
    var settings: BrowserSettings
    var observedEgressIp: String?
    var createdAt: String
    var updatedAt: String

    init(id: String, name: String, identityId: String? = nil, proxyId: String? = nil, proxyRequired: Bool = false,
         color: String, geometry: WindowGeometry = WindowGeometry(), settings: BrowserSettings = BrowserSettings(),
         observedEgressIp: String? = nil, createdAt: String = "", updatedAt: String = "") {
        self.id = id; self.name = name; self.identityId = identityId; self.proxyId = proxyId
        self.proxyRequired = proxyRequired; self.color = color; self.geometry = geometry; self.settings = settings
        self.observedEgressIp = observedEgressIp; self.createdAt = createdAt; self.updatedAt = updatedAt
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? "Untitled"
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired) ?? false
        color = try c.decodeIfPresent(String.self, forKey: .color) ?? "#7496FF"
        geometry = try c.decodeIfPresent(WindowGeometry.self, forKey: .geometry) ?? WindowGeometry()
        settings = try c.decodeIfPresent(BrowserSettings.self, forKey: .settings) ?? BrowserSettings()
        observedEgressIp = try c.decodeIfPresent(String.self, forKey: .observedEgressIp)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }
}

nonisolated struct ProfileSpec: Encodable, Sendable {
    var name: String
    var color: String?
    var geometry: WindowGeometry?
    var settings: BrowserSettings?
    var proxyId: String?
    var identityId: String?
    var proxyRequired: Bool?

    enum CodingKeys: String, CodingKey {
        case name, color, geometry, settings, proxyId, identityId, proxyRequired
    }

    /// `proxyId` and `identityId` are always written, as null to detach.
    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(name, forKey: .name)
        try c.encodeIfPresent(color, forKey: .color)
        try c.encodeIfPresent(geometry, forKey: .geometry)
        try c.encodeIfPresent(settings, forKey: .settings)
        try c.encode(proxyId, forKey: .proxyId)
        try c.encode(identityId, forKey: .identityId)
        try c.encodeIfPresent(proxyRequired, forKey: .proxyRequired)
    }

    init(profile: Profile) {
        name = profile.name
        color = profile.color
        geometry = profile.geometry
        settings = profile.settings
        proxyId = profile.proxyId
        identityId = profile.identityId
        proxyRequired = profile.proxyRequired
    }

    init(name: String, color: String?, settings: BrowserSettings?, proxyId: String?, identityId: String?, proxyRequired: Bool?) {
        self.name = name; self.color = color; self.settings = settings
        self.proxyId = proxyId; self.identityId = identityId; self.proxyRequired = proxyRequired
    }
}

nonisolated struct Launched: Codable, Sendable {
    let profileId: String
    let engine: String
    let debugPort: Int
    let themed: Bool
    let egressIp: String?
}

// MARK: - Proxies

nonisolated enum ProxyKind: String, Codable, Hashable, Sendable, CaseIterable, Identifiable {
    case http
    case socks5
    case wireGuard = "wire_guard"

    var id: String { rawValue }
    var label: String {
        switch self {
        case .http: "HTTP CONNECT"
        case .socks5: "SOCKS5"
        case .wireGuard: "WireGuard"
        }
    }
}

nonisolated struct ProxyView: Codable, Identifiable, Hashable, Sendable {
    var id: String
    var name: String
    var kind: ProxyKind
    var host: String
    var port: Int
    var socksRemoteDns: Bool
    var expectedCountry: String?
    var expectedIp: String?
    var hasCredentials: Bool

    init(id: String, name: String, kind: ProxyKind, host: String, port: Int, socksRemoteDns: Bool = true,
         expectedCountry: String? = nil, expectedIp: String? = nil, hasCredentials: Bool = false) {
        self.id = id; self.name = name; self.kind = kind; self.host = host; self.port = port
        self.socksRemoteDns = socksRemoteDns; self.expectedCountry = expectedCountry
        self.expectedIp = expectedIp; self.hasCredentials = hasCredentials
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? "Proxy"
        kind = (try? c.decode(ProxyKind.self, forKey: .kind)) ?? .http
        host = try c.decodeIfPresent(String.self, forKey: .host) ?? ""
        port = try c.decodeIfPresent(Int.self, forKey: .port) ?? 0
        socksRemoteDns = try c.decodeIfPresent(Bool.self, forKey: .socksRemoteDns) ?? true
        expectedCountry = try c.decodeIfPresent(String.self, forKey: .expectedCountry)
        expectedIp = try c.decodeIfPresent(String.self, forKey: .expectedIp)
        hasCredentials = try c.decodeIfPresent(Bool.self, forKey: .hasCredentials) ?? false
    }
}

nonisolated struct ProxyInput: Codable, Sendable {
    var name: String
    var kind: ProxyKind
    var host: String
    var port: Int
    var username: String?
    var password: String?
    var socksRemoteDns: Bool
    var expectedCountry: String?
    var expectedIp: String?
    var preserveCredentials: Bool = false
}

nonisolated struct ProxyEgress: Codable, Hashable, Sendable {
    let ip: String
    let country: String?
    let city: String?
    let asn: String?
}

nonisolated struct ProxyTestReport: Codable, Sendable {
    let ok: Bool
    let stage: String
    let tcpMs: Int?
    let totalMs: Int
    let tcpOk: Bool
    let tunnelOk: Bool
    let authUsed: Bool
    let egress: ProxyEgress?
    let expectationsMatched: Bool?
    let message: String
}

// MARK: - Identities

nonisolated enum ClaimedOs: String, Codable, Hashable, Sendable, CaseIterable, Identifiable {
    case macos, windows, linux
    var id: String { rawValue }
    var label: String {
        switch self {
        case .macos: "macOS"
        case .windows: "Windows"
        case .linux: "Linux"
        }
    }
}

nonisolated struct GeoIdentity: Codable, Identifiable, Hashable, Sendable {
    var id: String
    var timezone: String
    var timezoneOffsetMinutes: Int
    var language: String
    var languages: [String]
    var latitude: Double
    var longitude: Double
    var accuracyMetres: UInt32
    var claimedOs: ClaimedOs

    init(id: String, input: IdentityInput) {
        self.id = id; timezone = input.timezone; timezoneOffsetMinutes = input.timezoneOffsetMinutes
        language = input.language; languages = input.languages; latitude = input.latitude
        longitude = input.longitude; accuracyMetres = input.accuracyMetres; claimedOs = input.claimedOs
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone) ?? "UTC"
        timezoneOffsetMinutes = try c.decodeIfPresent(Int.self, forKey: .timezoneOffsetMinutes) ?? 0
        language = try c.decodeIfPresent(String.self, forKey: .language) ?? "en-US"
        languages = try c.decodeIfPresent([String].self, forKey: .languages) ?? []
        latitude = try c.decodeIfPresent(Double.self, forKey: .latitude) ?? 0
        longitude = try c.decodeIfPresent(Double.self, forKey: .longitude) ?? 0
        accuracyMetres = try c.decodeIfPresent(UInt32.self, forKey: .accuracyMetres) ?? 100
        claimedOs = (try? c.decode(ClaimedOs.self, forKey: .claimedOs)) ?? .macos
    }

    var input: IdentityInput {
        IdentityInput(timezone: timezone, timezoneOffsetMinutes: timezoneOffsetMinutes, language: language,
                      languages: languages, latitude: latitude, longitude: longitude,
                      accuracyMetres: accuracyMetres, claimedOs: claimedOs)
    }

    var offsetLabel: String {
        let sign = timezoneOffsetMinutes >= 0 ? "+" : "−"
        let m = abs(timezoneOffsetMinutes)
        return String(format: "UTC%@%02d:%02d", sign, m / 60, m % 60)
    }

    var cityLabel: String {
        timezone.split(separator: "/").last.map { $0.replacingOccurrences(of: "_", with: " ") } ?? timezone
    }
}

nonisolated struct IdentityInput: Codable, Hashable, Sendable {
    var timezone: String
    var timezoneOffsetMinutes: Int
    var language: String
    var languages: [String]
    var latitude: Double
    var longitude: Double
    var accuracyMetres: UInt32
    var claimedOs: ClaimedOs
}

struct IdentityPreset: Identifiable, Hashable {
    let id: String
    let title: String
    let flag: String
    let input: IdentityInput

    static let all: [IdentityPreset] = [
        IdentityPreset(id: "us-nyc", title: "New York", flag: "🇺🇸", input: IdentityInput(timezone: "America/New_York", timezoneOffsetMinutes: -300, language: "en-US", languages: ["en-US", "en"], latitude: 40.7128, longitude: -74.0060, accuracyMetres: 100, claimedOs: .macos)),
        IdentityPreset(id: "us-lax", title: "Los Angeles", flag: "🇺🇸", input: IdentityInput(timezone: "America/Los_Angeles", timezoneOffsetMinutes: -480, language: "en-US", languages: ["en-US", "en"], latitude: 34.0522, longitude: -118.2437, accuracyMetres: 100, claimedOs: .macos)),
        IdentityPreset(id: "gb-lon", title: "London", flag: "🇬🇧", input: IdentityInput(timezone: "Europe/London", timezoneOffsetMinutes: 0, language: "en-GB", languages: ["en-GB", "en"], latitude: 51.5074, longitude: -0.1278, accuracyMetres: 100, claimedOs: .windows)),
        IdentityPreset(id: "de-ber", title: "Berlin", flag: "🇩🇪", input: IdentityInput(timezone: "Europe/Berlin", timezoneOffsetMinutes: 60, language: "de-DE", languages: ["de-DE", "de", "en"], latitude: 52.5200, longitude: 13.4050, accuracyMetres: 100, claimedOs: .windows)),
        IdentityPreset(id: "fr-par", title: "Paris", flag: "🇫🇷", input: IdentityInput(timezone: "Europe/Paris", timezoneOffsetMinutes: 60, language: "fr-FR", languages: ["fr-FR", "fr", "en"], latitude: 48.8566, longitude: 2.3522, accuracyMetres: 100, claimedOs: .windows)),
        IdentityPreset(id: "jp-tyo", title: "Tokyo", flag: "🇯🇵", input: IdentityInput(timezone: "Asia/Tokyo", timezoneOffsetMinutes: 540, language: "ja-JP", languages: ["ja-JP", "ja", "en"], latitude: 35.6762, longitude: 139.6503, accuracyMetres: 100, claimedOs: .macos)),
        IdentityPreset(id: "au-syd", title: "Sydney", flag: "🇦🇺", input: IdentityInput(timezone: "Australia/Sydney", timezoneOffsetMinutes: 600, language: "en-AU", languages: ["en-AU", "en"], latitude: -33.8688, longitude: 151.2093, accuracyMetres: 100, claimedOs: .linux)),
    ]
}

// MARK: - Archives

nonisolated struct ArchiveExport: Codable, Sendable {
    var path: String
    var bytes: UInt64
    var sourceProfileId: String
}

nonisolated struct ArchiveInspectView: Codable, Sendable {
    var manifestVersion: UInt32
    var profileName: String
    var sourceProfileId: String
    var fileCount: Int
    var hasIdentity: Bool
    var proxyRequired: Bool
}

nonisolated struct ArchivePathBody: Codable, Sendable {
    var path: String
}

// MARK: - Agent tasks

nonisolated struct SiteCredential: Codable, Sendable {
    var site: String
    var username: String
    var password: String
}

nonisolated struct AgentTaskSpec: Codable, Sendable {
    var task: String
    var url: String?
    var maxSteps: Int?
    var credentials: [SiteCredential] = []
    var idempotencyKey: String?
}

nonisolated struct AgentAction: Codable, Hashable, Sendable {
    var action: String
    var reference: String?
    var value: String?
    var url: String?
    var reason: String?
    var thought: String?
}

nonisolated struct AgentStep: Codable, Hashable, Sendable {
    var index: Int
    var action: AgentAction
    var outcome: String
}

nonisolated struct AgentTaskView: Codable, Identifiable, Hashable, Sendable {
    var id: String
    var profileId: String
    var state: String
    var task: String
    var steps: [AgentStep]
    var result: String?
    var error: String?
    var createdAt: String
    var updatedAt: String

    init(id: String, profileId: String, state: String, task: String, steps: [AgentStep] = [],
         result: String? = nil, error: String? = nil, createdAt: String, updatedAt: String) {
        self.id = id; self.profileId = profileId; self.state = state; self.task = task
        self.steps = steps; self.result = result; self.error = error
        self.createdAt = createdAt; self.updatedAt = updatedAt
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        profileId = try c.decodeIfPresent(String.self, forKey: .profileId) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "queued"
        task = try c.decodeIfPresent(String.self, forKey: .task) ?? ""
        steps = (try? c.decodeIfPresent([AgentStep].self, forKey: .steps)) ?? []
        result = try c.decodeIfPresent(String.self, forKey: .result)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }

    static let liveStates: Set<String> = ["queued", "launching", "running", "awaiting_human", "verifying"]
    var isLive: Bool { Self.liveStates.contains(state) }
    var canResume: Bool { state == "awaiting_human" || state == "detached" }

    var stateLabel: String {
        switch state {
        case "awaiting_human": "Needs you"
        case "detached": "Detached"
        default: state.capitalized
        }
    }
}

nonisolated struct ResumeTaskBody: Codable, Sendable {
    var operatorNote: String?
}

nonisolated struct NudgeTaskBody: Codable, Sendable {
    var message: String
}

nonisolated struct YieldTaskBody: Codable, Sendable {
    var reason: String?
}

nonisolated struct ViewportFrame: Codable, Sendable {
    let profileId: String
    let targetId: String
    let url: String
    let title: String
    let mimeType: String
    let imageBase64: String
    let width: Int
    let height: Int
    let capturedAt: String
}

nonisolated struct AgentSSEEvent: Codable, Sendable {
    let seq: Int?
    let taskId: String?
    let kind: String
    let state: String?
    let stepIndex: Int?
    let detail: String?
    let timestamp: String?
}

nonisolated enum TransportKind: String, Sendable {
    case cloudflareTunnel
    case tailscaleHttps
    case httpsTunnel
    case localHttp

    static func detect(from urlString: String) -> TransportKind {
        let lower = urlString.lowercased()
        if lower.contains(".trycloudflare.com") || lower.contains(".cfargotunnel.com") {
            return .cloudflareTunnel
        }
        if lower.contains(".ts.net") {
            return .tailscaleHttps
        }
        if lower.hasPrefix("https://") {
            return .httpsTunnel
        }
        return .localHttp
    }

    var label: String {
        switch self {
        case .cloudflareTunnel: "Cloudflare HTTPS Tunnel"
        case .tailscaleHttps: "Tailscale HTTPS"
        case .httpsTunnel: "HTTPS Tunnel"
        case .localHttp: "Local HTTP"
        }
    }

    var isEncrypted: Bool { self != .localHttp }
}

// MARK: - Coherence audit (lenient subset)

nonisolated struct CoherenceGate: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let multiplier: Double
    let status: String
    let summary: String
    let remedy: String?
}

nonisolated struct CoherenceAuditFinding: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let category: String
    let severity: String
    let title: String
    let detail: String
    let autoFixable: Bool
    let fixAction: String?
}

nonisolated struct CoherenceReport: Decodable, Hashable, Sendable {
    var score: Double
    var band: String
    var gates: [CoherenceGate]
    var auditFindings: [CoherenceAuditFinding]
    var shortReport: String

    enum CodingKeys: String, CodingKey { case score, band, gates, auditFindings, shortReport }

    init(score: Double, band: String, gates: [CoherenceGate], auditFindings: [CoherenceAuditFinding], shortReport: String) {
        self.score = score; self.band = band; self.gates = gates
        self.auditFindings = auditFindings; self.shortReport = shortReport
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        score = try c.decodeIfPresent(Double.self, forKey: .score) ?? 0
        band = try c.decodeIfPresent(String.self, forKey: .band) ?? "caution"
        gates = (try? c.decodeIfPresent([CoherenceGate].self, forKey: .gates)) ?? []
        auditFindings = (try? c.decodeIfPresent([CoherenceAuditFinding].self, forKey: .auditFindings)) ?? []
        shortReport = try c.decodeIfPresent(String.self, forKey: .shortReport) ?? ""
    }

    var bandLabel: String {
        switch band {
        case "ready": "Ready"
        case "veto": "High friction risk"
        default: "Caution"
        }
    }

    /// Normalizes server score (`0...100`) or legacy unit score (`0...1`) into integer `0...100`.
    var scorePercent: Int {
        Self.normalizePercent(score)
    }

    /// Normalized `0...1` fraction for circular progress rings.
    var scoreUnit: Double {
        Double(scorePercent) / 100.0
    }

    static func normalizePercent(_ raw: Double) -> Int {
        let scaled = raw <= 1.0 && raw >= 0.0 ? raw * 100.0 : raw
        return max(0, min(100, Int(scaled.rounded())))
    }

    var autoFixableCount: Int { auditFindings.filter(\.autoFixable).count }
}

nonisolated struct CoherenceFixResult: Decodable, Sendable {
    let appliedFixes: [String]
    let beforeScore: Double
    let afterScore: Double
    let report: CoherenceReport
}

nonisolated struct WafPurgeResult: Decodable, Sendable {
    struct Token: Decodable, Sendable { let name: String; let domain: String; let vendor: String }
    let purged: [Token]
    let preservedCookieCount: Int
}

nonisolated struct ServerErrorBody: Decodable, Sendable {
    let error: String
    let message: String?
    let code: String?
    let subjectId: String?
    let subjectName: String?
}

// MARK: - Companion Pairing URI (`hollow://pair`)

nonisolated struct PairingPayload: Equatable, Sendable {
    let baseURL: String
    let token: String
    let hostName: String?

    static func parse(_ raw: String) -> PairingPayload? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let comps = URLComponents(string: trimmed),
              comps.scheme?.lowercased() == "hollow",
              comps.host?.lowercased() == "pair",
              let items = comps.queryItems else {
            return nil
        }
        let map = Dictionary(items.compactMap { item in
            item.value.map { (item.name.lowercased(), $0) }
        }, uniquingKeysWith: { _, latest in latest })
        guard let url = map["url"], !url.isEmpty,
              let token = map["token"], !token.isEmpty else {
            return nil
        }
        return PairingPayload(baseURL: url, token: token, hostName: map["host"])
    }
}

// MARK: - Blind-Handle Encrypted Autofill Vault (Cards, Personal Presets, Entities, Docs)

nonisolated struct AutofillPresetMetadata: Codable, Hashable, Sendable {
    var cardBrand: String?
    var cardLast4: String?
    var cardExpMonth: Int?
    var cardExpYear: Int?
    var maxAmountCents: UInt64?
    var allowedCurrencies: [String] = []
    var allowedMerchants: [String] = []
    var requireKnownPspIframe: Bool = false
    var maskedSummary: String?
    var availableFields: [String] = []

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        cardBrand = try c.decodeIfPresent(String.self, forKey: .cardBrand)
        cardLast4 = try c.decodeIfPresent(String.self, forKey: .cardLast4)
        cardExpMonth = try c.decodeIfPresent(Int.self, forKey: .cardExpMonth)
        cardExpYear = try c.decodeIfPresent(Int.self, forKey: .cardExpYear)
        maxAmountCents = try c.decodeIfPresent(UInt64.self, forKey: .maxAmountCents)
        allowedCurrencies = try c.decodeIfPresent([String].self, forKey: .allowedCurrencies) ?? []
        allowedMerchants = try c.decodeIfPresent([String].self, forKey: .allowedMerchants) ?? []
        requireKnownPspIframe = try c.decodeIfPresent(Bool.self, forKey: .requireKnownPspIframe) ?? false
        maskedSummary = try c.decodeIfPresent(String.self, forKey: .maskedSummary)
        availableFields = try c.decodeIfPresent([String].self, forKey: .availableFields) ?? []
    }
}

nonisolated struct AutofillPreset: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let kind: String
    let alias: String
    let label: String
    let handle: String
    let tier: Int
    let profileId: String?
    let countryCode: String?
    let metadata: AutofillPresetMetadata
    let createdAt: String
    let updatedAt: String
}

nonisolated struct ProposedFillField: Codable, Identifiable, Hashable, Sendable {
    var id: String { fieldKey }
    let fieldKey: String
    let label: String
    let selector: String?
    let required: Bool
    let maskedPreview: String?
    let selectedByDefault: Bool
}

nonisolated struct AutofillGuardrail: Codable, Identifiable, Hashable, Sendable {
    var id: String { code + message }
    let code: String
    let severity: String
    let message: String
}

nonisolated struct PendingFillApproval: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let nonce: String
    let presetId: String
    let presetAlias: String
    let presetKind: String
    let presetLabel: String
    let presetSummary: String
    let tier: Int
    let profileId: String?
    let taskId: String?
    let origin: String
    let formAction: String?
    let frameOrigin: String?
    let visibleTotal: String?
    let currency: String?
    let domFormHash: String
    let fields: [ProposedFillField]
    let guardrails: [AutofillGuardrail]
    let hardBlocked: Bool
    let nonSubmitEnforced: Bool
    let createdAt: String
    let expiresAt: String
}

nonisolated struct ApproveFillRequest: Codable, Sendable {
    let nonce: String
    let selectedFields: [String]?
    let currentOrigin: String?
    let currentVisibleTotal: String?
    let currentDomFormHash: String?
    let approvalSource: String
}

nonisolated struct RejectFillRequest: Codable, Sendable {
    let reason: String?
    let approvalSource: String
}

nonisolated struct AutofillReceipt: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let taskId: String?
    let profileId: String?
    let origin: String
    let presetId: String
    let presetAlias: String
    let presetKind: String
    let presetLabel: String
    let fieldsFilled: [String]
    let approvalSource: String
    let visibleTotal: String?
    let status: String
    let submittedByHuman: Bool
    let createdAt: String
}

nonisolated struct ExecuteFillResult: Codable, Sendable {
    let approvalId: String
    let status: String
    let fieldsFilled: [String]
    let cdpInjectedCount: Int
    let redactionShieldActive: Bool
    let postCardClickFrozen: Bool
    let receipt: AutofillReceipt
}
