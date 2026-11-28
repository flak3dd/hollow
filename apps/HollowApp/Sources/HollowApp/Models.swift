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

struct Profile: Codable, Identifiable, Hashable, Sendable {
    let id: String
    var name: String
    let identityId: String?
    var proxyId: String?
    var proxyRequired: Bool
    var color: String
    var geometry: WindowGeometry
    var settings: BrowserSettings
    var observedEgressIp: String?
    var lifecycleState: ProfileLifecycleState
    var cooldownUntil: String?
    let createdAt: String
    let updatedAt: String

    enum CodingKeys: String, CodingKey {
        case id, name, identityId, proxyId, proxyRequired
        case color, geometry, settings, observedEgressIp
        case lifecycleState, cooldownUntil, createdAt, updatedAt
    }

    init(
        id: String,
        name: String,
        identityId: String? = nil,
        proxyId: String? = nil,
        proxyRequired: Bool = false,
        color: String,
        geometry: WindowGeometry,
        settings: BrowserSettings,
        observedEgressIp: String? = nil,
        lifecycleState: ProfileLifecycleState = .quarantined,
        cooldownUntil: String? = nil,
        createdAt: String,
        updatedAt: String
    ) {
        self.id = id
        self.name = name
        self.identityId = identityId
        self.proxyId = proxyId
        self.proxyRequired = proxyRequired
        self.color = color
        self.geometry = geometry
        self.settings = settings
        self.observedEgressIp = observedEgressIp
        self.lifecycleState = lifecycleState
        self.cooldownUntil = cooldownUntil
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired) ?? false
        color = try c.decode(String.self, forKey: .color)
        geometry = try c.decode(WindowGeometry.self, forKey: .geometry)
        settings = try c.decode(BrowserSettings.self, forKey: .settings)
        observedEgressIp = try c.decodeIfPresent(String.self, forKey: .observedEgressIp)
        lifecycleState = try c.decodeIfPresent(ProfileLifecycleState.self, forKey: .lifecycleState) ?? .quarantined
        cooldownUntil = try c.decodeIfPresent(String.self, forKey: .cooldownUntil)
        createdAt = try c.decode(String.self, forKey: .createdAt)
        updatedAt = try c.decode(String.self, forKey: .updatedAt)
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

    enum CodingKeys: String, CodingKey {
        case name, color, geometry, settings, proxyId, identityId, proxyRequired
    }

    init(
        name: String,
        color: String? = nil,
        geometry: WindowGeometry? = nil,
        settings: BrowserSettings? = nil,
        proxyId: String? = nil,
        identityId: String? = nil,
        proxyRequired: Bool? = nil
    ) {
        self.name = name
        self.color = color
        self.geometry = geometry
        self.settings = settings
        self.proxyId = proxyId
        self.identityId = identityId
        self.proxyRequired = proxyRequired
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
    var autoPurgeWafOnEgressChange: Bool
    var humanizeInput: Bool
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
        case autoPurgeWafOnEgressChange, humanizeInput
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

    /// Selects a high-frequency, crowd-blending desktop fingerprint for the
    /// requested OS (preferring the host OS when `claimedOs` is `nil` so WebGL
    /// rendering parameters, GPU data, and system fonts stay natively aligned),
    /// avoiding the currently active UA/GPU pair so consecutive clicks rotate.
    static func randomCommon(
        for claimedOs: ClaimedOs? = nil,
        avoidingUserAgent currentUA: String? = nil,
        avoidingRenderer currentRenderer: String? = nil
    ) -> HardwareFootprintPreset {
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
        // MARK: macOS
        HardwareFootprintPreset(
            id: "macos-m3-pro",
            name: "MacBook Apple M1/M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "macos-m2-air",
            name: "MacBook Air M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "macos-m3-air",
            name: "MacBook Air 13\" M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "macos-m4-pro",
            name: "MacBook Pro 14\" M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "macos-studio-m2",
            name: "Mac Studio M2 Max",
            platform: "macOS",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Max, Unspecified Version)",
            windowWidth: 2560,
            windowHeight: 1440
        ),

        // MARK: Windows
        HardwareFootprintPreset(
            id: "win11-rtx3060",
            name: "RTX 3060 Desktop",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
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
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-rtx4070",
            name: "RTX 4070 Workstation",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 16,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 (0x00002786) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 2560,
            windowHeight: 1440
        ),
        HardwareFootprintPreset(
            id: "win11-rtx4060-laptop",
            name: "RTX 4060 Gaming Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028E0) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "win11-radeon-780m",
            name: "Ryzen Radeon 780M Laptop",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon 780M Graphics (0x000015BF) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1200
        ),
        HardwareFootprintPreset(
            id: "win11-edge-iris-xe",
            name: "Edge 157 · Intel Iris Xe",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36 Edg/157.0.0.0",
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
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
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
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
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
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA Corporation)",
            webglRenderer: "ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3070/PCIe/SSE2, OpenGL 4.5.0)",
            windowWidth: 2560,
            windowHeight: 1440
        ),

