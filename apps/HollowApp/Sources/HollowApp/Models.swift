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
enum ProfileLifecycleState: String, Codable, Hashable, CaseIterable, Sendable {
    case quarantined
    case warming
    case ready
    case cooldown
    case burned

    var label: String {
        switch self {
        case .quarantined: "Quarantined"
        case .warming: "Warming"
        case .ready: "Ready"
        case .cooldown: "Cooldown"
        case .burned: "Burned"
        }
    }
}

enum ProfileEngine: String, Codable, Hashable, CaseIterable, Sendable {
    case vendored
    case hollow
    case stock

    var label: String {
        switch self {
        case .vendored: "Auto (Hollow Engine)"
        case .hollow: "Hollow Engine (Strict)"
        case .stock: "Stock Chrome (CDP)"
        }
    }
}

/// 4-tier automation harness fallback policy mirrored from `hollow_core::ProfileHarness`.
enum ProfileHarness: String, Codable, Hashable, CaseIterable, Identifiable, Sendable {
    case vendored
    case grokStrict = "grok_strict"
    case externalAcp = "external_acp"
    case minimalBuiltin = "minimal_builtin"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .vendored: "Automatic — Grok Build with Fallback"
        case .grokStrict: "Strict Grok Build"
        case .externalAcp: "External ACP CLI"
        case .minimalBuiltin: "Built-in Micro-Loop"
        }
    }

    var shortLabel: String {
        switch self {
        case .vendored: "Auto (4-Tier)"
        case .grokStrict: "Grok Strict"
        case .externalAcp: "External ACP"
        case .minimalBuiltin: "Built-in"
        }
    }

    var subtitle: String {
        switch self {
        case .vendored: "Runs verified Grok Build (Tier 1), falling over to External ACP (Tier 2) or Built-in Micro-Loop (Tier 3)."
        case .grokStrict: "Requires verified Grok Build; refuses execution rather than falling over to another harness."
        case .externalAcp: "Starts on your chosen external ACP stdio CLI (claude, codex, opencode, or custom)."
        case .minimalBuiltin: "Uses Hollow's embedded <350-LoC OpenAI-compatible tool-calling loop with zero external binary."
        }
    }
}

/// 1-click Tier 2 external ACP CLI preset mirrored from `hollow_core::ExternalAcpPreset`.
enum ExternalAcpPreset: String, Codable, Hashable, CaseIterable, Identifiable, Sendable {
    case claude
    case codex
    case opencode
    case custom

    var id: String { rawValue }

    var label: String {
        switch self {
        case .claude: "Claude Code"
        case .codex: "Codex CLI"
        case .opencode: "OpenCode"
        case .custom: "Custom Command"
        }
    }

    var binaryName: String? {
        switch self {
        case .claude: "claude"
        case .codex: "codex"
        case .opencode: "opencode"
        case .custom: nil
        }
    }
}

struct Profile: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var name: String
    let identityId: String?
    var proxyId: String?
    var proxyRequired: Bool
    var engine: ProfileEngine
    var color: String
    var geometry: WindowGeometry
    var settings: BrowserSettings
    var observedEgressIp: String?
    var lifecycleState: ProfileLifecycleState
    var cooldownUntil: String?
    let createdAt: String
    let updatedAt: String
    /// Labels for finding and filtering. Empty on servers without tags.
    var tags: [String] = []
    /// One-level folder; nil is unfiled (and what older servers report).
    var folder: String? = nil

    enum CodingKeys: String, CodingKey {
        case id, name, identityId, proxyId, proxyRequired, engine
        case color, geometry, settings, observedEgressIp
        case lifecycleState, cooldownUntil, createdAt, updatedAt
        case tags, folder
    }

    init(
        id: String,
        name: String,
        identityId: String? = nil,
        proxyId: String? = nil,
        proxyRequired: Bool = false,
        engine: ProfileEngine = .vendored,
        color: String,
        geometry: WindowGeometry,
        settings: BrowserSettings,
        observedEgressIp: String? = nil,
        lifecycleState: ProfileLifecycleState = .quarantined,
        cooldownUntil: String? = nil,
        createdAt: String,
        updatedAt: String,
        tags: [String] = [],
        folder: String? = nil
    ) {
        self.id = id
        self.name = name
        self.identityId = identityId
        self.proxyId = proxyId
        self.proxyRequired = proxyRequired
        self.engine = engine
        self.color = color
        self.geometry = geometry
        self.settings = settings
        self.observedEgressIp = observedEgressIp
        self.lifecycleState = lifecycleState
        self.cooldownUntil = cooldownUntil
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.tags = tags
        self.folder = folder
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired) ?? false
        engine = try c.decodeIfPresent(ProfileEngine.self, forKey: .engine) ?? .vendored
        color = try c.decode(String.self, forKey: .color)
        geometry = try c.decode(WindowGeometry.self, forKey: .geometry)
        settings = try c.decode(BrowserSettings.self, forKey: .settings)
        observedEgressIp = try c.decodeIfPresent(String.self, forKey: .observedEgressIp)
        lifecycleState = try c.decodeIfPresent(ProfileLifecycleState.self, forKey: .lifecycleState) ?? .quarantined
        cooldownUntil = try c.decodeIfPresent(String.self, forKey: .cooldownUntil)
        createdAt = try c.decode(String.self, forKey: .createdAt)
        updatedAt = try c.decode(String.self, forKey: .updatedAt)
        tags = try c.decodeIfPresent([String].self, forKey: .tags) ?? []
        folder = try c.decodeIfPresent(String.self, forKey: .folder)
    }
}

/// What a client sends to create or replace a profile.
///
/// `PATCH` merge rules are not uniform: `settings` is atomic (omit = defaults),
/// while `color` / `geometry` are leave-on-omit. Attachment ids (`proxyId`,
/// `identityId`) are three-state on the server — omit / null / id —
/// so this type always encodes those keys, writing JSON `null` when the
/// Swift value is nil. That is what lets Profile → Proxy → None actually stick.
struct ProfileSpec: Codable, Sendable {
    var name: String
    var color: String?
    var geometry: WindowGeometry?
    var settings: BrowserSettings?
    var proxyId: String?
    /// Attached geo identity. Encoded as JSON null when nil so PATCH can clear.
    var identityId: String? = nil
    /// Whether direct launches are blocked when `proxyId` is nil.
    var proxyRequired: Bool? = nil
    /// Per-profile engine preference (`vendored` default, `hollow` opt-in).
    var engine: ProfileEngine? = nil
    /// Replacement tag list; nil leaves the tags alone (and keeps the request
    /// valid on servers that predate tags, which refuse unknown keys).
    var tags: [String]? = nil
    /// When true, `folder` is sent (nil → JSON null, which clears it).
    var sendsFolder = false
    var folder: String? = nil

    enum CodingKeys: String, CodingKey {
        case name, color, geometry, settings, proxyId, identityId, proxyRequired, engine
        case tags, folder
    }

    init(
        name: String,
        color: String? = nil,
        geometry: WindowGeometry? = nil,
        settings: BrowserSettings? = nil,
        proxyId: String? = nil,
        identityId: String? = nil,
        proxyRequired: Bool? = nil,
        engine: ProfileEngine? = nil,
        tags: [String]? = nil,
        sendsFolder: Bool = false,
        folder: String? = nil
    ) {
        self.name = name
        self.color = color
        self.geometry = geometry
        self.settings = settings
        self.proxyId = proxyId
        self.identityId = identityId
        self.proxyRequired = proxyRequired
        self.engine = engine
        self.tags = tags
        self.sendsFolder = sendsFolder
        self.folder = folder
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        color = try c.decodeIfPresent(String.self, forKey: .color)
        geometry = try c.decodeIfPresent(WindowGeometry.self, forKey: .geometry)
        settings = try c.decodeIfPresent(BrowserSettings.self, forKey: .settings)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired)
        engine = try c.decodeIfPresent(ProfileEngine.self, forKey: .engine)
        tags = try c.decodeIfPresent([String].self, forKey: .tags)
        sendsFolder = c.contains(.folder)
        folder = try c.decodeIfPresent(String.self, forKey: .folder)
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
        try c.encodeIfPresent(proxyRequired, forKey: .proxyRequired)
        try c.encodeIfPresent(engine, forKey: .engine)
        try c.encodeIfPresent(tags, forKey: .tags)
        if sendsFolder { try c.encode(folder, forKey: .folder) }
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

enum AgentPresenceMode: String, Codable, Hashable, CaseIterable, Sendable {
    case whisper
    case coPilot = "co_pilot"
    case cockpit

    var label: String {
        switch self {
        case .whisper: "Whisper"
        case .coPilot: "Co-Pilot"
        case .cockpit: "Cockpit"
        }
    }

    var subtitle: String {
        switch self {
        case .whisper: "0 px at rest · summon via ⌘K or ⌃Space only"
        case .coPilot: "Focused ✦ fill · Tab ghost-diffs · calm 15m sentinels"
        case .cockpit: "Persistent ⌘⇧A Side Panel · in-page capsule evicted"
        }
    }
}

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
    var autoPurgeWafOnEgressChange: Bool
    var humanizeInput: Bool
    var agentPresence: AgentPresenceMode
    var harness: ProfileHarness
    var requireCoherenceReady: Bool
    /// When true, Hollow still launches if the proxy exit country disagrees
    /// with the profile timezone and language. Off by default.
    var allowGeoMismatch: Bool
    var defaultMaxSteps: Int?
    var hardwareConcurrency: Int?
    var deviceMemory: Int?
    var webglVendor: String?
    var webglRenderer: String?
    var canvasNoise: Bool
    var audioNoise: Bool
    var clientRectsNoise: Bool
    var mediaDevicesSpoof: Bool
    var noiseSeed: UInt64?
    var screenWidth: Int?
    var screenHeight: Int?
    var extraArgs: [String]
    /// Unpacked extension directories to load alongside the profile.
    ///
    /// Each entry is an absolute path to a directory containing a Chrome
    /// extension `manifest.json`. At launch these are merged with Hollow's own
    /// extensions (the theme, if themed) into a single `--load-extension` flag.
    var extensions: [String]

    var hasHardwareFootprint: Bool {
        hardwareConcurrency != nil
            || deviceMemory != nil
            || (webglVendor != nil && !(webglVendor?.isEmpty ?? true))
            || (webglRenderer != nil && !(webglRenderer?.isEmpty ?? true))
            || screenWidth != nil
            || screenHeight != nil
            || canvasNoise
            || audioNoise
            || clientRectsNoise
            || mediaDevicesSpoof
    }

    mutating func clearHardwareFootprint() {
        hardwareConcurrency = nil
        deviceMemory = nil
        webglVendor = nil
        webglRenderer = nil
        screenWidth = nil
        screenHeight = nil
        canvasNoise = false
        audioNoise = false
        clientRectsNoise = false
        mediaDevicesSpoof = false
        noiseSeed = nil
    }

    /// The server's defaults, used for a freshly created profile and as the
    /// starting point when the server ever sends a spec that omits a key.
    static let `default` = BrowserSettings(
        headless: false,
        userAgent: nil,
        acceptLanguages: nil,
        timezone: nil,
        homepage: "about:blank",
        autoAdjustFromProxyGeo: false,
        hideAutomation: true,
        extraArgs: [],
        extensions: []
    )

    enum CodingKeys: String, CodingKey {
        case headless, userAgent, acceptLanguages, timezone, homepage
        case autoAdjustFromProxyGeo, hideAutomation
        case autoPurgeWafOnEgressChange, humanizeInput, agentPresence, harness, requireCoherenceReady, allowGeoMismatch, defaultMaxSteps
        case hardwareConcurrency, deviceMemory, webglVendor, webglRenderer
        case canvasNoise, audioNoise, clientRectsNoise, mediaDevicesSpoof, noiseSeed
        case screenWidth, screenHeight
        case extraArgs, extensions
    }

