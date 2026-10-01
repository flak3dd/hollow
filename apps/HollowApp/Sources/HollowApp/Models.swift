//
//  Models.swift
//  Hollow
//
//  Wire types mirrored from the Rust API's JSON contract.
//
//  Every field the server always sends is non-optional here on purpose: a
//  response that silently drops a required key should fail loudly at decode
//  time rather than surfacing as a blank field in the UI an hour later.
//  Fields the server itself models as `Option` stay optional.
//

import Foundation

// MARK: - Profile

/// A profile as the server stores it.
///
/// Optionality here mirrors the server's `Profile` field for field, not what
/// the UI would like. `identity_id` and friends are genuinely nullable on the
/// wire, and declaring one non-optional buys nothing except a decode failure
/// the first time a profile has no identity assigned yet.
struct Profile: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var name: String
    let identityId: String?
    let personaId: String?
    var proxyId: String?
    var color: String
    var geometry: WindowGeometry
    var settings: BrowserSettings
    var observedEgressIp: String?
    let createdAt: String
    let updatedAt: String
}

/// What a client sends to create or replace a profile.
///
/// `PATCH` merge rules are not uniform: `settings` is atomic (omit = defaults),
/// while `color` / `geometry` are leave-on-omit. Attachment ids (`proxyId`,
/// `identityId`, `personaId`) are three-state on the server — omit / null / id —
/// so this type always encodes those three keys, writing JSON `null` when the
/// Swift value is nil. That is what lets Profile → Proxy → None actually stick.
struct ProfileSpec: Codable, Sendable {
    var name: String
    var color: String?
    var geometry: WindowGeometry?
    var settings: BrowserSettings?
    var proxyId: String?
    /// Attached geo identity. Encoded as JSON null when nil so PATCH can clear.
    var identityId: String? = nil
    /// Attached persona. Same clear-via-null rule as `identityId`.
    var personaId: String? = nil

    enum CodingKeys: String, CodingKey {
        case name, color, geometry, settings, proxyId, identityId, personaId
    }

    init(
        name: String,
        color: String? = nil,
        geometry: WindowGeometry? = nil,
        settings: BrowserSettings? = nil,
        proxyId: String? = nil,
        identityId: String? = nil,
        personaId: String? = nil
    ) {
        self.name = name
        self.color = color
        self.geometry = geometry
        self.settings = settings
        self.proxyId = proxyId
        self.identityId = identityId
        self.personaId = personaId
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        color = try c.decodeIfPresent(String.self, forKey: .color)
        geometry = try c.decodeIfPresent(WindowGeometry.self, forKey: .geometry)
        settings = try c.decodeIfPresent(BrowserSettings.self, forKey: .settings)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        personaId = try c.decodeIfPresent(String.self, forKey: .personaId)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(name, forKey: .name)
        try c.encodeIfPresent(color, forKey: .color)
        try c.encodeIfPresent(geometry, forKey: .geometry)
        try c.encodeIfPresent(settings, forKey: .settings)
        // Always encode attachment keys so nil becomes JSON null (detach), not
        // an omitted key (leave alone). Matches the server's Option<Option<Id>>.
        try c.encode(proxyId, forKey: .proxyId)
        try c.encode(identityId, forKey: .identityId)
        try c.encode(personaId, forKey: .personaId)
    }
}

// MARK: - Geometry

struct WindowGeometry: Codable, Hashable, Sendable {
    var maxWidth: Int?
    var maxHeight: Int?
    var minWidth: Int?
    var minHeight: Int?
}

// MARK: - Browser settings

struct BrowserSettings: Codable, Hashable, Sendable {
    var headless: Bool
    var userAgent: String?
    var acceptLanguages: String?
    var timezone: String?
    /// Custom default homepage (http(s)/about:/chrome:). Nil = Chrome new-tab.
    var homepage: String?
    /// When true, Save/Launch fill timezone + Accept-Language from the attached
    /// proxy's expected country. Off by default. Unknown geo leaves free-form
    /// values alone; an attached Identity still wins at launch.
    var autoAdjustFromProxyGeo: Bool
    var hideAutomation: Bool
    var extraArgs: [String]
    /// Unpacked extension directories to load alongside the profile.
    ///
    /// Each entry is an absolute path to a directory containing a Chrome
    /// extension `manifest.json`. At launch these are merged with Hollow's own
    /// extensions (the theme, if themed) into a single `--load-extension` flag.
    var extensions: [String]

