//
//  HollowWireModels.swift
//  HollowKit
//
//  Public, cross-platform wire DTOs mirroring `crates/api` snake_case JSON
//  contracts plus Mode B on-device mobile profile models.
//

import Foundation

public enum HollowWireCoding {
    public static func makeDecoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }

    public static func makeEncoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return encoder
    }
}

// MARK: - Profiles & Proxies

public enum HollowProfileLifecycle: String, Codable, Hashable, CaseIterable, Sendable {
    case quarantined
    case warming
    case ready
    case cooldown
    case burned

    public var label: String {
        switch self {
        case .quarantined: "Quarantined"
        case .warming: "Warming"
        case .ready: "Ready"
        case .cooldown: "Cooldown"
        case .burned: "Burned"
        }
    }
}

public enum HollowProfileEngine: String, Codable, Hashable, CaseIterable, Sendable {
    case vendored
    case hollow

    public var label: String {
        switch self {
        case .vendored: "Standard (Chromium)"
        case .hollow: "Hollow Engine"
        }
    }
}

public struct HollowBrowserSettings: Codable, Hashable, Sendable {
    public var headless: Bool
    public var userAgent: String?
    public var acceptLanguages: String?
    public var timezone: String?
    public var homepage: String?
    public var autoAdjustFromProxyGeo: Bool
    public var hideAutomation: Bool
    public var autoPurgeWafOnEgressChange: Bool
    public var humanizeInput: Bool
    public var requireCoherenceReady: Bool
    public var webglVendor: String?
    public var webglRenderer: String?

    public init(
        headless: Bool = false,
        userAgent: String? = nil,
        acceptLanguages: String? = nil,
        timezone: String? = nil,
        homepage: String? = nil,
        autoAdjustFromProxyGeo: Bool = true,
        hideAutomation: Bool = true,
        autoPurgeWafOnEgressChange: Bool = true,
        humanizeInput: Bool = true,
        requireCoherenceReady: Bool = true,
        webglVendor: String? = nil,
        webglRenderer: String? = nil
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
        self.requireCoherenceReady = requireCoherenceReady
        self.webglVendor = webglVendor
        self.webglRenderer = webglRenderer
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        headless = try c.decodeIfPresent(Bool.self, forKey: .headless) ?? false
        userAgent = try c.decodeIfPresent(String.self, forKey: .userAgent)
        acceptLanguages = try c.decodeIfPresent(String.self, forKey: .acceptLanguages)
        timezone = try c.decodeIfPresent(String.self, forKey: .timezone)
        homepage = try c.decodeIfPresent(String.self, forKey: .homepage)
        autoAdjustFromProxyGeo = try c.decodeIfPresent(Bool.self, forKey: .autoAdjustFromProxyGeo) ?? false
        hideAutomation = try c.decodeIfPresent(Bool.self, forKey: .hideAutomation) ?? true
        autoPurgeWafOnEgressChange = try c.decodeIfPresent(Bool.self, forKey: .autoPurgeWafOnEgressChange) ?? false
        humanizeInput = try c.decodeIfPresent(Bool.self, forKey: .humanizeInput) ?? true
        requireCoherenceReady = try c.decodeIfPresent(Bool.self, forKey: .requireCoherenceReady) ?? false
        webglVendor = try c.decodeIfPresent(String.self, forKey: .webglVendor)
        webglRenderer = try c.decodeIfPresent(String.self, forKey: .webglRenderer)
    }
}

public struct HollowProfile: Codable, Identifiable, Hashable, Sendable {
    public let id: String
    public var name: String
    public var identityId: String?
    public var proxyId: String?
    public var proxyRequired: Bool
    public var engine: HollowProfileEngine
    public var color: String
    public var settings: HollowBrowserSettings
    public var observedEgressIp: String?
    public var lifecycleState: HollowProfileLifecycle
    public let createdAt: String
    public let updatedAt: String