    init(
        headless: Bool,
        userAgent: String?,
        acceptLanguages: String?,
        timezone: String?,
        homepage: String? = nil,
        autoAdjustFromProxyGeo: Bool = false,
        hideAutomation: Bool,
        autoPurgeWafOnEgressChange: Bool = false,
        humanizeInput: Bool = false,
        agentPresence: AgentPresenceMode = .whisper,
        harness: ProfileHarness = .vendored,
        requireCoherenceReady: Bool = false,
        allowGeoMismatch: Bool = false,
        defaultMaxSteps: Int? = nil,
        hardwareConcurrency: Int? = nil,
        deviceMemory: Int? = nil,
        webglVendor: String? = nil,
        webglRenderer: String? = nil,
        canvasNoise: Bool = false,
        audioNoise: Bool = false,
        clientRectsNoise: Bool = false,
        mediaDevicesSpoof: Bool = false,
        noiseSeed: UInt64? = nil,
        screenWidth: Int? = nil,
        screenHeight: Int? = nil,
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
        self.autoPurgeWafOnEgressChange = autoPurgeWafOnEgressChange
        self.humanizeInput = humanizeInput
        self.agentPresence = agentPresence
        self.harness = harness
        self.requireCoherenceReady = requireCoherenceReady
        self.allowGeoMismatch = allowGeoMismatch
        self.defaultMaxSteps = defaultMaxSteps
        self.hardwareConcurrency = hardwareConcurrency
        self.deviceMemory = deviceMemory
        self.webglVendor = webglVendor
        self.webglRenderer = webglRenderer
        self.canvasNoise = canvasNoise
        self.audioNoise = audioNoise
        self.clientRectsNoise = clientRectsNoise
        self.mediaDevicesSpoof = mediaDevicesSpoof
        self.noiseSeed = noiseSeed
        self.screenWidth = screenWidth
        self.screenHeight = screenHeight
        self.extraArgs = extraArgs
        self.extensions = extensions
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        headless = try c.decodeIfPresent(Bool.self, forKey: .headless) ?? false
        userAgent = try c.decodeIfPresent(String.self, forKey: .userAgent)
        acceptLanguages = try c.decodeIfPresent(String.self, forKey: .acceptLanguages)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone)
        homepage = c.contains(.homepage)
            ? try c.decode(String?.self, forKey: .homepage)
            : "about:blank"
        autoAdjustFromProxyGeo = try c.decodeIfPresent(Bool.self, forKey: .autoAdjustFromProxyGeo) ?? false
        hideAutomation = try c.decodeIfPresent(Bool.self, forKey: .hideAutomation) ?? false
        autoPurgeWafOnEgressChange = try c.decodeIfPresent(Bool.self, forKey: .autoPurgeWafOnEgressChange) ?? false
        humanizeInput = try c.decodeIfPresent(Bool.self, forKey: .humanizeInput) ?? false
        agentPresence = try c.decodeIfPresent(AgentPresenceMode.self, forKey: .agentPresence) ?? .whisper
        harness = try c.decodeIfPresent(ProfileHarness.self, forKey: .harness) ?? .vendored
        requireCoherenceReady = try c.decodeIfPresent(Bool.self, forKey: .requireCoherenceReady) ?? false
        allowGeoMismatch = try c.decodeIfPresent(Bool.self, forKey: .allowGeoMismatch) ?? false
        defaultMaxSteps = try c.decodeIfPresent(Int.self, forKey: .defaultMaxSteps)
        hardwareConcurrency = try c.decodeIfPresent(Int.self, forKey: .hardwareConcurrency)
        deviceMemory = try c.decodeIfPresent(Int.self, forKey: .deviceMemory)
        webglVendor = try c.decodeIfPresent(String.self, forKey: .webglVendor)
        webglRenderer = try c.decodeIfPresent(String.self, forKey: .webglRenderer)
        canvasNoise = try c.decodeIfPresent(Bool.self, forKey: .canvasNoise) ?? false
        audioNoise = try c.decodeIfPresent(Bool.self, forKey: .audioNoise) ?? false
        clientRectsNoise = try c.decodeIfPresent(Bool.self, forKey: .clientRectsNoise) ?? false
        mediaDevicesSpoof = try c.decodeIfPresent(Bool.self, forKey: .mediaDevicesSpoof) ?? false
        noiseSeed = try c.decodeIfPresent(UInt64.self, forKey: .noiseSeed)
        screenWidth = try c.decodeIfPresent(Int.self, forKey: .screenWidth)
        screenHeight = try c.decodeIfPresent(Int.self, forKey: .screenHeight)
        extraArgs = try c.decodeIfPresent([String].self, forKey: .extraArgs) ?? []
        extensions = try c.decodeIfPresent([String].self, forKey: .extensions) ?? []
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(headless, forKey: .headless)
        try c.encodeIfPresent(userAgent, forKey: .userAgent)
        try c.encodeIfPresent(acceptLanguages, forKey: .acceptLanguages)
        try c.encodeIfPresent(timezone, forKey: .timezone)
        // Always encode homepage (emitting JSON null when nil) so clearing the
        // homepage does not fall back to the server's `default_homepage`.
        try c.encode(homepage, forKey: .homepage)
        try c.encode(autoAdjustFromProxyGeo, forKey: .autoAdjustFromProxyGeo)
        try c.encode(hideAutomation, forKey: .hideAutomation)
        try c.encode(autoPurgeWafOnEgressChange, forKey: .autoPurgeWafOnEgressChange)
        try c.encode(humanizeInput, forKey: .humanizeInput)
        try c.encode(agentPresence, forKey: .agentPresence)
        if harness != .vendored {
            try c.encode(harness, forKey: .harness)
        }
        try c.encode(requireCoherenceReady, forKey: .requireCoherenceReady)
        try c.encode(allowGeoMismatch, forKey: .allowGeoMismatch)
        try c.encodeIfPresent(defaultMaxSteps, forKey: .defaultMaxSteps)
        try c.encodeIfPresent(hardwareConcurrency, forKey: .hardwareConcurrency)
        try c.encodeIfPresent(deviceMemory, forKey: .deviceMemory)
        try c.encodeIfPresent(webglVendor, forKey: .webglVendor)
        try c.encodeIfPresent(webglRenderer, forKey: .webglRenderer)
        try c.encode(canvasNoise, forKey: .canvasNoise)
        try c.encode(audioNoise, forKey: .audioNoise)
        try c.encode(clientRectsNoise, forKey: .clientRectsNoise)
        try c.encode(mediaDevicesSpoof, forKey: .mediaDevicesSpoof)
        try c.encodeIfPresent(noiseSeed, forKey: .noiseSeed)
        try c.encodeIfPresent(screenWidth, forKey: .screenWidth)
        try c.encodeIfPresent(screenHeight, forKey: .screenHeight)
        try c.encode(extraArgs, forKey: .extraArgs)
        try c.encode(extensions, forKey: .extensions)
    }
}