    /// The server's defaults, used for a freshly created profile and as the
    /// starting point when the server ever sends a spec that omits a key.
    static let `default` = BrowserSettings(
        headless: false,
        userAgent: nil,
        acceptLanguages: nil,
        timezone: nil,
        homepage: "https://amiunique.org/",
        autoAdjustFromProxyGeo: false,
        hideAutomation: true,
        extraArgs: [],
        extensions: []
    )

    enum CodingKeys: String, CodingKey {
        case headless, userAgent, acceptLanguages, timezone, homepage
        case autoAdjustFromProxyGeo, hideAutomation, extraArgs, extensions
    }

    init(
        headless: Bool,
        userAgent: String?,
        acceptLanguages: String?,
        timezone: String?,
        homepage: String? = nil,
        autoAdjustFromProxyGeo: Bool = false,
        hideAutomation: Bool,
        extraArgs: [String],
        extensions: [String]
    ) {
        self.headless = headless
        self.userAgent = userAgent
        self.acceptLanguages = acceptLanguages
        self.timezone = timezone
        self.homepage = homepage
        self.autoAdjustFromProxyGeo = autoAdjustFromProxyGeo
        self.hideAutomation = hideAutomation
        self.extraArgs = extraArgs
        self.extensions = extensions
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        headless = try c.decodeIfPresent(Bool.self, forKey: .headless) ?? false
        userAgent = try c.decodeIfPresent(String.self, forKey: .userAgent)
        acceptLanguages = try c.decodeIfPresent(String.self, forKey: .acceptLanguages)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone)
        homepage = try c.decodeIfPresent(String.self, forKey: .homepage) ?? "https://amiunique.org/"
        autoAdjustFromProxyGeo = try c.decodeIfPresent(Bool.self, forKey: .autoAdjustFromProxyGeo) ?? false
        hideAutomation = try c.decodeIfPresent(Bool.self, forKey: .hideAutomation) ?? true
        extraArgs = try c.decodeIfPresent([String].self, forKey: .extraArgs) ?? []
        extensions = try c.decodeIfPresent([String].self, forKey: .extensions) ?? []
    }
}

// MARK: - Launch

/// The response to a successful launch.
struct Launched: Codable, Sendable {
    let profileId: String
    let engine: String
    let debugPort: Int
    let themed: Bool
}

// MARK: - Proxy

struct ProxyView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let kind: ProxyKind
    let host: String
    let port: Int
    let socksRemoteDns: Bool
    let expectedCountry: String?
    let expectedIp: String?
    /// Whether credentials are stored. The values never leave the server.
    let hasCredentials: Bool
}

enum ProxyKind: String, Codable, Hashable, Sendable {
    case http
    case socks5
    case wireGuard = "wire_guard"

    var label: String {
        switch self {
        case .http: "HTTP CONNECT"
        case .socks5: "SOCKS5"
        case .wireGuard: "WireGuard"
        }
    }
}

/// A proxy as supplied to the server when creating or replacing one.
///
/// `password` is write-only in the server's API: it is sealed on the way in and
/// there is no read counterpart anywhere. So the editor must never try to
/// repopulate it from `ProxyView` — see `ProxyDraft`.
struct ProxyInput: Codable, Sendable {
    var name: String
    var kind: ProxyKind
    var host: String
    var port: Int
    var username: String?
    var password: String?
    var socksRemoteDns: Bool
    var expectedCountry: String?
    var expectedIp: String?
}

// MARK: - Skin

struct Skin: Codable, Hashable, Sendable {
    var theme: Theme = .auto
    var accent: Accent = .indigo
    var radius: Radius = .rounded
    var density: Density = .comfortable

    static let `default` = Skin()
}

enum Theme: String, Codable, CaseIterable, Sendable {
    case light, dark, auto
}

enum Accent: String, Codable, CaseIterable, Sendable {
    case indigo, teal, amber, rose, moss, slate
}

enum Radius: String, Codable, CaseIterable, Sendable {
    case sharp, rounded, pill
}

enum Density: String, Codable, CaseIterable, Sendable {
    case compact, comfortable
}

// MARK: - Fingerprint