    public init(
        id: String,
        name: String,
        identityId: String? = nil,
        proxyId: String? = nil,
        proxyRequired: Bool = false,
        engine: HollowProfileEngine = .hollow,
        color: String = "#7496FF",
        settings: HollowBrowserSettings = HollowBrowserSettings(),
        observedEgressIp: String? = nil,
        lifecycleState: HollowProfileLifecycle = .ready,
        createdAt: String = ISO8601DateFormatter().string(from: Date()),
        updatedAt: String = ISO8601DateFormatter().string(from: Date())
    ) {
        self.id = id
        self.name = name
        self.identityId = identityId
        self.proxyId = proxyId
        self.proxyRequired = proxyRequired
        self.engine = engine
        self.color = color
        self.settings = settings
        self.observedEgressIp = observedEgressIp
        self.lifecycleState = lifecycleState
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        identityId = try c.decodeIfPresent(String.self, forKey: .identityId)
        proxyId = try c.decodeIfPresent(String.self, forKey: .proxyId)
        proxyRequired = try c.decodeIfPresent(Bool.self, forKey: .proxyRequired) ?? false
        engine = try c.decodeIfPresent(HollowProfileEngine.self, forKey: .engine) ?? .vendored
        color = try c.decodeIfPresent(String.self, forKey: .color) ?? "#7496FF"
        settings = try c.decodeIfPresent(HollowBrowserSettings.self, forKey: .settings) ?? HollowBrowserSettings()
        observedEgressIp = try c.decodeIfPresent(String.self, forKey: .observedEgressIp)
        lifecycleState = try c.decodeIfPresent(HollowProfileLifecycle.self, forKey: .lifecycleState) ?? .quarantined
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }
}

public enum HollowProxyKind: String, Codable, Hashable, CaseIterable, Sendable {
    case http
    case socks5
    case wireGuard = "wire_guard"

    public var label: String {
        switch self {
        case .http: "HTTP CONNECT"
        case .socks5: "SOCKS5"
        case .wireGuard: "WireGuard"
        }
    }
}

public struct HollowProxy: Codable, Identifiable, Hashable, Sendable {
    public let id: String
    public var name: String
    public var kind: HollowProxyKind
    public var host: String
    public var port: Int
    public var socksRemoteDns: Bool
    public var expectedCountry: String?
    public var expectedIp: String?
    public var hasCredentials: Bool

    public init(
        id: String,
        name: String,
        kind: HollowProxyKind,
        host: String,
        port: Int,
        socksRemoteDns: Bool = true,
        expectedCountry: String? = nil,
        expectedIp: String? = nil,
        hasCredentials: Bool = false
    ) {
        self.id = id
        self.name = name
        self.kind = kind
        self.host = host
        self.port = port
        self.socksRemoteDns = socksRemoteDns
        self.expectedCountry = expectedCountry
        self.expectedIp = expectedIp
        self.hasCredentials = hasCredentials
    }
}

// MARK: - 10-Gate Coherence Audit

public enum HollowCoherenceBand: String, Codable, Equatable, Sendable {
    case ready
    case caution
    case veto

    public var label: String {
        switch self {
        case .ready: "Ready"
        case .caution: "Caution"
        case .veto: "Veto"
        }
    }
}

public enum HollowGateStatus: String, Codable, Equatable, Sendable {
    case pass
    case caution
    case veto
}

public struct HollowCoherenceGate: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let multiplier: Double
    public let status: HollowGateStatus
    public let remediationCode: String
    public let summary: String
    public let remedy: String?

    public init(
        id: String,
        name: String,
        multiplier: Double,
        status: HollowGateStatus,
        remediationCode: String,
        summary: String,
        remedy: String? = nil
    ) {
        self.id = id
        self.name = name
        self.multiplier = multiplier
        self.status = status
        self.remediationCode = remediationCode
        self.summary = summary
        self.remedy = remedy
    }
}

public struct HollowPillarScores: Codable, Equatable, Sendable {
    public let ipNetwork: Double
    public let transportWire: Double
    public let browserHardware: Double
    public let storageMaturity: Double
    public let additiveBaseline: Double

    public init(
        ipNetwork: Double,
        transportWire: Double,
        browserHardware: Double,
        storageMaturity: Double,
        additiveBaseline: Double
    ) {
        self.ipNetwork = ipNetwork
        self.transportWire = transportWire
        self.browserHardware = browserHardware
        self.storageMaturity = storageMaturity
        self.additiveBaseline = additiveBaseline
    }
}