/// Coherent hardware & identity blueprints modelled after Octo Browser's
/// real-device profile templates. Applying a blueprint sets matching
/// User-Agent, CPU concurrency, device memory, WebGL vendor/renderer,
/// window dimensions, and a deterministic per-profile noise seed.
struct HardwareFootprintPreset: Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let platform: String
    let icon: String
    let userAgent: String
    let hardwareConcurrency: Int
    let deviceMemory: Int
    let webglVendor: String
    let webglRenderer: String
    let windowWidth: Int
    let windowHeight: Int

    func apply(
        to settings: inout BrowserSettings,
        geometry: inout WindowGeometry,
        enableNoise: Bool = true
    ) {
        settings.userAgent = userAgent
        settings.hardwareConcurrency = hardwareConcurrency
        settings.deviceMemory = deviceMemory
        settings.webglVendor = webglVendor
        settings.webglRenderer = webglRenderer
        settings.screenWidth = windowWidth
        settings.screenHeight = windowHeight
        settings.canvasNoise = enableNoise
        settings.audioNoise = enableNoise
        settings.clientRectsNoise = enableNoise
        settings.mediaDevicesSpoof = true
        if enableNoise && settings.noiseSeed == nil {
            settings.noiseSeed = Self.randomSeed()
        }
        let currentLangs = settings.acceptLanguages?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if currentLangs.isEmpty {
            settings.acceptLanguages = "en-US,en;q=0.9"
        }
        geometry.maxWidth = windowWidth
        geometry.maxHeight = windowHeight
        if (geometry.minWidth ?? 0) > windowWidth || (geometry.minHeight ?? 0) > windowHeight {
            geometry.minWidth = nil
            geometry.minHeight = nil
        }
    }

    func apply(
        to draft: inout ProfileDraft,
        enableNoise: Bool = true
    ) {
        apply(to: &draft.settings, geometry: &draft.geometry, enableNoise: enableNoise)
    }

    static func defaultFor(claimedOs: ClaimedOs) -> HardwareFootprintPreset {
        let target: String = switch claimedOs {
        case .macos: "macOS"
        case .windows: "Windows"
        case .linux: "Linux"
        }
        return all.first { $0.platform == target } ?? all[0]
    }

    static func randomSeed() -> UInt64 {
        UInt64(UInt32.random(in: 0x1000_0000...0xFFFF_FFFE))
    }

    /// Selects a high-frequency, crowd-blending footprint for the requested OS
    /// (staying within the 15-device Android mobile pool when the active UA is
    /// already Android and no desktop `claimedOs` is pinned), avoiding the
    /// currently active UA/GPU pair so consecutive clicks rotate.
    static func randomCommon(
        for claimedOs: ClaimedOs? = nil,
        avoidingUserAgent currentUA: String? = nil,
        avoidingRenderer currentRenderer: String? = nil
    ) -> HardwareFootprintPreset {
        if claimedOs == nil, let ua = currentUA?.lowercased(), ua.contains("android") {
            return randomMobile(avoidingUserAgent: currentUA, avoidingRenderer: currentRenderer)
        }
        let candidates: [HardwareFootprintPreset] = switch claimedOs {
        case .macos:
            commonPool.filter { $0.platform == "macOS" }
        case .windows:
            commonPool.filter { $0.platform == "Windows" }
        case .linux:
            commonPool.filter { $0.platform == "Linux" }
        case nil:
            #if os(macOS)
            commonPool.filter { $0.platform == "macOS" }
            #else
            commonPool.filter { $0.platform == "Windows" || $0.platform == "macOS" }
            #endif
        }
        let filtered = candidates.filter {
            $0.userAgent != currentUA || $0.webglRenderer != currentRenderer
        }
        let pool = filtered.isEmpty ? candidates : filtered
        return pool.randomElement() ?? all[0]
    }

    /// All 15 mobile device footprints (`platform == "Android"`).
    static var mobilePresets: [HardwareFootprintPreset] {
        presets(for: "Android")
    }

    /// All 15 macOS device blueprints (`platform == "macOS"`).
    static var macosPresets: [HardwareFootprintPreset] {
        presets(for: "macOS")
    }

    /// All 15 Windows device blueprints (`platform == "Windows"`).
    static var windowsPresets: [HardwareFootprintPreset] {
        presets(for: "Windows")
    }

    /// All Linux device blueprints (`platform == "Linux"`).
    static var linuxPresets: [HardwareFootprintPreset] {
        presets(for: "Linux")
    }

    /// All desktop device blueprints (`macOS`, `Windows`, `Linux`).
    static var desktopPresets: [HardwareFootprintPreset] {
        all.filter { $0.platform.caseInsensitiveCompare("Android") != .orderedSame }
    }

    /// Picks a random mobile footprint from the 15-device Android catalogue,
    /// avoiding the currently selected UA/renderer so consecutive clicks rotate.
    static func randomMobile(
        avoidingUserAgent currentUA: String? = nil,
        avoidingRenderer currentRenderer: String? = nil
    ) -> HardwareFootprintPreset {
        let candidates = mobilePresets
        let filtered = candidates.filter {
            $0.userAgent != currentUA || $0.webglRenderer != currentRenderer
        }
        let pool = filtered.isEmpty ? candidates : filtered
        return pool.randomElement() ?? candidates[0]
    }

    /// Short one-line hardware summary for tooltips and blueprint pickers.
    var summary: String {
        "\(hardwareConcurrency) cores · \(deviceMemory) GB · \(windowWidth)×\(windowHeight)"
    }

    /// Combined deduplicated catalog of featured blueprints and crowd-blending presets.
    static var catalog: [HardwareFootprintPreset] {
        var seen = Set<String>()
        return (all + commonPool).filter { seen.insert($0.id).inserted }
    }

    /// Filters featured blueprints by platform label (`"macOS"`, `"Windows"`, `"Linux"`, `"Android"`).
    static func presets(for platform: String) -> [HardwareFootprintPreset] {
        all.filter { $0.platform.caseInsensitiveCompare(platform) == .orderedSame }
    }

    static let all: [HardwareFootprintPreset] = [
        // MARK: macOS (15 Apple Silicon Blueprints)
        HardwareFootprintPreset(
            id: "macos-m3-pro",
            name: "MacBook Air 13\" M1",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "macos-m2-air",
            name: "MacBook Air 13\" M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "macos-m2-air-15",
            name: "MacBook Air 15\" M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1710,
            windowHeight: 1107
        ),
        HardwareFootprintPreset(
            id: "macos-m3-air",
            name: "MacBook Air 13\" M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "macos-m3-air-15",
            name: "MacBook Air 15\" M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1710,
            windowHeight: 1107
        ),
        HardwareFootprintPreset(
            id: "macos-m1-pro-14",
            name: "MacBook Pro 14\" M1 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "macos-m1-max-16",
            name: "MacBook Pro 16\" M1 Max",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Max, Unspecified Version)",
            windowWidth: 1728,
            windowHeight: 1117
        ),
        HardwareFootprintPreset(
            id: "macos-m2-pro-14",
            name: "MacBook Pro 14\" M2 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "macos-m2-max-16",
            name: "MacBook Pro 16\" M2 Max",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Max, Unspecified Version)",
            windowWidth: 1728,
            windowHeight: 1117
        ),
        HardwareFootprintPreset(
            id: "macos-m3-pro-14",
            name: "MacBook Pro 14\" M3 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "macos-m3-max-16",
            name: "MacBook Pro 16\" M3 Max",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 14,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Max, Unspecified Version)",
            windowWidth: 1728,
            windowHeight: 1117
        ),
        HardwareFootprintPreset(
            id: "macos-m4-pro",
            name: "MacBook Pro 14\" M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "macos-m4-pro-16",
            name: "MacBook Pro 16\" M4 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 14,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4 Pro, Unspecified Version)",
            windowWidth: 1728,
            windowHeight: 1117
        ),
        HardwareFootprintPreset(
            id: "macos-mini-m4",
            name: "Mac mini M4 (FHD)",
            platform: "macOS",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "macos-studio-m2",
            name: "Mac Studio M2 Max",
            platform: "macOS",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Max, Unspecified Version)",
            windowWidth: 2560,
            windowHeight: 1440
        ),

        // MARK: Windows (15 NVIDIA / Intel / AMD Blueprints)
        HardwareFootprintPreset(
            id: "win11-rtx3060",
            name: "RTX 3060 Desktop",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-iris-xe",
            name: "Intel UHD / Iris Xe Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-iris-xe-1536",
            name: "Intel Iris Xe Laptop (125% Scale)",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1536,
            windowHeight: 864
        ),
        HardwareFootprintPreset(
            id: "win11-uhd-620",
            name: "ThinkPad · Intel UHD 620",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 620 (0x00005917) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-uhd-770",
            name: "Core i7 Office · Intel UHD 770",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 770 (0x00004680) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-arc-graphics",
            name: "Core Ultra · Intel Arc Graphics",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 16,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Arc(TM) Graphics (0x00007D55) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1200
        ),
        HardwareFootprintPreset(
            id: "win11-gtx-1650",
            name: "GTX 1650 Mainstream Desktop",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce GTX 1650 (0x00001F82) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-rtx-3050-laptop",
            name: "RTX 3050 Creator Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3050 Laptop GPU (0x000025A2) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-rtx-3070-qhd",
            name: "RTX 3070 Desktop (QHD)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3070 (0x00002484) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 2560,
            windowHeight: 1440
        ),
        HardwareFootprintPreset(
            id: "win11-rtx4060-laptop",
            name: "RTX 4060 Gaming Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028E0) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-rtx-4060-desktop",
            name: "RTX 4060 Desktop",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-rtx4070",
            name: "RTX 4070 Workstation (QHD)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 16,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 (0x00002786) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 2560,
            windowHeight: 1440
        ),
        HardwareFootprintPreset(
            id: "win11-rtx-4080-4k",
            name: "RTX 4080 Enthusiast (4K)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 16,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4080 (0x00002704) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 3840,
            windowHeight: 2160
        ),
        HardwareFootprintPreset(
            id: "win11-radeon-780m",
            name: "Ryzen Radeon 780M Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon 780M Graphics (0x000015BF) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1200
        ),
        HardwareFootprintPreset(
            id: "win11-edge-iris-xe",
            name: "Edge · Intel Iris Xe Business",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36 Edg/146.0.0.0",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),

        // MARK: Linux
        HardwareFootprintPreset(
            id: "linux-radeon",
            name: "Radeon RX 6700 XT",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon RX 6700 XT (navi22, LLVM 15.0.7), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "linux-intel-iris",
            name: "Ubuntu · Mesa Intel Iris Xe",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) Xe Graphics (TGL GT2), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "linux-nvidia-rtx3070",
            name: "Fedora · NVIDIA RTX 3070",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA Corporation)",
            webglRenderer: "ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3070/PCIe/SSE2, OpenGL 4.5.0)",
            windowWidth: 2560,
            windowHeight: 1440
        ),

        // MARK: Mobile (15 Crowd-Blending Android Device Blueprints)
        HardwareFootprintPreset(
            id: "android-pixel9",
            name: "Pixel 9 Mobile",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            windowWidth: 412,
            windowHeight: 915
        ),
        HardwareFootprintPreset(
            id: "android-pixel9-pro",
            name: "Pixel 9 Pro",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9 Pro) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            windowWidth: 427,
            windowHeight: 952
        ),
        HardwareFootprintPreset(
            id: "android-pixel9-pro-xl",
            name: "Pixel 9 Pro XL",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9 Pro XL) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            windowWidth: 448,
            windowHeight: 998
        ),
        HardwareFootprintPreset(
            id: "android-pixel8-pro",
            name: "Pixel 8 Pro",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 8 Pro) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            windowWidth: 412,
            windowHeight: 915
        ),
        HardwareFootprintPreset(
            id: "android-pixel8a",
            name: "Pixel 8a",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 8a) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715 MC7, OpenGL ES 3.2)",
            windowWidth: 412,
            windowHeight: 892
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s24",
            name: "Galaxy S24 Ultra",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; SM-S928B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 832
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s24-plus",
            name: "Galaxy S24+ (Snapdragon)",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; SM-S926U) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 832
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s24-exynos",
            name: "Galaxy S24 (Exynos Xclipse)",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Samsung Electronics Co., Ltd.)",
            webglRenderer: "ANGLE (Samsung Electronics Co., Ltd., Samsung Xclipse 940, OpenGL ES 3.2)",
            windowWidth: 360,
            windowHeight: 780
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s23-ultra",
            name: "Galaxy S23 Ultra",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 14; SM-S918B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 740, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 824
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s23",
            name: "Galaxy S23",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 14; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 740, OpenGL ES 3.2)",
            windowWidth: 360,
            windowHeight: 780
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-a55",
            name: "Galaxy A55 5G",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 14; SM-A556E) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Samsung Electronics Co., Ltd.)",
            webglRenderer: "ANGLE (Samsung Electronics Co., Ltd., Samsung Xclipse 530, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 854
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-a54",
            name: "Galaxy A54 5G",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 14; SM-A546B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G68 MC4, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 854
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-zfold6",
            name: "Galaxy Z Fold6 (Cover)",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; SM-F956B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 368,
            windowHeight: 884
        ),
        HardwareFootprintPreset(
            id: "android-oneplus-12",
            name: "OnePlus 12",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; CPH2581) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 360,
            windowHeight: 800
        ),
        HardwareFootprintPreset(
            id: "android-xiaomi-14",
            name: "Xiaomi 14",
            platform: "Android",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (Linux; Android 14; 23127PN0CG) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 393,
            windowHeight: 873
        ),
    ]

    /// Extended catalogue of high-frequency, crowd-blending desktop fingerprints
    /// used by User-Agent and Blueprint randomisation. Every entry pairs a
    /// current stable Chromium release (Chrome 146 / Edge 146) with
    /// Chromium's 8 GB `deviceMemory` cap, 8 logical CPU cores, and top-share
    /// GPU/resolution pairs.
    static let commonPool: [HardwareFootprintPreset] = [
        // Windows (14 crowd entries)
        HardwareFootprintPreset(
            id: "common-win-chrome157-uhd",
            name: "Chrome 146 · Intel UHD Graphics",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-irisxe",
            name: "Chrome 146 · Intel Iris Xe",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-uhd",
            name: "Chrome 146 · Intel UHD Graphics",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-irisxe",
            name: "Chrome 146 · Intel Iris Xe",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-uhd620",
            name: "Chrome 146 · Intel UHD 620",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 620 (0x00005917) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-uhd770",
            name: "Chrome 146 · Intel UHD 770",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 770 (0x00004680) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-rtx3060",
            name: "Chrome 146 · NVIDIA RTX 3060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-rtx3060",
            name: "Chrome 146 · NVIDIA RTX 3060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-rtx4060",
            name: "Chrome 146 · NVIDIA RTX 4060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-gtx1650",
            name: "Chrome 146 · NVIDIA GTX 1650",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce GTX 1650 (0x00001F82) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-radeon-vega",
            name: "Chrome 146 · AMD Radeon Graphics",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon(TM) Graphics (0x00001638) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1536,
            windowHeight: 864
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-radeon-780m",
            name: "Chrome 146 · AMD Radeon 780M",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon 780M Graphics (0x000015BF) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-edge157-uhd",
            name: "Edge 146 · Intel UHD Graphics",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36 Edg/146.0.0.0",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1536,
            windowHeight: 864
        ),
        HardwareFootprintPreset(
            id: "common-win-edge158-irisxe",
            name: "Edge 146 · Intel Iris Xe",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36 Edg/146.0.0.0",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),

        // macOS (10 crowd entries — Apple M1/M2/M3/M4 & native logical displays)
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m1",
            name: "Chrome 146 · Apple M1",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m1",
            name: "Chrome 146 · Apple M1",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m1pro",
            name: "Chrome 146 · Apple M1 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m2",
            name: "Chrome 146 · Apple M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m2",
            name: "Chrome 146 · Apple M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m2pro",
            name: "Chrome 146 · Apple M2 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m3",
            name: "Chrome 146 · Apple M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m3",
            name: "Chrome 146 · Apple M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m4",
            name: "Chrome 146 · Apple M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m4",
            name: "Chrome 146 · Apple M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1680,
            windowHeight: 1050
        ),

        // Linux (6 crowd entries — Mesa Intel / AMD Radeon / NVIDIA)
        HardwareFootprintPreset(
            id: "common-linux-chrome157-uhd620",
            name: "Chrome 146 · Mesa Intel UHD 620",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) UHD Graphics 620 (KBL GT2), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-irisxe",
            name: "Chrome 146 · Mesa Intel Iris Xe",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) Xe Graphics (TGL GT2), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome157-rpl",
            name: "Chrome 146 · Mesa Intel Graphics (RPL-P)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) Graphics (RPL-P), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-radeon",
            name: "Chrome 146 · AMD Radeon RX 6700 XT",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon RX 6700 XT (navi22, LLVM 15.0.7), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome157-radeon6600",
            name: "Chrome 146 · AMD Radeon RX 6600",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon RX 6600 (navi23, LLVM 15.0.7), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-rtx3060",
            name: "Chrome 146 · NVIDIA RTX 3060",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA Corporation)",
            webglRenderer: "ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3060/PCIe/SSE2, OpenGL 4.5.0)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
    ]
}

// MARK: - Launch

/// The response to a successful launch.
struct Launched: Codable, Sendable {
    let profileId: String
    let engine: String
    let debugPort: Int
    let themed: Bool
    let egressIp: String?
    let fingerprintAppliedBy: String?

    init(
        profileId: String,
        engine: String,
        debugPort: Int,
        themed: Bool,
        egressIp: String? = nil,
        fingerprintAppliedBy: String? = nil
    ) {
        self.profileId = profileId
        self.engine = engine
        self.debugPort = debugPort
        self.themed = themed
        self.egressIp = egressIp
        self.fingerprintAppliedBy = fingerprintAppliedBy
    }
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
    /// When `true` on an update (or test of an edited saved proxy) and both
    /// `username` and `password` are omitted, the server keeps the proxy's
    /// existing sealed credentials instead of clearing them.
    var preserveCredentials: Bool = false
}

/// Wire-level TLS, timing, and echo telemetry observed through a proxy tunnel.
struct ProxyWireTelemetry: Codable, Hashable, Sendable {
    var connectMs: Int? = nil
    var roundTripMs: Int? = nil
    var tlsVersion: String? = nil
    var tlsCipher: String? = nil
    var alpnProtocol: String? = nil
    var echoJa4: String? = nil
    var echoHttpProtocol: String? = nil
    var echoClientTcpRttMs: Int? = nil
    var multiHopRttSuspect: Bool = false

    enum CodingKeys: String, CodingKey {
        case connectMs, roundTripMs, tlsVersion, tlsCipher, alpnProtocol
        case echoJa4, echoHttpProtocol, echoClientTcpRttMs, multiHopRttSuspect
    }

    init(
        connectMs: Int? = nil,
        roundTripMs: Int? = nil,
        tlsVersion: String? = nil,
        tlsCipher: String? = nil,
        alpnProtocol: String? = nil,
        echoJa4: String? = nil,
        echoHttpProtocol: String? = nil,
        echoClientTcpRttMs: Int? = nil,
        multiHopRttSuspect: Bool = false
    ) {
        self.connectMs = connectMs
        self.roundTripMs = roundTripMs
        self.tlsVersion = tlsVersion
        self.tlsCipher = tlsCipher
        self.alpnProtocol = alpnProtocol
        self.echoJa4 = echoJa4
        self.echoHttpProtocol = echoHttpProtocol
        self.echoClientTcpRttMs = echoClientTcpRttMs
        self.multiHopRttSuspect = multiHopRttSuspect
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        connectMs = try c.decodeIfPresent(Int.self, forKey: .connectMs)
        roundTripMs = try c.decodeIfPresent(Int.self, forKey: .roundTripMs)
        tlsVersion = try c.decodeIfPresent(String.self, forKey: .tlsVersion)
        tlsCipher = try c.decodeIfPresent(String.self, forKey: .tlsCipher)
        alpnProtocol = try c.decodeIfPresent(String.self, forKey: .alpnProtocol)
        echoJa4 = try c.decodeIfPresent(String.self, forKey: .echoJa4)
        echoHttpProtocol = try c.decodeIfPresent(String.self, forKey: .echoHttpProtocol)
        echoClientTcpRttMs = try c.decodeIfPresent(Int.self, forKey: .echoClientTcpRttMs)
        multiHopRttSuspect = try c.decodeIfPresent(Bool.self, forKey: .multiHopRttSuspect) ?? false
    }
}

