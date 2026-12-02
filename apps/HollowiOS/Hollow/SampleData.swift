import Foundation

/// The clearly-labelled sample workspace. Lives in memory only.
enum SampleData {
    struct Bundle {
        var profiles: [Profile]
        var proxies: [ProxyView]
        var identities: [GeoIdentity]
        var tasks: [AgentTaskView]
        var running: [String: Int]
    }

    private static func ago(_ minutes: Double) -> String {
        ISO8601DateFormatter().string(from: Date.now.addingTimeInterval(-minutes * 60))
    }

    static func make() -> Bundle {
        let proxies = [
            ProxyView(id: "prx_nyc01", name: "Residential NYC", kind: .socks5, host: "us-east.residential.example", port: 1080, socksRemoteDns: true, expectedCountry: "US", hasCredentials: true),
            ProxyView(id: "prx_lon02", name: "London DC", kind: .http, host: "lon.dc-proxy.example", port: 8080, socksRemoteDns: false, expectedCountry: "GB", hasCredentials: true),
            ProxyView(id: "prx_wg03", name: "Home WireGuard", kind: .wireGuard, host: "vpn.home.example", port: 51820, socksRemoteDns: false),
        ]
        let presets = IdentityPreset.all
        let identities = [
            GeoIdentity(id: "idn_nyc", input: presets[0].input),
            GeoIdentity(id: "idn_lon", input: presets[2].input),
            GeoIdentity(id: "idn_tyo", input: presets[5].input),
        ]
        var research = BrowserSettings()
        research.timezone = "America/New_York"
        research.acceptLanguages = "en-US,en;q=0.9"
        research.hardwareConcurrency = 8
        research.deviceMemory = 8
        research.homepage = "https://news.ycombinator.com"

        var shop = BrowserSettings()
        shop.timezone = "Europe/London"
        shop.acceptLanguages = "en-GB,en;q=0.9"
        shop.autoAdjustFromProxyGeo = true

        var qa = BrowserSettings()
        qa.headless = true
        qa.canvasNoise = false
        qa.hideAutomation = false

        let profiles = [
            Profile(id: "prof_a1", name: "Atlas Research", identityId: "idn_nyc", proxyId: "prx_nyc01", proxyRequired: true, color: "#7496FF", settings: research, observedEgressIp: "72.229.14.8", createdAt: ago(9000), updatedAt: ago(40)),
            Profile(id: "prof_b2", name: "Brightline Shop", identityId: "idn_lon", proxyId: "prx_lon02", color: "#33DD9D", settings: shop, createdAt: ago(7000), updatedAt: ago(220)),
            Profile(id: "prof_c3", name: "Cobalt Socials", identityId: nil, proxyId: nil, color: "#FDC437", createdAt: ago(5000), updatedAt: ago(1400)),
            Profile(id: "prof_d4", name: "Dusk QA Runner", color: "#FC6F6F", settings: qa, createdAt: ago(3000), updatedAt: ago(3000)),
            Profile(id: "prof_e5", name: "Ember Tokyo", identityId: "idn_tyo", proxyId: "prx_wg03", color: "#B48CFF", createdAt: ago(900), updatedAt: ago(90)),
        ]
        let tasks = [
            AgentTaskView(id: "task_9f2", profileId: "prof_a1", state: "running", task: "Open the Hacker News front page and list the top five stories with their points.",
                          steps: Array(agentScript.prefix(2).enumerated().map { AgentStep(index: $0.offset, action: $0.element.0, outcome: $0.element.1) }),
                          createdAt: ago(3), updatedAt: ago(0.2)),
            AgentTaskView(id: "task_7c1", profileId: "prof_b2", state: "awaiting_human", task: "Sign in to the store dashboard and download last month's orders CSV.",
                          steps: [AgentStep(index: 0, action: AgentAction(action: "navigate", url: "https://shop.example/login"), outcome: "Loaded login page"),
                                  AgentStep(index: 1, action: AgentAction(action: "pause", reason: "Two-factor code required"), outcome: "Waiting for a person")],
                          createdAt: ago(25), updatedAt: ago(20)),
            AgentTaskView(id: "task_3a8", profileId: "prof_a1", state: "done", task: "Check the pricing page of example.com and summarise the tiers.",
                          steps: Array(agentScript.enumerated().map { AgentStep(index: $0.offset, action: $0.element.0, outcome: $0.element.1) }),
                          result: "Three tiers: Free, Pro ($12/mo), Team ($29/seat).", createdAt: ago(300), updatedAt: ago(296)),
            AgentTaskView(id: "task_1d0", profileId: "prof_d4", state: "failed", task: "Run the checkout smoke test on staging.", error: "Navigation timed out after 30s (staging.example unreachable).", createdAt: ago(1500), updatedAt: ago(1499)),
        ]
        return Bundle(profiles: profiles, proxies: proxies, identities: identities, tasks: tasks, running: ["prof_a1": 9222])
    }