public struct HollowAuditFinding: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let category: String
    public let severity: String
    public let title: String
    public let detail: String
    public let autoFixable: Bool
    public let fixAction: String?

    public init(
        id: String,
        category: String,
        severity: String,
        title: String,
        detail: String,
        autoFixable: Bool,
        fixAction: String? = nil
    ) {
        self.id = id
        self.category = category
        self.severity = severity
        self.title = title
        self.detail = detail
        self.autoFixable = autoFixable
        self.fixAction = fixAction
    }
}

public struct HollowCoherenceReport: Codable, Equatable, Sendable {
    public let score: Double
    public let band: HollowCoherenceBand
    public let pillars: HollowPillarScores
    public let gateProduct: Double
    public let gates: [HollowCoherenceGate]
    public let crowdSimilarityPct: Double
    public let liveCdpIncluded: Bool
    public let auditFindings: [HollowAuditFinding]
    public let autoFixableCount: Int
    public let shortReport: String

    public init(
        score: Double,
        band: HollowCoherenceBand,
        pillars: HollowPillarScores,
        gateProduct: Double,
        gates: [HollowCoherenceGate],
        crowdSimilarityPct: Double = 92.0,
        liveCdpIncluded: Bool = false,
        auditFindings: [HollowAuditFinding] = [],
        autoFixableCount: Int = 0,
        shortReport: String = ""
    ) {
        self.score = score
        self.band = band
        self.pillars = pillars
        self.gateProduct = gateProduct
        self.gates = gates
        self.crowdSimilarityPct = crowdSimilarityPct
        self.liveCdpIncluded = liveCdpIncluded
        self.auditFindings = auditFindings
        self.autoFixableCount = autoFixableCount
        self.shortReport = shortReport
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        score = try c.decode(Double.self, forKey: .score)
        band = try c.decode(HollowCoherenceBand.self, forKey: .band)
        pillars = try c.decode(HollowPillarScores.self, forKey: .pillars)
        gateProduct = try c.decodeIfPresent(Double.self, forKey: .gateProduct) ?? 1.0
        gates = try c.decodeIfPresent([HollowCoherenceGate].self, forKey: .gates) ?? []
        crowdSimilarityPct = try c.decodeIfPresent(Double.self, forKey: .crowdSimilarityPct) ?? 85.0
        liveCdpIncluded = try c.decodeIfPresent(Bool.self, forKey: .liveCdpIncluded) ?? false
        auditFindings = try c.decodeIfPresent([HollowAuditFinding].self, forKey: .auditFindings) ?? []
        autoFixableCount = try c.decodeIfPresent(Int.self, forKey: .autoFixableCount) ?? 0
        shortReport = try c.decodeIfPresent(String.self, forKey: .shortReport) ?? ""
    }
}

public struct HollowCoherenceFixResult: Codable, Equatable, Sendable {
    public let profile: HollowProfile
    public let appliedFixes: [String]
    public let purgedWafTokens: Int
    public let beforeScore: Double
    public let afterScore: Double
    public let report: HollowCoherenceReport

    public init(
        profile: HollowProfile,
        appliedFixes: [String],
        purgedWafTokens: Int,
        beforeScore: Double,
        afterScore: Double,
        report: HollowCoherenceReport
    ) {
        self.profile = profile
        self.appliedFixes = appliedFixes
        self.purgedWafTokens = purgedWafTokens
        self.beforeScore = beforeScore
        self.afterScore = afterScore
        self.report = report
    }
}

// MARK: - Agent Tasks, Human Gates & SSE

public struct HollowHumanGate: Codable, Equatable, Hashable, Sendable {
    public let kind: String
    public let reason: String
    public let observedUrl: String
    public let triggeredAt: String
    public let leaseExpiresAt: String
    public let timeoutPolicy: String?

    public init(
        kind: String,
        reason: String,
        observedUrl: String,
        triggeredAt: String,
        leaseExpiresAt: String,
        timeoutPolicy: String? = nil
    ) {
        self.kind = kind
        self.reason = reason
        self.observedUrl = observedUrl
        self.triggeredAt = triggeredAt
        self.leaseExpiresAt = leaseExpiresAt
        self.timeoutPolicy = timeoutPolicy
    }
}