/// Live egress identity observed through a tested proxy tunnel.
struct ProxyEgress: Codable, Hashable, Sendable {
    let ip: String
    let country: String?
    let city: String?
    var region: String? = nil
    var timezone: String? = nil
    let asn: String?
    var ipClass: String? = nil
    var wire: ProxyWireTelemetry? = nil
}

/// Structured multi-stage diagnostic verdict returned by
/// `POST /proxies/{id}/test` and `POST /proxies/test`.
struct ProxyTestReport: Codable, Hashable, Sendable {
    let ok: Bool
    let stage: String
    let tcpMs: Int?
    let totalMs: Int
    let tcpOk: Bool
    let tunnelOk: Bool
    let authUsed: Bool
    let egress: ProxyEgress?
    var ipClass: String? = nil
    var wire: ProxyWireTelemetry? = nil
    let expectationsMatched: Bool?
    let message: String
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
/// Key browser attributes captured live from the probed browser tab.
struct FingerprintSnapshot: Codable, Hashable, Sendable {
    var userAgent: String?
    var platform: String?
    var webglVendor: String?
    var webglRenderer: String?
    var hardwareConcurrency: Int?
    var deviceMemory: Double?
    var screenWidth: Int?
    var screenHeight: Int?
    var screenAvailWidth: Int?
    var availWidth: Int?
    var availHeight: Int?
    var languages: [String]?
    var plugins: [String]?
    var pluginsLength: Int?
    var webgpuVendor: String?
    var webgpuArchitecture: String?
    var webglMaxTextureSize: Int?
    var devicePixelRatio: Double?
    var detectedOsFonts: [String]?
    var connectionEffectiveType: String?
    var connectionRtt: Int?
    var pdfViewerEnabled: Bool?
    var h264Supported: Bool?
    var webrtcHostIpLeak: Bool?

    var effectivePluginsCount: Int? {
        plugins?.count ?? pluginsLength
    }
}

/// Signals stored on the profile, written in plain language. This is not a
/// live probe of a running browser.
struct FingerprintLab: Codable, Equatable, Sendable {
    var profileName: String
    var signals: [LabSignal]
    var plain: [String]
}

struct LabSignal: Codable, Equatable, Sendable, Identifiable {
    var id: String { label }
    var label: String
    var value: String
    var plain: String
}

struct SheetRowError: Codable, Sendable {
    var line: Int
    var message: String
}

struct SheetImportResult: Codable, Sendable {
    var created: [Profile]
    var errors: [SheetRowError]
}

struct FingerprintReport: Codable, Sendable {
    let findings: [Finding]
    let worstSeverity: Severity?
    let fatalCount: Int
    let warningCount: Int
    let infoCount: Int
    /// cleanip.io reading of the exit IP, when the server included one.
    var cleanip: CleanIpAssessment?
    /// Whether the probe actually reached a browser.
    ///
    /// Separate from an empty `findings` list on purpose. "Checked, nothing
    /// wrong" and "could not check" must never render the same way, and a view
    /// that showed a green badge for a profile that was never inspected would be
    /// the most confident wrong thing this app could do.
    let verified: Bool
    var snapshot: FingerprintSnapshot? = nil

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

// MARK: - Identity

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
    var proxyRequired: Bool

    enum CodingKeys: String, CodingKey {
        case manifestVersion, profileName, sourceProfileId, fileCount, hasIdentity, proxyRequired
    }

    init(
        manifestVersion: UInt32,
        profileName: String,
        sourceProfileId: String,
        fileCount: Int,
        hasIdentity: Bool,
        proxyRequired: Bool = false
    ) {
        self.manifestVersion = manifestVersion
        self.profileName = profileName
        self.sourceProfileId = sourceProfileId
        self.fileCount = fileCount
        self.hasIdentity = hasIdentity
        self.proxyRequired = proxyRequired
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        manifestVersion = try c.decode(UInt32.self, forKey: .manifestVersion)
        profileName = try c.decode(String.self, forKey: .profileName)
        sourceProfileId = try c.decode(String.self, forKey: .sourceProfileId)
        fileCount = try c.decode(Int.self, forKey: .fileCount)
        hasIdentity = try c.decode(Bool.self, forKey: .hasIdentity)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired) ?? false
    }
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
    /// Synthesised: hostOnly + domain + path + name uniquely identifies a cookie in RFC 6265.
    var id: String { "\(hostOnly ? "" : ".")\(domain)\(path)/\(name)" }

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
    /// True when the profile was stopped: the server parked the import for the
    /// next launch, so `cookies` is empty and nothing is in a jar yet. The
    /// server has always sent this; the app used to drop it, which made a
    /// successful staged import look like an import of nothing.
    var staged: Bool
}

// MARK: - Errors


/// An error body as the server renders it: `{"error": "..."}`.
///
/// The server deliberately collapses internal faults to the literal string
/// "internal error" and logs the real chain, so this is the most detail a
/// client is entitled to and the message is shown to the user verbatim.
///
/// `code` / `subject_id` / `subject_name` are additive keys that appear only
/// on failures the client can resolve itself (today: a proxy whose stored
/// password no longer opens). They are optional because every other error
/// shape — and every error from an older server — still decodes here.
struct ServerErrorBody: Decodable, Sendable {
    let error: String
    var message: String?
    var code: String?
    var subjectId: String?
    var subjectName: String?
}

// MARK: - Agent

/// A site credential the agent can use during a task.
struct SiteCredentialModel: Codable, Sendable {
    var site: String
    var username: String
    var password: String
}

/// Metadata for a task paused at a human-in-the-loop gate (`awaiting_human`).
struct HumanGateModel: Codable, Sendable {
    let kind: String
    let reason: String
    let observedUrl: String
    let triggeredAt: String
    let leaseExpiresAt: String
    let timeoutPolicy: String?
}

/// Result of one external completion proof check.
struct ProofResultModel: Codable, Sendable {
    let passed: Bool
    let detail: String
}

/// Payload for `POST /tasks/{id}/resume`.
struct ResumeTaskBody: Codable, Sendable {
    var operatorNote: String? = nil
    var editedPlanSteps: [String]? = nil
}

struct TaskMessageBody: Codable, Sendable {
    var text: String
}

struct TaskExtendBody: Codable, Sendable {
    var extraSecs: UInt64
}

struct TaskContinueBody: Codable, Sendable {
    var extraSteps: Int?
}

struct OpenWindowView: Codable, Sendable {
    var mode: String
    var headless: Bool
    var pid: UInt32? = nil
}

/// Payload for `POST /tasks/{id}/yield` (Zero-Friction Co-Pilot Shared Control).
struct YieldTaskBody: Codable, Sendable {
    var reason: String?
}

/// Payload for `POST /tasks/{id}/nudge` (`#12` Mid-Run Note Injection).
struct NudgeTaskBody: Codable, Sendable {
    let message: String
}

/// Incremental SSE event payload streamed over `GET /agent/events` and `GET /tasks/{id}/events`.
struct AgentSSEEventModel: Codable, Sendable {
    let seq: Int
    let taskId: String
    let kind: String
    let state: String
    var stepIndex: Int? = nil
    var detail: String? = nil
    let timestamp: String
}

/// Per-step token accounting reported by OpenAI-compatible providers (`#6`).
struct StepTokenUsageModel: Codable, Hashable, Sendable {
    let promptTokens: Int
    let completionTokens: Int
    let totalTokens: Int
}

/// Task-level aggregated token usage and estimated USD spend (`#6`).
struct TaskUsageViewModel: Codable, Hashable, Sendable {
    var promptTokens: Int = 0
    var completionTokens: Int = 0
    var totalTokens: Int = 0
    var estimatedCostUsd: Double = 0.0
}

/// Open browser tab summary from `GET /profiles/{id}/tabs` (`@Tab` context chips).
struct ProfileTabView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let url: String
    let title: String
    let focused: Bool
    let background: Bool
}

/// Secret-free Vault metadata from `GET /vault/secrets` (`@vault:<alias>` chips & Vault studio).
struct VaultSecretChipView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let alias: String
    let primaryOrigin: String
    var allowedOrigins: [String]? = nil
    var profileId: String? = nil
    var allowNonPasswordInput: Bool? = nil
    var hasUsername: Bool? = nil
    var hasPassword: Bool? = nil
    var hasTotp: Bool? = nil
    var hasToken: Bool? = nil
    let handles: [String]
    var updatedAt: String? = nil
}

/// Payload for creating or updating an encrypted Vault secret (`POST / PUT /vault/secrets`).
struct VaultSecretInputModel: Codable, Sendable {
    var alias: String
    var primaryOrigin: String
    var allowedOrigins: [String] = []
    var profileId: String? = nil
    var allowNonPasswordInput: Bool = false
    var username: String? = nil
    var password: String? = nil
    var totpSecret: String? = nil
    var apiToken: String? = nil
}

enum VaultCsvDuplicateMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case skip
    case update
    case error

    var id: String { rawValue }

    var label: String {
        switch self {
        case .skip: "Skip existing aliases"
        case .update: "Update existing aliases"
        case .error: "Report duplicates as errors"
        }
    }
}

struct VaultCsvImportBodyModel: Codable, Sendable {
    var csv: String
    var duplicateMode: VaultCsvDuplicateMode = .skip
    var defaultKind: String? = nil
}

struct VaultCsvRowIssueModel: Codable, Hashable, Identifiable, Sendable {
    var id: String { "\(line):\(alias ?? ""):\(message)" }
    let line: Int
    var alias: String? = nil
    let message: String
}

struct VaultSecretsCsvImportResultModel: Codable, Sendable {
    let totalRows: Int
    let created: [VaultSecretChipView]
    let updated: [VaultSecretChipView]
    let skipped: [VaultCsvRowIssueModel]
    let errors: [VaultCsvRowIssueModel]
}

struct AutofillCsvImportResultModel: Codable, Sendable {
    let totalRows: Int
    let created: [AutofillPresetViewModel]
    let updated: [AutofillPresetViewModel]
    let skipped: [VaultCsvRowIssueModel]
    let errors: [VaultCsvRowIssueModel]
}

// MARK: - Blind-Handle Encrypted Autofill Vault (Cards, Personal Presets, Entities, Documents)

struct AutofillPresetMetadataModel: Hashable, Sendable {
    var cardBrand: String? = nil
    var last4: String? = nil
    var expMonth: Int? = nil
    var expYear: Int? = nil
    var cardLast4: String? = nil
    var cardExpMonth: Int? = nil
    var cardExpYear: Int? = nil
    var maxAmountCents: UInt64? = nil
    var allowedCurrencies: [String] = []
    var allowedMerchants: [String] = []
    var requireKnownPspIframe: Bool = false
    var maskedSummary: String? = nil
    var availableFields: [String] = []
    var allowedOrigins: [String] = []
    var docFilename: String? = nil
    var docMime: String? = nil
    var docType: String? = nil
    var docBytes: Int? = nil
    var expiresAt: String? = nil
    var billingCountry: String? = nil
    var billingRegion: String? = nil
    var billingCity: String? = nil
    var binPrefix: String? = nil
    var issuerCountry: String? = nil
    var cardStatus: String? = nil
    var cooldownUntil: String? = nil

    var effectiveLast4: String? { last4 ?? cardLast4 }
    var effectiveExpMonth: Int? { expMonth ?? cardExpMonth }
    var effectiveExpYear: Int? { expYear ?? cardExpYear }
}