        // MARK: Mobile
        HardwareFootprintPreset(
            id: "android-pixel9",
            name: "Pixel 9 Mobile",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            windowWidth: 412,
            windowHeight: 915
        ),
        HardwareFootprintPreset(
            id: "android-galaxy-s24",
            name: "Galaxy S24 Ultra",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; SM-S928B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Mobile Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Qualcomm)",
            webglRenderer: "ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)",
            windowWidth: 384,
            windowHeight: 832
        ),
    ]

    /// Extended catalogue of high-frequency, crowd-blending desktop fingerprints
    /// used by User-Agent and Blueprint randomisation. Every entry pairs a
    /// current stable Chromium release (Chrome 157 & 158 / Edge 157 & 158) with
    /// Chromium's 8 GB `deviceMemory` cap, 8 logical CPU cores, and top-share
    /// GPU/resolution pairs.
    static let commonPool: [HardwareFootprintPreset] = [
        // Windows (14 crowd entries)
        HardwareFootprintPreset(
            id: "common-win-chrome157-uhd",
            name: "Chrome 157 · Intel UHD Graphics",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-irisxe",
            name: "Chrome 157 · Intel Iris Xe",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-uhd",
            name: "Chrome 158 · Intel UHD Graphics",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-irisxe",
            name: "Chrome 158 · Intel Iris Xe",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-uhd620",
            name: "Chrome 157 · Intel UHD 620",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 620 (0x00005917) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-uhd770",
            name: "Chrome 158 · Intel UHD 770",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics 770 (0x00004680) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-rtx3060",
            name: "Chrome 157 · NVIDIA RTX 3060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-rtx3060",
            name: "Chrome 158 · NVIDIA RTX 3060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-rtx4060",
            name: "Chrome 157 · NVIDIA RTX 4060",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-gtx1650",
            name: "Chrome 158 · NVIDIA GTX 1650",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce GTX 1650 (0x00001F82) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome157-radeon-vega",
            name: "Chrome 157 · AMD Radeon Graphics",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon(TM) Graphics (0x00001638) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1536,
            windowHeight: 864
        ),
        HardwareFootprintPreset(
            id: "common-win-chrome158-radeon-780m",
            name: "Chrome 158 · AMD Radeon 780M",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon 780M Graphics (0x000015BF) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-win-edge157-uhd",
            name: "Edge 157 · Intel UHD Graphics",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36 Edg/157.0.0.0",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            windowWidth: 1536,
            windowHeight: 864
        ),
        HardwareFootprintPreset(
            id: "common-win-edge158-irisxe",
            name: "Edge 158 · Intel Iris Xe",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0",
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
            name: "Chrome 157 · Apple M1",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m1",
            name: "Chrome 158 · Apple M1",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m1pro",
            name: "Chrome 157 · Apple M1 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m2",
            name: "Chrome 157 · Apple M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1440,
            windowHeight: 900
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m2",
            name: "Chrome 158 · Apple M2",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m2pro",
            name: "Chrome 158 · Apple M2 Pro",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Pro, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m3",
            name: "Chrome 157 · Apple M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1470,
            windowHeight: 956
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m3",
            name: "Chrome 158 · Apple M3",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome157-m4",
            name: "Chrome 157 · Apple M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
            windowWidth: 1512,
            windowHeight: 982
        ),
        HardwareFootprintPreset(
            id: "common-mac-chrome158-m4",
            name: "Chrome 158 · Apple M4",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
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
            name: "Chrome 157 · Mesa Intel UHD 620",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) UHD Graphics 620 (KBL GT2), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-irisxe",
            name: "Chrome 158 · Mesa Intel Iris Xe",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) Xe Graphics (TGL GT2), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome157-rpl",
            name: "Chrome 157 · Mesa Intel Graphics (RPL-P)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Intel)",
            webglRenderer: "ANGLE (Intel, Mesa Intel(R) Graphics (RPL-P), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-radeon",
            name: "Chrome 158 · AMD Radeon RX 6700 XT",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon RX 6700 XT (navi22, LLVM 15.0.7), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome157-radeon6600",
            name: "Chrome 157 · AMD Radeon RX 6600",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (AMD)",
            webglRenderer: "ANGLE (AMD, AMD Radeon RX 6600 (navi23, LLVM 15.0.7), OpenGL 4.6)",
            windowWidth: 1920,
            windowHeight: 1080
        ),
        HardwareFootprintPreset(
            id: "common-linux-chrome158-rtx3060",
            name: "Chrome 158 · NVIDIA RTX 3060",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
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

    init(profileId: String, engine: String, debugPort: Int, themed: Bool, egressIp: String? = nil) {
        self.profileId = profileId
        self.engine = engine
        self.debugPort = debugPort
        self.themed = themed
        self.egressIp = egressIp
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

    var effectivePluginsCount: Int? {
        plugins?.count ?? pluginsLength
    }
}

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
    var operatorNote: String?
}