public struct HollowAgentAction: Codable, Equatable, Sendable {
    public let action: String
    public var reference: String?
    public var value: String?
    public var url: String?
    public var reason: String?
    public var thought: String?

    public init(
        action: String,
        reference: String? = nil,
        value: String? = nil,
        url: String? = nil,
        reason: String? = nil,
        thought: String? = nil
    ) {
        self.action = action
        self.reference = reference
        self.value = value
        self.url = url
        self.reason = reason
        self.thought = thought
    }
}

public struct HollowAgentStep: Codable, Identifiable, Equatable, Sendable {
    public var id: Int { index }
    public let index: Int
    public let action: HollowAgentAction
    public let outcome: String
    public var durationMs: Int?

    public init(index: Int, action: HollowAgentAction, outcome: String, durationMs: Int? = nil) {
        self.index = index
        self.action = action
        self.outcome = outcome
        self.durationMs = durationMs
    }
}

public struct HollowAgentTask: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let profileId: String
    public var state: String
    public let task: String
    public var steps: [HollowAgentStep]
    public var result: String?
    public var error: String?
    public var humanGate: HollowHumanGate?
    public let createdAt: String
    public var updatedAt: String

    public init(
        id: String,
        profileId: String,
        state: String,
        task: String,
        steps: [HollowAgentStep] = [],
        result: String? = nil,
        error: String? = nil,
        humanGate: HollowHumanGate? = nil,
        createdAt: String = ISO8601DateFormatter().string(from: Date()),
        updatedAt: String = ISO8601DateFormatter().string(from: Date())
    ) {
        self.id = id
        self.profileId = profileId
        self.state = state
        self.task = task
        self.steps = steps
        self.result = result
        self.error = error
        self.humanGate = humanGate
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    public var isLive: Bool {
        ["queued", "launching", "running", "awaiting_human", "verifying"].contains(state)
    }

    public var isAwaitingHuman: Bool { state == "awaiting_human" }
    public var isDone: Bool { state == "done" }
    public var isFailed: Bool { ["failed", "cancelled", "detached"].contains(state) }

    public var summary: String {
        if let gate = humanGate, isAwaitingHuman {
            return "Awaiting approval (\(gate.kind)): \(gate.reason)"
        }
        if let r = result, !r.isEmpty { return r }
        if let e = error, !e.isEmpty { return "Failed: \(e)" }
        if let last = steps.last { return last.outcome }
        return state.replacingOccurrences(of: "_", with: " ").capitalized
    }
}

public struct HollowAgentTaskSpec: Codable, Sendable {
    public var task: String
    public var url: String?
    public var maxSteps: Int?
    public var closureTier: String?
    public var requireActionApproval: Bool

    public init(
        task: String,
        url: String? = nil,
        maxSteps: Int? = nil,
        closureTier: String? = "human_gate",
        requireActionApproval: Bool = false
    ) {
        self.task = task
        self.url = url
        self.maxSteps = maxSteps
        self.closureTier = closureTier
        self.requireActionApproval = requireActionApproval
    }
}

public struct HollowAgentSSEEvent: Codable, Equatable, Sendable {
    public let seq: Int
    public let taskId: String
    public let kind: String
    public let state: String
    public var stepIndex: Int?
    public var detail: String?
    public let timestamp: String

    public init(
        seq: Int,
        taskId: String,
        kind: String,
        state: String,
        stepIndex: Int? = nil,
        detail: String? = nil,
        timestamp: String
    ) {
        self.seq = seq
        self.taskId = taskId
        self.kind = kind
        self.state = state
        self.stepIndex = stepIndex
        self.detail = detail
        self.timestamp = timestamp
    }
}

public struct HollowBatchSummary: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let state: String
    public let totalPartitions: Int
    public let succeededPartitions: Int
    public let failedPartitions: Int
    public let createdAt: String

    public init(
        id: String,
        name: String,
        state: String,
        totalPartitions: Int,
        succeededPartitions: Int,
        failedPartitions: Int,
        createdAt: String
    ) {
        self.id = id
        self.name = name
        self.state = state
        self.totalPartitions = totalPartitions
        self.succeededPartitions = succeededPartitions
        self.failedPartitions = failedPartitions
        self.createdAt = createdAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? "Fleet Batch"
        state = try c.decode(String.self, forKey: .state)
        totalPartitions = try c.decodeIfPresent(Int.self, forKey: .totalPartitions) ?? 0
        succeededPartitions = try c.decodeIfPresent(Int.self, forKey: .succeededPartitions) ?? 0
        failedPartitions = try c.decodeIfPresent(Int.self, forKey: .failedPartitions) ?? 0
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
    }
}