extension AutofillPresetMetadataModel: Codable {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cardBrand = try c.decodeIfPresent(String.self, forKey: .cardBrand)
        self.last4 = try c.decodeIfPresent(String.self, forKey: .last4)
        self.expMonth = try c.decodeIfPresent(Int.self, forKey: .expMonth)
        self.expYear = try c.decodeIfPresent(Int.self, forKey: .expYear)
        self.cardLast4 = try c.decodeIfPresent(String.self, forKey: .cardLast4)
        self.cardExpMonth = try c.decodeIfPresent(Int.self, forKey: .cardExpMonth)
        self.cardExpYear = try c.decodeIfPresent(Int.self, forKey: .cardExpYear)
        self.maxAmountCents = try c.decodeIfPresent(UInt64.self, forKey: .maxAmountCents)
        self.allowedCurrencies = try c.decodeIfPresent([String].self, forKey: .allowedCurrencies) ?? []
        self.allowedMerchants = try c.decodeIfPresent([String].self, forKey: .allowedMerchants) ?? []
        self.requireKnownPspIframe = try c.decodeIfPresent(Bool.self, forKey: .requireKnownPspIframe) ?? false
        self.maskedSummary = try c.decodeIfPresent(String.self, forKey: .maskedSummary)
        self.availableFields = try c.decodeIfPresent([String].self, forKey: .availableFields) ?? []
        self.allowedOrigins = try c.decodeIfPresent([String].self, forKey: .allowedOrigins) ?? []
        self.docFilename = try c.decodeIfPresent(String.self, forKey: .docFilename)
        self.docMime = try c.decodeIfPresent(String.self, forKey: .docMime)
        self.docType = try c.decodeIfPresent(String.self, forKey: .docType)
        self.docBytes = try c.decodeIfPresent(Int.self, forKey: .docBytes)
        self.expiresAt = try c.decodeIfPresent(String.self, forKey: .expiresAt)
        self.billingCountry = try c.decodeIfPresent(String.self, forKey: .billingCountry)
        self.billingRegion = try c.decodeIfPresent(String.self, forKey: .billingRegion)
        self.billingCity = try c.decodeIfPresent(String.self, forKey: .billingCity)
        self.binPrefix = try c.decodeIfPresent(String.self, forKey: .binPrefix)
        self.issuerCountry = try c.decodeIfPresent(String.self, forKey: .issuerCountry)
        self.cardStatus = try c.decodeIfPresent(String.self, forKey: .cardStatus)
        self.cooldownUntil = try c.decodeIfPresent(String.self, forKey: .cooldownUntil)
    }
}

struct AutofillPresetViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let kind: String
    let alias: String
    let label: String
    let handle: String
    let tier: Int
    var profileId: String? = nil
    var countryCode: String? = nil
    let metadata: AutofillPresetMetadataModel
    let createdAt: String
    let updatedAt: String
}

struct AutofillPresetInputModel: Codable, Sendable {
    var kind: String
    var alias: String
    var label: String
    var tier: Int? = nil
    var profileId: String? = nil
    var countryCode: String? = nil
    var maxAmountCents: UInt64? = nil
    var allowedCurrencies: [String] = []
    var allowedMerchants: [String] = []
    var requireKnownPspIframe: Bool? = nil
    var allowedOrigins: [String] = []
    // Card
    var cardNumber: String? = nil
    var cardCvv: String? = nil
    var cardExpMonth: Int? = nil
    var cardExpYear: Int? = nil
    var cardholderName: String? = nil
    var billingPostalCode: String? = nil
    var billingCountry: String? = nil
    var billingRegion: String? = nil
    var billingCity: String? = nil
    var issuerCountry: String? = nil
    var cardStatus: String? = nil
    // Personal
    var fullName: String? = nil
    var firstName: String? = nil
    var lastName: String? = nil
    var email: String? = nil
    var phone: String? = nil
    var addressLine1: String? = nil
    var addressLine2: String? = nil
    var city: String? = nil
    var state: String? = nil
    var postalCode: String? = nil
    var country: String? = nil
    var dateOfBirth: String? = nil
    var govIdNumber: String? = nil
    var shippingNotes: String? = nil
    // Business / Tax Entity
    var legalName: String? = nil
    var tradeName: String? = nil
    var taxId: String? = nil
    var billingEmail: String? = nil
    var billingPhone: String? = nil
    var iban: String? = nil
    var bsbAccount: String? = nil
    // Document
    var docFilename: String? = nil
    var docMime: String? = nil
    var docType: String? = nil
    var docBase64: String? = nil
    var expiresAt: String? = nil
}

struct ProposedFillFieldModel: Codable, Hashable, Identifiable, Sendable {
    var id: String { fieldKey }
    let fieldKey: String
    let label: String
    var selector: String? = nil
    let required: Bool
    var maskedPreview: String? = nil
    let selectedByDefault: Bool
}

struct AutofillGuardrailModel: Codable, Hashable, Identifiable, Sendable {
    var id: String { code + message }
    let code: String
    let severity: String
    let message: String
}

struct PendingFillApprovalViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let nonce: String
    let presetId: String
    let presetAlias: String
    let presetKind: String
    let presetLabel: String
    let presetSummary: String
    let tier: Int
    var profileId: String? = nil
    var taskId: String? = nil
    let origin: String
    var formAction: String? = nil
    var frameOrigin: String? = nil
    var frameOrigins: [String]? = nil
    var visibleTotal: String? = nil
    var currency: String? = nil
    let domFormHash: String
    let fields: [ProposedFillFieldModel]
    let guardrails: [AutofillGuardrailModel]
    let hardBlocked: Bool
    let nonSubmitEnforced: Bool
    let createdAt: String
    let expiresAt: String
}

struct ApproveFillBodyModel: Codable, Sendable {
    let nonce: String
    var selectedFields: [String]? = nil
    var currentOrigin: String? = nil
    var currentVisibleTotal: String? = nil
    var currentDomFormHash: String? = nil
    var approvalSource: String = "desktop"
}

struct RejectFillBodyModel: Codable, Sendable {
    var reason: String? = nil
    var approvalSource: String = "desktop"
}

struct AutofillReceiptViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var taskId: String? = nil
    var profileId: String? = nil
    let origin: String
    let presetId: String
    let presetAlias: String
    let presetKind: String
    let presetLabel: String
    let fieldsFilled: [String]
    let approvalSource: String
    var visibleTotal: String? = nil
    let status: String
    let submittedByHuman: Bool
    let createdAt: String
}

struct ExecuteFillResultModel: Codable, Sendable {
    let approvalId: String
    let status: String
    let fieldsFilled: [String]
    let cdpInjectedCount: Int
    let redactionShieldActive: Bool
    let postCardClickFrozen: Bool
    let receipt: AutofillReceiptViewModel
}

struct CardTransactionViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var cardPresetId: String? = nil
    let cardAlias: String
    let cardLabel: String
    var cardLast4: String? = nil
    var profileId: String? = nil
    var taskId: String? = nil
    var receiptId: String? = nil
    let merchantOrigin: String
    var amountCents: UInt64? = nil
    var currency: String? = nil
    var billingCountry: String? = nil
    var billingRegion: String? = nil
    var egressCountry: String? = nil
    var egressRegion: String? = nil
    let outcome: String
    var declineCode: String? = nil
    var threeDsStatus: String = "none"
    var fillToSubmitMs: UInt64? = nil
    var submittedByHuman: Bool = false
    var matrixScore: Double? = nil
    var matrixBand: String? = nil
    let createdAt: String
}

struct CardTransactionInputModel: Codable, Sendable {
    var cardPresetId: String? = nil
    var profileId: String? = nil
    var merchantOrigin: String
    var amountCents: UInt64? = nil
    var currency: String? = nil
    var outcome: String
    var declineCode: String? = nil
    var threeDsStatus: String? = nil
    var fillToSubmitMs: UInt64? = nil
    var submittedByHuman: Bool? = true
}

struct CardVelocitySummaryModel: Hashable, Sendable {
    var totalTransactions: Int = 0
    var attempts15m: Int = 0
    var attempts1h: Int = 0
    var attempts24h: Int = 0
    var declines1h: Int = 0
    var declines24h: Int = 0
    var consecutiveDeclines: Int = 0
    var hardDeclineSeen: Bool = false
    var inCooldown: Bool = false
    var cooldownUntil: String? = nil
    var lastOutcome: String? = nil
    var lastDeclineCode: String? = nil
    var lastThreeDsStatus: String? = nil
    var lastFillToSubmitMs: UInt64? = nil
}

extension CardVelocitySummaryModel: Codable {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.totalTransactions = try c.decodeIfPresent(Int.self, forKey: .totalTransactions) ?? 0
        self.attempts15m = try c.decodeIfPresent(Int.self, forKey: .attempts15m) ?? 0
        self.attempts1h = try c.decodeIfPresent(Int.self, forKey: .attempts1h) ?? 0
        self.attempts24h = try c.decodeIfPresent(Int.self, forKey: .attempts24h) ?? 0
        self.declines1h = try c.decodeIfPresent(Int.self, forKey: .declines1h) ?? 0
        self.declines24h = try c.decodeIfPresent(Int.self, forKey: .declines24h) ?? 0
        self.consecutiveDeclines = try c.decodeIfPresent(Int.self, forKey: .consecutiveDeclines) ?? 0
        self.hardDeclineSeen = try c.decodeIfPresent(Bool.self, forKey: .hardDeclineSeen) ?? false
        self.inCooldown = try c.decodeIfPresent(Bool.self, forKey: .inCooldown) ?? false
        self.cooldownUntil = try c.decodeIfPresent(String.self, forKey: .cooldownUntil)
        self.lastOutcome = try c.decodeIfPresent(String.self, forKey: .lastOutcome)
        self.lastDeclineCode = try c.decodeIfPresent(String.self, forKey: .lastDeclineCode)
        self.lastThreeDsStatus = try c.decodeIfPresent(String.self, forKey: .lastThreeDsStatus)
        self.lastFillToSubmitMs = try c.decodeIfPresent(UInt64.self, forKey: .lastFillToSubmitMs)
    }
}

struct CardTransactionOutcomeModel: Codable, Sendable {
    let transaction: CardTransactionViewModel
    let velocity: CardVelocitySummaryModel
    var cardStatus: String? = nil
}

/// Typed `{{param.x}}` slot on a Hybrid Playbook.
struct PlaybookParameterModel: Codable, Hashable, Sendable {
    let name: String
    var description: String = ""
    var required: Bool = false
    var defaultValue: String? = nil
}

/// Quarantined role-constrained selector self-heal awaiting operator promotion (`Decision A4`).
struct PendingHealModel: Codable, Identifiable, Hashable, Sendable {
    var id: String { healId }
    let healId: String
    let stepIndex: Int
    let originalLocator: String
    let proposedLocator: String
    let matchedRole: String
    let matchedName: String
    let observedUrl: String
    let createdAt: String
}

/// One step in a saved or demonstration-recorded Hybrid Playbook.
struct PlaybookStepModel: Codable, Hashable, Sendable {
    let step: String
    var url: String? = nil
    var locator: String? = nil
    var value: String? = nil
    var key: String? = nil
    var option: String? = nil
    var kind: String? = nil
    var expression: String? = nil
    var outputKey: String? = nil
    var goal: String? = nil

    var summaryLabel: String {
        switch step {
        case "navigate": "navigate \(url ?? "")"
        case "click": "click \(locator ?? "")"
        case "fill": "fill \(locator ?? "") ← \(value ?? "")"
        case "press": "press \(key ?? "")"
        case "select": "select \(option ?? "") on \(locator ?? "")"
        case "wait": "wait \(kind ?? "")"
        case "extract": "extract → \(outputKey ?? "")"
        case "export_cookies": "export_cookies → \(outputKey ?? "")"
        case "agent_step": "agent_step: \(goal ?? "")"
        default: step
        }
    }
}

/// Saved or demonstration-recorded Hybrid Playbook (`GET /playbooks`).
struct PlaybookSummaryView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let description: String
    let version: Int
    var parameters: [PlaybookParameterModel]? = nil
    var steps: [PlaybookStepModel]? = nil
    var onLocatorMiss: String? = nil
    var pendingHeals: [PendingHealModel]? = nil
}

/// Request body for `POST /profiles/{id}/playbooks/{pid}/run`.
struct RunPlaybookBody: Codable, Sendable {
    var params: [String: String] = [:]
    var closureTier: String = "auto"
    var stopBrowserOnComplete: Bool = false
}

/// Request body for `POST /playbooks/{id}/promote-heals`.
struct PromoteHealsBody: Codable, Sendable {
    var healIds: [String] = []
}

/// Declarative external completion proof sent on `AgentTaskSpec`.
struct ProofSpecInputModel: Codable, Hashable, Sendable {
    var type: String
    var pattern: String? = nil
    var substring: String? = nil
    var selector: String? = nil
    var name: String? = nil
    var requiredKeys: [String]? = nil

    var summaryLabel: String {
        switch type {
        case "url_matches": "URL matches \(pattern ?? "")"
        case "title_contains": "Title contains “\(substring ?? "")”"
        case "page_text_contains": "Page contains “\(substring ?? "")”"
        case "page_text_excludes": "Page excludes “\(substring ?? "")”"
        case "selector_present": "Selector present \(selector ?? "")"
        case "selector_absent": "Selector absent \(selector ?? "")"
        case "cookie_present": "Cookie \(name ?? "")"
        case "result_json":
            if let keys = requiredKeys, !keys.isEmpty {
                "JSON keys: \(keys.joined(separator: ", "))"
            } else {
                "Valid JSON result"
            }
        default: type
        }
    }
}

/// Multi-profile Fleet Batch models (`GET / POST /batches`).
struct BatchPartitionModel: Codable, Hashable, Sendable {
    let profileId: String
    let state: String
    let taskId: String?
    let expectedEgressIp: String?
    let error: String?
}