/// A task the agent runs on a profile's browser.
struct AgentTaskSpec: Codable, Sendable {
    var task: String
    var url: String?
    var maxSteps: Int?
    var credentials: [SiteCredentialModel]
    var idempotencyKey: String? = nil
    var closureTier: String? = nil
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
    let createdAt: String
    let updatedAt: String

    var isLive: Bool {
        state == "queued"
            || state == "launching"
            || state == "running"
            || state == "awaiting_human"
            || state == "verifying"
    }

    var isAwaitingHuman: Bool { state == "awaiting_human" }
    var isDone: Bool { state == "done" }
    var isFailed: Bool { state == "failed" || state == "cancelled" || state == "detached" }

    var summary: String {
        if let gate = humanGate, isAwaitingHuman {
            return "Awaiting operator (\(gate.kind)): \(gate.reason)"
        }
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
    var baseUrl: String?
    var model: String?
    var apiKey: String?
    var endpoints: [LocalEndpointInput]?
    var activeEndpointId: String?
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

struct CoherenceReport: Decodable, Equatable, Sendable {
    let score: Double
    let band: CoherenceBand
    let pillars: PillarScores
    let gateProduct: Double
    let gates: [CoherenceGate]
    let cardTerm: Double
    let storage: StorageForensics
    let workspaceCollision: WorkspaceIpCollision
    let liveCdpIncluded: Bool
    let disclaimer: String
    let auditFindings: [CoherenceAuditFinding]
    let autoFixableCount: Int
    let shortReport: String

    private enum CodingKeys: String, CodingKey {
        case score, band, pillars, gateProduct, gates, cardTerm, storage
        case workspaceCollision, liveCdpIncluded, disclaimer
        case auditFindings, autoFixableCount, shortReport
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        score = try c.decode(Double.self, forKey: .score)
        band = try c.decode(CoherenceBand.self, forKey: .band)
        pillars = try c.decode(PillarScores.self, forKey: .pillars)
        gateProduct = try c.decode(Double.self, forKey: .gateProduct)
        gates = try c.decode([CoherenceGate].self, forKey: .gates)
        cardTerm = try c.decodeIfPresent(Double.self, forKey: .cardTerm) ?? 1.0
        storage = try c.decode(StorageForensics.self, forKey: .storage)
        workspaceCollision = try c.decode(WorkspaceIpCollision.self, forKey: .workspaceCollision)
        liveCdpIncluded = try c.decode(Bool.self, forKey: .liveCdpIncluded)
        disclaimer = try c.decode(String.self, forKey: .disclaimer)
        auditFindings = try c.decodeIfPresent([CoherenceAuditFinding].self, forKey: .auditFindings) ?? []
        autoFixableCount = try c.decodeIfPresent(Int.self, forKey: .autoFixableCount) ?? 0
        shortReport = try c.decodeIfPresent(String.self, forKey: .shortReport) ?? ""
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
