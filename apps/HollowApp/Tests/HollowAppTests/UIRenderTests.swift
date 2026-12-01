import AppKit
import Foundation
import SwiftUI
import Testing
import Vision

@testable import HollowApp

@Suite("Workspace interface")
@MainActor
struct UIRenderTests {
    @Test("The workspace shell renders without starting the server")
    func shellRendersWithAnIsolatedModel() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-ui-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let image = try capture(ContentView(model: model), width: 1180, height: 720)
        #expect(image.size.width == 1180)
        #expect(image.size.height == 720)
        #expect(model.serverState == .stopped)
        try saveIfRequested(image, name: "workspace-shell.png")
        await Task.yield()
    }

    @Test("The overview draws content in both appearances")
    func overviewRendersInBothAppearances() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-overview-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root))

        for scheme in [ColorScheme.dark, .light] {
            let view = WorkspaceOverview(model: model, onNavigate: { _ in })
                .background(Palette.void)
                .environment(\.colorScheme, scheme)
            let image = try capture(view, width: 936, height: 720)
            #expect(image.size.width == 936)
            #expect(image.size.height == 720)
            // A uniform background is not a useful UI snapshot. ImageRenderer on
            // macOS omits AppKit-backed ScrollView contents, so check real pixels.
            #expect(try sampledColorCount(image) > 40)
            try saveIfRequested(image, name: scheme == .dark ? "overview-dark.png" : "overview-light.png")
            await Task.yield()
        }
        #expect(model.serverState == .stopped)
    }

    @Test("Key offline screens draw content with an isolated model")
    func offlineScreensRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-screens-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root))
        let screens: [(String, AnyView)] = [
            ("server", AnyView(ServerView(model: model))),
            ("proxies", AnyView(ProxiesView(model: model))),
            ("identities", AnyView(IdentitiesView(model: model))),
            ("archives", AnyView(ArchivesView(model: model))),
            ("preferences", AnyView(PreferencesView(model: model))),
            ("appearance", AnyView(AppearanceView(model: model))),
            ("help", AnyView(HelpView())),
            ("first-run-tour", AnyView(FirstRunTourView(model: model, onDismiss: {}))),
        ]
        for (name, view) in screens {
            let image = try capture(view.background(Palette.void).environment(\.colorScheme, .dark), width: 936, height: 720)
            #expect(try sampledColorCount(image) > 40, "\(name) should not be a blank image")
            try saveIfRequested(image, name: "screen-\(name).png")
            await Task.yield()
        }
        let sheet = try capture(CreateProfileSheet(model: model, onDismiss: {}), width: 520, height: 600)
        #expect(try sampledColorCount(sheet) > 40)
        try saveIfRequested(sheet, name: "screen-create-profile.png")
        #expect(model.serverState == .stopped)
        #expect(model.workspaceDataState == .notLoaded)
        #expect(!model.hasCurrentWorkspaceData)
    }

    @Test("Offline workspace data remains unavailable and creation does not proceed")
    func offlineWorkspaceState() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-offline-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root))
        await model.refresh()
        #expect(model.workspaceDataState == .notLoaded)
        #expect(!model.hasCurrentWorkspaceData)
        model.requestCreateProfile()
        #expect(!model.presentCreateProfile)
        let created = await model.createProfile(name: "Offline", color: nil, proxyId: nil)
        #expect(created == nil)
        #expect(model.profiles.isEmpty)
        #expect(model.serverState == .stopped)
    }

    @Test("Filled controls choose contrasting ink")
    func filledButtonInkContrasts() throws {
        let darkInk = try #require(NSColor(Palette.contrastingInk(on: .white, scheme: .light)).usingColorSpace(.sRGB))
        let lightInk = try #require(NSColor(Palette.contrastingInk(on: .black, scheme: .dark)).usingColorSpace(.sRGB))
        #expect(darkInk.redComponent < 0.2)
        #expect(lightInk.redComponent > 0.9)
    }

    @Test("Profile settings and automation showcase screens render")
    func showcaseScreensRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-showcase-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let proxyId = "proxy-berlin-01"
        let identityId = "ident-berlin-01"
        let profileId = "prof-berlin-01"

        let proxy = ProxyView(
            id: proxyId,
            name: "Berlin Residential",
            kind: .socks5,
            host: "de-ber.residential.example",
            port: 1080,
            socksRemoteDns: true,
            expectedCountry: "DE",
            expectedIp: "185.220.101.42",
            hasCredentials: true
        )
        let identity = GeoIdentity(
            id: identityId,
            timezone: "Europe/Berlin",
            timezoneOffsetMinutes: 60,
            language: "de-DE",
            languages: ["de-DE", "de", "en-US"],
            latitude: 52.5200,
            longitude: 13.4050,
            accuracyMetres: 45,
            claimedOs: .windows
        )
        let settings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
            timezone: "Europe/Berlin",
            homepage: "https://amiunique.org/fingerprint",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x8F4C_2A91_77B3_01D4,
            screenWidth: 1920,
            screenHeight: 1080,
            extraArgs: ["--mute-audio"],
            extensions: []
        )
        let profile = Profile(
            id: profileId,
            name: "Berlin Research · Win11",
            identityId: identityId,
            proxyId: proxyId,
            proxyRequired: true,
            color: "#6370F4",
            geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
            settings: settings,
            observedEgressIp: "185.220.101.42",
            createdAt: "2026-11-23T02:10:00Z",
            updatedAt: "2026-11-23T04:15:00Z"
        )
        let fpReport = FingerprintReport(
            findings: [],
            worstSeverity: nil,
            fatalCount: 0,
            warningCount: 0,
            infoCount: 0,
            verified: true,
            snapshot: FingerprintSnapshot(
                userAgent: settings.userAgent,
                platform: "Win32",
                webglVendor: settings.webglVendor,
                webglRenderer: settings.webglRenderer,
                hardwareConcurrency: 8,
                deviceMemory: 8,
                screenWidth: 1920,
                screenHeight: 1080,
                screenAvailWidth: 1920,
                availWidth: 1920,
                availHeight: 1040,
                languages: ["de-DE", "de", "en-US"],
                plugins: ["PDF Viewer", "Chrome PDF Viewer", "Chromium PDF Viewer", "Microsoft Edge PDF Viewer", "WebKit built-in PDF"],
                pluginsLength: 5
            )
        )
        let agentConfig = AgentConfigView(
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            hasApiKey: true,
            endpoints: [
                LocalEndpointView(id: "ep-local", name: "Local Ollama Vision", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-vl:32b", hasApiKey: true),
                LocalEndpointView(id: "ep-openrouter", name: "OpenRouter Sonnet", baseUrl: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", hasApiKey: true),
            ],
            activeEndpointId: "ep-local"
        )
        let task = AgentTaskView(
            id: "task-9f31c2e4",
            profileId: profileId,
            state: "done",
            task: "Open https://ipinfo.io/json and verify the Berlin SOCKS5h egress IP, timezone, and WebGL renderer.",
            steps: [
                AgentStep(index: 1, action: AgentAction(action: "navigate", reference: nil, value: nil, url: "https://ipinfo.io/json", expression: nil, result: nil, reason: nil, thought: "Check active proxy exit and geo metadata."), outcome: "Loaded https://ipinfo.io/json (HTTP 200)"),
                AgentStep(index: 2, action: AgentAction(action: "extract", reference: nil, value: nil, url: nil, expression: "document.body.innerText", result: nil, reason: nil, thought: "Read JSON egress response from page."), outcome: "IP 185.220.101.42 · Berlin, DE · Europe/Berlin"),
                AgentStep(index: 3, action: AgentAction(action: "done", reference: nil, value: nil, url: nil, expression: nil, result: "Verified DE egress (185.220.101.42) matching Europe/Berlin and ANGLE RTX 3060 profile.", reason: nil, thought: "All profile checks agree."), outcome: "Completed with 0 discrepancies"),
            ],
            result: "Verified DE egress (185.220.101.42) matching Europe/Berlin, de-DE locale, and ANGLE RTX 3060 WebGL profile.",
            error: nil,
            humanGate: nil,
            proofResults: [ProofResultModel(passed: true, detail: "URL matched https://ipinfo.io/json")],
            createdAt: "2026-11-23T04:12:00Z",
            updatedAt: "2026-11-23T04:12:14Z"
        )

        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            running: [profileId: 9222],
            agentConfig: agentConfig,
            agentTasks: [task],
            fingerprints: [profileId: fpReport]
        )

        let shots: [(String, AnyView, CGFloat, CGFloat)] = [
            ("screen-profile-browser.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .browser)), 1080, 760),
            ("screen-profile-overview.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .overview)), 1080, 760),
            ("screen-profile-fingerprint.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .fingerprint)), 1080, 760),
            ("screen-profile-agent.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .agent)), 1080, 760),
            ("screen-profile-panel-route.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .overview, initialPanel: .route)), 1280, 800),
            ("screen-profile-panel-device.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .overview, initialPanel: .device)), 1280, 800),
            // A temp home, so the render never reads (or could write) the real
            // Claude Desktop / Cursor configs.
            ("screen-agents-hub.png", AnyView(AgentsView(
                model: model,
                installerHome: FileManager.default.temporaryDirectory.appending(path: "hollow-render-home-\(UUID().uuidString)"),
                seededClients: {
                    let now = MCPConnectionStatus.nowSeconds()
                    return [
                        MCPClientSeen(name: "claude-ai", version: "0.14.0", firstSeen: now - 86_400, lastSeen: now - 20, connected: true),
                        MCPClientSeen(name: "cursor-vscode", version: "1.0.0", firstSeen: now - 172_800, lastSeen: now - 3 * 3600, connected: false),
                    ]
                }()
            )), 1080, 760),
        ]
        for (name, view, w, h) in shots {
            let image = try capture(view.background(Palette.void).environment(\.colorScheme, .dark), width: w, height: h)
            #expect(try sampledColorCount(image) > 40, "\(name) should draw real UI")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
    }

    @Test("The Health panel renders the score a real setup check produced")
    func healthPanelRendersRealScore() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-health-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root))
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let profile = Profile(id: "prof-health", name: "Berlin Research", color: "#6370F4",
                              geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
                              settings: .default, createdAt: "2026-12-01T00:00:00Z", updatedAt: "2026-12-01T00:00:00Z")
        for (name, json, expected) in [
            ("screen-profile-panel-health-before.png", RealCoherenceFixtures.before, "49"),
            ("screen-profile-panel-health.png", RealCoherenceFixtures.after, "78"),
        ] {
            let report = try decoder.decode(CoherenceReport.self, from: Data(json.utf8))
            model.seedPreviewState(profiles: [profile], coherenceReports: [profile.id: report], simulateRunningServer: true)
            let image = try capture(
                ProfileDetailView(model: model, profileId: profile.id, initialTab: .overview, initialPanel: .health)
                    .background(Palette.void).environment(\.colorScheme, .dark),
                width: 1280, height: 800
            )
            let text = try recognizedText(image)
            #expect(text.contains(expected) && text.contains("/ 100"), "Health should show the real score \(expected); saw: \(text)")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
    }

    @Test("Each fixable Checks finding gets its own Fix button")
    func checksFindingsRenderWithFixButtons() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-checks-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let profileId = "prof-checks-01"
        let profile = Profile(
            id: profileId,
            name: "Checks demo",
            identityId: nil,
            proxyId: nil,
            proxyRequired: false,
            color: "#7496FF",
            geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
            settings: BrowserSettings(
                headless: false,
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/158.0.0.0 Safari/537.36",
                acceptLanguages: nil,
                timezone: nil,
                homepage: nil,
                autoAdjustFromProxyGeo: false,
                hideAutomation: false,
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: nil,
                webglRenderer: nil,
                canvasNoise: true,
                audioNoise: true,
                clientRectsNoise: true,
                mediaDevicesSpoof: true,
                noiseSeed: 42,
                screenWidth: 1920,
                screenHeight: 1080,
                extraArgs: [],
                extensions: []
            ),
            observedEgressIp: nil,
            createdAt: "2026-11-24T00:00:00Z",
            updatedAt: "2026-11-24T00:00:00Z"
        )
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let report = try decoder.decode(CoherenceReport.self, from: Data(#"""
        {
          "score": 62.0, "band": "caution",
          "pillars": {"ip_network": 70.0, "transport_wire": 80.0, "browser_hardware": 55.0, "storage_maturity": 60.0, "additive_baseline": 66.0},
          "gate_product": 0.94, "gates": [], "card_term": 1.0,
          "storage": {"cookies_db_found": false, "total_cookies": 0, "distinct_hosts": 0, "cookie_age_span_hours": 0.0,
            "updated_cookie_count": 0, "partitioned_cookie_count": 0, "v20_abe_cookie_count": 0,
            "cookie_robot_burst_detected": false, "local_storage_present": false, "indexed_db_present": false,
            "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": true},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "live_cdp_included": false, "disclaimer": "Diagnostic only.",
          "audit_findings": [
            {"id": "headless_ua_leak", "category": "browser", "severity": "fatal", "title": "Headless token in User-Agent",
             "detail": "User-Agent contains 'Headless' on a headful profile.", "auto_fixable": true,
             "fix_action": "Replace with a coherent non-headless Chrome 158 User-Agent."},
            {"id": "hide_automation_disabled", "category": "browser", "severity": "warning", "title": "Automation concealment is disabled",
             "detail": "navigator.webdriver and Chromium AutomationControlled flags remain exposed.", "auto_fixable": true,
             "fix_action": "Enable hide_automation."},
            {"id": "socks_remote_dns_disabled", "category": "network", "severity": "warning", "title": "SOCKS5 remote DNS is disabled",
             "detail": "DNS queries may resolve locally instead of through the SOCKS5h tunnel.", "auto_fixable": false}
          ],
          "auto_fixable_count": 2,
          "short_report": "62.0/100 (CAUTION) — 1 fatal, 2 warning(s)."
        }
        """#.utf8))
        model.seedPreviewState(
            profiles: [profile],
            coherenceReports: [profileId: report],
            simulateRunningServer: true
        )
        let shots: [(String, AnyView)] = [
            ("screen-profile-overview-checks.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .overview))),
            ("screen-profile-checks-tab.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .fingerprint))),
        ]
        for (name, view) in shots {
            let image = try capture(view.background(Palette.void).environment(\.colorScheme, .dark), width: 1080, height: 860)
            #expect(try sampledColorCount(image) > 40, "\(name) should draw real UI")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
        #expect(model.coherenceReports[profileId]?.auditFindings.filter(\.autoFixable).count == 2)
    }

    @Test("Profile tabs are all visible and the Cookies tab renders its cookies")
    func cookiesTabIsReachableAndRenders() async throws {
        // The tab bar must offer every tab directly; Cookies was hidden in a menu.
        #expect(ProfileDetailTab.allCases.map(\.title) == ["Overview", "Agent", "Browser", "Cookies", "Checks"])

        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-cookies-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let profileId = "prof-cookies-01"
        let profile = Profile(
            id: profileId,
            name: "Cookies demo",
            identityId: nil,
            proxyId: nil,
            proxyRequired: false,
            color: "#7496FF",
            geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
            settings: BrowserSettings(
                headless: false, userAgent: nil, acceptLanguages: nil, timezone: nil, homepage: nil,
                autoAdjustFromProxyGeo: false, hideAutomation: true, hardwareConcurrency: nil,
                deviceMemory: nil, webglVendor: nil, webglRenderer: nil, canvasNoise: false,
                audioNoise: false, clientRectsNoise: false, mediaDevicesSpoof: false, noiseSeed: nil,
                screenWidth: nil, screenHeight: nil, extraArgs: [], extensions: []
            ),
            observedEgressIp: nil,
            createdAt: "2026-11-25T00:00:00Z",
            updatedAt: "2026-11-25T00:00:00Z"
        )
        // Made-up cookies for the render only.
        let cookies = [
            CookieItem(name: "session_demo", value: "abc123", domain: "example.com", path: "/", expirationDate: 1_830_000_000, session: false, hostOnly: false, httpOnly: true, secure: true, sameSite: .lax),
            CookieItem(name: "prefs_demo", value: "dark", domain: "example.com", path: "/", expirationDate: nil, session: true, hostOnly: true, httpOnly: false, secure: false, sameSite: .unspecified),
            CookieItem(name: "cf_clearance", value: "demo", domain: "example.org", path: "/", expirationDate: 1_830_000_000, session: false, hostOnly: false, httpOnly: true, secure: true, sameSite: .noRestriction),
        ]
        model.seedPreviewState(
            profiles: [profile],
            running: [profileId: 9222],
            cookies: [profileId: cookies],
            simulateRunningServer: true
        )
        for (name, tab) in [("screen-profile-cookies.png", ProfileDetailTab.cookies), ("screen-profile-tabs-overview.png", .overview)] {
            let view = ProfileDetailView(model: model, profileId: profileId, initialTab: tab)
            let image = try capture(view.background(Palette.void).environment(\.colorScheme, .dark), width: 1080, height: 760)
            #expect(try sampledColorCount(image) > 40, "\(name) should draw real UI")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
        #expect(model.cookies[profileId]?.count == 3)

        // Read the drawn tab bar back. The dropdown that hid Cookies still had
        // every case in ProfileDetailTab, so only the pixels catch that.
        let overview = try capture(
            ProfileDetailView(model: model, profileId: profileId, initialTab: .overview)
                .background(Palette.void).environment(\.colorScheme, .dark),
            width: 1080, height: 760
        )
        let tabBarText = try recognizedText(overview, topFraction: 0.35)
        for title in ["Agent", "Browser", "Cookies", "Checks"] {
            #expect(tabBarText.contains(title), "the \(title) tab should be visible without opening a menu; saw: \(tabBarText)")
        }
        let cookiesTab = try capture(
            ProfileDetailView(model: model, profileId: profileId, initialTab: .cookies)
                .background(Palette.void).environment(\.colorScheme, .dark),
            width: 1080, height: 760
        )
        let cookiesText = try recognizedText(cookiesTab)
        for name in ["session_demo", "prefs_demo", "cf_clearance"] {
            #expect(cookiesText.contains(name), "the Cookies tab should list \(name); saw: \(cookiesText)")
        }
    }

    @Test("A connected proxy editor shows its fields, test result and enabled actions")
    func connectedProxyEditorRenders() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-proxy-editor-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let proxyId = "proxy-editor-01"
        // Made-up endpoint and exit for the render only.
        let proxy = ProxyView(
            id: proxyId,
            name: "Editor Demo",
            kind: .http,
            host: "gw.proxy.example",
            port: 8080,
            socksRemoteDns: false,
            expectedCountry: "DE",
            expectedIp: nil,
            hasCredentials: true
        )
        let report = ProxyTestReport(
            ok: true, stage: "ok", tcpMs: 41, totalMs: 612, tcpOk: true, tunnelOk: true,
            authUsed: true,
            egress: ProxyEgress(ip: "203.0.113.7", country: "DE", city: "Berlin", asn: "AS64500 Example"),
            expectationsMatched: true,
            message: "Tunnel and credentials accepted."
        )
        model.seedPreviewState(
            profiles: [],
            proxies: [proxy],
            proxyTestReports: [proxyId: report],
            simulateRunningServer: true
        )
        #expect(model.serverState.isRunning)

        let image = try capture(
            ProxiesView(model: model, initialProxyId: proxyId)
                .background(Palette.void).environment(\.colorScheme, .dark),
            width: 1080, height: 760
        )
        #expect(try sampledColorCount(image) > 40)
        try saveIfRequested(image, name: "screen-proxy-editor-connected.png")
        let text = try recognizedText(image)
        #expect(text.contains("Proxy verified"), "the saved test result should show; saw: \(text)")
        #expect(text.contains("203.0.113.7"), "the exit IP should show; saw: \(text)")
        #expect(text.contains("gw.proxy.example"), "the endpoint fields should hold the proxy; saw: \(text)")
        // Ports are identifiers; a localised Int would draw "8,080".
        #expect(!text.contains("8,080"), "ports must not get thousands separators; saw: \(text)")
        #expect(text.contains("Test proxy"), "the test button should be offered; saw: \(text)")
        #expect(!text.contains("Start the server"), "a running server must not show the offline hint; saw: \(text)")
        await Task.yield()
    }

    @Test("Light mode gallery and AI agent demo keyframes render")
    func lightModeAndAgentDemoRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-light-demo-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root))
        let proxies = [
            ProxyView(
                id: "proxy-berlin-01",
                name: "Berlin Residential",
                kind: .socks5,
                host: "de-ber.residential.example",
                port: 1080,
                socksRemoteDns: true,
                expectedCountry: "DE",
                expectedIp: "185.220.101.42",
                hasCredentials: true
            ),
            ProxyView(
                id: "proxy-tokyo-01",
                name: "Tokyo Fiber",
                kind: .http,
                host: "jp-tyo.edge.example",
                port: 8080,
                socksRemoteDns: false,
                expectedCountry: "JP",
                expectedIp: "203.0.113.88",
                hasCredentials: true
            ),
        ]
        let identities = [
            GeoIdentity(
                id: "ident-berlin-01",
                timezone: "Europe/Berlin",
                timezoneOffsetMinutes: 60,
                language: "de-DE",
                languages: ["de-DE", "de", "en-US"],
                latitude: 52.5200,
                longitude: 13.4050,
                accuracyMetres: 45,
                claimedOs: .windows
            ),
            GeoIdentity(
                id: "ident-tokyo-01",
                timezone: "Asia/Tokyo",
                timezoneOffsetMinutes: 540,
                language: "ja-JP",
                languages: ["ja-JP", "ja", "en-US"],
                latitude: 35.6762,
                longitude: 139.6503,
                accuracyMetres: 30,
                claimedOs: .macos
            ),
            GeoIdentity(
                id: "ident-nyc-01",
                timezone: "America/New_York",
                timezoneOffsetMinutes: -300,
                language: "en-US",
                languages: ["en-US", "en"],
                latitude: 40.7128,
                longitude: -74.0060,
                accuracyMetres: 25,
                claimedOs: .windows
            ),
        ]
        let berlinSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
            timezone: "Europe/Berlin",
            homepage: "https://amiunique.org/fingerprint",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x8F4C_2A91_77B3_01D4,
            screenWidth: 1920,
            screenHeight: 1080,
            extraArgs: [],
            extensions: []
        )
        let profiles = [
            Profile(
                id: "prof-berlin-01",
                name: "Berlin Research · Win11",
                identityId: "ident-berlin-01",
                proxyId: "proxy-berlin-01",
                proxyRequired: true,
                color: "#6370F4",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: berlinSettings,
                observedEgressIp: "185.220.101.42",
                createdAt: "2026-11-23T02:10:00Z",
                updatedAt: "2026-11-23T04:15:00Z"
            ),
            Profile(
                id: "prof-tokyo-01",
                name: "Tokyo Storefront · macOS",
                identityId: "ident-tokyo-01",
                proxyId: "proxy-tokyo-01",
                proxyRequired: true,
                color: "#22C55E",
                geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: 1200, minHeight: 760),
                settings: BrowserSettings(
                    headless: false,
                    userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
                    acceptLanguages: "ja-JP,ja;q=0.9,en-US;q=0.8",
                    timezone: "Asia/Tokyo",
                    homepage: nil,
                    autoAdjustFromProxyGeo: true,
                    hideAutomation: true,
                    hardwareConcurrency: 10,
                    deviceMemory: 16,
                    webglVendor: "Apple Inc.",
                    webglRenderer: "Apple M3",
                    canvasNoise: true,
                    audioNoise: true,
                    clientRectsNoise: true,
                    mediaDevicesSpoof: true,
                    noiseSeed: 0x1A2B_3C4D_5E6F_7788,
                    screenWidth: 1512,
                    screenHeight: 982,
                    extraArgs: [],
                    extensions: []
                ),
                observedEgressIp: "203.0.113.88",
                createdAt: "2026-11-22T11:00:00Z",
                updatedAt: "2026-11-23T01:30:00Z"
            ),
            Profile(
                id: "prof-nyc-01",
                name: "NYC QA · Win11",
                identityId: "ident-nyc-01",
                proxyId: nil,
                proxyRequired: false,
                color: "#F59E0B",
                geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1200, minHeight: 760),
                settings: .default,
                observedEgressIp: nil,
                createdAt: "2026-11-21T09:15:00Z",
                updatedAt: "2026-11-22T18:40:00Z"
            ),
        ]
        let agentConfig = AgentConfigView(
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            hasApiKey: true,
            endpoints: [
                LocalEndpointView(id: "ep-local", name: "Local Ollama Vision", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-vl:32b", hasApiKey: true),
                LocalEndpointView(id: "ep-openrouter", name: "OpenRouter Sonnet", baseUrl: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", hasApiKey: true),
            ],
            activeEndpointId: "ep-local"
        )

        model.seedPreviewState(
            profiles: profiles,
            proxies: proxies,
            identities: identities,
            running: ["prof-berlin-01": 9222],
            agentConfig: agentConfig,
            agentTasks: [],
            fingerprints: [:],
            simulateRunningServer: true
        )

        // 1. Light mode gallery screenshots
        let previousLightPref = UserDefaults.standard.object(forKey: HollowPrefs.lightColorScheme)
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        defer {
            if let previousLightPref {
                UserDefaults.standard.set(previousLightPref, forKey: HollowPrefs.lightColorScheme)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.lightColorScheme)
            }
        }
        let lightShots: [(String, AnyView, CGFloat, CGFloat)] = [
            ("screen-workspace-light.png", AnyView(WorkspaceOverview(model: model, onNavigate: { _ in })), 1080, 740),
            ("screen-create-profile-light.png", AnyView(CreateProfileSheet(model: model, onDismiss: {})), 620, 680),
            ("screen-identities-light.png", AnyView(IdentitiesView(model: model, initialIdentity: identities.first)), 1080, 740),
        ]
        for (name, view, w, h) in lightShots {
            let image = try capture(
                view.background(Palette.void).environment(\.colorScheme, .light),
                width: w,
                height: h,
                appearance: .aqua
            )
            #expect(try sampledColorCount(image) > 40, "\(name) should draw light UI")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)

        // 2. Progressive AI Agent keyframes for demo video (dark mode)
        let promptText = "Open https://ipinfo.io/json and verify the Berlin SOCKS5h egress IP, timezone, and WebGL renderer."
        let step1 = AgentStep(
            index: 1,
            action: AgentAction(action: "navigate", reference: nil, value: nil, url: "https://ipinfo.io/json", expression: nil, result: nil, reason: nil, thought: "Check active proxy exit and geo metadata."),
            outcome: "Loaded https://ipinfo.io/json (HTTP 200)"
        )
        let step2 = AgentStep(
            index: 2,
            action: AgentAction(action: "extract", reference: nil, value: nil, url: nil, expression: "document.body.innerText", result: nil, reason: nil, thought: "Read JSON egress response from page."),
            outcome: "IP 185.220.101.42 · Berlin, DE · Europe/Berlin"
        )
        let step3 = AgentStep(
            index: 3,
            action: AgentAction(action: "done", reference: nil, value: nil, url: nil, expression: nil, result: "Verified DE egress (185.220.101.42) matching Europe/Berlin and ANGLE RTX 3060 profile.", reason: nil, thought: "All profile checks agree."),
            outcome: "Completed with 0 discrepancies"
        )

        let taskFrames: [(String, [AgentTaskView])] = [
            ("agent-demo-01-idle.png", []),
            ("agent-demo-02-step1.png", [
                AgentTaskView(id: "task-9f31c2e4", profileId: "prof-berlin-01", state: "running", task: promptText, steps: [step1], result: nil, error: nil, humanGate: nil, proofResults: [], createdAt: "2026-11-23T04:12:00Z", updatedAt: "2026-11-23T04:12:04Z")
            ]),
            ("agent-demo-03-step2.png", [
                AgentTaskView(id: "task-9f31c2e4", profileId: "prof-berlin-01", state: "running", task: promptText, steps: [step1, step2], result: nil, error: nil, humanGate: nil, proofResults: [], createdAt: "2026-11-23T04:12:00Z", updatedAt: "2026-11-23T04:12:09Z")
            ]),
            ("agent-demo-04-done.png", [
                AgentTaskView(id: "task-9f31c2e4", profileId: "prof-berlin-01", state: "done", task: promptText, steps: [step1, step2, step3], result: "Verified DE egress (185.220.101.42) matching Europe/Berlin, de-DE locale, and ANGLE RTX 3060 WebGL profile.", error: nil, humanGate: nil, proofResults: [ProofResultModel(passed: true, detail: "URL matched https://ipinfo.io/json")], createdAt: "2026-11-23T04:12:00Z", updatedAt: "2026-11-23T04:12:14Z")
            ]),
        ]

        for (name, tasks) in taskFrames {
            model.seedPreviewState(
                profiles: profiles,
                proxies: proxies,
                identities: identities,
                running: ["prof-berlin-01": 9222],
                agentConfig: agentConfig,
                agentTasks: tasks,
                fingerprints: [:]
            )
            let image = try capture(
                ProfileDetailView(model: model, profileId: "prof-berlin-01", initialTab: .agent)
                    .background(Palette.void)
                    .environment(\.colorScheme, .dark),
                width: 1080,
                height: 760,
                appearance: .darkAqua
            )
            #expect(try sampledColorCount(image) > 40, "\(name) should draw agent frame")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
    }

    @Test("Folders and tags show in the sidebar and All profiles")
    func foldersAndTagsRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-folders-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root))
        func demo(_ id: String, _ name: String, _ color: String, folder: String?, tags: [String]) -> Profile {
            Profile(id: id, name: name, color: color,
                    geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
                    settings: .default, createdAt: "2026-11-30T00:00:00Z", updatedAt: "2026-12-01T00:00:00Z",
                    tags: tags, folder: folder)
        }
        model.seedPreviewState(profiles: [
            demo("p-1", "Berlin Research", "#6370F4", folder: "Client A", tags: ["research", "de"]),
            demo("p-2", "Berlin Checkout", "#22C55E", folder: "Client A", tags: ["checkout"]),
            demo("p-3", "Tokyo Storefront", "#F59E0B", folder: "Client B", tags: ["research"]),
            demo("p-4", "Scratch", "#94A3B8", folder: nil, tags: []),
        ])
        let sidebar = try capture(
            Sidebar(model: model, nav: .constant(.allProfiles)).background(Palette.void).environment(\.colorScheme, .dark),
            width: 280, height: 720
        )
        let sidebarText = try recognizedText(sidebar)
        #expect(sidebarText.contains("Client A") && sidebarText.contains("Client B") && sidebarText.contains("Unfiled"),
                "folder headers should show; saw: \(sidebarText)")
        try saveIfRequested(sidebar, name: "sidebar-folders.png")

        let table = try capture(
            AllProfilesView(model: model, onOpen: { _ in }).background(Palette.void).environment(\.colorScheme, .dark),
            width: 1180, height: 520
        )
        let tableText = try recognizedText(table)
        #expect(tableText.contains("Folder") && tableText.contains("Tags"), "folder and tag columns should show; saw: \(tableText)")
        try saveIfRequested(table, name: "all-profiles-folders.png")

        let jump = try capture(
            QuickJumpView(model: model, onPick: { _ in }).background(Palette.void).environment(\.colorScheme, .dark),
            width: 560, height: 420
        )
        #expect(try recognizedText(jump).contains("Berlin Research"), "Quick Jump should list profiles")
        try saveIfRequested(jump, name: "quick-jump.png")
        await Task.yield()
    }

    private func capture<Content: View>(
        _ content: Content,
        width: CGFloat,
        height: CGFloat,
        appearance: NSAppearance.Name = .darkAqua
    ) throws -> NSImage {
        _ = NSApplication.shared
        let rect = NSRect(x: 0, y: 0, width: width, height: height)
        let host = NSHostingView(rootView: content.frame(width: width, height: height))
        host.frame = rect
        let window = NSWindow(contentRect: rect, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: appearance)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
        window.contentView = host
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.close() }
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()
        let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let image = NSImage(size: rect.size)
        image.addRepresentation(bitmap)
        return image
    }

    private func sampledColorCount(_ image: NSImage) throws -> Int {
        let tiff = try #require(image.tiffRepresentation)
        let bitmap = try #require(NSBitmapImageRep(data: tiff))
        var colors = Set<UInt32>()
        for y in stride(from: 0, to: bitmap.pixelsHigh, by: 10) {
            for x in stride(from: 0, to: bitmap.pixelsWide, by: 10) {
                guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                let r = UInt32(max(0, min(255, Int(color.redComponent * 255))))
                let g = UInt32(max(0, min(255, Int(color.greenComponent * 255))))
                let b = UInt32(max(0, min(255, Int(color.blueComponent * 255))))
                colors.insert((r << 16) | (g << 8) | b)
            }
        }
        return colors.count
    }

    /// Text drawn in `image` (optionally only its top part), read back with
    /// Vision so a test can check what a person would actually see.
    private func recognizedText(_ image: NSImage, topFraction: CGFloat = 1) throws -> String {
        var rect = CGRect(origin: .zero, size: image.size)
        let cg = try #require(image.cgImage(forProposedRect: &rect, context: nil, hints: nil))
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = false
        // Vision's region of interest is normalised with the origin at the bottom left.
        request.regionOfInterest = CGRect(x: 0, y: 1 - topFraction, width: 1, height: topFraction)
        try VNImageRequestHandler(cgImage: cg, options: [:]).perform([request])
        return (request.results ?? [])
            .compactMap { $0.topCandidates(1).first?.string }
            .joined(separator: " | ")
    }

    private func saveIfRequested(_ image: NSImage, name: String) throws {
        guard let directory = ProcessInfo.processInfo.environment["HOLLOW_UI_SNAPSHOT_DIR"] else { return }
        let url = URL(filePath: directory).appending(path: name)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let tiff = try #require(image.tiffRepresentation)
        let bitmap = try #require(NSBitmapImageRep(data: tiff))
        let png = try #require(bitmap.representation(using: .png, properties: [:]))
        try png.write(to: url, options: .atomic)
    }
}