public struct HollowVaultSecretSummary: Codable, Identifiable, Hashable, Sendable {
    public let id: String
    public let alias: String
    public let primaryOrigin: String
    public let allowedOrigins: [String]
    public let hasUsername: Bool
    public let hasPassword: Bool
    public let hasTotp: Bool
    public let hasToken: Bool
    public let handles: [String]

    public init(
        id: String,
        alias: String,
        primaryOrigin: String,
        allowedOrigins: [String] = [],
        hasUsername: Bool = true,
        hasPassword: Bool = true,
        hasTotp: Bool = false,
        hasToken: Bool = false,
        handles: [String] = []
    ) {
        self.id = id
        self.alias = alias
        self.primaryOrigin = primaryOrigin
        self.allowedOrigins = allowedOrigins
        self.hasUsername = hasUsername
        self.hasPassword = hasPassword
        self.hasTotp = hasTotp
        self.hasToken = hasToken
        self.handles = handles
    }
}

public struct HollowViewportFrame: Codable, Equatable, Sendable {
    public let profileId: String
    public let targetId: String?
    public let url: String
    public let title: String
    public let mimeType: String
    public let imageBase64: String
    public let width: Int
    public let height: Int
    public let capturedAt: String

    public init(
        profileId: String,
        targetId: String?,
        url: String,
        title: String,
        mimeType: String,
        imageBase64: String,
        width: Int,
        height: Int,
        capturedAt: String
    ) {
        self.profileId = profileId
        self.targetId = targetId
        self.url = url
        self.title = title
        self.mimeType = mimeType
        self.imageBase64 = imageBase64
        self.width = width
        self.height = height
        self.capturedAt = capturedAt
    }
}

// MARK: - Curated Mobile Recipes

public struct HollowQuickRecipe: Identifiable, Hashable, Sendable {
    public let id: String
    public let title: String
    public let subtitle: String
    public let prompt: String
    public let defaultUrl: String?
    public let closureTier: String
    public let systemImage: String

    public init(
        id: String,
        title: String,
        subtitle: String,
        prompt: String,
        defaultUrl: String? = nil,
        closureTier: String = "human_gate",
        systemImage: String
    ) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.prompt = prompt
        self.defaultUrl = defaultUrl
        self.closureTier = closureTier
        self.systemImage = systemImage
    }

    public static let curated: [HollowQuickRecipe] = [
        HollowQuickRecipe(
            id: "checkout-guard",
            title: "Checkout Guard",
            subtitle: "Apply promo code, fill @vault address & pause before payment",
            prompt: "Apply coupon code SPRING15, fill shipping details from @vault:eu_checkout, verify order total, and pause at human_gate before clicking Pay.",
            defaultUrl: "https://store.example.eu/checkout",
            closureTier: "human_gate",
            systemImage: "creditcard.and.123"
        ),
        HollowQuickRecipe(
            id: "portal-login-2fa",
            title: "Client Portal Login & 2FA",
            subtitle: "Authenticate with @vault credentials & wait for 6-digit OTP",
            prompt: "Sign into the seller console using @vault:kanto_ops credentials, pause at human_gate for 6-digit 2FA verification, and confirm the dashboard loads.",
            defaultUrl: "https://console.example.jp/login",
            closureTier: "human_gate",
            systemImage: "lock.shield"
        ),
        HollowQuickRecipe(
            id: "invoice-collect",
            title: "Monthly Invoice Collection",
            subtitle: "Download Q4 PDFs and return structured tax_id totals",
            prompt: "Open Billing History, download all Q4 PDF invoices, extract invoice numbers, tax_id, and total amount as structured JSON.",
            defaultUrl: "https://billing.example.com/invoices",
            closureTier: "auto",
            systemImage: "doc.text.magnifyingglass"
        ),
        HollowQuickRecipe(
            id: "storefront-qa",
            title: "Regional Storefront Check",
            subtitle: "Verify localized currency, VAT, and stock on this profile's geo exit",
            prompt: "Load the product page, verify localized currency symbol, price, shipping availability for this profile's region, and report any geo mismatch.",
            defaultUrl: "https://shop.example.com/product/flagship",
            closureTier: "auto",
            systemImage: "globe.europe.africa"
        )
    ]
}