struct BatchViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let state: String
    let concurrency: Int
    let partitions: [BatchPartitionModel]
    let succeededCount: Int
    let failedCount: Int
    let createdAt: String
    let updatedAt: String

    var isLive: Bool { state == "queued" || state == "running" }
}

struct BatchWorkloadInputModel: Codable, Sendable {
    var kind: String
    var playbookId: String? = nil
    var params: [String: String]? = nil
    var spec: AgentTaskSpec? = nil
}

struct BatchSpecInputModel: Codable, Sendable {
    var name: String
    var profileIds: [String]
    var workload: BatchWorkloadInputModel
    var concurrency: Int? = nil
    var enforceUniqueEgressIp: Bool = false
    var stopBrowserOnComplete: Bool = true
    var staggerMs: Int = 250
}

/// Recurring automation schedule models (`GET / POST /agent/schedules`).
struct ScheduleSpecModel: Codable, Hashable, Sendable {
    var id: String? = nil
    var name: String
    var profileId: String
    var task: String
    var cronish: String? = nil
    var repeatWindowSecs: Int? = nil
    var jitterSecs: Int? = nil
    var maxSteps: Int? = nil
    var headless: Bool? = nil
}

struct ScheduleViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let profileId: String
    let active: Bool
    let spec: ScheduleSpecModel
    let createdAt: String
    let updatedAt: String

    var cadenceLabel: String {
        if let c = spec.cronish, !c.isEmpty { return "cron: \(c)" }
        if let s = spec.repeatWindowSecs { return "every \(s)s" }
        return "scheduled"
    }

    var nextRunSummary: String {
        guard active else { return "Paused" }
        if let secs = spec.repeatWindowSecs, secs > 0 {
            let fmt = ISO8601DateFormatter()
            fmt.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            let parsed = fmt.date(from: updatedAt) ?? ISO8601DateFormatter().date(from: updatedAt)
            if let anchor = parsed {
                let nextDate = anchor.addingTimeInterval(TimeInterval(secs))
                let remaining = Int(nextDate.timeIntervalSinceNow)
                if remaining > 60 {
                    let mins = remaining / 60
                    return "Next in \(mins)m"
                } else if remaining > 0 {
                    return "Next in \(remaining)s"
                }
            }
            return "Every \(secs)s"
        }
        if let c = spec.cronish?.lowercased() {
            if c == "hourly" { return "Next: top of hour" }
            if c == "0 9 * * *" { return "Next: 9:00 AM daily" }
            if c == "0 9 * * 1-5" { return "Next: 9:00 AM weekdays" }
        }
        return "Scheduled · \(cadenceLabel)"
    }
}

/// Live runner concurrency, session budget & cumulative token/spend telemetry (`GET /agent/budget`).
struct AgentBudgetModel: Codable, Equatable, Sendable {
    let activeTasks: Int
    let maxConcurrentTasks: Int
    let openSessions: Int
    let maxConcurrentSessions: Int
    let batchConcurrency: Int
    let batchConcurrencyMax: Int
    var totalPromptTokens: Int? = nil
    var totalCompletionTokens: Int? = nil
    var totalTokens: Int? = nil
    var estimatedCostUsd: Double? = nil
    var completedTasks: Int? = nil
    var failedTasks: Int? = nil
}

/// Least-privilege scoped automation token models (`GET / POST /auth/tokens`).
struct ScopedTokenCapabilitiesModel: Codable, Hashable, Sendable {
    var observe: Bool = true
    var sessionAct: Bool = true
    var runTasks: Bool = true
    var runPlaybooks: Bool = true
    var runBatches: Bool = false
    var manageProfiles: Bool = false
    var deleteProfiles: Bool = false
    var manageProxies: Bool = false
    var manageCookies: Bool = true
    var manageVault: Bool = false
    var fingerprint: Bool = true
    var appearance: Bool = false
}

struct ScopedTokenInputModel: Codable, Sendable {
    var name: String
    var allowedProfiles: [String] = []
    var capabilities: ScopedTokenCapabilitiesModel = ScopedTokenCapabilitiesModel()
    var rateLimitPerMin: Int? = 120
    var ttlSeconds: Int? = 86400 * 30
}

struct ScopedTokenViewModel: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let tokenPrefix: String
    let allowedProfiles: [String]
    let capabilities: ScopedTokenCapabilitiesModel
    let rateLimitPerMin: Int
    let expiresAt: String?
    let createdAt: String
    let lastUsedAt: String?
}

struct MintedScopedTokenModel: Codable, Sendable {
    let token: String
    let record: ScopedTokenViewModel
}

/// Result summary from `POST /profiles/{id}/playbooks/{pid}/run`.
struct PlaybookRunResponseView: Codable, Sendable {
    let playbookId: String
    let passed: Bool
    let error: String?
}

/// Typed task workspace milestone (`Decision::UpdateWorkspace`).
struct WorkspaceMilestoneModel: Codable, Hashable, Sendable {
    let label: String
    let done: Bool
}

/// Provenance-verified extracted fact in a typed task workspace.
struct WorkspaceEntityModel: Codable, Hashable, Sendable {
    let key: String
    let value: String
    let sourceUrl: String
    let rawQuote: String
    let verified: Bool
}

/// Persisted typed task workspace surfaced in the single Capsule & HollowApp.
struct TaskWorkspaceModel: Codable, Hashable, Sendable {
    let taskId: String
    let profileId: String
    let goal: String
    let milestones: [WorkspaceMilestoneModel]
    let entities: [WorkspaceEntityModel]
    let updatedAt: String

    var doneCount: Int { milestones.filter(\.done).count }
}

/// Per-profile, per-origin learned autonomy record (`GET /profiles/{id}/trust`).
struct OriginTrustModel: Codable, Identifiable, Hashable, Sendable {
    var id: String { origin }
    let profileId: String
    let origin: String
    let autonomyTier: String
    let cleanRuns: Int
    let undoCount: Int
    let yieldCount: Int
    let mutedTriggers: [String]
    let updatedAt: String

    var tierLabel: String {
        switch autonomyTier {
        case "auto_reversible": "AUTO + ⌘Z"
        case "stage": "STAGE"
        default: "CONFIRM"
        }
    }
}

/// A task the agent runs on a profile's browser.
struct AgentTaskSpec: Codable, Sendable {
    var task: String
    var url: String?
    var maxSteps: Int?
    var credentials: [SiteCredentialModel]
    var idempotencyKey: String? = nil
    var closureTier: String? = nil
    var inputRealism: String? = nil
    var proofs: [ProofSpecInputModel]? = nil
    var requireActionApproval: Bool = false
    var autoApprove: Bool = false
    var targetTabId: String? = nil
    var selectedText: String? = nil
    var scopeSelector: String? = nil
    var pinnedLocator: String? = nil
    var humanTimeoutSecs: Int? = nil
    var outputFormat: String? = nil
    var headless: Bool? = nil
}

/// Proposed step from Grok Build ACP Plan Mode.
struct HarnessPlanStepModel: Codable, Equatable, Hashable, Identifiable, Sendable {
    var id: Int { index }
    let index: Int
    var title: String
    var status: String
}

/// Non-secret status of Grok Build's native xAI (`grok.com`) sign-in.
struct GrokAuthStatusModel: Codable, Equatable, Sendable {
    var signedIn: Bool = false
    var state: String = "signed_out"
    var method: String? = nil
    var authUrl: String? = nil
    var userCode: String? = nil
    var accountLabel: String? = nil
    var error: String? = nil

    var isAwaitingBrowser: Bool { state == "awaiting_browser" }
}

/// Live status snapshot returned by `GET /harnesses/status` and `POST /harnesses/install`.
struct HarnessStatusViewModel: Codable, Equatable, Sendable {
    let installed: Bool
    let verified: Bool
    var source: String? = nil
    var version: String? = nil
    var binaryPath: String? = nil
    var sha256: String? = nil
    var externalAcpAvailable: [String] = []
    let activeTier: String
    var diagnostic: String? = nil
    var grokAuth: GrokAuthStatusModel? = nil

    var badgeText: String {
        if installed && verified {
            if let version, !version.isEmpty {
                return "Grok Build v\(version) Verified"
            }
            return "Grok Build Verified"
        }
        switch activeTier {
        case "tier2_external_acp":
            return "Tier 2 · External ACP"
        default:
            return "Tier 3 · Built-in Fallback"
        }
    }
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
    let humanGate: HumanGateModel?
    let proofResults: [ProofResultModel]?
    var workspace: TaskWorkspaceModel? = nil
    var failureKind: String? = nil
    var usage: TaskUsageViewModel? = nil
    let createdAt: String
    let updatedAt: String
    var errorClass: String? = nil
    var errorMessage: String? = nil
    var phase: String? = nil
    var liveScreenshot: String? = nil
    var control: String? = nil
    var pendingApproval: PendingApprovalModel? = nil
    var autoApprove: Bool? = nil
    var headless: Bool? = nil
    var maxSteps: Int? = nil
    var outputFormat: String? = nil
    var activeHarnessTier: String? = nil
    var planSteps: [HarnessPlanStepModel]? = nil

    var isAutoApproveEnabled: Bool { autoApprove == true }
    var isHeadless: Bool { headless == true }
    var effectiveMaxSteps: Int { maxSteps ?? 24 }

    var isAwaitingPlanReview: Bool {
        isAwaitingHuman && (humanGate?.kind == "plan_review" || phase == "plan_review" || !(planSteps ?? []).isEmpty)
    }

    var isAwaitingFailoverConfirmation: Bool {
        isAwaitingHuman && (humanGate?.kind == "failover_resume_confirmation" || humanGate?.kind == "high_stakes_failover")
    }

    var harnessTierBadgeLabel: String? {
        switch activeHarnessTier {
        case "tier0_compiled_trace": "Tier 0 · Compiled Trace"
        case "tier1_grok_build": "Grok Build"
        case "tier2_external_acp": "External ACP"
        case "tier3_minimal_builtin": "Built-in Fallback"
        default: nil
        }
    }

    var isLive: Bool {
        state == "queued"
            || state == "launching"
            || state == "running"
            || state == "awaiting_human"
            || state == "verifying"
    }

    var isAwaitingHuman: Bool { state == "awaiting_human" }
    var isPaused: Bool { control == "pause" || control == "takeover" }
    var isTakeover: Bool { control == "takeover" }
    var isDone: Bool { state == "done" }
    var isFailed: Bool { state == "failed" || state == "cancelled" || state == "detached" }

    var failureKindLabel: String? {
        switch failureKind {
        case "provider_error": "PROVIDER ERROR"
        case "model_refused": "MODEL DECLINED"
        case "budget_exhausted": "BUDGET LIMIT"
        case "proof_failed": "PROOF FAILED"
        case "browser_error": "BROWSER ERROR"
        case "gate_timeout": "GATE EXPIRED"
        default: failureKind?.replacingOccurrences(of: "_", with: " ").uppercased()
        }
    }

    var totalDurationMs: Int {
        steps.compactMap { $0.durationMs ?? $0.elapsedMs }.reduce(0, +)
    }

    var summary: String {
        if let approval = pendingApproval, isAwaitingHuman {
            return "Awaiting confirmation: \(approval.label)"
        }
        if let gate = humanGate, isAwaitingHuman {
            return "Awaiting operator (\(gate.kind)): \(gate.reason)"
        }
        if let r = result, !r.isEmpty { return r }
        if let e = errorMessage ?? error, !e.isEmpty { return "Failed: \(e)" }
        if let last = steps.last { return last.outcome }
        return state
    }
}

/// One recorded step.
struct AgentStep: Codable, Sendable {
    let index: Int
    let action: AgentAction
    let outcome: String
    var durationMs: Int? = nil
    var usage: StepTokenUsageModel? = nil
    var screenshotDataUrl: String? = nil
    var label: String? = nil
    var screenshot: String? = nil
    var elapsedMs: Int? = nil

    var plainTitle: String {
        if let label, !label.isEmpty { return label }
        return action.action
    }
}

struct PendingApprovalModel: Codable, Sendable, Equatable {
    var risk: String
    var label: String
    var url: String
}

/// Input payload for creating a Hybrid Playbook (`POST /playbooks`).
struct PlaybookCreateInputModel: Codable, Sendable {
    var name: String
    var description: String = ""
    var steps: [PlaybookStepModel]
}

struct StagedFieldPreviewModel: Codable, Hashable, Sendable {
    let reference: String
    let label: String?
    let value: String
}

struct AgentAction: Codable, Sendable {
    var action: String
    var label: String? = nil
    var reference: String? = nil
    var value: String? = nil
    var url: String? = nil
    var expression: String? = nil
    var result: String? = nil
    var reason: String? = nil
    var thought: String? = nil
    var key: String? = nil
    var option: String? = nil
    var dx: Double? = nil
    var dy: Double? = nil
    var edge: String? = nil
    var kind: String? = nil
    var timeoutMs: Int? = nil
    var targetId: String? = nil
    var files: [String]? = nil
    var accept: Bool? = nil
    var format: String? = nil
    var fields: [StagedFieldPreviewModel]? = nil
    var milestones: [WorkspaceMilestoneModel]? = nil
    var playbookId: String? = nil
    var params: [String: String]? = nil