    static let agentScript: [(AgentAction, String)] = [
        (AgentAction(action: "navigate", url: "https://news.ycombinator.com"), "Page loaded in 1.2s"),
        (AgentAction(action: "snapshot", thought: "Reading the list of stories"), "38 interactive elements"),
        (AgentAction(action: "extract", reference: "table.itemlist"), "Found 30 stories"),
        (AgentAction(action: "scroll", value: "down"), "Scrolled 900px"),
        (AgentAction(action: "evaluate", reason: "Sort by points"), "Top five collected"),
    ]

    static func report(for profile: Profile?, hasProxy: Bool, hasIdentity: Bool) -> CoherenceReport {
        var gates = [
            CoherenceGate(id: "ip_geo", name: "IP ↔ geo", multiplier: hasProxy ? 1.0 : 0.72, status: hasProxy ? "pass" : "caution", summary: hasProxy ? "Egress country matches the identity." : "No proxy: your own IP is used.", remedy: hasProxy ? nil : "Attach a proxy in the profile's Browser settings."),
            CoherenceGate(id: "tz_locale", name: "Timezone ↔ locale", multiplier: hasIdentity ? 1.0 : 0.85, status: hasIdentity ? "pass" : "caution", summary: hasIdentity ? "Timezone and languages agree." : "No identity attached.", remedy: hasIdentity ? nil : "Attach an identity from the Library."),
            CoherenceGate(id: "ua_platform", name: "User agent ↔ platform", multiplier: 1.0, status: "pass", summary: "User agent matches the claimed OS.", remedy: nil),
            CoherenceGate(id: "webgl", name: "WebGL renderer", multiplier: 0.94, status: "caution", summary: "Renderer string is common but generic.", remedy: "Set a WebGL vendor and renderer."),
            CoherenceGate(id: "storage", name: "Storage maturity", multiplier: 1.0, status: "pass", summary: "Cookies and history look lived-in.", remedy: nil),
        ]
        if profile?.settings.hideAutomation == false {
            gates.append(CoherenceGate(id: "automation", name: "Automation flags", multiplier: 0.4, status: "veto", summary: "navigator.webdriver is exposed.", remedy: "Turn on Hide automation."))
        }
        var findings = [
            CoherenceAuditFinding(id: "webgl_generic", category: "hardware", severity: "low", title: "Generic WebGL renderer", detail: "Set a vendor/renderer pair that fits the claimed OS.", autoFixable: true, fixAction: "set_webgl"),
        ]
        if profile?.settings.canvasNoise == false {
            findings.append(CoherenceAuditFinding(id: "canvas_noise_off", category: "hardware", severity: "medium", title: "Canvas noise is off", detail: "A stable canvas hash links sessions together.", autoFixable: true, fixAction: "enable_canvas_noise"))
        }
        if !hasProxy {
            findings.append(CoherenceAuditFinding(id: "no_proxy", category: "network", severity: "medium", title: "Direct connection", detail: "Traffic leaves from this server's own IP.", autoFixable: false, fixAction: nil))
        }
        let score = (gates.map(\.multiplier).reduce(1, *) * 100.0).rounded()
        let band = gates.contains { $0.status == "veto" } ? "veto" : (score >= 80 ? "ready" : "caution")
        return CoherenceReport(score: score, band: band, gates: gates, auditFindings: findings, shortReport: "\(gates.filter { $0.status == "pass" }.count) of \(gates.count) gates pass.")
    }

    static func proxyReport(for proxy: ProxyView?) -> ProxyTestReport {
        let country = proxy?.expectedCountry ?? "US"
        let city = ["US": "New York", "GB": "London", "DE": "Berlin", "JP": "Tokyo"][country] ?? "Ashburn"
        return ProxyTestReport(ok: true, stage: "complete", tcpMs: Int.random(in: 18...90), totalMs: Int.random(in: 340...980), tcpOk: true, tunnelOk: true,
                               authUsed: proxy?.hasCredentials ?? false,
                               egress: ProxyEgress(ip: "185.199.\(Int.random(in: 1...254)).\(Int.random(in: 1...254))", country: country, city: city, asn: "AS20473"),
                               expectationsMatched: proxy?.expectedCountry == nil ? nil : true,
                               message: "Tunnel open, egress confirmed.")
    }
}