/// What a running profile's browser gives away about itself.
///
/// Produced by the server by attaching to the *running* instance and probing
/// it, so the answer describes the profile's own browser rather than the
/// machine this app happens to be running on. Nothing here is patched: the
/// server reports, and a finding is a finding to fix in the profile's settings
/// or its launch flags, not something to hide.
///
/// `snapshot` is sent by the server and deliberately not declared. It is the
/// raw evidence, it is large, and the findings already carry the parts a
/// person acts on — so decoding it here would be paying to hold a page's worth
/// of text in a view that never reads it.
struct FingerprintReport: Codable, Sendable {
    let findings: [Finding]
    let worstSeverity: Severity?
    let fatalCount: Int
    let warningCount: Int
    let infoCount: Int
    /// Whether the probe actually reached a browser.
    ///
    /// Separate from an empty `findings` list on purpose. "Checked, nothing
    /// wrong" and "could not check" must never render the same way, and a view
    /// that showed a green badge for a profile that was never inspected would be
    /// the most confident wrong thing this app could do.
    let verified: Bool

    /// True only when a browser was inspected *and* nothing was found.
    ///
    /// A warning still counts against this: a warning is a signal that
    /// distinguishes this browser from an ordinary one, which is the thing
    /// being asked about.
    var isCoherent: Bool { verified && findings.isEmpty }
}

/// One inconsistency, with enough context to act on it.
struct Finding: Codable, Identifiable, Sendable {
    /// A stable identifier rather than a message, so a finding can be tracked
    /// across runs and a reworded summary does not look like a new problem.
    var id: String { check }
    let check: String
    let severity: Severity
    let summary: String
    let observed: String?
    let expected: String?
    let remedy: String?
}

enum Severity: String, Codable, Sendable, CaseIterable {
    /// Identifies the browser as automated on its own.
    case fatal
    /// Means something only in combination with others.
    case warning
    /// An oddity worth recording, not a signal.
    case info

    var label: String {
        switch self {
        case .fatal: "Fatal"
        case .warning: "Warning"
        case .info: "Info"
        }
    }
}

// MARK: - Identity / Persona

/// A reusable geo identity as the server stores it.
struct GeoIdentity: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var timezone: String
    var timezoneOffsetMinutes: Int
    var language: String
    var languages: [String]
    var latitude: Double
    var longitude: Double
    var accuracyMetres: UInt32
    var claimedOs: ClaimedOs
}

enum ClaimedOs: String, Codable, Hashable, Sendable, CaseIterable {
    case macos
    case windows
    case linux

    var label: String {
        switch self {
        case .macos: "macOS"
        case .windows: "Windows"
        case .linux: "Linux"
        }
    }
}

/// Body for creating or replacing an identity.
struct IdentityInput: Codable, Sendable {
    var timezone: String
    var timezoneOffsetMinutes: Int
    var language: String
    var languages: [String]
    var latitude: Double
    var longitude: Double
    var accuracyMetres: UInt32
    var claimedOs: ClaimedOs

    init(
        timezone: String,
        timezoneOffsetMinutes: Int = 0,
        language: String,
        languages: [String] = [],
        latitude: Double,
        longitude: Double,
        accuracyMetres: UInt32 = 100,
        claimedOs: ClaimedOs = .macos
    ) {
        self.timezone = timezone
        self.timezoneOffsetMinutes = timezoneOffsetMinutes
        self.language = language
        self.languages = languages.isEmpty ? [language] : languages
        self.latitude = latitude
        self.longitude = longitude
        self.accuracyMetres = accuracyMetres
        self.claimedOs = claimedOs
    }
}

/// A persona: synthetic PII fields presented to sites.
struct Persona: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var fields: [String: String]
}

struct PersonaInput: Codable, Sendable {
    var fields: [String: String]
}

// MARK: - Archives

/// Result of `POST /profiles/{id}/export`. CamelCase on the wire.
struct ArchiveExport: Codable, Sendable {
    var path: String
    var bytes: UInt64
    var sourceProfileId: String
}

/// Summary from `POST /archives/inspect`. CamelCase on the wire.
struct ArchiveInspectView: Codable, Sendable {
    var manifestVersion: UInt32
    var profileName: String
    var sourceProfileId: String
    var fileCount: Int
    var hasIdentity: Bool
    var hasPersona: Bool
}

struct ArchivePathBody: Codable, Sendable {
    var path: String
}

/// Cookie jar export format matching `GET …/cookies/export?format=`.
enum CookieExportFormat: String, Sendable, CaseIterable {
    case netscape
    case json

    var fileExtension: String {
        switch self {
        case .netscape: "txt"
        case .json: "json"
        }
    }

    var contentTypeHint: String {
        switch self {
        case .netscape: "Netscape cookies.txt"
        case .json: "JSON cookie array"
        }
    }
}

// MARK: - Cookies

