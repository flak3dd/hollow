//
//  HollowDemoWorkspace.swift
//  HollowKit
//
//  Interactive offline Demo Workspace for instant exploration and App Store
//  Review (Guideline 2.1) when no desktop Hollow host is paired yet.
//

import Foundation

public struct HollowDemoSnapshot: Sendable {
    public var profiles: [HollowProfile]
    public var runningPids: [String: Int]
    public var coherenceByProfile: [String: HollowCoherenceReport]
    public var proxies: [HollowProxy]
    public var tasks: [HollowAgentTask]
    public var batches: [HollowBatchSummary]
    public var vaultSecrets: [HollowVaultSecretSummary]
    public var mobileProfiles: [MobileProfile]
    public var localVaultItems: [LocalVaultItem]

    public init(
        profiles: [HollowProfile],
        runningPids: [String: Int],
        coherenceByProfile: [String: HollowCoherenceReport],
        proxies: [HollowProxy],
        tasks: [HollowAgentTask],
        batches: [HollowBatchSummary],
        vaultSecrets: [HollowVaultSecretSummary],
        mobileProfiles: [MobileProfile],
        localVaultItems: [LocalVaultItem]
    ) {
        self.profiles = profiles
        self.runningPids = runningPids
        self.coherenceByProfile = coherenceByProfile
        self.proxies = proxies
        self.tasks = tasks
        self.batches = batches
        self.vaultSecrets = vaultSecrets
        self.mobileProfiles = mobileProfiles
        self.localVaultItems = localVaultItems
    }

    public static func initial() -> HollowDemoSnapshot {
        let now = ISO8601DateFormatter().string(from: Date())
        let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(600))