// MARK: - Mode B: On-Device Isolated Mobile Profiles & Local Vault

public struct MobileProxyConfig: Codable, Hashable, Sendable {
    public var kind: HollowProxyKind
    public var host: String
    public var port: Int
    public var username: String?
    public var keychainSecretId: String?

    public init(
        kind: HollowProxyKind = .socks5,
        host: String,
        port: Int,
        username: String? = nil,
        keychainSecretId: String? = nil
    ) {
        self.kind = kind
        self.host = host
        self.port = port
        self.username = username
        self.keychainSecretId = keychainSecretId
    }

    public var displayAddress: String {
        "\(kind.label) · \(host):\(port)"
    }
}

public struct MobileProfile: Codable, Identifiable, Hashable, Sendable {
    public let id: UUID
    public var name: String
    public var regionCode: String
    public var timezone: String
    public var homepage: String
    public var proxy: MobileProxyConfig?
    public var autoPurgeWafCookies: Bool
    public var customUserAgent: String?
    public let createdAt: Date
    public var lastUsedAt: Date?

    public init(
        id: UUID = UUID(),
        name: String,
        regionCode: String = "US",
        timezone: String = TimeZone.current.identifier,
        homepage: String = "https://browserleaks.com/ip",
        proxy: MobileProxyConfig? = nil,
        autoPurgeWafCookies: Bool = true,
        customUserAgent: String? = nil,
        createdAt: Date = Date(),
        lastUsedAt: Date? = nil
    ) {
        self.id = id
        self.name = name
        self.regionCode = regionCode
        self.timezone = timezone
        self.homepage = homepage
        self.proxy = proxy
        self.autoPurgeWafCookies = autoPurgeWafCookies
        self.customUserAgent = customUserAgent
        self.createdAt = createdAt
        self.lastUsedAt = lastUsedAt
    }

    public var regionFlag: String {
        let base: UInt32 = 127397
        let upper = regionCode.uppercased()
        guard upper.count == 2 else { return "🌐" }
        var scalars = String.UnicodeScalarView()
        for v in upper.unicodeScalars {
            if let s = UnicodeScalar(base + v.value) {
                scalars.append(s)
            }
        }
        return String(scalars)
    }
}

public struct LocalVaultItem: Codable, Identifiable, Hashable, Sendable {
    public let id: UUID
    public var alias: String
    public var origin: String
    public var username: String
    public var hasPassword: Bool
    public var hasTotp: Bool
    public let createdAt: Date

    public init(
        id: UUID = UUID(),
        alias: String,
        origin: String,
        username: String,
        hasPassword: Bool = true,
        hasTotp: Bool = false,
        createdAt: Date = Date()
    ) {
        self.id = id
        self.alias = alias
        self.origin = origin
        self.username = username
        self.hasPassword = hasPassword
        self.hasTotp = hasTotp
        self.createdAt = createdAt
    }
}

// MARK: - Blind-Handle Encrypted Autofill Vault (Cards, Personal Presets, Entities, Docs)

public struct HollowAutofillPresetMetadata: Codable, Equatable, Hashable, Sendable {
    public var cardBrand: String?
    public var cardLast4: String?
    public var cardExpMonth: Int?
    public var cardExpYear: Int?
    public var maxAmountCents: UInt64?
    public var allowedCurrencies: [String]
    public var allowedMerchants: [String]
    public var requireKnownPspIframe: Bool
    public var maskedSummary: String?
    public var availableFields: [String]

