import AppKit
import Foundation
import SwiftUI
import Testing

@testable import HollowApp

@Suite("Workspace interface", .serialized)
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
            ("cloud-vault", AnyView(CloudVaultView(model: model))),
            ("preferences", AnyView(PreferencesView(model: model))),
            ("appearance", AnyView(AppearanceView(model: model))),
            ("help", AnyView(HelpView())),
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
            ("screen-agents-hub.png", AnyView(AgentsView(model: model, initialStudioTab: .providers)), 1080, 760),
            ("screen-agents-tasks.png", AnyView(AgentsView(model: model, initialStudioTab: .tasks)), 1080, 760),
            ("screen-agents-playbooks.png", AnyView(AgentsView(model: model, initialStudioTab: .playbooks)), 1080, 760),
            ("screen-agents-vault.png", AnyView(AgentsView(model: model, initialStudioTab: .vault)), 1080, 760),
            ("screen-agents-fleet.png", AnyView(AgentsView(model: model, initialStudioTab: .fleet)), 1080, 760),
        ]
        for (name, view, w, h) in shots {
            let image = try capture(view.background(Palette.void).environment(\.colorScheme, .dark), width: w, height: h)
            #expect(try sampledColorCount(image) > 40, "\(name) should draw real UI")
            try saveIfRequested(image, name: name)
            await Task.yield()
        }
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
            let demoMirror = AgentMirrorFrameModel(
                profileId: "prof-berlin-01",
                browserRunning: true,
                url: "https://ipinfo.io/json",
                title: "ipinfo.io/json",
                viewportWidth: 1280,
                viewportHeight: 800,
                frameDataUrl: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
                activeTaskId: tasks.first?.id,
                taskState: tasks.first?.state,
                stepIndex: tasks.first?.steps.count,
                maxSteps: 24,
                activeActionLabel: tasks.first?.steps.last?.action.action ?? "observe",
                activeThought: tasks.first?.steps.last?.action.thought,
                focusReticle: tasks.first?.isLive == true ? AgentFocusReticleModel(
                    x: 340,
                    y: 220,
                    width: 240,
                    height: 54,
                    cursorX: 460,
                    cursorY: 247,
                    actionVerb: "extract",
                    refId: "e2",
                    label: "JSON payload",
                    updatedAtMs: 1_764_400_000
                ) : nil,
                recalledMemories: ["FAST PATH: Read ipinfo JSON body directly (2 steps)"],
                memoryAccountId: "berlin-ops",
                capturedAtMs: 1_764_400_050
            )
            let demoBank = AgentMemoryBankModel(
                env: AgentMemoryEnvModel(
                    accountId: "berlin-ops",
                    provider: .encryptedCloudFolder,
                    endpointUrl: "https://memory.hollowbrowser.com",
                    effectiveFolderPath: "/tmp/berlin-ops",
                    envOverrideActive: false,
                    autoRecall: true,
                    autoLearn: true,
                    autoCloudSync: true,
                    encryptionArmed: true,
                    hasApiToken: false,
                    lastSyncedAt: "2026-11-29T04:10:00Z",
                    lastRevision: 5,
                    lastEncryptedBytes: 2048,
                    lastError: nil,
                    envVarsTemplate: "HOLLOW_MEMORY_ACCOUNT_ID=berlin-ops"
                ),
                stats: AgentMemoryStatsModel(
                    accountId: "berlin-ops",
                    totalMemories: 6,
                    distinctOrigins: 3,
                    fastPathsCount: 4,
                    pitfallsCount: 1,
                    totalRecalls: 19,
                    totalSuccesses: 18,
                    avgConfidence: 0.94,
                    avgStepsLearned: 2.5,
                    estimatedSpeedupPct: 54.0
                ),
                memories: []
            )
            model.seedPreviewState(
                profiles: profiles,
                proxies: proxies,
                identities: identities,
                running: ["prof-berlin-01": 9222],
                agentConfig: agentConfig,
                agentTasks: tasks,
                fingerprints: [:],
                agentMirrorFrames: ["prof-berlin-01": demoMirror],
                agentMemoryBank: demoBank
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

        // 3. Render QuickConnectModelSheet & TaskReplaySheet (#14 & #15)
        let onboardingImage = try capture(
            QuickConnectModelSheet(model: model, onDismiss: {})
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 680,
            height: 560,
            appearance: .darkAqua
        )
        #expect(try sampledColorCount(onboardingImage) > 30, "QuickConnectModelSheet should render")

        let replayTask = AgentTaskView(
            id: "task-replay-01",
            profileId: "prof-berlin-01",
            state: "done",
            task: promptText,
            steps: [step1, step2, step3],
            result: "Verified DE egress",
            error: nil,
            humanGate: nil,
            proofResults: [],
            usage: TaskUsageViewModel(promptTokens: 640, completionTokens: 95, totalTokens: 735, estimatedCostUsd: 0.0),
            createdAt: "2026-11-29T04:12:00Z",
            updatedAt: "2026-11-29T04:12:14Z"
        )
        let replayImage = try capture(
            TaskReplaySheet(task: replayTask, profileName: "Berlin Retail · DE", onDismiss: {})
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 760,
            height: 600,
            appearance: .darkAqua
        )
        #expect(try sampledColorCount(replayImage) > 30, "TaskReplaySheet should render")
    }

    @Test("Dynamic Build 5 real-UI proof stills render")
    func captureDynamicBuildProofFrames() async throws {
        let fm = FileManager.default
        let root = URL(filePath: "/tmp/HollowWorkspace-\(ProcessInfo.processInfo.processIdentifier)")
        try? fm.removeItem(at: root)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        // Seed pinned vendored engine (`146.0.7680.31`) so AppearanceView's ThemedEngineInstaller lights green.
        let engineDir = root.appending(path: "engines/146.0.7680.31")
        try fm.createDirectory(at: engineDir, withIntermediateDirectories: true)
        try "146.0.7680.31\n".write(
            to: root.appending(path: "engines/current"),
            atomically: true,
            encoding: .utf8
        )

        let model = AppModel(server: ServerController(dataRoot: root))
        let profileId = "2aa4aa7e-8d35-47ce-a325-0083158f2266"
        let proxyId = "proxy-fra-01"
        let identityId = "ident-de-01"

        let proxy = ProxyView(
            id: proxyId,
            name: "Frankfurt Residential · SOCKS5h",
            kind: .socks5,
            host: "de-fra.edge-relay.net",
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
            latitude: 50.1109,
            longitude: 8.6821,
            accuracyMetres: 35,
            claimedOs: .macos
        )
        let settings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
            timezone: "Europe/Berlin",
            homepage: "about:blank",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x6A09_E667_F3BC_C908,
            screenWidth: 1512,
            screenHeight: 982,
            extraArgs: [],
            extensions: []
        )
        let profile = Profile(
            id: profileId,
            name: "Frankfurt Studio · M3",
            identityId: identityId,
            proxyId: proxyId,
            proxyRequired: true,
            color: "#5B79F2",
            geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: 1280, minHeight: 800),
            settings: settings,
            observedEgressIp: "185.220.101.42",
            createdAt: "2026-11-27T21:16:38Z",
            updatedAt: "2026-11-28T06:15:00Z"
        )

        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let beforeCoherenceJSON = """
        {
          "score": 11.0,
          "band": "veto",
          "pillars": {
            "ip_network": 84.0,
            "transport_wire": 78.0,
            "browser_hardware": 31.0,
            "storage_maturity": 24.0,
            "additive_baseline": 58.2
          },
          "gate_product": 0.19,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "Pre-flight static evaluation blocked 3 cross-layer mismatches before browser spawn.",
          "auto_fixable_count": 3,
          "short_report": "VETO (11.0/100): Claimed Windows RTX 3060 GPU conflicts with macOS UA; America/New_York timezone disagrees with DE exit IP 185.220.101.42; 3 stale cross-IP WAF cookies (cf_clearance, _abck, datadome) detected in jar.",
          "gates": [
            {
              "id": "G3",
              "name": "Geo, Timezone & Locale Parity",
              "multiplier": 0.45,
              "status": "veto",
              "remediation_code": "align_geo_locale",
              "summary": "America/New_York (en-US) contradicts Frankfurt DE proxy exit 185.220.101.42.",
              "remedy": "Align timezone to Europe/Berlin and Accept-Language to de-DE,de;q=0.9."
            },
            {
              "id": "G4",
              "name": "OS, UA & WebGL Hardware Blueprint",
              "multiplier": 0.50,
              "status": "veto",
              "remediation_code": "align_os_blueprint",
              "summary": "Direct3D11 NVIDIA renderer cannot exist on Macintosh Intel/ARM User-Agent.",
              "remedy": "Apply ANGLE Metal Apple M3 Pro hardware blueprint."
            },
            {
              "id": "G5",
              "name": "Offline Cookie & WAF Token Hygiene",
              "multiplier": 0.84,
              "status": "caution",
              "remediation_code": "purge_stale_waf",
              "summary": "3 WAF clearance tokens bound to prior US egress IP will trigger immediate re-challenge.",
              "remedy": "Selectively purge cf_clearance, _abck, and datadome while keeping session logins."
            }
          ],
          "storage": {
            "cookies_db_found": true,
            "total_cookies": 48,
            "distinct_hosts": 9,
            "cookie_age_span_hours": 164.5,
            "updated_cookie_count": 31,
            "partitioned_cookie_count": 6,
            "v20_abe_cookie_count": 0,
            "cookie_robot_burst_detected": false,
            "local_storage_present": true,
            "indexed_db_present": true,
            "storage_decoupled": false,
            "waf_tokens": [
              {"name": "cf_clearance", "host_key": ".cloudflare.com", "vendor": "Cloudflare", "stale_cross_ip": true},
              {"name": "_abck", "host_key": ".checkout.example.de", "vendor": "Akamai Bot Manager", "stale_cross_ip": true},
              {"name": "datadome", "host_key": ".storefront.example.de", "vendor": "DataDome", "stale_cross_ip": true}
            ],
            "is_day_zero_cold": false
          },
          "workspace_collision": {
            "shared_endpoint": null,
            "colliding_profiles": [],
            "is_cgnat": false
          },
          "audit_findings": [
            {
              "id": "f1",
              "category": "geo",
              "severity": "fatal",
              "title": "Timezone & locale mismatch against DE exit",
              "detail": "America/New_York vs Europe/Berlin (185.220.101.42)",
              "auto_fixable": true,
              "fix_action": "Set Europe/Berlin + de-DE"
            },
            {
              "id": "f2",
              "category": "hardware",
              "severity": "fatal",
              "title": "D3D11 WebGL renderer on macOS User-Agent",
              "detail": "Switched to ANGLE Metal Apple M3 Pro",
              "auto_fixable": true,
              "fix_action": "Apply macOS Apple Silicon GPU blueprint"
            },
            {
              "id": "f3",
              "category": "storage",
              "severity": "warning",
              "title": "3 cross-IP WAF clearance cookies staged",
              "detail": "cf_clearance, _abck, datadome minted under prior IP",
              "auto_fixable": true,
              "fix_action": "Purge stale WAF tokens"
            }
          ]
        }
        """
        let beforeReport = try decoder.decode(CoherenceReport.self, from: Data(beforeCoherenceJSON.utf8))

        let afterCoherenceJSON = """
        {
          "score": 76.6,
          "band": "ready",
          "pillars": {
            "ip_network": 86.0,
            "transport_wire": 82.0,
            "browser_hardware": 88.5,
            "storage_maturity": 74.2,
            "additive_baseline": 83.3
          },
          "gate_product": 0.92,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All 10 coherence gates passing across network route, TLS/ wire posture, macOS Metal blueprint, and storage jar.",
          "auto_fixable_count": 0,
          "short_report": "READY (76.6/100): 10/10 gates clear · DE SOCKS5h exit 185.220.101.42 aligned with Europe/Berlin (de-DE), ANGLE Metal Apple M3 Pro, and clean 45-cookie jar.",
          "gates": [
            {
              "id": "G1",
              "name": "Proxy Egress & DNS Leak Lock",
              "multiplier": 1.0,
              "status": "pass",
              "remediation_code": "ok",
              "summary": "SOCKS5h remote DNS verified at 185.220.101.42 (DE).",
              "remedy": null
            },
            {
              "id": "G3",
              "name": "Geo, Timezone & Locale Parity",
              "multiplier": 1.0,
              "status": "pass",
              "remediation_code": "ok",
              "summary": "Europe/Berlin (+01:00) and de-DE match Frankfurt exit.",
              "remedy": null
            },
            {
              "id": "G4",
              "name": "OS, UA & WebGL Hardware Blueprint",
              "multiplier": 1.0,
              "status": "pass",
              "remediation_code": "ok",
              "summary": "macOS Chrome 146 UA matches ANGLE Metal Apple M3 Pro (10 cores, 8 GB).",
              "remedy": null
            }
          ],
          "storage": {
            "cookies_db_found": true,
            "total_cookies": 45,
            "distinct_hosts": 9,
            "cookie_age_span_hours": 164.5,
            "updated_cookie_count": 31,
            "partitioned_cookie_count": 6,
            "v20_abe_cookie_count": 0,
            "cookie_robot_burst_detected": false,
            "local_storage_present": true,
            "indexed_db_present": true,
            "storage_decoupled": false,
            "waf_tokens": [],
            "is_day_zero_cold": false
          },
          "workspace_collision": {
            "shared_endpoint": null,
            "colliding_profiles": [],
            "is_cgnat": false
          },
          "audit_findings": []
        }
        """
        let afterReport = try decoder.decode(CoherenceReport.self, from: Data(afterCoherenceJSON.utf8))
        let fixResult = CoherenceFixResult(
            profile: profile,
            appliedFixes: [
                "Aligned timezone to Europe/Berlin and Accept-Language to de-DE,de;q=0.9,en-US;q=0.8",
                "Applied macOS Apple M3 Pro ANGLE Metal WebGL & Sec-CH-UA blueprint",
                "Purged 3 stale cross-IP WAF cookies (cf_clearance, _abck, datadome); preserved 45 session cookies"
            ],
            purgedWafTokens: 3,
            beforeScore: 11.0,
            afterScore: 76.6,
            report: afterReport
        )

        // Frame 01: Engine Resolution (AppearanceView pinned engine card + live engine resolution log)
        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            simulateRunningServer: true
        )
        let engineLogLines = [
            "— starting hollow-api on 127.0.0.1:50164 —",
            "2026-11-28T06:14:02.114Z  INFO hollow_api: master key resolved source=macOS Keychain",
            "2026-11-28T06:14:02.189Z  INFO hollow_profile::engine: pinned vendored engine read from <data_root>/engines/current version=146.0.7680.31",
            "2026-11-28T06:14:02.192Z  INFO hollow_profile::engine: resolved Engine::Vendored(\"hollow-engine 146.0.7680.31\") binary=Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
            "2026-11-28T06:14:02.195Z  INFO hollow_api::launch: flags prepared: --user-data-dir --host-resolver-rules --force-webrtc-ip-handling-policy=disable_non_proxied_udp --disable-quic --load-extension",
            "— server ready on port 50164 · engine ready —"
        ]
        let frame01View = VStack(alignment: .leading, spacing: 0) {
            AppearanceView(model: model, initialPinnedEngine: "146.0.7680.31")
                .frame(height: 686, alignment: .top)
                .clipped()
            Rectangle().fill(Palette.stroke).frame(height: 1)
            LogView(model: model, initialLines: engineLogLines)
                .frame(height: 493)
        }
        .background(Palette.void)
        .environment(\.colorScheme, .dark)
        let img01 = try capture(frame01View, width: 960, height: 1180)
        #expect(try sampledColorCount(img01) > 40)
        try saveIfRequested(img01, name: "raw-frame-01-engine-resolution.png")
        await Task.yield()
        guard ProcessInfo.processInfo.environment["HOLLOW_UI_SNAPSHOT_DIR"] != nil else { return }

        // Frame 02: Dynamic Branding / BrandStamp Verification
        let brandLogLines = [
            "— profile launch requested: Frankfurt Studio · M3 (2aa4aa7e) —",
            "2026-11-28T06:15:10.041Z  INFO hollow_proxy::probe: Stage 1 TCP + Stage 2 SOCKS5h + Stage 3 TLS echo READY ip=185.220.101.42 country=DE rtt=38ms",
            "2026-11-28T06:15:10.112Z  INFO hollow_profile::branding: BrandStamp check source=Google Chrome for Testing.app profile=\"Frankfurt Studio · M3\" icon=AppIcon.icns",
            "2026-11-28T06:15:10.118Z  INFO hollow_profile::branding: BrandStamp verified -> bundle=/Users/adminuser/Library/Application Support/Hollow/branded/2aa4aa7e/Frankfurt Studio · M3.app stamp=.hollow-brand.json",
            "2026-11-28T06:15:10.119Z  INFO hollow_api::launch: browser branded for this profile profile=Frankfurt Studio · M3 bundle=.../Frankfurt Studio · M3.app reused=true iconed=true",
            "2026-11-28T06:15:10.402Z  INFO hollow_gateway::overrides: Target.setAutoAttach(waitForDebuggerOnStart=true) armed across browser + workers + iframes",
            "2026-11-28T06:15:10.455Z  INFO hollow_api::launch: READY · CDP port=9222 · themed=true · egress=185.220.101.42"
        ]
        let frame02View = VStack(alignment: .leading, spacing: 0) {
            ProfileDetailView(model: model, profileId: profileId, initialTab: .overview)
                .frame(height: 620)
            Rectangle().fill(Palette.stroke).frame(height: 1)
            LogView(model: model, initialLines: brandLogLines)
                .frame(height: 559)
        }
        .background(Palette.void)
        .environment(\.colorScheme, .dark)
        let img02 = try capture(frame02View, width: 960, height: 1180)
        #expect(try sampledColorCount(img02) > 40)
        try saveIfRequested(img02, name: "raw-frame-02-branding-stamp.png")
        await Task.yield()

        // Frame 03: Trust Matrix BEFORE (11.0 VETO)
        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            running: [:],
            coherenceReports: [profileId: beforeReport],
            simulateRunningServer: true
        )
        let img03 = try capture(
            ProfileDetailView(model: model, profileId: profileId, initialTab: .fingerprint)
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 960,
            height: 1180
        )
        #expect(try sampledColorCount(img03) > 40)
        try saveIfRequested(img03, name: "raw-frame-03-trust-matrix-before.png")
        await Task.yield()

        // Frame 04: Trust Matrix AFTER One-Click Repair (76.6 READY)
        let fpClean = FingerprintReport(
            findings: [],
            worstSeverity: nil,
            fatalCount: 0,
            warningCount: 0,
            infoCount: 0,
            verified: true,
            snapshot: FingerprintSnapshot(
                userAgent: settings.userAgent,
                platform: "MacIntel",
                webglVendor: settings.webglVendor,
                webglRenderer: settings.webglRenderer,
                hardwareConcurrency: 10,
                deviceMemory: 8,
                screenWidth: 1512,
                screenHeight: 982,
                screenAvailWidth: 1512,
                availWidth: 1512,
                availHeight: 944,
                languages: ["de-DE", "de", "en-US"],
                plugins: ["PDF Viewer", "Chrome PDF Viewer", "Chromium PDF Viewer", "WebKit built-in PDF"],
                pluginsLength: 4
            )
        )
        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            running: [profileId: 9222],
            fingerprints: [profileId: fpClean],
            coherenceReports: [profileId: afterReport],
            lastCoherenceFixes: [profileId: fixResult],
            simulateRunningServer: true
        )
        let img04 = try capture(
            ProfileDetailView(model: model, profileId: profileId, initialTab: .fingerprint)
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 960,
            height: 1180
        )
        #expect(try sampledColorCount(img04) > 40)
        try saveIfRequested(img04, name: "raw-frame-04-trust-matrix-after.png")
        await Task.yield()

        // Frame 05: Passive WAF Header / Cookie-Flip Observation Panel
        let observedCookies: [CookieItem] = [
            CookieItem(
                name: "cf_clearance",
                value: "0f9a83bc71d2e441990ab2c81f3a90e2-1764300910-1.2.1.1",
                domain: "storefront.example.de",
                path: "/",
                expirationDate: 1_795_836_910,
                session: false,
                hostOnly: false,
                httpOnly: true,
                secure: true,
                sameSite: .noRestriction
            ),
            CookieItem(
                name: "__Host-session",
                value: "hlw_live_de_98a7bc6512ef44d19c02",
                domain: "storefront.example.de",
                path: "/",
                expirationDate: 1_795_836_910,
                session: false,
                hostOnly: true,
                httpOnly: true,
                secure: true,
                sameSite: .lax
            ),
            CookieItem(
                name: "_abck",
                value: "88F1C2A90D4E7B11~0~YAAQr9A1X9m2~1~0~185.220.101.42",
                domain: "checkout.example.de",
                path: "/",
                expirationDate: 1_795_836_910,
                session: false,
                hostOnly: false,
                httpOnly: false,
                secure: true,
                sameSite: .noRestriction
            ),
            CookieItem(
                name: "datadome",
                value: "4a7c9e21b08d4f11a9203c8e71b2d5f0912a3c",
                domain: "api.example.de",
                path: "/",
                expirationDate: 1_795_836_910,
                session: false,
                hostOnly: false,
                httpOnly: false,
                secure: true,
                sameSite: .lax
            )
        ]
        let inspectionJSON = """
        {
          "format": "Chromium Live Jar + Passive Set-Cookie Observer",
          "grade": "A",
          "score": 94.0,
          "total_cookies": 45,
          "valid_cookies": 45,
          "skipped_count": 0,
          "expired_count": 0,
          "session_cookie_count": 6,
          "persistent_cookie_count": 39,
          "distinct_domains": 9,
          "top_domains": ["storefront.example.de", "checkout.example.de", "api.example.de"],
          "waf_tokens": [
            {"name": "cf_clearance", "domain": ".storefront.example.de", "vendor": "Cloudflare Turnstile (Set-Cookie 200 OK · DE)"},
            {"name": "_abck", "domain": ".checkout.example.de", "vendor": "Akamai Sensor Flip (~0~ -> ~0~ Verified)"},
            {"name": "datadome", "domain": ".api.example.de", "vendor": "DataDome Header Pass (x-datadome-cid)"}
          ],
          "uniform_ttl_burst_suspect": false,
          "warnings": [],
          "sanitized_netscape": null,
          "skipped": []
        }
        """
        let inspection = try decoder.decode(CookieJarInspection.self, from: Data(inspectionJSON.utf8))
        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            running: [profileId: 9222],
            cookies: [profileId: observedCookies],
            cookieInspections: [profileId: inspection],
            simulateRunningServer: true
        )
        let img05 = try capture(
            ProfileDetailView(model: model, profileId: profileId, initialTab: .cookies)
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 960,
            height: 1180
        )
        #expect(try sampledColorCount(img05) > 40)
        try saveIfRequested(img05, name: "raw-frame-05-observation-headers.png")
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