        let pBerlin = HollowProfile(
            id: "prof-berlin-01",
            name: "Berlin Research",
            proxyId: "px-de-01",
            proxyRequired: true,
            engine: .hollow,
            color: "#7496FF",
            settings: HollowBrowserSettings(
                acceptLanguages: "de-DE,de;q=0.9,en;q=0.8",
                timezone: "Europe/Berlin",
                webglVendor: "Google Inc. (NVIDIA)",
                webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060)"
            ),
            observedEgressIp: "185.220.101.42",
            lifecycleState: .ready,
            createdAt: now,
            updatedAt: now
        )

        let pTokyo = HollowProfile(
            id: "prof-tokyo-02",
            name: "Tokyo Storefront",
            proxyId: "px-jp-02",
            proxyRequired: true,
            engine: .hollow,
            color: "#33DDA0",
            settings: HollowBrowserSettings(
                acceptLanguages: "ja-JP,ja;q=0.9,en;q=0.8",
                timezone: "Asia/Tokyo",
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, Apple M3 Pro)"
            ),
            observedEgressIp: "103.5.140.88",
            lifecycleState: .ready,
            createdAt: now,
            updatedAt: now
        )

        let pFrankfurt = HollowProfile(
            id: "prof-frankfurt-03",
            name: "Frankfurt Audit",
            proxyId: "px-de-03",
            proxyRequired: true,
            engine: .vendored,
            color: "#FC6F6F",
            settings: HollowBrowserSettings(
                acceptLanguages: "en-US,en;q=0.9",
                timezone: "America/New_York",
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Iris Xe Graphics)"
            ),
            observedEgressIp: "91.198.174.19",
            lifecycleState: .quarantined,
            createdAt: now,
            updatedAt: now
        )

        let pLondon = HollowProfile(
            id: "prof-london-04",
            name: "London Store QA",
            proxyId: "px-gb-04",
            proxyRequired: true,
            engine: .hollow,
            color: "#A3B8FF",
            settings: HollowBrowserSettings(
                acceptLanguages: "en-GB,en;q=0.9",
                timezone: "Europe/London",
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, Apple M4)"
            ),
            observedEgressIp: "81.149.24.11",
            lifecycleState: .ready,
            createdAt: now,
            updatedAt: now
        )

        let readyReport = HollowCoherenceReport(
            score: 92,
            band: .ready,
            pillars: HollowPillarScores(
                ipNetwork: 94,
                transportWire: 93,
                browserHardware: 91,
                storageMaturity: 90,
                additiveBaseline: 92
            ),
            gateProduct: 1.0,
            gates: [
                HollowCoherenceGate(id: "g1", name: "Proxy & Geo Lock", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Residential exit aligned with timezone & locale."),
                HollowCoherenceGate(id: "g2", name: "TLS JA4 & Wire", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Chrome 146 JA4 parity verified."),
                HollowCoherenceGate(id: "g3", name: "GPU & WebGL Parity", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Hardware blueprint matches OS profile."),
                HollowCoherenceGate(id: "g4", name: "WAF Cookie Hygiene", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Zero stale cross-IP clearance cookies.")
            ],
            crowdSimilarityPct: 94.2,
            liveCdpIncluded: true,
            auditFindings: [],
            autoFixableCount: 0,
            shortReport: "All 10 coherence gates passing · Ready to launch."
        )

        let vetoReport = HollowCoherenceReport(
            score: 14,
            band: .veto,
            pillars: HollowPillarScores(
                ipNetwork: 78,
                transportWire: 82,
                browserHardware: 64,
                storageMaturity: 40,
                additiveBaseline: 66
            ),
            gateProduct: 0.21,
            gates: [
                HollowCoherenceGate(
                    id: "g_tz",
                    name: "Timezone / Egress Parity",
                    multiplier: 0.35,
                    status: .veto,
                    remediationCode: "sync_timezone",
                    summary: "Profile timezone America/New_York conflicts with DE egress (Europe/Berlin).",
                    remedy: "Auto-sync timezone and Accept-Language to Europe/Berlin (de-DE)."
                ),
                HollowCoherenceGate(
                    id: "g_waf",
                    name: "WAF Cookie Hygiene",
                    multiplier: 0.60,
                    status: .caution,
                    remediationCode: "purge_waf",
                    summary: "2 stale cf_clearance cookies bound to previous exit IP.",
                    remedy: "Purge stale WAF tokens while preserving session cookies."
                )
            ],
            crowdSimilarityPct: 38.5,
            liveCdpIncluded: false,
            auditFindings: [
                HollowAuditFinding(
                    id: "f1",
                    category: "geo",
                    severity: "veto",
                    title: "Timezone mismatch (America/New_York vs DE exit)",
                    detail: "Egress IP resolves to Frankfurt, DE while Intl.DateTimeFormat reports America/New_York.",
                    autoFixable: true,
                    fixAction: "Align timezone to Europe/Berlin and locale to de-DE"
                ),
                HollowAuditFinding(
                    id: "f2",
                    category: "storage",
                    severity: "caution",
                    title: "Stale Cloudflare clearance cookies",
                    detail: "2 cf_clearance cookies were minted on an older IP.",
                    autoFixable: true,
                    fixAction: "Purge WAF tokens"
                )
            ],
            autoFixableCount: 2,
            shortReport: "Vetoed (14/100) · 2 auto-fixable issues detected."
        )

        let proxies = [
            HollowProxy(id: "px-de-01", name: "Berlin Residential", kind: .socks5, host: "de-res.proxy.internal", port: 1080, expectedCountry: "DE", expectedIp: "185.220.101.42", hasCredentials: true),
            HollowProxy(id: "px-jp-02", name: "Tokyo Residential", kind: .socks5, host: "jp-res.proxy.internal", port: 1080, expectedCountry: "JP", expectedIp: "103.5.140.88", hasCredentials: true),
            HollowProxy(id: "px-de-03", name: "Frankfurt ISP", kind: .http, host: "fra-isp.proxy.internal", port: 8080, expectedCountry: "DE", expectedIp: "91.198.174.19", hasCredentials: true),
            HollowProxy(id: "px-gb-04", name: "London Mobile 5G", kind: .socks5, host: "uk-mob.proxy.internal", port: 1080, expectedCountry: "GB", expectedIp: "81.149.24.11", hasCredentials: true)
        ]

        let checkoutTask = HollowAgentTask(
            id: "task-checkout-eu",
            profileId: pBerlin.id,
            state: "awaiting_human",
            task: "Apply SPRING15, fill @vault:eu_checkout shipping details, and pause before paying.",
            steps: [
                HollowAgentStep(index: 1, action: HollowAgentAction(action: "navigate", url: "https://store.example.eu/checkout"), outcome: "Loaded checkout cart (2 items)", durationMs: 840),
                HollowAgentStep(index: 2, action: HollowAgentAction(action: "type", reference: "promo_input", value: "SPRING15"), outcome: "Applied coupon SPRING15 (-€32.85)", durationMs: 410),
                HollowAgentStep(index: 3, action: HollowAgentAction(action: "fill_vault", reference: "shipping_form", value: "@vault:eu_checkout"), outcome: "Filled verified EU billing & shipping details", durationMs: 620)
            ],
            humanGate: HollowHumanGate(
                kind: "checkout_approval",
                reason: "Confirm payment of €186.15 to Nordic Tech EU (Coupon SPRING15 applied)",
                observedUrl: "https://store.example.eu/checkout/confirm",
                triggeredAt: now,
                leaseExpiresAt: expires,
                timeoutPolicy: "fail_closed"
            ),
            createdAt: now,
            updatedAt: now
        )

        let invoiceTask = HollowAgentTask(
            id: "task-invoices-q4",
            profileId: pTokyo.id,
            state: "done",
            task: "Collect Q4 PDF invoices and verify tax_id totals.",
            steps: [
                HollowAgentStep(index: 1, action: HollowAgentAction(action: "navigate", url: "https://billing.example.jp/invoices"), outcome: "Opened Q4 invoice ledger", durationMs: 730),
                HollowAgentStep(index: 2, action: HollowAgentAction(action: "extract", reason: "Sum Q4 PDFs"), outcome: "Verified 4 PDFs totaling $4,820.00 (tax_id validated)", durationMs: 1120)
            ],
            result: "Collected 4 Q4 invoices · Total: $4,820.00 · tax_id verified",
            createdAt: now,
            updatedAt: now
        )

        let batches = [
            HollowBatchSummary(
                id: "batch-qa-emea",
                name: "Multi-Region Storefront QA (GB / DE / JP)",
                state: "done",
                totalPartitions: 3,
                succeededPartitions: 3,
                failedPartitions: 0,
                createdAt: now
            )
        ]

        let vaultSecrets = [
            HollowVaultSecretSummary(
                id: "vs-eu-checkout",
                alias: "eu_checkout",
                primaryOrigin: "https://store.example.eu",
                hasUsername: true,
                hasPassword: true,
                hasTotp: true,
                handles: ["{{secret:eu_checkout.username}}", "{{secret:eu_checkout.password}}", "{{secret:eu_checkout.totp}}"]
            ),
            HollowVaultSecretSummary(
                id: "vs-kanto-ops",
                alias: "kanto_ops",
                primaryOrigin: "https://console.example.jp",
                hasUsername: true,
                hasPassword: true,
                hasTotp: true,
                handles: ["{{secret:kanto_ops.username}}", "{{secret:kanto_ops.password}}", "{{secret:kanto_ops.totp}}"]
            )
        ]

        let mobileProfiles = [
            MobileProfile(
                name: "iOS Research · Clean",
                regionCode: "US",
                timezone: "America/New_York",
                homepage: "https://hollowbrowser.com",
                proxy: nil,
                autoPurgeWafCookies: true
            ),
            MobileProfile(
                name: "EU Storefront · Mobile",
                regionCode: "DE",
                timezone: "Europe/Berlin",
                homepage: "https://browserleaks.com/ip",
                proxy: nil,
                autoPurgeWafCookies: true
            )
        ]

        let localVaultItems = [
            LocalVaultItem(
                alias: "eu_checkout",
                origin: "https://store.example.eu",
                username: "ops@hollowbrowser.com",
                hasPassword: true,
                hasTotp: true
            ),
            LocalVaultItem(
                alias: "kanto_ops",
                origin: "https://console.example.jp",
                username: "kanto-admin@hollowbrowser.com",
                hasPassword: true,
                hasTotp: true
            )
        ]

        return HollowDemoSnapshot(
            profiles: [pBerlin, pTokyo, pFrankfurt, pLondon],
            runningPids: [pBerlin.id: 41820, pTokyo.id: 41902],
            coherenceByProfile: [
                pBerlin.id: readyReport,
                pTokyo.id: readyReport,
                pFrankfurt.id: vetoReport,
                pLondon.id: readyReport
            ],
            proxies: proxies,
            tasks: [checkoutTask, invoiceTask],
            batches: batches,
            vaultSecrets: vaultSecrets,
            mobileProfiles: mobileProfiles,
            localVaultItems: localVaultItems
        )
    }

    public mutating func applyAutoFix(profileId: String) -> HollowCoherenceFixResult? {
        guard let idx = profiles.firstIndex(where: { $0.id == profileId }) else { return nil }
        let before = coherenceByProfile[profileId]?.score ?? 14
        profiles[idx].settings.timezone = "Europe/Berlin"
        profiles[idx].settings.acceptLanguages = "de-DE,de;q=0.9,en;q=0.8"
        profiles[idx].lifecycleState = .ready
        profiles[idx].color = "#33DDA0"

        let fixedReport = HollowCoherenceReport(
            score: 89,
            band: .ready,
            pillars: HollowPillarScores(
                ipNetwork: 90,
                transportWire: 88,
                browserHardware: 89,
                storageMaturity: 89,
                additiveBaseline: 89
            ),
            gateProduct: 1.0,
            gates: [
                HollowCoherenceGate(id: "g_tz", name: "Timezone / Egress Parity", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Aligned to Europe/Berlin (de-DE)."),
                HollowCoherenceGate(id: "g_waf", name: "WAF Cookie Hygiene", multiplier: 1.0, status: .pass, remediationCode: "ok", summary: "Purged 2 stale cf_clearance tokens.")
            ],
            crowdSimilarityPct: 91.8,
            liveCdpIncluded: false,
            auditFindings: [],
            autoFixableCount: 0,
            shortReport: "All 10 coherence gates passing · Auto-fixed cleanly."
        )
        coherenceByProfile[profileId] = fixedReport
        return HollowCoherenceFixResult(
            profile: profiles[idx],
            appliedFixes: [
                "Synced timezone to Europe/Berlin & Accept-Language to de-DE",
                "Purged 2 stale cf_clearance WAF cookies"
            ],
            purgedWafTokens: 2,
            beforeScore: before,
            afterScore: fixedReport.score,
            report: fixedReport
        )
    }
}