    public init(
        cardBrand: String? = nil,
        cardLast4: String? = nil,
        cardExpMonth: Int? = nil,
        cardExpYear: Int? = nil,
        maxAmountCents: UInt64? = nil,
        allowedCurrencies: [String] = [],
        allowedMerchants: [String] = [],
        requireKnownPspIframe: Bool = false,
        maskedSummary: String? = nil,
        availableFields: [String] = []
    ) {
        self.cardBrand = cardBrand
        self.cardLast4 = cardLast4
        self.cardExpMonth = cardExpMonth
        self.cardExpYear = cardExpYear
        self.maxAmountCents = maxAmountCents
        self.allowedCurrencies = allowedCurrencies
        self.allowedMerchants = allowedMerchants
        self.requireKnownPspIframe = requireKnownPspIframe
        self.maskedSummary = maskedSummary
        self.availableFields = availableFields
    }

    public init(from decoder: Decoder) throws {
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

public struct HollowAutofillPreset: Codable, Identifiable, Equatable, Hashable, Sendable {
    public let id: String
    public let kind: String
    public let alias: String
    public let label: String
    public let handle: String
    public let tier: Int
    public let profileId: String?
    public let countryCode: String?
    public let metadata: HollowAutofillPresetMetadata
    public let createdAt: String
    public let updatedAt: String
}

public struct HollowProposedFillField: Codable, Identifiable, Equatable, Hashable, Sendable {
    public var id: String { fieldKey }
    public let fieldKey: String
    public let label: String
    public let selector: String?
    public let required: Bool
    public let maskedPreview: String?
    public let selectedByDefault: Bool
}

public struct HollowAutofillGuardrail: Codable, Identifiable, Equatable, Hashable, Sendable {
    public var id: String { code + message }
    public let code: String
    public let severity: String
    public let message: String
}

public struct HollowPendingFillApproval: Codable, Identifiable, Equatable, Hashable, Sendable {
    public let id: String
    public let nonce: String
    public let presetId: String
    public let presetAlias: String
    public let presetKind: String
    public let presetLabel: String
    public let presetSummary: String
    public let tier: Int
    public let profileId: String?
    public let taskId: String?
    public let origin: String
    public let formAction: String?
    public let frameOrigin: String?
    public let visibleTotal: String?
    public let currency: String?
    public let domFormHash: String
    public let fields: [HollowProposedFillField]
    public let guardrails: [HollowAutofillGuardrail]
    public let hardBlocked: Bool
    public let nonSubmitEnforced: Bool
    public let createdAt: String
    public let expiresAt: String
}

public struct HollowApproveFillRequest: Codable, Sendable {
    public let nonce: String
    public let selectedFields: [String]?
    public let currentOrigin: String?
    public let currentVisibleTotal: String?
    public let currentDomFormHash: String?
    public let approvalSource: String

    public init(
        nonce: String,
        selectedFields: [String]? = nil,
        currentOrigin: String? = nil,
        currentVisibleTotal: String? = nil,
        currentDomFormHash: String? = nil,
        approvalSource: String = "ios_face_id"
    ) {
        self.nonce = nonce
        self.selectedFields = selectedFields
        self.currentOrigin = currentOrigin
        self.currentVisibleTotal = currentVisibleTotal
        self.currentDomFormHash = currentDomFormHash
        self.approvalSource = approvalSource
    }
}

public struct HollowRejectFillRequest: Codable, Sendable {
    public let reason: String?
    public let approvalSource: String

    public init(reason: String? = nil, approvalSource: String = "ios_face_id") {
        self.reason = reason
        self.approvalSource = approvalSource
    }
}

public struct HollowAutofillReceipt: Codable, Identifiable, Equatable, Hashable, Sendable {
    public let id: String
    public let taskId: String?
    public let profileId: String?
    public let origin: String
    public let presetId: String
    public let presetAlias: String
    public let presetKind: String
    public let presetLabel: String
    public let fieldsFilled: [String]
    public let approvalSource: String
    public let visibleTotal: String?
    public let status: String
    public let submittedByHuman: Bool
    public let createdAt: String
}

public struct HollowExecuteFillResult: Codable, Equatable, Sendable {
    public let approvalId: String
    public let status: String
    public let fieldsFilled: [String]
    public let cdpInjectedCount: Int
    public let redactionShieldActive: Bool
    public let postCardClickFrozen: Bool
    public let receipt: HollowAutofillReceipt
}