/// One cookie, as the server carries it.
///
/// Field names follow the JSON export shape, matching the Rust `Cookie` struct
/// in `core::cookie`. `camelCase` on the wire is handled by the encoder's
/// `.convertToSnakeCase` / `.convertFromSnakeCase` strategy, so no
/// `CodingKeys` are needed here.
struct CookieItem: Codable, Identifiable, Hashable, Sendable {
    /// Synthesised: domain + name is unique enough for a list row.
    var id: String { "\(domain)/\(name)" }

    var name: String
    var value: String
    /// Host, without a leading dot.
    var domain: String
    var path: String
    /// Unix seconds, or `nil` for a session cookie.
    var expirationDate: Int64?
    var session: Bool
    var hostOnly: Bool
    var httpOnly: Bool
    var secure: Bool
    var sameSite: SameSite

    /// A short human label for a list row.
    var label: String { "\(domain) · \(name)" }

    /// Whether this cookie has expired relative to `now`.
    var isExpired: Bool {
        guard let exp = expirationDate else { return false }
        return exp < Int64(Date().timeIntervalSince1970)
    }

    /// A display-friendly expiry string.
    var expiryLabel: String {
        if session { return "Session" }
        guard let exp = expirationDate else { return "Session" }
        let date = Date(timeIntervalSince1970: TimeInterval(exp))
        return date.formatted(date: .abbreviated, time: .shortened)
    }
}

/// Cross-site request policy, matching the Rust `SameSite` enum.
enum SameSite: String, Codable, Hashable, Sendable, CaseIterable {
    case unspecified
    case lax
    case strict
    case noRestriction = "no_restriction"

    var label: String {
        switch self {
        case .unspecified: "Unspecified"
        case .lax: "Lax"
        case .strict: "Strict"
        case .noRestriction: "None"
        }
    }
}

/// A cookie the parser refused.
struct SkippedCookie: Codable, Sendable {
    var line: Int?
    var name: String?
    var reason: String
}

/// The result of importing a cookie file.
struct CookieImportResult: Codable, Sendable {
    var cookies: [CookieItem]
    var skipped: [SkippedCookie]
}

// MARK: - Errors


/// An error body as the server renders it: `{"error": "..."}`.
///
/// The server deliberately collapses internal faults to the literal string
/// "internal error" and logs the real chain, so this is the most detail a
/// client is entitled to and the message is shown to the user verbatim.
struct ServerErrorBody: Decodable, Sendable {
    let error: String
}

// MARK: - Agent

/// A site credential the agent can use during a task.
struct SiteCredentialModel: Codable, Sendable {
    var site: String
    var username: String
    var password: String
}

/// A task the agent runs on a profile's browser.
struct AgentTaskSpec: Codable, Sendable {
    var task: String
    var url: String?
    var maxSteps: Int?
    var credentials: [SiteCredentialModel]
}

/// One task, as the server returns it.
struct AgentTaskView: Codable, Identifiable, Sendable {
    let id: String
    let profileId: String
    let state: String
    let task: String
    let steps: [AgentStep]
    let result: String?
    let error: String?
    let createdAt: String
    let updatedAt: String

    var isLive: Bool {
        state == "queued" || state == "running"
    }

    var isDone: Bool { state == "done" }
    var isFailed: Bool { state == "failed" || state == "cancelled" }

    var summary: String {
        if let r = result, !r.isEmpty { return r }
        if let e = error, !e.isEmpty { return "Failed: \(e)" }
        if let last = steps.last { return last.outcome }
        return state
    }
}

/// One recorded step.
struct AgentStep: Codable, Sendable {
    let index: Int
    let action: AgentAction
    let outcome: String
}

struct AgentAction: Codable, Sendable {
    let action: String
    let reference: String?
    let value: String?
    let url: String?
    let expression: String?
    let result: String?
    let reason: String?
    let thought: String?
}

struct LocalEndpointView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let baseUrl: String
    let model: String
    let hasApiKey: Bool
}

struct LocalEndpointInput: Codable, Sendable {
    var id: String?
    var name: String
    var baseUrl: String
    var model: String
    var apiKey: String?
}

struct AgentConfigView: Codable, Sendable {
    let baseUrl: String
    let model: String
    let hasApiKey: Bool
    /// Saved local OpenAI-compatible endpoints; empty only before first load.
    var endpoints: [LocalEndpointView]
    var activeEndpointId: String?
}

struct AgentConfigInput: Codable, Sendable {
    var baseUrl: String?
    var model: String?
    var apiKey: String?
    var endpoints: [LocalEndpointInput]?
    var activeEndpointId: String?
}