    enum CodingKeys: String, CodingKey {
        case action, label, reference, value, url, expression, result, reason, thought
        case key, option, dx, dy, edge, kind, timeoutMs, targetId, files, accept
        case format, fields, milestones, playbookId, params
    }

    init(
        action: String,
        label: String? = nil,
        reference: String? = nil,
        value: String? = nil,
        url: String? = nil,
        expression: String? = nil,
        result: String? = nil,
        reason: String? = nil,
        thought: String? = nil,
        key: String? = nil,
        option: String? = nil,
        dx: Double? = nil,
        dy: Double? = nil,
        edge: String? = nil,
        kind: String? = nil,
        timeoutMs: Int? = nil,
        targetId: String? = nil,
        files: [String]? = nil,
        accept: Bool? = nil,
        format: String? = nil,
        fields: [StagedFieldPreviewModel]? = nil,
        milestones: [WorkspaceMilestoneModel]? = nil,
        playbookId: String? = nil,
        params: [String: String]? = nil
    ) {
        self.action = action
        self.label = label
        self.reference = reference
        self.value = value
        self.url = url
        self.expression = expression
        self.result = result
        self.reason = reason
        self.thought = thought
        self.key = key
        self.option = option
        self.dx = dx
        self.dy = dy
        self.edge = edge
        self.kind = kind
        self.timeoutMs = timeoutMs
        self.targetId = targetId
        self.files = files
        self.accept = accept
        self.format = format
        self.fields = fields
        self.milestones = milestones
        self.playbookId = playbookId
        self.params = params
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let decodedLabel = try c.decodeIfPresent(String.self, forKey: .label)
        let decodedKind = try c.decodeIfPresent(String.self, forKey: .kind)
        self.action = try c.decodeIfPresent(String.self, forKey: .action)
            ?? decodedLabel
            ?? decodedKind
            ?? "step"
        self.label = decodedLabel
        self.reference = try c.decodeIfPresent(String.self, forKey: .reference)
        self.value = try c.decodeIfPresent(String.self, forKey: .value)
        self.url = try c.decodeIfPresent(String.self, forKey: .url)
        self.expression = try c.decodeIfPresent(String.self, forKey: .expression)
        self.result = try c.decodeIfPresent(String.self, forKey: .result)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.thought = try c.decodeIfPresent(String.self, forKey: .thought)
        self.key = try c.decodeIfPresent(String.self, forKey: .key)
        self.option = try c.decodeIfPresent(String.self, forKey: .option)
        self.dx = try c.decodeIfPresent(Double.self, forKey: .dx)
        self.dy = try c.decodeIfPresent(Double.self, forKey: .dy)
        self.edge = try c.decodeIfPresent(String.self, forKey: .edge)
        self.kind = decodedKind
        self.timeoutMs = try c.decodeIfPresent(Int.self, forKey: .timeoutMs)
        self.targetId = try c.decodeIfPresent(String.self, forKey: .targetId)
        self.files = try c.decodeIfPresent([String].self, forKey: .files)
        self.accept = try c.decodeIfPresent(Bool.self, forKey: .accept)
        self.format = try c.decodeIfPresent(String.self, forKey: .format)
        self.fields = try c.decodeIfPresent([StagedFieldPreviewModel].self, forKey: .fields)
        self.milestones = try c.decodeIfPresent([WorkspaceMilestoneModel].self, forKey: .milestones)
        self.playbookId = try c.decodeIfPresent(String.self, forKey: .playbookId)
        self.params = try c.decodeIfPresent([String: String].self, forKey: .params)
    }

    var targetSummary: String? {
        switch action {
        case "navigate": return url
        case "click", "toggle", "hover": return reference
        case "fill":
            if let r = reference { return "\(r) ← \(value ?? "")" }
            return value
        case "stage_fills":
            return "\(fields?.count ?? 0) field diff(s)"
        case "press":
            if let r = reference { return "\(key ?? "") on \(r)" }
            return key
        case "select":
            if let r = reference { return "\(option ?? "") on \(r)" }
            return option
        case "scroll":
            if let e = edge { return "to \(e)" }
            if let dy { return "dy \(Int(dy))" }
            return reference
        case "wait":
            return kind
        case "switch_tab", "close_tab":
            return targetId
        case "new_tab":
            return url ?? "about:blank"
        case "upload_file":
            return "\(files?.count ?? 0) file(s) → \(reference ?? "")"
        case "handle_dialog":
            return "accept=\(accept ?? true)"
        case "update_workspace":
            return "\(milestones?.count ?? 0) milestone(s)"
        case "invoke_playbook":
            return playbookId
        case "extract":
            return expression
        case "request_human":
            return kind
        default:
            return nil
        }
    }
}

struct LocalEndpointView: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let baseUrl: String
    let model: String
    let hasApiKey: Bool
    var timeoutSecs: Int? = nil
    var structuredOutputs: Bool? = nil
    var visionEnabled: Bool? = nil
    var contextWindowTokens: Int? = nil
    var costPer1mInputUsd: Double? = nil
    var costPer1mOutputUsd: Double? = nil
    var defaultHeadless: Bool? = nil
}

struct LocalEndpointInput: Codable, Sendable {
    var id: String? = nil
    var name: String
    var baseUrl: String
    var model: String
    var apiKey: String? = nil
    var timeoutSecs: Int? = nil
    var structuredOutputs: Bool? = nil
    var visionEnabled: Bool? = nil
    var contextWindowTokens: Int? = nil
    var costPer1mInputUsd: Double? = nil
    var costPer1mOutputUsd: Double? = nil
    var defaultHeadless: Bool? = nil
}

struct AgentConfigView: Codable, Sendable {
    let baseUrl: String
    let model: String
    let hasApiKey: Bool
    /// Saved local OpenAI-compatible endpoints; empty only before first load.
    var endpoints: [LocalEndpointView]
    var activeEndpointId: String?
    var timeoutSecs: Int? = nil
    var structuredOutputs: Bool? = nil
    var visionEnabled: Bool? = nil
    var contextWindowTokens: Int? = nil
    var costPer1mInputUsd: Double? = nil
    var costPer1mOutputUsd: Double? = nil
    var defaultHeadless: Bool? = nil
    var defaultHarness: ProfileHarness? = nil
    var externalAcpPreset: ExternalAcpPreset? = nil
    var externalAcpCommand: String? = nil
    var useGrokLogin: Bool? = nil
    var grokModel: String? = nil
}

struct AgentConfigHealth: Codable, Equatable, Sendable {
    let reachable: Bool
    let configured: Bool
    let baseUrl: String
    let model: String
    let statusCode: Int?
    let latencyMs: Int
    let error: String?
}

struct AgentConfigInput: Codable, Sendable {
    var baseUrl: String? = nil
    var model: String? = nil
    var apiKey: String? = nil
    var endpoints: [LocalEndpointInput]? = nil
    var activeEndpointId: String? = nil
    var timeoutSecs: Int? = nil
    var structuredOutputs: Bool? = nil
    var visionEnabled: Bool? = nil
    var contextWindowTokens: Int? = nil
    var costPer1mInputUsd: Double? = nil
    var costPer1mOutputUsd: Double? = nil
    var defaultHeadless: Bool? = nil
    var defaultHarness: ProfileHarness? = nil
    var externalAcpPreset: ExternalAcpPreset? = nil
    var externalAcpCommand: String? = nil
    var useGrokLogin: Bool? = nil
    var grokModel: String? = nil
}

typealias AgentConfigUpdate = AgentConfigInput

enum HollowWireCoding {
    private struct LiteralKey: CodingKey {
        var stringValue: String
        var intValue: Int? { nil }
        init(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { return nil }
    }

    /// Converts camelCase property names to snake_case while preserving
    /// already-snake_case `CodingKeys` and encoding `Per1m` as `_per_1m` so
    /// Rust's `cost_per_1m_*` fields round-trip losslessly.
    static func camelToSnake(_ raw: String) -> String {
        if raw.contains("_") || raw.isEmpty { return raw }
        var out = ""
        out.reserveCapacity(raw.count + 4)
        let chars = Array(raw)
        for i in chars.indices {
            let c = chars[i]
            if c.isUppercase {
                if i > 0 {
                    let prev = chars[i - 1]
                    let nextIsLower = (i + 1 < chars.count) && chars[i + 1].isLowercase
                    if prev.isLowercase || prev.isNumber || (prev.isUppercase && nextIsLower) {
                        out.append("_")
                    }
                }
                out.append(contentsOf: c.lowercased())
            } else {
                out.append(c)
            }
        }
        return out.replacingOccurrences(of: "_per1m_", with: "_per_1m_")
    }

    /// Converts snake_case JSON keys to camelCase, capitalizing only the first
    /// character of each segment so `_1m_` becomes `1m` (matching Swift
    /// `costPer1mInputUsd`) rather than Foundation's `1M`.
    static func snakeToCamel(_ raw: String) -> String {
        guard raw.contains("_"), !raw.isEmpty else { return raw }
        let parts = raw.split(separator: "_", omittingEmptySubsequences: true)
        guard let first = parts.first else { return raw }
        var out = String(first)
        for part in parts.dropFirst() {
            guard let head = part.first else { continue }
            out.append(contentsOf: head.uppercased())
            out.append(contentsOf: part.dropFirst())
        }
        return out
    }

    static func makeEncoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .custom { path in
            guard let last = path.last else { return LiteralKey(stringValue: "") }
            if last.intValue != nil { return last }
            return LiteralKey(stringValue: camelToSnake(last.stringValue))
        }
        return e
    }

    static func makeDecoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .custom { path in
            guard let last = path.last else { return LiteralKey(stringValue: "") }
            if last.intValue != nil { return last }
            return LiteralKey(stringValue: snakeToCamel(last.stringValue))
        }
        return d
    }
}

// MARK: - 4-Pillar, 7-Gate Coherence & Hygiene Audit

enum CoherenceBand: String, Decodable, Equatable, Sendable {
    case ready
    case caution
    case veto

    var label: String {
        switch self {
        case .ready: "Ready"
        case .caution: "Caution"
        case .veto: "High friction risk"
        }
    }
}

enum GateStatus: String, Decodable, Equatable, Sendable {
    case pass
    case caution
    case veto
}

struct CoherenceGate: Decodable, Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let multiplier: Double
    let status: GateStatus
    let remediationCode: String
    let summary: String
    let remedy: String?
}

struct PillarScores: Decodable, Equatable, Sendable {
    let ipNetwork: Double
    let transportWire: Double
    let browserHardware: Double
    let storageMaturity: Double
    let additiveBaseline: Double
}

struct WafTokenFinding: Decodable, Equatable, Sendable {
    let name: String
    let hostKey: String
    let vendor: String
    let staleCrossIp: Bool
}

struct StorageForensics: Decodable, Equatable, Sendable {
    let cookiesDbFound: Bool
    let totalCookies: Int
    let distinctHosts: Int
    let cookieAgeSpanHours: Double
    let updatedCookieCount: Int
    let partitionedCookieCount: Int
    let v20AbeCookieCount: Int
    let cookieRobotBurstDetected: Bool
    let localStoragePresent: Bool
    let indexedDbPresent: Bool
    let storageDecoupled: Bool
    let wafTokens: [WafTokenFinding]
    let isDayZeroCold: Bool
}

struct WorkspaceIpCollision: Decodable, Equatable, Sendable {
    let sharedEndpoint: String?
    let collidingProfiles: [String]
    let isCgnat: Bool
}

struct CoherenceAuditFinding: Decodable, Identifiable, Equatable, Sendable {
    let id: String
    let category: String
    let severity: String
    let title: String
    let detail: String
    let autoFixable: Bool
    let fixAction: String?
}

struct AmiUniqueSnapshot: Decodable, Equatable, Sendable {
    let checked: Bool
    let reachable: Bool
    let url: String
    let verdict: String?
    let isUnique: Bool?
    let httpUserAgent: String?
    let jsUserAgent: String?
    let httpAcceptLanguage: String?
    let jsLanguages: [String]
    let secChUa: String?
    let secChUaPlatform: String?
    let jsPlatform: String?
    let timezone: String?
    let webglVendor: String?
    let webglRenderer: String?
    let screenResolution: String?
    let anomalies: [String]
    let error: String?

    private enum CodingKeys: String, CodingKey {
        case checked, reachable, url, verdict, isUnique, httpUserAgent, jsUserAgent
        case httpAcceptLanguage, jsLanguages, secChUa, secChUaPlatform, jsPlatform
        case timezone, webglVendor, webglRenderer, screenResolution, anomalies, error
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        checked = try c.decodeIfPresent(Bool.self, forKey: .checked) ?? false
        reachable = try c.decodeIfPresent(Bool.self, forKey: .reachable) ?? false
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? "https://amiunique.org/fingerprint"
        verdict = try c.decodeIfPresent(String.self, forKey: .verdict)
        isUnique = try c.decodeIfPresent(Bool.self, forKey: .isUnique)
        httpUserAgent = try c.decodeIfPresent(String.self, forKey: .httpUserAgent)
        jsUserAgent = try c.decodeIfPresent(String.self, forKey: .jsUserAgent)
        httpAcceptLanguage = try c.decodeIfPresent(String.self, forKey: .httpAcceptLanguage)
        jsLanguages = try c.decodeIfPresent([String].self, forKey: .jsLanguages) ?? []
        secChUa = try c.decodeIfPresent(String.self, forKey: .secChUa)
        secChUaPlatform = try c.decodeIfPresent(String.self, forKey: .secChUaPlatform)
        jsPlatform = try c.decodeIfPresent(String.self, forKey: .jsPlatform)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone)
        webglVendor = try c.decodeIfPresent(String.self, forKey: .webglVendor)
        webglRenderer = try c.decodeIfPresent(String.self, forKey: .webglRenderer)
        screenResolution = try c.decodeIfPresent(String.self, forKey: .screenResolution)
        anomalies = try c.decodeIfPresent([String].self, forKey: .anomalies) ?? []
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }
}

struct CoherenceReport: Decodable, Equatable, Sendable {
    let score: Double
    let band: CoherenceBand
    let pillars: PillarScores
    let gateProduct: Double
    let gates: [CoherenceGate]
    let cardTerm: Double
    let crowdSimilarityPct: Double
    let storage: StorageForensics
    let workspaceCollision: WorkspaceIpCollision
    let liveCdpIncluded: Bool
    let amiunique: AmiUniqueSnapshot?
    let disclaimer: String
    let auditFindings: [CoherenceAuditFinding]
    let autoFixableCount: Int
    let shortReport: String
    let cleanip: CleanIpAssessment?

    private enum CodingKeys: String, CodingKey {
        case score, band, pillars, gateProduct, gates, cardTerm, crowdSimilarityPct, storage
        case workspaceCollision, liveCdpIncluded, amiunique, disclaimer
        case auditFindings, autoFixableCount, shortReport, cleanip
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        score = try c.decode(Double.self, forKey: .score)
        band = try c.decode(CoherenceBand.self, forKey: .band)
        pillars = try c.decode(PillarScores.self, forKey: .pillars)
        gateProduct = try c.decode(Double.self, forKey: .gateProduct)
        gates = try c.decode([CoherenceGate].self, forKey: .gates)
        cardTerm = try c.decodeIfPresent(Double.self, forKey: .cardTerm) ?? 1.0
        crowdSimilarityPct = try c.decodeIfPresent(Double.self, forKey: .crowdSimilarityPct) ?? 85.0
        storage = try c.decode(StorageForensics.self, forKey: .storage)
        workspaceCollision = try c.decode(WorkspaceIpCollision.self, forKey: .workspaceCollision)
        liveCdpIncluded = try c.decode(Bool.self, forKey: .liveCdpIncluded)
        amiunique = try c.decodeIfPresent(AmiUniqueSnapshot.self, forKey: .amiunique)
        disclaimer = try c.decode(String.self, forKey: .disclaimer)
        auditFindings = try c.decodeIfPresent([CoherenceAuditFinding].self, forKey: .auditFindings) ?? []
        autoFixableCount = try c.decodeIfPresent(Int.self, forKey: .autoFixableCount) ?? 0
        shortReport = try c.decodeIfPresent(String.self, forKey: .shortReport) ?? ""
        cleanip = try c.decodeIfPresent(CleanIpAssessment.self, forKey: .cleanip)
    }
}

/// cleanip.io reading of the profile's exit IP.
struct CleanIpAssessment: Codable, Equatable, Sendable {
    var status: String
    var ip: String?
    var score: Int?
    var grade: String?
    var proxy: Bool?
    var vpn: Bool?
    var tor: Bool?
    var abuseReports: Int?
    var blacklists: Int?
    var ipqsScore: Int?
    var reportUrl: String?
    var summary: String
    var flagsSummary: String?
    var skippedReason: String?

    var statusLabel: String {
        switch status {
        case "pass": "Pass"
        case "warn": "Warn"
        case "fail": "Fail"
        default: "Unknown"
        }
    }

    var linkTitle: String {
        if let ip, !ip.isEmpty {
            "Open cleanip.io report for \(ip)"
        } else {
            "Open cleanip.io report"
        }
    }

    /// Only the public cleanip.io report page. Anything else is not opened.
    var safeReportURL: URL? {
        guard let reportUrl, let url = URL(string: reportUrl), url.scheme == "https",
              url.host?.lowercased() == "cleanip.io" else {
            return nil
        }
        return url
    }
}

struct CoherenceFixResult: Decodable, Equatable, Sendable {
    let profile: Profile
    let appliedFixes: [String]
    let purgedWafTokens: Int
    let beforeScore: Double
    let afterScore: Double
    let report: CoherenceReport
}

struct PurgedWafToken: Decodable, Equatable, Sendable {
    let name: String
    let domain: String
    let vendor: String
}

struct WafPurgeResult: Decodable, Equatable, Sendable {
    let purged: [PurgedWafToken]
    let preservedCookieCount: Int
    let mode: String
}

struct CookieJarInspection: Decodable, Sendable {
    let format: String
    let grade: String
    let score: Double
    let totalCookies: Int
    let validCookies: Int
    let skippedCount: Int
    let expiredCount: Int
    let sessionCookieCount: Int
    let persistentCookieCount: Int
    let distinctDomains: Int
    let topDomains: [String]
    let wafTokens: [PurgedWafToken]
    let uniformTtlBurstSuspect: Bool
    let warnings: [String]
    let sanitizedNetscape: String?
    let skipped: [SkippedCookie]
}

struct MatrixRunRow: Decodable, Identifiable, Equatable, Sendable {
    let id: String
    let profileId: String
    let createdAt: String
    let mode: String
    let score: Double
    let band: String
    let l1: Double
    let l2: Double
    let l3: Double
    let l4: Double
    let gateMultiplier: Double
    let cardTerm: Double
    let shortReport: String
}

// MARK: - Zero-Knowledge Encrypted Cloud Vault

enum CloudSyncProviderModel: String, Codable, CaseIterable, Hashable, Sendable {
    case hollowCloud = "hollow_cloud"
    case s3Compatible = "s3_compatible"
    case localFolder = "local_folder"

    var label: String {
        switch self {
        case .hollowCloud: "Hollow Cloud Vault"
        case .s3Compatible: "BYO S3 / Cloudflare R2"
        case .localFolder: "Encrypted Folder / iCloud"
        }
    }

    var subtitle: String {
        switch self {
        case .hollowCloud: "Dedicated per-account hosted encrypted vault (zero-knowledge)"
        case .s3Compatible: "Direct AWS SigV4 to your own Cloudflare R2, S3, B2, or MinIO bucket"
        case .localFolder: "Write XChaCha20-Poly1305 encrypted vault files to iCloud Drive, Tailscale, or NAS"
        }
    }
}

struct CloudSyncScopesModel: Codable, Equatable, Hashable, Sendable {
    var playbooks: Bool = true
    var workspacesAndTrust: Bool = true
    var agentMemories: Bool = true
    var schedules: Bool = true
    var profilesAndRoutes: Bool = true
    var vaultSecrets: Bool = true
    var cleanCookies: Bool = false

    init(
        playbooks: Bool = true,
        workspacesAndTrust: Bool = true,
        agentMemories: Bool = true,
        schedules: Bool = true,
        profilesAndRoutes: Bool = true,
        vaultSecrets: Bool = true,
        cleanCookies: Bool = false
    ) {
        self.playbooks = playbooks
        self.workspacesAndTrust = workspacesAndTrust
        self.agentMemories = agentMemories
        self.schedules = schedules
        self.profilesAndRoutes = profilesAndRoutes
        self.vaultSecrets = vaultSecrets
        self.cleanCookies = cleanCookies
    }

    private enum CodingKeys: String, CodingKey {
        case playbooks
        case workspacesAndTrust
        case agentMemories
        case schedules
        case profilesAndRoutes
        case vaultSecrets
        case cleanCookies
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        playbooks = try c.decodeIfPresent(Bool.self, forKey: .playbooks) ?? true
        workspacesAndTrust = try c.decodeIfPresent(Bool.self, forKey: .workspacesAndTrust) ?? true
        agentMemories = try c.decodeIfPresent(Bool.self, forKey: .agentMemories) ?? true
        schedules = try c.decodeIfPresent(Bool.self, forKey: .schedules) ?? true
        profilesAndRoutes = try c.decodeIfPresent(Bool.self, forKey: .profilesAndRoutes) ?? true
        vaultSecrets = try c.decodeIfPresent(Bool.self, forKey: .vaultSecrets) ?? true
        cleanCookies = try c.decodeIfPresent(Bool.self, forKey: .cleanCookies) ?? false
    }
}

struct CloudSyncCountsModel: Codable, Equatable, Hashable, Sendable {
    let profiles: Int
    let proxies: Int
    let identities: Int
    let vaultSecrets: Int
    let playbooks: Int
    let workspaces: Int
    let originTrust: Int
    var agentMemories: Int? = nil
    let schedules: Int
    let cookieJars: Int
}

struct CloudSyncConfigInputModel: Codable, Sendable {
    var enabled: Bool
    var provider: CloudSyncProviderModel
    var tenantId: String
    var deviceName: String? = nil
    var endpointUrl: String? = nil
    var accountToken: String? = nil
    var s3Bucket: String? = nil
    var s3Region: String? = nil
    var s3AccessKeyId: String? = nil
    var s3SecretAccessKey: String? = nil
    var localFolderPath: String? = nil
    var vaultSecretKey: String? = nil
    var passphrase: String? = nil
    var scopes: CloudSyncScopesModel = CloudSyncScopesModel()
    var enforceLeaseLock: Bool = true
    var autoSyncOnStop: Bool = false
}

struct CloudSyncStatusModel: Codable, Equatable, Sendable {
    let configured: Bool
    let enabled: Bool
    let provider: CloudSyncProviderModel
    let tenantId: String
    let deviceId: String
    let deviceName: String
    let endpointUrl: String
    let s3Bucket: String?
    let s3Region: String?
    let s3AccessKeyId: String?
    let localFolderPath: String?
    let hasEncryptionKey: Bool
    let hasAccountToken: Bool
    let hasS3SecretKey: Bool
    let scopes: CloudSyncScopesModel
    let enforceLeaseLock: Bool
    let autoSyncOnStop: Bool
    let lastSyncedAt: String?
    let lastRevision: Int
    let lastSnapshotBytes: Int?
    let lastError: String?
}

struct CloudSyncRunResultModel: Codable, Equatable, Sendable {
    let direction: String
    let revision: Int
    let encryptedBytes: Int
    let payloadSha256: String
    let syncedAt: String
    let counts: CloudSyncCountsModel
}

struct CloudLeaseModel: Codable, Identifiable, Equatable, Sendable {
    var id: String { profileId }
    let profileId: String
    let deviceId: String
    let deviceName: String
    let isThisDevice: Bool
    let acquiredAt: String
    let expiresAt: String
}

struct GeneratedVaultKeyModel: Codable, Sendable {
    let secretKey: String
}

// MARK: - Mirrored Focus Browser & Continuous-Learning Memory Cloud Env

struct AgentFocusReticleModel: Codable, Equatable, Hashable, Sendable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double
    let cursorX: Double
    let cursorY: Double
    let actionVerb: String
    var refId: String? = nil
    let label: String
    let updatedAtMs: UInt64
}

struct AgentMirrorFrameModel: Codable, Equatable, Sendable {
    let profileId: String
    let browserRunning: Bool
    let url: String
    let title: String
    let viewportWidth: Double
    let viewportHeight: Double
    var frameDataUrl: String? = nil
    var activeTaskId: String? = nil
    var taskState: String? = nil
    var stepIndex: Int? = nil
    var maxSteps: Int? = nil
    var activeActionLabel: String? = nil
    var activeThought: String? = nil
    var focusReticle: AgentFocusReticleModel? = nil
    var recalledMemories: [String]? = nil
    let memoryAccountId: String
    let capturedAtMs: UInt64

    var recalledMemoryLabels: [String] {
        recalledMemories ?? []
    }
}

struct AgentActivityLogEntryModel: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let source: String
    var profileId: String? = nil
    var taskId: String? = nil
    let action: String
    var page: String? = nil
    var detail: String? = nil
    let createdAt: String
}

struct ScheduleRunEntryModel: Codable, Identifiable, Equatable, Sendable {
    let scheduleId: String
    var taskId: String? = nil
    let state: String
    var detail: String? = nil
    let firedAt: String

    var id: String { "\(scheduleId):\(firedAt):\(taskId ?? state)" }
}
