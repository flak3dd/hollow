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
            ("first-run-tour", AnyView(FirstRunTourView(onDismiss: {}))),
            ("license-login", AnyView(LicenseLoginView(model: model))),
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
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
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
            lifecycleState: .ready,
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
                LocalEndpointView(
                    id: "ep-local",
                    name: "Local Ollama Vision",
                    baseUrl: "http://127.0.0.1:11434/v1",
                    model: "qwen2.5-vl:32b",
                    hasApiKey: true,
                    timeoutSecs: 45,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 32_768
                ),
                LocalEndpointView(
                    id: "ep-openrouter",
                    name: "OpenRouter Sonnet",
                    baseUrl: "https://openrouter.ai/api/v1",
                    model: "anthropic/claude-sonnet-4",
                    hasApiKey: true,
                    timeoutSecs: 60,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 204_800,
                    costPer1mInputUsd: 3.0,
                    costPer1mOutputUsd: 15.0
                ),
                LocalEndpointView(
                    id: "ep-openai",
                    name: "OpenAI GPT-4.1",
                    baseUrl: "https://api.openai.com/v1",
                    model: "gpt-4.1",
                    hasApiKey: true,
                    timeoutSecs: 60,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 131_072,
                    costPer1mInputUsd: 2.0,
                    costPer1mOutputUsd: 8.0
                ),
            ],
            activeEndpointId: "ep-local"
        )
        let agentHealth = AgentConfigHealth(
            reachable: true,
            configured: true,
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            statusCode: 200,
            latencyMs: 42,
            error: nil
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

        let autofillPresets: [AutofillPresetViewModel] = [
            AutofillPresetViewModel(
                id: "af-card-visa",
                kind: "card",
                alias: "visa_4821",
                label: "Personal Visa",
                handle: "{{card:visa_4821}}",
                tier: 3,
                profileId: nil,
                countryCode: "DE",
                metadata: AutofillPresetMetadataModel(
                    cardBrand: "Visa",
                    cardLast4: "4821",
                    cardExpMonth: 9,
                    cardExpYear: 2028,
                    maxAmountCents: 25_000,
                    allowedCurrencies: ["EUR", "USD"],
                    allowedMerchants: ["nordic-gear.example"],
                    requireKnownPspIframe: true,
                    maskedSummary: "Visa •••• 4821 · exp 09/28",
                    availableFields: ["card_number", "cardholder_name", "card_exp_month", "card_exp_year", "card_cvv"]
                ),
                createdAt: "2026-12-01T10:00:00Z",
                updatedAt: "2026-12-02T04:10:00Z"
            ),
            AutofillPresetViewModel(
                id: "af-card-amex",
                kind: "card",
                alias: "amex_1009",
                label: "Corporate Amex",
                handle: "{{card:amex_1009}}",
                tier: 3,
                profileId: profileId,
                countryCode: "US",
                metadata: AutofillPresetMetadataModel(
                    cardBrand: "Amex",
                    cardLast4: "1009",
                    cardExpMonth: 11,
                    cardExpYear: 2028,
                    maxAmountCents: 50_000,
                    allowedCurrencies: ["USD"],
                    allowedMerchants: ["billing.cloudstack.example"],
                    requireKnownPspIframe: true,
                    maskedSummary: "Amex •••• 1009 · exp 11/28",
                    availableFields: ["card_number", "cardholder_name", "card_exp_month", "card_exp_year", "card_cvv"]
                ),
                createdAt: "2026-12-01T10:05:00Z",
                updatedAt: "2026-12-02T04:12:00Z"
            ),
            AutofillPresetViewModel(
                id: "af-personal-berlin",
                kind: "personal",
                alias: "berlin_home",
                label: "Berlin Home",
                handle: "{{preset:berlin_home}}",
                tier: 1,
                profileId: profileId,
                countryCode: "DE",
                metadata: AutofillPresetMetadataModel(
                    maskedSummary: "Clara Weber · 10117 Berlin, DE",
                    availableFields: ["full_name", "email", "phone", "address_line1", "postal_code", "city"]
                ),
                createdAt: "2026-12-01T09:30:00Z",
                updatedAt: "2026-12-02T04:00:00Z"
            ),
            AutofillPresetViewModel(
                id: "af-personal-us",
                kind: "personal",
                alias: "us_billing",
                label: "US Billing Contact",
                handle: "{{preset:us_billing}}",
                tier: 1,
                profileId: nil,
                countryCode: "US",
                metadata: AutofillPresetMetadataModel(
                    maskedSummary: "Alex Chen · Austin, TX 78701",
                    availableFields: ["full_name", "email", "phone", "address_line1", "postal_code", "city"]
                ),
                createdAt: "2026-12-01T09:35:00Z",
                updatedAt: "2026-12-02T04:02:00Z"
            ),
        ]
        let pendingApprovals: [PendingFillApprovalViewModel] = [
            PendingFillApprovalViewModel(
                id: "appr-checkout-01",
                nonce: "nonce-84921",
                presetId: "af-card-visa",
                presetAlias: "visa_4821",
                presetKind: "card",
                presetLabel: "Personal Visa",
                presetSummary: "Visa •••• 4821 · exp 09/28",
                tier: 3,
                profileId: profileId,
                taskId: task.id,
                origin: "https://nordic-gear.example",
                formAction: "/checkout",
                frameOrigin: "https://js.stripe.com",
                visibleTotal: "€186.15",
                currency: "EUR",
                domFormHash: "sha256:9a4f...e21c",
                fields: [
                    ProposedFillFieldModel(fieldKey: "card_number", label: "Card number", selector: "input[autocomplete='cc-number']", required: true, maskedPreview: "•••• •••• •••• 4821", selectedByDefault: true),
                    ProposedFillFieldModel(fieldKey: "cardholder_name", label: "Name on card", selector: "input[autocomplete='cc-name']", required: true, maskedPreview: "Clara Weber", selectedByDefault: true),
                    ProposedFillFieldModel(fieldKey: "card_exp", label: "Expiration", selector: "input[autocomplete='cc-exp']", required: true, maskedPreview: "09/28", selectedByDefault: true),
                    ProposedFillFieldModel(fieldKey: "card_cvv", label: "Security code", selector: "input[autocomplete='cc-csc']", required: true, maskedPreview: "•••", selectedByDefault: true),
                ],
                guardrails: [
                    AutofillGuardrailModel(code: "spend_cap_ok", severity: "info", message: "Visible total €186.15 is within the $250.00 spend cap."),
                    AutofillGuardrailModel(code: "psp_frame_ok", severity: "info", message: "Hosted payment frame verified (js.stripe.com) · Post-card click freeze armed."),
                ],
                hardBlocked: false,
                nonSubmitEnforced: true,
                createdAt: "2026-12-02T05:10:00Z",
                expiresAt: "2026-12-02T05:15:00Z"
            ),
        ]
        let autofillReceipts: [AutofillReceiptViewModel] = [
            AutofillReceiptViewModel(
                id: "rcpt-01",
                taskId: task.id,
                profileId: profileId,
                origin: "https://nordic-gear.example",
                presetId: "af-personal-berlin",
                presetAlias: "berlin_home",
                presetKind: "personal",
                presetLabel: "Berlin Home",
                fieldsFilled: ["full_name", "email", "address_line1", "postal_code"],
                approvalSource: "desktop",
                visibleTotal: "€186.15",
                status: "filled_non_submit",
                submittedByHuman: false,
                createdAt: "2026-12-02T05:09:42Z"
            ),
        ]

        model.seedPreviewState(
            profiles: [profile],
            proxies: [proxy],
            identities: [identity],
            running: [profileId: 9222],
            agentConfig: agentConfig,
            agentConfigHealth: agentHealth,
            agentTasks: [task],
            fingerprints: [profileId: fpReport],
            autofillPresets: autofillPresets,
            pendingFillApprovals: pendingApprovals,
            autofillReceipts: autofillReceipts,
            simulateRunningServer: true
        )

        let shots: [(String, AnyView, CGFloat, CGFloat)] = [
            ("screen-profile-browser.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .browser)), 1080, 760),
            ("screen-profile-overview.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .overview)), 1080, 760),
            ("screen-profile-fingerprint.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .fingerprint)), 1080, 760),
            ("screen-profile-agent.png", AnyView(ProfileDetailView(model: model, profileId: profileId, initialTab: .agent)), 1080, 760),
            ("screen-agents-hub.png", AnyView(AgentsView(model: model, initialStudioTab: .setup)), 1180, 828),
            ("screen-autofill-vault.png", AnyView(
                VStack(alignment: .leading, spacing: 16) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Vault · Cards & Autofill")
                            .font(.system(.title, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("Encrypted Saved Cards, Personal Detail Presets, Per-Fill Approvals, and Practice Sandbox.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    AutofillVaultSection(model: model)
                }
                .padding(24)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            ), 1140, 880),
            ("screen-agents-tasks.png", AnyView(AgentsView(model: model, initialStudioTab: .activity)), 1080, 760),
            ("screen-agents-playbooks.png", AnyView(AgentsView(model: model, initialStudioTab: .routines)), 1080, 760),
            ("screen-agents-vault.png", AnyView(VaultLoginsView(model: model)), 1080, 760),
            ("screen-agents-fleet.png", AnyView(AgentsView(
                model: model,
                initialStudioTab: .setup,
                installerHome: root,
                seededClients: [
                    MCPClientSeen(name: "claude-ai", version: "0.14.0", firstSeen: 1_700_000_000, lastSeen: MCPConnectionStatus.nowSeconds() - 20, connected: true),
                    MCPClientSeen(name: "cursor-vscode", version: "1.0.0", firstSeen: 1_700_000_000, lastSeen: MCPConnectionStatus.nowSeconds() - 3_600, connected: false),
                ]
            )), 1080, 760),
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
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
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
                lifecycleState: .ready,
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
                LocalEndpointView(
                    id: "ep-local",
                    name: "Local Ollama Vision",
                    baseUrl: "http://127.0.0.1:11434/v1",
                    model: "qwen2.5-vl:32b",
                    hasApiKey: true,
                    timeoutSecs: 45,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 32_768
                ),
                LocalEndpointView(
                    id: "ep-openrouter",
                    name: "OpenRouter Sonnet",
                    baseUrl: "https://openrouter.ai/api/v1",
                    model: "anthropic/claude-sonnet-4",
                    hasApiKey: true,
                    timeoutSecs: 60,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 204_800,
                    costPer1mInputUsd: 3.0,
                    costPer1mOutputUsd: 15.0
                ),
                LocalEndpointView(
                    id: "ep-openai",
                    name: "OpenAI GPT-4.1",
                    baseUrl: "https://api.openai.com/v1",
                    model: "gpt-4.1",
                    hasApiKey: true,
                    timeoutSecs: 60,
                    structuredOutputs: true,
                    visionEnabled: true,
                    contextWindowTokens: 131_072,
                    costPer1mInputUsd: 2.0,
                    costPer1mOutputUsd: 8.0
                ),
            ],
            activeEndpointId: "ep-local"
        )
        let agentHealth = AgentConfigHealth(
            reachable: true,
            configured: true,
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            statusCode: 200,
            latencyMs: 42,
            error: nil
        )

        model.seedPreviewState(
            profiles: profiles,
            proxies: proxies,
            identities: identities,
            running: ["prof-berlin-01": 9222],
            agentConfig: agentConfig,
            agentConfigHealth: agentHealth,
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

    @Test("Tactical studio populated shell and Command Palette render in dark and light appearances")
    func tacticalShellAndCommandPaletteRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-tactical-shell-\(UUID().uuidString)")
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
        ]
        let profiles = [
            Profile(
                id: "prof-berlin-01",
                name: "Berlin Research · Win11",
                identityId: "ident-berlin-01",
                proxyId: "proxy-berlin-01",
                proxyRequired: true,
                color: "#6370F4",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: BrowserSettings(
                    headless: false,
                    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
                    acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
                    timezone: "Europe/Berlin",
                    homepage: "https://ipinfo.io/json",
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
                ),
                observedEgressIp: "185.220.101.42",
                lifecycleState: .ready,
                createdAt: "2026-11-23T02:10:00Z",
                updatedAt: "2026-11-23T04:15:00Z"
            ),
            Profile(
                id: "prof-tokyo-01",
                name: "Tokyo Storefront · M3",
                identityId: "ident-tokyo-01",
                proxyId: "proxy-tokyo-01",
                proxyRequired: true,
                color: "#22C55E",
                geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: 1200, minHeight: 760),
                settings: BrowserSettings(
                    headless: false,
                    userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
                    acceptLanguages: "ja-JP,ja;q=0.9,en-US;q=0.8",
                    timezone: "Asia/Tokyo",
                    homepage: nil,
                    autoAdjustFromProxyGeo: true,
                    hideAutomation: true,
                    hardwareConcurrency: 10,
                    deviceMemory: 8,
                    webglVendor: "Google Inc. (Apple)",
                    webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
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
        ]

        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let readyJSON = """
        {
          "score": 88.4,
          "band": "ready",
          "pillars": {"ip_network": 90.0, "transport_wire": 88.0, "browser_hardware": 91.0, "storage_maturity": 82.0, "additive_baseline": 88.0},
          "gate_product": 0.96,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All 10 coherence gates passing.",
          "auto_fixable_count": 0,
          "short_report": "READY (88.4/100)",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 24, "distinct_hosts": 5, "cookie_age_span_hours": 96.0, "updated_cookie_count": 12, "partitioned_cookie_count": 2, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """
        let vetoJSON = """
        {
          "score": 14.0,
          "band": "veto",
          "pillars": {"ip_network": 82.0, "transport_wire": 76.0, "browser_hardware": 30.0, "storage_maturity": 28.0, "additive_baseline": 54.0},
          "gate_product": 0.25,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "Cross-layer mismatch detected.",
          "auto_fixable_count": 2,
          "short_report": "VETO (14.0/100)",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 18, "distinct_hosts": 4, "cookie_age_span_hours": 48.0, "updated_cookie_count": 6, "partitioned_cookie_count": 0, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": false, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """
        let readyReport = try decoder.decode(CoherenceReport.self, from: Data(readyJSON.utf8))
        let vetoReport = try decoder.decode(CoherenceReport.self, from: Data(vetoJSON.utf8))

        let liveTask = AgentTaskView(
            id: "task-live-01",
            profileId: "prof-berlin-01",
            state: "running",
            task: "Verify DE SOCKS5h exit IP and WebGL Metal/D3D11 coherence.",
            steps: [],
            result: nil,
            error: nil,
            humanGate: nil,
            proofResults: [],
            createdAt: "2026-11-29T05:00:00Z",
            updatedAt: "2026-11-29T05:00:02Z"
        )

        model.seedPreviewState(
            profiles: profiles,
            proxies: proxies,
            identities: identities,
            running: ["prof-berlin-01": 9222],
            agentTasks: [liveTask],
            coherenceReports: [
                "prof-berlin-01": readyReport,
                "prof-tokyo-01": vetoReport,
            ],
            simulateRunningServer: true
        )

        let previousTour = UserDefaults.standard.object(forKey: HollowPrefs.hasSeenFirstRunTour)
        let previousLight = UserDefaults.standard.object(forKey: HollowPrefs.lightColorScheme)
        UserDefaults.standard.set(true, forKey: HollowPrefs.hasSeenFirstRunTour)
        defer {
            if let previousTour {
                UserDefaults.standard.set(previousTour, forKey: HollowPrefs.hasSeenFirstRunTour)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.hasSeenFirstRunTour)
            }
            if let previousLight {
                UserDefaults.standard.set(previousLight, forKey: HollowPrefs.lightColorScheme)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.lightColorScheme)
            }
        }

        // Dark populated shell + Command Palette
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.presentCommandPalette = false
        let darkShell = try capture(ContentView(model: model), width: 1220, height: 760, appearance: .darkAqua)
        #expect(try sampledColorCount(darkShell) > 40)
        try saveIfRequested(darkShell, name: "screen-shell-populated.png")

        model.presentCommandPalette = true
        let darkPalette = try capture(ContentView(model: model), width: 1220, height: 760, appearance: .darkAqua)
        #expect(try sampledColorCount(darkPalette) > 40)
        try saveIfRequested(darkPalette, name: "screen-command-palette.png")

        // Light populated shell + Command Palette
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        model.presentCommandPalette = false
        let lightShell = try capture(ContentView(model: model), width: 1220, height: 760, appearance: .aqua)
        #expect(try sampledColorCount(lightShell) > 40)
        try saveIfRequested(lightShell, name: "screen-shell-populated-light.png")

        model.presentCommandPalette = true
        let lightPalette = try capture(ContentView(model: model), width: 1220, height: 760, appearance: .aqua)
        #expect(try sampledColorCount(lightPalette) > 40)
        try saveIfRequested(lightPalette, name: "screen-command-palette-light.png")
        model.presentCommandPalette = false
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
            lifecycleState: .ready,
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

    @Test("Precision Instrument Workbench 1440x900 showcase snapshots render")
    func workbenchShowcaseSnapshotsRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-workbench-showcase-\(UUID().uuidString)")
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
                kind: .socks5,
                host: "jp-tyo.edge.example",
                port: 1080,
                socksRemoteDns: true,
                expectedCountry: "JP",
                expectedIp: "203.0.113.88",
                hasCredentials: true
            ),
            ProxyView(
                id: "proxy-london-01",
                name: "London Mobile 5G",
                kind: .http,
                host: "uk-lon.mobile.example",
                port: 8080,
                socksRemoteDns: false,
                expectedCountry: "GB",
                expectedIp: "198.51.100.74",
                hasCredentials: true
            ),
            ProxyView(
                id: "proxy-frankfurt-01",
                name: "Frankfurt Core",
                kind: .socks5,
                host: "de-fra.relay.example",
                port: 1080,
                socksRemoteDns: true,
                expectedCountry: "DE",
                expectedIp: "194.26.135.19",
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
                accuracyMetres: 42,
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
                accuracyMetres: 28,
                claimedOs: .macos
            ),
            GeoIdentity(
                id: "ident-frankfurt-01",
                timezone: "Europe/Berlin",
                timezoneOffsetMinutes: 60,
                language: "de-DE",
                languages: ["de-DE", "de", "en-US"],
                latitude: 50.1109,
                longitude: 8.6821,
                accuracyMetres: 35,
                claimedOs: .macos
            ),
        ]

        let berlinSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
            timezone: "Europe/Berlin",
            homepage: "https://amiunique.org/fingerprint",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            autoPurgeWafOnEgressChange: true,
            humanizeInput: true,
            agentPresence: .coPilot,
            requireCoherenceReady: true,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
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

        let tokyoSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "ja-JP,ja;q=0.9,en-US;q=0.8",
            timezone: "Asia/Tokyo",
            homepage: "https://storefront.jp/inventory",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            agentPresence: .whisper,
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x1A2B_3C4D_5E6F_7788,
            screenWidth: 1512,
            screenHeight: 982,
            extraArgs: [],
            extensions: []
        )

        let londonAndroidSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            acceptLanguages: "en-GB,en;q=0.9",
            timezone: "Europe/London",
            homepage: "https://checkout.example.co.uk/cart",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            agentPresence: .whisper,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x3C4D_5E6F_9911_2233,
            screenWidth: 412,
            screenHeight: 915,
            extraArgs: [],
            extensions: []
        )

        let frankfurtVetoSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "en-US,en;q=0.9",
            timezone: "America/New_York",
            homepage: "https://portal.example.de/dashboard",
            autoAdjustFromProxyGeo: false,
            hideAutomation: true,
            agentPresence: .cockpit,
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)",
            canvasNoise: false,
            audioNoise: false,
            clientRectsNoise: false,
            mediaDevicesSpoof: false,
            noiseSeed: nil,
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
                color: "#7496FF",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: berlinSettings,
                observedEgressIp: "185.220.101.42",
                lifecycleState: .ready,
                createdAt: "2026-11-23T02:10:00Z",
                updatedAt: "2026-11-29T04:15:00Z"
            ),
            Profile(
                id: "prof-tokyo-01",
                name: "Tokyo Storefront · M3",
                identityId: "ident-tokyo-01",
                proxyId: "proxy-tokyo-01",
                proxyRequired: true,
                color: "#33DD9D",
                geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: 1200, minHeight: 760),
                settings: tokyoSettings,
                observedEgressIp: "203.0.113.88",
                lifecycleState: .ready,
                createdAt: "2026-11-22T11:00:00Z",
                updatedAt: "2026-11-29T03:30:00Z"
            ),
            Profile(
                id: "prof-frankfurt-01",
                name: "Frankfurt Audit · Drift",
                identityId: "ident-frankfurt-01",
                proxyId: "proxy-frankfurt-01",
                proxyRequired: true,
                color: "#FC6F6F",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: frankfurtVetoSettings,
                observedEgressIp: "194.26.135.19",
                lifecycleState: .quarantined,
                createdAt: "2026-11-21T09:15:00Z",
                updatedAt: "2026-11-29T02:40:00Z"
            ),
            Profile(
                id: "prof-london-01",
                name: "London Mobile · Pixel 9",
                identityId: nil,
                proxyId: "proxy-london-01",
                proxyRequired: true,
                color: "#FDC437",
                geometry: WindowGeometry(maxWidth: 412, maxHeight: 915, minWidth: 360, minHeight: 740),
                settings: londonAndroidSettings,
                observedEgressIp: "198.51.100.74",
                lifecycleState: .warming,
                createdAt: "2026-11-24T14:20:00Z",
                updatedAt: "2026-11-29T01:12:00Z"
            ),
        ]

        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let berlinReadyJSON = """
        {
          "score": 88.4,
          "band": "ready",
          "pillars": {"ip_network": 92.0, "transport_wire": 88.0, "browser_hardware": 91.0, "storage_maturity": 82.0, "additive_baseline": 88.4},
          "gate_product": 0.96,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All 10 cross-layer coherence gates passing with live CDP telemetry.",
          "auto_fixable_count": 0,
          "short_report": "READY (88.4/100): DE SOCKS5h exit 185.220.101.42 aligned with Europe/Berlin, de-DE, and ANGLE NVIDIA RTX 3060 Direct3D11.",
          "gates": [
            {"id": "G1", "name": "Proxy Egress & DNS Leak Lock", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "SOCKS5h remote DNS verified at 185.220.101.42 (DE).", "remedy": null},
            {"id": "G2", "name": "TLS / JA4 Wire Posture", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Chrome 146 ALPN h2 + GREASE cipher order coherent.", "remedy": null},
            {"id": "G3", "name": "Geo, Timezone & Locale Parity", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Europe/Berlin (+01:00) & de-DE match Berlin residential exit.", "remedy": null},
            {"id": "G4", "name": "OS, UA & WebGL Hardware", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Win11 Chrome 146 UA aligns with ANGLE RTX 3060 D3D11 (8C/8G).", "remedy": null},
            {"id": "G5", "name": "Cookie & WAF Jar Hygiene", "multiplier": 0.96, "status": "pass", "remediation_code": "ok", "summary": "34 cookies across 6 hosts, 0 stale cross-IP WAF tokens.", "remedy": null}
          ],
          "storage": {"cookies_db_found": true, "total_cookies": 34, "distinct_hosts": 6, "cookie_age_span_hours": 112.0, "updated_cookie_count": 19, "partitioned_cookie_count": 4, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """

        let tokyoReadyJSON = """
        {
          "score": 91.2,
          "band": "ready",
          "pillars": {"ip_network": 94.0, "transport_wire": 90.0, "browser_hardware": 93.0, "storage_maturity": 87.0, "additive_baseline": 91.2},
          "gate_product": 0.99,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All 10 coherence gates passing.",
          "auto_fixable_count": 0,
          "short_report": "READY (91.2/100): JP SOCKS5h exit 203.0.113.88 aligned with Asia/Tokyo and Apple M3 Pro.",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 52, "distinct_hosts": 8, "cookie_age_span_hours": 144.0, "updated_cookie_count": 28, "partitioned_cookie_count": 5, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """

        let frankfurtVetoJSON = """
        {
          "score": 14.0,
          "band": "veto",
          "pillars": {"ip_network": 84.0, "transport_wire": 79.0, "browser_hardware": 28.0, "storage_maturity": 34.0, "additive_baseline": 56.2},
          "gate_product": 0.25,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "Pre-flight evaluation flagged 3 cross-layer mismatches before launch.",
          "auto_fixable_count": 3,
          "short_report": "VETO (14.0/100): Direct3D11 RTX 4070 renderer contradicts macOS UA; America/New_York disagrees with DE exit 194.26.135.19; 2 stale WAF cookies detected.",
          "gates": [
            {"id": "G1", "name": "Proxy Egress & DNS Lock", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "SOCKS5h remote DNS verified at 194.26.135.19 (DE).", "remedy": null},
            {"id": "G2", "name": "TLS / JA4 Wire Posture", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "HTTP/2 + TLS 1.3 handshake matches Chrome 146.", "remedy": null},
            {"id": "G3", "name": "Geo, Timezone & Locale", "multiplier": 0.48, "status": "veto", "remediation_code": "align_geo_locale", "summary": "America/New_York (en-US) contradicts Frankfurt DE exit 194.26.135.19.", "remedy": "Align timezone to Europe/Berlin and locale to de-DE."},
            {"id": "G4", "name": "OS, UA & WebGL Hardware", "multiplier": 0.52, "status": "veto", "remediation_code": "align_os_blueprint", "summary": "Direct3D11 RTX 4070 renderer impossible on Macintosh User-Agent.", "remedy": "Apply ANGLE Metal Apple M3 Pro hardware blueprint."},
            {"id": "G5", "name": "Cookie & WAF Jar Hygiene", "multiplier": 0.84, "status": "caution", "remediation_code": "purge_stale_waf", "summary": "2 WAF clearance tokens bound to prior US egress IP.", "remedy": "Purge cf_clearance and _abck while preserving logins."},
            {"id": "G6", "name": "Workspace IP Collision", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Unique egress IP across active workspace profiles.", "remedy": null},
            {"id": "G7", "name": "WebRTC ICE Leak Guard", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Non-proxied UDP disabled; zero host ICE candidates.", "remedy": null},
            {"id": "G8", "name": "Font & Canvas Entropy", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Deterministic noise seed armed; OS stock font set coherent.", "remedy": null},
            {"id": "G9", "name": "UA-CH & Milestone Parity", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Sec-CH-UA brands match vendored Chrome 146 engine.", "remedy": null},
            {"id": "G10", "name": "Storage Maturity & Age", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "72h organic cookie span across 7 distinct origins.", "remedy": null}
          ],
          "storage": {"cookies_db_found": true, "total_cookies": 41, "distinct_hosts": 7, "cookie_age_span_hours": 72.0, "updated_cookie_count": 14, "partitioned_cookie_count": 2, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [{"name": "cf_clearance", "host_key": ".portal.example.de", "vendor": "Cloudflare", "stale_cross_ip": true}, {"name": "_abck", "host_key": ".portal.example.de", "vendor": "Akamai", "stale_cross_ip": true}], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": [
            {"id": "f1", "category": "geo", "severity": "fatal", "title": "Timezone contradicts DE exit IP", "detail": "America/New_York vs Europe/Berlin (194.26.135.19)", "auto_fixable": true, "fix_action": "Set Europe/Berlin + de-DE"},
            {"id": "f2", "category": "browser", "severity": "fatal", "title": "D3D11 GPU on macOS User-Agent", "detail": "RTX 4070 Direct3D11 conflicts with Macintosh platform", "auto_fixable": true, "fix_action": "Apply Apple M3 Pro Metal blueprint"}
          ]
        }
        """

        let londonCautionJSON = """
        {
          "score": 78.5,
          "band": "ready",
          "pillars": {"ip_network": 86.0, "transport_wire": 80.0, "browser_hardware": 84.0, "storage_maturity": 64.0, "additive_baseline": 78.5},
          "gate_product": 0.94,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "Android Pixel 9 mobile blueprint coherent.",
          "auto_fixable_count": 0,
          "short_report": "READY (78.5/100): UK Mobile exit 198.51.100.74 aligned with Pixel 9 Mali-G715.",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 14, "distinct_hosts": 3, "cookie_age_span_hours": 18.0, "updated_cookie_count": 6, "partitioned_cookie_count": 1, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": false, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """

        let berlinReport = try decoder.decode(CoherenceReport.self, from: Data(berlinReadyJSON.utf8))
        let tokyoReport = try decoder.decode(CoherenceReport.self, from: Data(tokyoReadyJSON.utf8))
        let frankfurtReport = try decoder.decode(CoherenceReport.self, from: Data(frankfurtVetoJSON.utf8))
        let londonReport = try decoder.decode(CoherenceReport.self, from: Data(londonCautionJSON.utf8))

        let agentConfig = AgentConfigView(
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            hasApiKey: true,
            endpoints: [
                LocalEndpointView(id: "ep-local", name: "Local Ollama Vision", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-vl:32b", hasApiKey: true),
                LocalEndpointView(id: "ep-sonnet", name: "OpenRouter Sonnet", baseUrl: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", hasApiKey: true),
            ],
            activeEndpointId: "ep-local"
        )

        let berlinTask = AgentTaskView(
            id: "task-berlin-live",
            profileId: "prof-berlin-01",
            state: "running",
            task: "Verify DE SOCKS5h exit IP (185.220.101.42), Europe/Berlin timezone, and ANGLE RTX 3060 WebGL renderer parity on amiunique.org.",
            steps: [
                AgentStep(
                    index: 1,
                    action: AgentAction(action: "navigate", reference: nil, value: nil, url: "https://amiunique.org/fingerprint", expression: nil, result: nil, reason: nil, thought: "Load fingerprint telemetry dashboard through Berlin SOCKS5h exit."),
                    outcome: "HTTP 200 · TLS 1.3 · DE 185.220.101.42",
                    durationMs: 412
                ),
                AgentStep(
                    index: 2,
                    action: AgentAction(action: "extract", reference: "e14", value: nil, url: nil, expression: "webgl.getParameter(UNMASKED_RENDERER)", result: nil, reason: nil, thought: "Inspect WebGL renderer card and compare against Win11 Chrome 146 UA."),
                    outcome: "ANGLE (NVIDIA GeForce RTX 3060 Direct3D11) · Match 100%",
                    durationMs: 186
                ),
                AgentStep(
                    index: 3,
                    action: AgentAction(action: "verify", reference: "e19", value: nil, url: nil, expression: "Intl.DateTimeFormat().resolvedOptions().timeZone", result: nil, reason: nil, thought: "Confirm Europe/Berlin TZ & de-DE Accept-Language alignment."),
                    outcome: "Europe/Berlin · de-DE · 0 drift findings",
                    durationMs: 94
                ),
            ],
            result: "Verified DE SOCKS5h exit 185.220.101.42, Europe/Berlin locale, and ANGLE RTX 3060 Direct3D11 parity.",
            error: nil,
            humanGate: nil,
            proofResults: [
                ProofResultModel(passed: true, detail: "URL matched amiunique.org/fingerprint"),
                ProofResultModel(passed: true, detail: "WebGL RTX 3060 parity confirmed"),
            ],
            usage: TaskUsageViewModel(promptTokens: 1180, completionTokens: 214, totalTokens: 1394, estimatedCostUsd: 0.0),
            recalledMemories: ["FAST PATH: Read WebGL & TZ cards directly (3 steps)"],
            createdAt: "2026-11-29T04:12:00Z",
            updatedAt: "2026-11-29T04:12:14Z"
        )

        let mockBerlinPage = makeMockFingerprintWebpageDataUrl()
        let mockTokyoPage = makeMockStorefrontWebpageDataUrl()

        let berlinMirror = AgentMirrorFrameModel(
            profileId: "prof-berlin-01",
            browserRunning: true,
            url: "https://amiunique.org/fingerprint",
            title: "AmIUnique · Live Telemetry",
            viewportWidth: 1280,
            viewportHeight: 800,
            frameDataUrl: mockBerlinPage,
            activeTaskId: berlinTask.id,
            taskState: "running",
            stepIndex: 3,
            maxSteps: 24,
            activeActionLabel: "extract e14",
            activeThought: "Verifying ANGLE RTX 3060 D3D11 WebGL parity against Win11 Chrome 146.",
            focusReticle: AgentFocusReticleModel(
                x: 64,
                y: 236,
                width: 560,
                height: 102,
                cursorX: 420,
                cursorY: 288,
                actionVerb: "extract",
                refId: "e14",
                label: "WebGL Unmasked Renderer",
                updatedAtMs: 1_764_400_120
            ),
            recalledMemories: ["FAST PATH: Read WebGL & TZ cards directly (3 steps)"],
            memoryAccountId: "berlin-ops",
            capturedAtMs: 1_764_400_150
        )

        let tokyoMirror = AgentMirrorFrameModel(
            profileId: "prof-tokyo-01",
            browserRunning: true,
            url: "https://storefront.jp/inventory",
            title: "Tokyo Storefront · Inventory",
            viewportWidth: 1280,
            viewportHeight: 800,
            frameDataUrl: mockTokyoPage,
            activeTaskId: nil,
            taskState: nil,
            stepIndex: nil,
            maxSteps: 24,
            activeActionLabel: "observe",
            activeThought: nil,
            focusReticle: nil,
            recalledMemories: [],
            memoryAccountId: "berlin-ops",
            capturedAtMs: 1_764_400_150
        )

        let memoryBank = AgentMemoryBankModel(
            env: AgentMemoryEnvModel(
                accountId: "berlin-ops",
                provider: .encryptedCloudFolder,
                endpointUrl: "https://memory.hollowbrowser.com",
                effectiveFolderPath: "/Users/operator/Hollow/memory-cloud",
                envOverrideActive: false,
                autoRecall: true,
                autoLearn: true,
                autoCloudSync: true,
                encryptionArmed: true,
                hasApiToken: false,
                lastSyncedAt: "2026-11-29T04:10:00Z",
                lastRevision: 12,
                lastEncryptedBytes: 4096,
                lastError: nil,
                envVarsTemplate: "HOLLOW_MEMORY_ACCOUNT_ID=berlin-ops"
            ),
            stats: AgentMemoryStatsModel(
                accountId: "berlin-ops",
                totalMemories: 8,
                distinctOrigins: 4,
                fastPathsCount: 5,
                pitfallsCount: 2,
                totalRecalls: 34,
                totalSuccesses: 33,
                avgConfidence: 0.96,
                avgStepsLearned: 2.8,
                estimatedSpeedupPct: 58.0
            ),
            memories: []
        )

        let fpSnapshot = FingerprintReport(
            findings: [],
            worstSeverity: nil,
            fatalCount: 0,
            warningCount: 0,
            infoCount: 0,
            verified: true,
            snapshot: FingerprintSnapshot(
                userAgent: berlinSettings.userAgent,
                platform: "Win32",
                webglVendor: berlinSettings.webglVendor,
                webglRenderer: berlinSettings.webglRenderer,
                hardwareConcurrency: 8,
                deviceMemory: 8,
                screenWidth: 1920,
                screenHeight: 1080,
                screenAvailWidth: 1920,
                availWidth: 1920,
                availHeight: 1040,
                languages: ["de-DE", "de", "en-US"],
                plugins: ["PDF Viewer", "Chrome PDF Viewer", "Chromium PDF Viewer"],
                pluginsLength: 3
            )
        )

        let previousTour = UserDefaults.standard.object(forKey: HollowPrefs.hasSeenFirstRunTour)
        let previousLight = UserDefaults.standard.object(forKey: HollowPrefs.lightColorScheme)
        UserDefaults.standard.set(true, forKey: HollowPrefs.hasSeenFirstRunTour)
        defer {
            if let previousTour {
                UserDefaults.standard.set(previousTour, forKey: HollowPrefs.hasSeenFirstRunTour)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.hasSeenFirstRunTour)
            }
            if let previousLight {
                UserDefaults.standard.set(previousLight, forKey: HollowPrefs.lightColorScheme)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.lightColorScheme)
            }
        }

        // 1. workbench_cockpit_dark.png (Split-Bench + Live Webpage + Reticle + Route Inspector + Bottom Telemetry)
        model.seedPreviewState(
            profiles: profiles,
            proxies: proxies,
            identities: identities,
            running: ["prof-berlin-01": 9222, "prof-tokyo-01": 9223],
            agentConfig: agentConfig,
            agentTasks: [berlinTask],
            fingerprints: ["prof-berlin-01": fpSnapshot],
            coherenceReports: [
                "prof-berlin-01": berlinReport,
                "prof-tokyo-01": tokyoReport,
                "prof-frankfurt-01": frankfurtReport,
                "prof-london-01": londonReport,
            ],
            agentMirrorFrames: [
                "prof-berlin-01": berlinMirror,
                "prof-tokyo-01": tokyoMirror,
            ],
            agentMemoryBank: memoryBank,
            simulateRunningServer: true,
            inspectorOpen: true,
            activeInspectorLens: .route,
            inspectorExpandedCanvas: false,
            batchSelectedIds: []
        )
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.presentCommandPalette = false
        let shot1 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(shot1) > 40)
        try saveIfRequested(shot1, name: "workbench_cockpit_dark.png")

        // 2. workbench_cockpit_light.png (Same Split-Bench Cockpit in Pearl-Alabaster Light Mode)
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        let shot2 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .aqua)
        #expect(try sampledColorCount(shot2) > 40)
        try saveIfRequested(shot2, name: "workbench_cockpit_light.png")

        // 3. workbench_inspector_coherence_dark.png (Coherence Inspector with 4-pillar & 10-gate matrix + Autofix + authentic Frankfurt VETO standby stage)
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.selectedProfileId = "prof-frankfurt-01"
        model.inspectorOpen = true
        model.activeInspectorLens = .coherence
        let shot3 = try capture(ContentView(model: model, initialNav: .profile("prof-frankfurt-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(shot3) > 40)
        try saveIfRequested(shot3, name: "workbench_inspector_coherence_dark.png")

        // 4. workbench_inspector_hardware_dark.png (Hardware Inspector with full-width WebGL/UA & OS controls)
        model.selectedProfileId = "prof-berlin-01"
        model.inspectorOpen = true
        model.activeInspectorLens = .hardware
        let shot4 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(shot4) > 40)
        try saveIfRequested(shot4, name: "workbench_inspector_hardware_dark.png")

        // 5. workbench_fleet_grid_dark.png (Multi-Session Operations Grid with 4 realistic profiles + batch bar active)
        model.setBatchSelection(["prof-berlin-01", "prof-frankfurt-01"], anchor: "prof-berlin-01")
        let shot5 = try capture(ContentView(model: model, initialNav: .overview), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(shot5) > 40)
        try saveIfRequested(shot5, name: "workbench_fleet_grid_dark.png")

        // 6. workbench_fleet_grid_light.png (Multi-Session Operations Grid in Pearl Light Mode)
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        let shot6 = try capture(ContentView(model: model, initialNav: .overview), width: 1440, height: 900, appearance: .aqua)
        #expect(try sampledColorCount(shot6) > 40)
        try saveIfRequested(shot6, name: "workbench_fleet_grid_light.png")

        // 7. workbench_cmdk_dark.png (⌘K Universal Command Palette overlay over Split-Bench shell)
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.clearBatchSelection()
        model.inspectorOpen = true
        model.activeInspectorLens = .route
        model.presentCommandPalette = true
        let shot7 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(shot7) > 40)
        try saveIfRequested(shot7, name: "workbench_cmdk_dark.png")
        model.presentCommandPalette = false
    }

    @Test("Hollow Calm simplicity 1440x900 showcase snapshots render")
    func hollowCalmSimplicityShowcaseSnapshotsRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-calm-showcase-\(UUID().uuidString)")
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
                kind: .socks5,
                host: "jp-tyo.edge.example",
                port: 1080,
                socksRemoteDns: true,
                expectedCountry: "JP",
                expectedIp: "203.0.113.88",
                hasCredentials: true
            ),
            ProxyView(
                id: "proxy-frankfurt-01",
                name: "Frankfurt Core",
                kind: .socks5,
                host: "de-fra.relay.example",
                port: 1080,
                socksRemoteDns: true,
                expectedCountry: "DE",
                expectedIp: "194.26.135.19",
                hasCredentials: true
            ),
            ProxyView(
                id: "proxy-london-01",
                name: "London Mobile",
                kind: .http,
                host: "uk-lon.mobile.example",
                port: 8080,
                socksRemoteDns: false,
                expectedCountry: "GB",
                expectedIp: "198.51.100.74",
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
                accuracyMetres: 42,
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
                accuracyMetres: 28,
                claimedOs: .macos
            ),
            GeoIdentity(
                id: "ident-frankfurt-01",
                timezone: "Europe/Berlin",
                timezoneOffsetMinutes: 60,
                language: "de-DE",
                languages: ["de-DE", "de", "en-US"],
                latitude: 50.1109,
                longitude: 8.6821,
                accuracyMetres: 35,
                claimedOs: .macos
            ),
        ]

        let berlinSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "de-DE,de;q=0.9,en-US;q=0.8",
            timezone: "Europe/Berlin",
            homepage: "https://amiunique.org/fingerprint",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            autoPurgeWafOnEgressChange: true,
            humanizeInput: true,
            agentPresence: .coPilot,
            requireCoherenceReady: true,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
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

        let tokyoSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "ja-JP,ja;q=0.9,en-US;q=0.8",
            timezone: "Asia/Tokyo",
            homepage: "https://storefront.jp/inventory",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            agentPresence: .whisper,
            hardwareConcurrency: 10,
            deviceMemory: 8,
            webglVendor: "Google Inc. (Apple)",
            webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x1A2B_3C4D_5E6F_7788,
            screenWidth: 1512,
            screenHeight: 982,
            extraArgs: [],
            extensions: []
        )

        let frankfurtSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            acceptLanguages: "en-US,en;q=0.9",
            timezone: "America/New_York",
            homepage: "https://portal.example.de/dashboard",
            autoAdjustFromProxyGeo: false,
            hideAutomation: true,
            agentPresence: .whisper,
            hardwareConcurrency: 12,
            deviceMemory: 8,
            webglVendor: "Google Inc. (NVIDIA)",
            webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)",
            canvasNoise: false,
            audioNoise: false,
            clientRectsNoise: false,
            mediaDevicesSpoof: false,
            noiseSeed: nil,
            screenWidth: 1920,
            screenHeight: 1080,
            extraArgs: [],
            extensions: []
        )

        let londonSettings = BrowserSettings(
            headless: false,
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            acceptLanguages: "en-GB,en;q=0.9",
            timezone: "Europe/London",
            homepage: "https://checkout.example.co.uk/cart",
            autoAdjustFromProxyGeo: true,
            hideAutomation: true,
            agentPresence: .whisper,
            hardwareConcurrency: 8,
            deviceMemory: 8,
            webglVendor: "Google Inc. (ARM)",
            webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            canvasNoise: true,
            audioNoise: true,
            clientRectsNoise: true,
            mediaDevicesSpoof: true,
            noiseSeed: 0x3C4D_5E6F_9911_2233,
            screenWidth: 412,
            screenHeight: 915,
            extraArgs: [],
            extensions: []
        )

        let profiles = [
            Profile(
                id: "prof-berlin-01",
                name: "Berlin Research",
                identityId: "ident-berlin-01",
                proxyId: "proxy-berlin-01",
                proxyRequired: true,
                color: "#7496FF",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: berlinSettings,
                observedEgressIp: "185.220.101.42",
                lifecycleState: .ready,
                createdAt: "2026-11-23T02:10:00Z",
                updatedAt: "2026-11-29T04:15:00Z"
            ),
            Profile(
                id: "prof-tokyo-01",
                name: "Tokyo Storefront",
                identityId: "ident-tokyo-01",
                proxyId: "proxy-tokyo-01",
                proxyRequired: true,
                color: "#33DD9D",
                geometry: WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: 1200, minHeight: 760),
                settings: tokyoSettings,
                observedEgressIp: "203.0.113.88",
                lifecycleState: .ready,
                createdAt: "2026-11-22T11:00:00Z",
                updatedAt: "2026-11-29T03:30:00Z"
            ),
            Profile(
                id: "prof-frankfurt-01",
                name: "Frankfurt Audit",
                identityId: "ident-frankfurt-01",
                proxyId: "proxy-frankfurt-01",
                proxyRequired: true,
                color: "#FC6F6F",
                geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: 1280, minHeight: 800),
                settings: frankfurtSettings,
                observedEgressIp: "194.26.135.19",
                lifecycleState: .quarantined,
                createdAt: "2026-11-21T09:15:00Z",
                updatedAt: "2026-11-29T02:40:00Z"
            ),
            Profile(
                id: "prof-london-01",
                name: "London Mobile",
                identityId: nil,
                proxyId: "proxy-london-01",
                proxyRequired: true,
                color: "#FDC437",
                geometry: WindowGeometry(maxWidth: 412, maxHeight: 915, minWidth: 360, minHeight: 740),
                settings: londonSettings,
                observedEgressIp: "198.51.100.74",
                lifecycleState: .ready,
                createdAt: "2026-11-24T14:20:00Z",
                updatedAt: "2026-11-29T01:12:00Z"
            ),
        ]

        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let berlinReport = try decoder.decode(CoherenceReport.self, from: Data("""
        {
          "score": 88.4,
          "band": "ready",
          "pillars": {"ip_network": 92.0, "transport_wire": 88.0, "browser_hardware": 91.0, "storage_maturity": 82.0, "additive_baseline": 88.4},
          "gate_product": 0.96,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All checks passing.",
          "auto_fixable_count": 0,
          "short_report": "Ready (88/100): Berlin proxy, timezone, and Windows RTX 3060 device match.",
          "gates": [
            {"id": "G1", "name": "Proxy & DNS Lock", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "SOCKS5h exit verified in Berlin (DE).", "remedy": null},
            {"id": "G3", "name": "Timezone & Language", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Europe/Berlin and de-DE match exit.", "remedy": null},
            {"id": "G4", "name": "Device & GPU", "multiplier": 1.00, "status": "pass", "remediation_code": "ok", "summary": "Windows 11 matches RTX 3060 Direct3D11.", "remedy": null}
          ],
          "storage": {"cookies_db_found": true, "total_cookies": 34, "distinct_hosts": 6, "cookie_age_span_hours": 112.0, "updated_cookie_count": 19, "partitioned_cookie_count": 4, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """.utf8))

        let tokyoReport = try decoder.decode(CoherenceReport.self, from: Data("""
        {
          "score": 91.2,
          "band": "ready",
          "pillars": {"ip_network": 94.0, "transport_wire": 90.0, "browser_hardware": 93.0, "storage_maturity": 87.0, "additive_baseline": 91.2},
          "gate_product": 0.99,
          "card_term": 1.0,
          "live_cdp_included": true,
          "disclaimer": "All checks passing.",
          "auto_fixable_count": 0,
          "short_report": "Ready (91/100)",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 52, "distinct_hosts": 8, "cookie_age_span_hours": 144.0, "updated_cookie_count": 28, "partitioned_cookie_count": 5, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """.utf8))

        let frankfurtReport = try decoder.decode(CoherenceReport.self, from: Data("""
        {
          "score": 14.0,
          "band": "veto",
          "pillars": {"ip_network": 84.0, "transport_wire": 79.0, "browser_hardware": 28.0, "storage_maturity": 34.0, "additive_baseline": 56.2},
          "gate_product": 0.25,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "3 mismatches found before launch.",
          "auto_fixable_count": 3,
          "short_report": "Needs fix (14/100): New York timezone, Windows GPU on macOS, and 2 stale WAF cookies.",
          "gates": [
            {"id": "G3", "name": "Timezone & Language", "multiplier": 0.48, "status": "veto", "remediation_code": "align_geo_locale", "summary": "New York timezone doesn't match Frankfurt proxy (DE).", "remedy": "Switch to Europe/Berlin and de-DE."},
            {"id": "G4", "name": "Device & GPU", "multiplier": 0.52, "status": "veto", "remediation_code": "align_os_blueprint", "summary": "Windows NVIDIA GPU conflicts with macOS browser.", "remedy": "Switch to Apple M3 Pro preset."},
            {"id": "G5", "name": "Stale WAF Cookies", "multiplier": 0.84, "status": "caution", "remediation_code": "purge_stale_waf", "summary": "2 challenge cookies from a previous IP address.", "remedy": "Clear stale WAF tokens while keeping logins."}
          ],
          "storage": {"cookies_db_found": true, "total_cookies": 41, "distinct_hosts": 7, "cookie_age_span_hours": 72.0, "updated_cookie_count": 14, "partitioned_cookie_count": 2, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": true, "storage_decoupled": false, "waf_tokens": [{"name": "cf_clearance", "host_key": ".portal.example.de", "vendor": "Cloudflare", "stale_cross_ip": true}, {"name": "_abck", "host_key": ".portal.example.de", "vendor": "Akamai", "stale_cross_ip": true}], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": [
            {"id": "f1", "category": "geo", "severity": "fatal", "title": "Timezone doesn't match Frankfurt proxy", "detail": "Set to America/New_York instead of Europe/Berlin", "auto_fixable": true, "fix_action": "Align timezone"},
            {"id": "f2", "category": "browser", "severity": "fatal", "title": "Windows GPU set on a macOS browser", "detail": "RTX 4070 conflicts with macOS user agent", "auto_fixable": true, "fix_action": "Apply Apple GPU"}
          ]
        }
        """.utf8))

        let londonReport = try decoder.decode(CoherenceReport.self, from: Data("""
        {
          "score": 82.0,
          "band": "ready",
          "pillars": {"ip_network": 86.0, "transport_wire": 80.0, "browser_hardware": 84.0, "storage_maturity": 78.0, "additive_baseline": 82.0},
          "gate_product": 0.94,
          "card_term": 1.0,
          "live_cdp_included": false,
          "disclaimer": "All checks passing.",
          "auto_fixable_count": 0,
          "short_report": "Ready (82/100)",
          "gates": [],
          "storage": {"cookies_db_found": true, "total_cookies": 14, "distinct_hosts": 3, "cookie_age_span_hours": 18.0, "updated_cookie_count": 6, "partitioned_cookie_count": 1, "v20_abe_cookie_count": 0, "cookie_robot_burst_detected": false, "local_storage_present": true, "indexed_db_present": false, "storage_decoupled": false, "waf_tokens": [], "is_day_zero_cold": false},
          "workspace_collision": {"shared_endpoint": null, "colliding_profiles": [], "is_cgnat": false},
          "audit_findings": []
        }
        """.utf8))

        let agentConfig = AgentConfigView(
            baseUrl: "http://127.0.0.1:11434/v1",
            model: "qwen2.5-vl:32b",
            hasApiKey: true,
            endpoints: [
                LocalEndpointView(id: "ep-local", name: "Local Ollama", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-vl:32b", hasApiKey: true),
                LocalEndpointView(id: "ep-sonnet", name: "Claude Sonnet", baseUrl: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", hasApiKey: true),
            ],
            activeEndpointId: "ep-local"
        )

        let completedBerlinTask = AgentTaskView(
            id: "task-berlin-done",
            profileId: "prof-berlin-01",
            state: "done",
            task: "Verify Berlin proxy IP, timezone, and WebGL renderer on amiunique.org.",
            steps: [
                AgentStep(
                    index: 1,
                    action: AgentAction(action: "navigate", reference: nil, value: nil, url: "https://amiunique.org/fingerprint", expression: nil, result: nil, reason: nil, thought: "Open fingerprint test page."),
                    outcome: "Loaded amiunique.org/fingerprint",
                    durationMs: 390
                ),
                AgentStep(
                    index: 2,
                    action: AgentAction(action: "extract", reference: "e14", value: nil, url: nil, expression: "webgl", result: nil, reason: nil, thought: "Read reported GPU and timezone."),
                    outcome: "RTX 3060 Direct3D11 · Europe/Berlin",
                    durationMs: 164
                ),
                AgentStep(
                    index: 3,
                    action: AgentAction(action: "done", reference: nil, value: nil, url: nil, expression: nil, result: "Verified Berlin exit 185.220.101.42, Europe/Berlin timezone, and RTX 3060 WebGL parity.", reason: nil, thought: "All signals agree."),
                    outcome: "0 issues detected",
                    durationMs: 78
                ),
            ],
            result: "Verified Berlin exit 185.220.101.42, Europe/Berlin timezone, and RTX 3060 WebGL parity.",
            error: nil,
            humanGate: nil,
            proofResults: [ProofResultModel(passed: true, detail: "URL matched amiunique.org/fingerprint")],
            usage: TaskUsageViewModel(promptTokens: 890, completionTokens: 142, totalTokens: 1032, estimatedCostUsd: 0.0),
            recalledMemories: nil,
            createdAt: "2026-11-29T04:12:00Z",
            updatedAt: "2026-11-29T04:12:14Z"
        )

        let cleanWebpage = makeCalmMockWebpageDataUrl()
        let berlinMirror = AgentMirrorFrameModel(
            profileId: "prof-berlin-01",
            browserRunning: true,
            url: "https://amiunique.org/fingerprint",
            title: "AmIUnique",
            viewportWidth: 1280,
            viewportHeight: 800,
            frameDataUrl: cleanWebpage,
            activeTaskId: nil,
            taskState: "done",
            stepIndex: nil,
            maxSteps: 24,
            activeActionLabel: nil,
            activeThought: nil,
            focusReticle: nil,
            recalledMemories: [],
            memoryAccountId: "berlin-ops",
            capturedAtMs: 1_764_400_150
        )

        let previousTour = UserDefaults.standard.object(forKey: HollowPrefs.hasSeenFirstRunTour)
        let previousLight = UserDefaults.standard.object(forKey: HollowPrefs.lightColorScheme)
        UserDefaults.standard.set(true, forKey: HollowPrefs.hasSeenFirstRunTour)
        defer {
            if let previousTour {
                UserDefaults.standard.set(previousTour, forKey: HollowPrefs.hasSeenFirstRunTour)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.hasSeenFirstRunTour)
            }
            if let previousLight {
                UserDefaults.standard.set(previousLight, forKey: HollowPrefs.lightColorScheme)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.lightColorScheme)
            }
        }

        model.seedPreviewState(
            profiles: profiles,
            proxies: proxies,
            identities: identities,
            running: ["prof-berlin-01": 9222, "prof-tokyo-01": 9223],
            agentConfig: agentConfig,
            agentTasks: [completedBerlinTask],
            coherenceReports: [
                "prof-berlin-01": berlinReport,
                "prof-tokyo-01": tokyoReport,
                "prof-frankfurt-01": frankfurtReport,
                "prof-london-01": londonReport,
            ],
            agentMirrorFrames: ["prof-berlin-01": berlinMirror],
            simulateRunningServer: true,
            inspectorOpen: false,
            activeInspectorLens: .route,
            inspectorExpandedCanvas: false,
            batchSelectedIds: []
        )

        // 1. simple_profile_dark.png (Default calm active profile view — Settings drawer CLOSED)
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.presentCommandPalette = false
        model.inspectorOpen = false
        let s1 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s1) > 40)
        try saveIfRequested(s1, name: "simple_profile_dark.png")

        // 2. simple_profile_light.png (Same default calm active profile view — Light Mode)
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        let s2 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .aqua)
        #expect(try sampledColorCount(s2) > 40)
        try saveIfRequested(s2, name: "simple_profile_light.png")

        // 3. simple_settings_route_dark.png (Active profile with Slide-Over Profile Settings open to Route)
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.inspectorOpen = true
        model.activeInspectorLens = .route
        let s3 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s3) > 40)
        try saveIfRequested(s3, name: "simple_settings_route_dark.png")

        // 4. simple_settings_health_dark.png (Frankfurt Audit VETO standby + Health drawer with Auto-fix)
        model.selectedProfileId = "prof-frankfurt-01"
        model.inspectorOpen = true
        model.activeInspectorLens = .coherence
        let s4 = try capture(ContentView(model: model, initialNav: .profile("prof-frankfurt-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s4) > 40)
        try saveIfRequested(s4, name: "simple_settings_health_dark.png")

        // 5. simple_settings_device_dark.png (Berlin Research with Device drawer)
        model.selectedProfileId = "prof-berlin-01"
        model.inspectorOpen = true
        model.activeInspectorLens = .hardware
        let s5 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s5) > 40)
        try saveIfRequested(s5, name: "simple_settings_device_dark.png")

        // 6. simple_profiles_list_dark.png (Calm All Profiles overview — Dark Mode)
        model.inspectorOpen = false
        model.clearBatchSelection()
        let s6 = try capture(ContentView(model: model, initialNav: .overview), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s6) > 40)
        try saveIfRequested(s6, name: "simple_profiles_list_dark.png")

        // 7. simple_profiles_list_light.png (Calm All Profiles overview — Light Mode)
        UserDefaults.standard.set(true, forKey: HollowPrefs.lightColorScheme)
        let s7 = try capture(ContentView(model: model, initialNav: .overview), width: 1440, height: 900, appearance: .aqua)
        #expect(try sampledColorCount(s7) > 40)
        try saveIfRequested(s7, name: "simple_profiles_list_light.png")

        // 8. simple_cmdk_dark.png (Calm ⌘K Quick Jump modal over clean active profile)
        UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
        model.inspectorOpen = false
        model.presentCommandPalette = true
        let s8 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
        #expect(try sampledColorCount(s8) > 40)
        try saveIfRequested(s8, name: "simple_cmdk_dark.png")
        model.presentCommandPalette = false

        // Optional: Export complete 12-step marketing workflow experience screenshots when
        // HOLLOW_WORKFLOW_SCREENSHOT_DIR is set.
        if let wfDir = ProcessInfo.processInfo.environment["HOLLOW_WORKFLOW_SCREENSHOT_DIR"], !wfDir.isEmpty {
            func saveWorkflow(_ img: NSImage, _ filename: String) throws {
                let url = URL(filePath: wfDir).appending(path: filename)
                try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                let tiff = try #require(img.tiffRepresentation)
                let bitmap = try #require(NSBitmapImageRep(data: tiff))
                let png = try #require(bitmap.representation(using: .png, properties: [:]))
                try png.write(to: url, options: .atomic)
            }

            // Step 01: Fleet Overview (All Profiles — Dark)
            try saveWorkflow(s6, "01-fleet-overview.png")

            // Step 02: Create New Profile sheet over calm workspace
            UserDefaults.standard.set(false, forKey: HollowPrefs.lightColorScheme)
            let createOverlay = ZStack {
                ContentView(model: model, initialNav: .overview)
                    .overlay(Color.black.opacity(0.45))
                CreateProfileSheet(model: model, onDismiss: {})
                    .frame(width: 560, height: 640)
                    .background(Palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
                    .shadow(color: .black.opacity(0.45), radius: 28, y: 12)
            }
            let wf02 = try capture(createOverlay, width: 1440, height: 900, appearance: .darkAqua)
            try saveWorkflow(wf02, "02-create-profile.png")

            // Step 03: Configure Route & Proxy (Slide-Over Settings → Route)
            try saveWorkflow(s3, "03-configure-route-proxy.png")

            // Step 04: Configure Device Blueprint & Browser Engine (Slide-Over Settings → Device)
            try saveWorkflow(s5, "04-configure-device-engine.png")

            // Step 05: Pre-Flight Health Audit Catches Drift (VETO Standby + Health Drawer + Auto-fix)
            try saveWorkflow(s4, "05-health-audit-veto.png")

            // Step 06: Verified Coherence Ready (Berlin Research + Health Drawer 88/100 Ready)
            model.selectedProfileId = "prof-berlin-01"
            model.inspectorOpen = true
            model.activeInspectorLens = .coherence
            let wf06 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
            try saveWorkflow(wf06, "06-health-audit-ready.png")

            // Step 07: Clean Standby Ready to Launch (London Mobile stopped, ready)
            model.selectedProfileId = "prof-london-01"
            model.inspectorOpen = false
            let wf07 = try capture(ContentView(model: model, initialNav: .profile("prof-london-01")), width: 1440, height: 900, appearance: .darkAqua)
            try saveWorkflow(wf07, "07-standby-ready-to-launch.png")

            // Step 08: Live Isolated Browser Session (Berlin Research live, unobstructed mirrored viewport)
            try saveWorkflow(s1, "08-live-browser-session.png")

            // Step 09: Run Autonomous Agent Hands-Free (active running mission + live focus reticle + Steer/Stop)
            let runningBerlinTask = AgentTaskView(
                id: "task-calm-running",
                profileId: "prof-berlin-01",
                state: "running",
                task: "Open https://amiunique.org/fingerprint and verify Berlin exit IP, timezone, and RTX 3060 WebGL parity.",
                steps: [
                    AgentStep(
                        index: 1,
                        action: AgentAction(action: "navigate", reference: nil, value: nil, url: "https://amiunique.org/fingerprint", expression: nil, result: nil, reason: nil, thought: "Load fingerprint check."),
                        outcome: "Loaded https://amiunique.org/fingerprint (HTTP 200)",
                        durationMs: 390
                    ),
                    AgentStep(
                        index: 2,
                        action: AgentAction(action: "extract", reference: "e14", value: nil, url: nil, expression: "webgl.UNMASKED_RENDERER_WEBGL", result: nil, reason: nil, thought: "Verifying WebGL RTX 3060 renderer and timezone parity."),
                        outcome: "Checking WebGL & timezone alignment...",
                        durationMs: 145
                    ),
                ],
                result: nil,
                error: nil,
                humanGate: nil,
                proofResults: [],
                createdAt: "2026-11-30T08:40:00Z",
                updatedAt: "2026-11-30T08:40:04Z"
            )
            let runningBerlinMirror = AgentMirrorFrameModel(
                profileId: "prof-berlin-01",
                browserRunning: true,
                url: "https://amiunique.org/fingerprint",
                title: "AmIUnique — Fingerprint Report",
                viewportWidth: 1280,
                viewportHeight: 800,
                frameDataUrl: makeCalmMockWebpageDataUrl(),
                activeTaskId: "task-calm-running",
                taskState: "running",
                stepIndex: 2,
                maxSteps: 24,
                activeActionLabel: "extract",
                activeThought: "Verifying WebGL RTX 3060 renderer and timezone parity.",
                focusReticle: AgentFocusReticleModel(
                    x: 920,
                    y: 222,
                    width: 248,
                    height: 92,
                    cursorX: 1052,
                    cursorY: 268,
                    actionVerb: "extract",
                    refId: "e14",
                    label: "GPU Renderer",
                    updatedAtMs: 1_764_400_999
                ),
                recalledMemories: ["Berlin AmIUnique fast-path"],
                memoryAccountId: "berlin-ops",
                capturedAtMs: 1_764_400_999
            )
            model.seedPreviewState(
                profiles: profiles,
                proxies: proxies,
                identities: identities,
                running: ["prof-berlin-01": 9222, "prof-tokyo-01": 9223],
                agentConfig: agentConfig,
                agentTasks: [runningBerlinTask],
                coherenceReports: [
                    "prof-berlin-01": berlinReport,
                    "prof-tokyo-01": tokyoReport,
                    "prof-frankfurt-01": frankfurtReport,
                    "prof-london-01": londonReport,
                ],
                agentMirrorFrames: ["prof-berlin-01": runningBerlinMirror],
                simulateRunningServer: true,
                inspectorOpen: false,
                activeInspectorLens: .route,
                inspectorExpandedCanvas: false,
                batchSelectedIds: []
            )
            model.selectedProfileId = "prof-berlin-01"
            let wf09 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
            try saveWorkflow(wf09, "09-autonomous-agent-running.png")

            // Step 10: Automation Controls & Memory Cloud (Settings → Agent Drawer)
            model.seedPreviewState(
                profiles: profiles,
                proxies: proxies,
                identities: identities,
                running: ["prof-berlin-01": 9222, "prof-tokyo-01": 9223],
                agentConfig: agentConfig,
                agentTasks: [completedBerlinTask],
                coherenceReports: [
                    "prof-berlin-01": berlinReport,
                    "prof-tokyo-01": tokyoReport,
                    "prof-frankfurt-01": frankfurtReport,
                    "prof-london-01": londonReport,
                ],
                agentMirrorFrames: ["prof-berlin-01": berlinMirror],
                simulateRunningServer: true,
                inspectorOpen: true,
                activeInspectorLens: .agentMemory,
                inspectorExpandedCanvas: false,
                batchSelectedIds: []
            )
            let wf10 = try capture(ContentView(model: model, initialNav: .profile("prof-berlin-01")), width: 1440, height: 900, appearance: .darkAqua)
            try saveWorkflow(wf10, "10-automation-settings-and-memory.png")

            // Step 11: Instant Keyboard Navigation (⌘K Quick Jump)
            try saveWorkflow(s8, "11-quick-jump-command-palette.png")

            // Step 12: Pearl-Alabaster Light Mode Workspace
            try saveWorkflow(s2, "12-light-mode-workspace.png")
        }
    }

    private func makeCalmMockWebpageDataUrl() -> String {
        let width = 1280
        let height = 800
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: width,
            pixelsHigh: height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .calibratedRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        ),
        let ctx = NSGraphicsContext(bitmapImageRep: rep) else {
            return ""
        }
        NSGraphicsContext.saveGraphicsState()
        let cg = ctx.cgContext
        cg.translateBy(x: 0, y: CGFloat(height))
        cg.scaleBy(x: 1, y: -1)
        NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)

        // Clean light webpage canvas
        cg.setFillColor(NSColor(srgbRed: 0.975, green: 0.980, blue: 0.992, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: height))

        // Top nav bar
        cg.setFillColor(NSColor(srgbRed: 0.082, green: 0.106, blue: 0.165, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: 64))

        func drawText(_ str: String, x: CGFloat, y: CGFloat, size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false, color: NSColor) {
            let font = mono
                ? NSFont.monospacedSystemFont(ofSize: size, weight: weight)
                : NSFont.systemFont(ofSize: size, weight: weight)
            NSAttributedString(string: str, attributes: [.font: font, .foregroundColor: color]).draw(at: NSPoint(x: x, y: y))
        }

        func fillRounded(_ rect: CGRect, radius: CGFloat, fill: NSColor, stroke: NSColor? = nil) {
            let path = CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
            cg.setFillColor(fill.cgColor)
            cg.addPath(path)
            cg.fillPath()
            if let stroke {
                cg.setStrokeColor(stroke.cgColor)
                cg.setLineWidth(1.2)
                cg.addPath(path)
                cg.strokePath()
            }
        }

        // Naturally left-aligned website brand (zero floating HUDs blocking the corner!)
        fillRounded(CGRect(x: 64, y: 18, width: 28, height: 28), radius: 7, fill: NSColor(srgbRed: 0.25, green: 0.45, blue: 0.96, alpha: 1))
        drawText("AmIUnique", x: 104, y: 20, size: 19, weight: .bold, color: .white)
        drawText("My Fingerprint", x: 248, y: 24, size: 13.5, weight: .medium, color: NSColor(white: 0.86, alpha: 1))
        drawText("Statistics", x: 378, y: 24, size: 13.5, color: NSColor(white: 0.68, alpha: 1))
        drawText("Timeline", x: 472, y: 24, size: 13.5, color: NSColor(white: 0.68, alpha: 1))
        fillRounded(CGRect(x: 1018, y: 18, width: 198, height: 28), radius: 14, fill: NSColor(srgbRed: 0.06, green: 0.64, blue: 0.43, alpha: 0.22), stroke: NSColor(srgbRed: 0.20, green: 0.87, blue: 0.62, alpha: 0.7))
        drawText("● DE 185.220.101.42", x: 1036, y: 24, size: 12.5, weight: .semibold, mono: true, color: NSColor(srgbRed: 0.35, green: 0.94, blue: 0.72, alpha: 1))

        // Clean page title
        drawText("Browser Fingerprint Report", x: 64, y: 92, size: 26, weight: .bold, color: NSColor(srgbRed: 0.08, green: 0.11, blue: 0.17, alpha: 1))
        drawText("Verified via Berlin residential route · Europe/Berlin · Chrome 146 on Windows 11", x: 64, y: 128, size: 13.5, color: NSColor(srgbRed: 0.36, green: 0.43, blue: 0.54, alpha: 1))

        // 4 clean KPI cards
        let kpis: [(String, String, String, NSColor)] = [
            ("NETWORK EXIT", "185.220.101.42", "Berlin, DE · Residential", NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1)),
            ("PLATFORM", "Windows 11", "Chrome 146 · Win32", NSColor(srgbRed: 0.16, green: 0.30, blue: 0.68, alpha: 1)),
            ("TIMEZONE", "Europe/Berlin", "de-DE, de, en-US", NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1)),
            ("GPU RENDERER", "NVIDIA RTX 3060", "Direct3D11 · 8 cores", NSColor(srgbRed: 0.16, green: 0.30, blue: 0.68, alpha: 1)),
        ]
        for (idx, kpi) in kpis.enumerated() {
            let x = 64 + CGFloat(idx) * 292
            fillRounded(CGRect(x: x, y: 168, width: 276, height: 84), radius: 10, fill: .white, stroke: NSColor(srgbRed: 0.86, green: 0.89, blue: 0.94, alpha: 1))
            drawText(kpi.0, x: x + 16, y: 182, size: 10, weight: .bold, mono: true, color: NSColor(srgbRed: 0.45, green: 0.52, blue: 0.62, alpha: 1))
            drawText(kpi.1, x: x + 16, y: 200, size: 16, weight: .bold, color: kpi.3)
            drawText(kpi.2, x: x + 16, y: 224, size: 12, color: NSColor(srgbRed: 0.36, green: 0.43, blue: 0.54, alpha: 1))
        }

        // Clean attribute table card
        fillRounded(CGRect(x: 64, y: 276, width: 1152, height: 320), radius: 12, fill: .white, stroke: NSColor(srgbRed: 0.86, green: 0.89, blue: 0.94, alpha: 1))
        drawText("HTTP Headers & JavaScript Attributes", x: 88, y: 298, size: 15, weight: .semibold, color: NSColor(srgbRed: 0.08, green: 0.11, blue: 0.17, alpha: 1))

        let rows = [
            ("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/146.0.0.0 Safari/537.36", "Consistent"),
            ("Accept-Language", "de-DE,de;q=0.9,en-US;q=0.8", "Matches DE"),
            ("WebGL Renderer", "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)", "Consistent"),
            ("Intl Timezone", "Europe/Berlin (UTC+01:00)", "Matches DE"),
            ("navigator.webdriver", "false", "Cloaked"),
            ("WebRTC Local IP", "Disabled (proxied UDP only)", "No leak"),
        ]
        for (i, row) in rows.enumerated() {
            let ry = 340 + CGFloat(i) * 40
            if i > 0 {
                cg.setFillColor(NSColor(srgbRed: 0.92, green: 0.94, blue: 0.97, alpha: 1).cgColor)
                cg.fill(CGRect(x: 88, y: ry - 10, width: 1104, height: 1))
            }
            drawText(row.0, x: 88, y: ry, size: 13, weight: .semibold, color: NSColor(srgbRed: 0.24, green: 0.30, blue: 0.40, alpha: 1))
            drawText(row.1, x: 290, y: ry, size: 12.5, mono: true, color: NSColor(srgbRed: 0.16, green: 0.21, blue: 0.30, alpha: 1))
            drawText(row.2, x: 1090, y: ry, size: 12.5, weight: .semibold, color: NSColor(srgbRed: 0.04, green: 0.48, blue: 0.32, alpha: 1))
        }

        NSGraphicsContext.restoreGraphicsState()
        guard let png = rep.representation(using: .png, properties: [:]) else { return "" }
        return "data:image/png;base64," + png.base64EncodedString()
    }

    /// Programmatically paints a crisp 1280×800 mock live webpage (`amiunique.org/fingerprint`)
    /// so the Mirrored Focus Browser renders real webpage telemetry beneath the Focus Reticle.
    private func makeMockFingerprintWebpageDataUrl() -> String {
        let width = 1280
        let height = 800
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: width,
            pixelsHigh: height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .calibratedRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        ),
        let ctx = NSGraphicsContext(bitmapImageRep: rep) else {
            return ""
        }
        NSGraphicsContext.saveGraphicsState()
        let cg = ctx.cgContext
        // Flip coordinate system to top-left origin AND register a flipped NSGraphicsContext
        // so NSAttributedString draws upright glyphs cleanly at top-left coordinates.
        cg.translateBy(x: 0, y: CGFloat(height))
        cg.scaleBy(x: 1, y: -1)
        NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)

        // Page background (clean web slate-alabaster)
        cg.setFillColor(NSColor(srgbRed: 0.965, green: 0.973, blue: 0.988, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: height))

        // Top website header bar
        cg.setFillColor(NSColor(srgbRed: 0.082, green: 0.106, blue: 0.165, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: 64))

        func drawText(_ str: String, x: CGFloat, y: CGFloat, size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false, color: NSColor) {
            let font = mono
                ? NSFont.monospacedSystemFont(ofSize: size, weight: weight)
                : NSFont.systemFont(ofSize: size, weight: weight)
            let attrs: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: color,
            ]
            NSAttributedString(string: str, attributes: attrs).draw(at: NSPoint(x: x, y: y))
        }

        func fillRounded(_ rect: CGRect, radius: CGFloat, fill: NSColor, stroke: NSColor? = nil) {
            let path = CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
            cg.setFillColor(fill.cgColor)
            cg.addPath(path)
            cg.fillPath()
            if let stroke {
                cg.setStrokeColor(stroke.cgColor)
                cg.setLineWidth(1.5)
                cg.addPath(path)
                cg.strokePath()
            }
        }

        // Navbar brand + nav items positioned to clear the top-left STEP / Memory overlay pills cleanly
        fillRounded(CGRect(x: 380, y: 18, width: 28, height: 28), radius: 7, fill: NSColor(srgbRed: 0.25, green: 0.45, blue: 0.96, alpha: 1))
        drawText("AmIUnique", x: 420, y: 20, size: 19, weight: .bold, color: .white)
        drawText("Fingerprint Telemetry", x: 540, y: 24, size: 13, weight: .medium, color: NSColor(white: 0.80, alpha: 1))
        drawText("HTTP Headers", x: 710, y: 24, size: 13, color: NSColor(white: 0.68, alpha: 1))
        drawText("WebGL / Canvas", x: 830, y: 24, size: 13, color: NSColor(white: 0.68, alpha: 1))
        fillRounded(CGRect(x: 1020, y: 18, width: 198, height: 28), radius: 14, fill: NSColor(srgbRed: 0.06, green: 0.64, blue: 0.43, alpha: 0.22), stroke: NSColor(srgbRed: 0.20, green: 0.87, blue: 0.62, alpha: 0.7))
        drawText("● DE 185.220.101.42", x: 1038, y: 24, size: 12.5, weight: .semibold, mono: true, color: NSColor(srgbRed: 0.35, green: 0.94, blue: 0.72, alpha: 1))

        // Page title & summary banner (compact top rhythm leaving generous clearance for reticle & bottom HUD)
        drawText("Browser Fingerprint & Cross-Layer Parity Report", x: 64, y: 78, size: 24, weight: .bold, color: NSColor(srgbRed: 0.08, green: 0.11, blue: 0.17, alpha: 1))
        drawText("Live DOM + HTTP Client Hints + WebGL Hardware Inspection · Session #8F4C-2A91", x: 64, y: 110, size: 12.5, mono: true, color: NSColor(srgbRed: 0.33, green: 0.40, blue: 0.50, alpha: 1))

        // Summary KPI cards row (y: 136..198 -> leaves 38pt gutter above WebGL reticle tag!)
        let kpis: [(String, String, String, NSColor)] = [
            ("COHERENCE SCORE", "88.4 / 100", "10/10 Gates Clear", NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1)),
            ("EGRESS NETWORK", "185.220.101.42", "Berlin, DE · AS3320", NSColor(srgbRed: 0.16, green: 0.30, blue: 0.68, alpha: 1)),
            ("PLATFORM / UA", "Win32 · Chrome 146", "Sec-CH-UA Matched", NSColor(srgbRed: 0.16, green: 0.30, blue: 0.68, alpha: 1)),
            ("TIMEZONE / LOCALE", "Europe/Berlin", "de-DE, de, en-US", NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1)),
        ]
        for (idx, kpi) in kpis.enumerated() {
            let x = 64 + CGFloat(idx) * 292
            fillRounded(CGRect(x: x, y: 136, width: 276, height: 62), radius: 8, fill: .white, stroke: NSColor(srgbRed: 0.84, green: 0.88, blue: 0.93, alpha: 1))
            drawText(kpi.0, x: x + 14, y: 144, size: 9.5, weight: .bold, mono: true, color: NSColor(srgbRed: 0.42, green: 0.49, blue: 0.59, alpha: 1))
            drawText(kpi.1, x: x + 14, y: 159, size: 15, weight: .bold, mono: true, color: kpi.3)
            drawText(kpi.2, x: x + 14, y: 179, size: 11, color: NSColor(srgbRed: 0.35, green: 0.42, blue: 0.52, alpha: 1))
        }

        // Left Column: WebGL Target Card (positioned at x:64, y:236, w:560, h:102 matching Focus Reticle!)
        fillRounded(CGRect(x: 64, y: 236, width: 560, height: 102), radius: 9, fill: .white, stroke: NSColor(srgbRed: 0.78, green: 0.84, blue: 0.92, alpha: 1))
        drawText("WEBGL UNMASKED RENDERER · REF e14", x: 82, y: 248, size: 10.5, weight: .bold, mono: true, color: NSColor(srgbRed: 0.16, green: 0.30, blue: 0.68, alpha: 1))
        drawText("Google Inc. (NVIDIA)", x: 82, y: 268, size: 15.5, weight: .bold, color: NSColor(srgbRed: 0.08, green: 0.11, blue: 0.17, alpha: 1))
        drawText("ANGLE (NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0, D3D11)", x: 82, y: 292, size: 11.5, weight: .medium, mono: true, color: NSColor(srgbRed: 0.22, green: 0.28, blue: 0.38, alpha: 1))
        drawText("CPU: 8 cores  ·  Memory: 8 GB  ·  Viewport: 1920×1080", x: 82, y: 312, size: 11, weight: .medium, mono: true, color: NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1))

        // Left Column Card 2: Navigator & HTTP Headers (y: 350..492 -> fully visible above dark glass HUD!)
        fillRounded(CGRect(x: 64, y: 350, width: 560, height: 142), radius: 9, fill: .white, stroke: NSColor(srgbRed: 0.84, green: 0.88, blue: 0.93, alpha: 1))
        drawText("NAVIGATOR & HTTP PARITY SIGNALS", x: 82, y: 362, size: 10.5, weight: .bold, mono: true, color: NSColor(srgbRed: 0.42, green: 0.49, blue: 0.59, alpha: 1))
        let rows = [
            ("navigator.webdriver", "false (native cloaked)"),
            ("Sec-CH-UA-Platform", "\"Windows\" · 10.0.0"),
            ("Accept-Language", "de-DE,de;q=0.9,en-US;q=0.8"),
            ("Canvas / Audio Seed", "0x8F4C2A91 (deterministic)"),
            ("WebRTC ICE Policy", "disable_non_proxied_udp"),
        ]
        for (i, row) in rows.enumerated() {
            let ry = 384 + CGFloat(i) * 20
            drawText(row.0, x: 82, y: ry, size: 11.5, weight: .semibold, mono: true, color: NSColor(srgbRed: 0.24, green: 0.30, blue: 0.40, alpha: 1))
            drawText(row.1, x: 268, y: ry, size: 11.5, mono: true, color: NSColor(srgbRed: 0.04, green: 0.44, blue: 0.30, alpha: 1))
        }

        // Right Column: Live JSON Output Well (y: 236..492 -> closing `}` sits cleanly above HUD!)
        fillRounded(CGRect(x: 648, y: 236, width: 568, height: 256), radius: 9, fill: NSColor(srgbRed: 0.09, green: 0.11, blue: 0.16, alpha: 1), stroke: NSColor(srgbRed: 0.20, green: 0.25, blue: 0.35, alpha: 1))
        drawText("LIVE JSON PAYLOAD · GET /fingerprint/verify", x: 668, y: 250, size: 10.5, weight: .bold, mono: true, color: NSColor(srgbRed: 0.45, green: 0.59, blue: 1.0, alpha: 1))
        let jsonLines = [
            "{",
            "  \"status\": \"COHERENT_READY\",",
            "  \"egress_ip\": \"185.220.101.42\",",
            "  \"country\": \"DE\", \"city\": \"Berlin\",",
            "  \"timezone\": \"Europe/Berlin\",",
            "  \"platform\": \"Win32\", \"chrome\": 146,",
            "  \"webgl_renderer\": \"RTX 3060 Direct3D11\",",
            "  \"dns_leak\": false, \"webrtc_leak\": false,",
            "  \"waf_clearance_stale\": 0",
            "}",
        ]
        for (i, line) in jsonLines.enumerated() {
            drawText(line, x: 668, y: 274 + CGFloat(i) * 20, size: 12, mono: true, color: NSColor(srgbRed: 0.84, green: 0.90, blue: 0.98, alpha: 1))
        }

        NSGraphicsContext.restoreGraphicsState()
        guard let png = rep.representation(using: .png, properties: [:]) else { return "" }
        return "data:image/png;base64," + png.base64EncodedString()
    }

    private func makeMockStorefrontWebpageDataUrl() -> String {
        let width = 1280
        let height = 800
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: width,
            pixelsHigh: height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .calibratedRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        ),
        let ctx = NSGraphicsContext(bitmapImageRep: rep) else {
            return ""
        }
        NSGraphicsContext.saveGraphicsState()
        let cg = ctx.cgContext
        cg.translateBy(x: 0, y: CGFloat(height))
        cg.scaleBy(x: 1, y: -1)
        NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)

        cg.setFillColor(NSColor(srgbRed: 0.08, green: 0.10, blue: 0.15, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: height))

        cg.setFillColor(NSColor(srgbRed: 0.11, green: 0.14, blue: 0.21, alpha: 1).cgColor)
        cg.fill(CGRect(x: 0, y: 0, width: width, height: 68))

        func drawText(_ str: String, x: CGFloat, y: CGFloat, size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false, color: NSColor) {
            let font = mono ? NSFont.monospacedSystemFont(ofSize: size, weight: weight) : NSFont.systemFont(ofSize: size, weight: weight)
            NSAttributedString(string: str, attributes: [.font: font, .foregroundColor: color]).draw(at: NSPoint(x: x, y: y))
        }

        drawText("TOKYO STOREFRONT · INVENTORY MONITOR", x: 340, y: 22, size: 18, weight: .bold, mono: true, color: .white)
        drawText("JP-TYO · 203.0.113.88 · Apple M3 Pro", x: 880, y: 26, size: 13, weight: .semibold, mono: true, color: NSColor(srgbRed: 0.20, green: 0.87, blue: 0.62, alpha: 1))

        let items = [
            ("SKU-JP-9041", "Studio Display 27\" Nano-Texture", "¥267,800", "IN STOCK"),
            ("SKU-JP-9042", "MacBook Pro 14\" M3 Pro 18GB", "¥328,800", "IN STOCK"),
            ("SKU-JP-9043", "AirPods Max USB-C Midnight", "¥84,800", "LOW (4)"),
            ("SKU-JP-9044", "Magic Trackpad Black Multi-Touch", "¥21,800", "IN STOCK"),
        ]
        for (i, item) in items.enumerated() {
            let y = 112 + CGFloat(i) * 110
            let rect = CGRect(x: 56, y: y, width: 1168, height: 88)
            let path = CGPath(roundedRect: rect, cornerWidth: 10, cornerHeight: 10, transform: nil)
            cg.setFillColor(NSColor(srgbRed: 0.13, green: 0.16, blue: 0.24, alpha: 1).cgColor)
            cg.addPath(path)
            cg.fillPath()
            drawText(item.0, x: 82, y: y + 18, size: 13, weight: .bold, mono: true, color: NSColor(srgbRed: 0.45, green: 0.59, blue: 1.0, alpha: 1))
            drawText(item.1, x: 82, y: y + 44, size: 18, weight: .semibold, color: .white)
            drawText(item.2, x: 880, y: y + 32, size: 19, weight: .bold, mono: true, color: .white)
            drawText(item.3, x: 1060, y: y + 34, size: 14, weight: .bold, mono: true, color: NSColor(srgbRed: 0.20, green: 0.87, blue: 0.62, alpha: 1))
        }

        NSGraphicsContext.restoreGraphicsState()
        guard let png = rep.representation(using: .png, properties: [:]) else { return "" }
        return "data:image/png;base64," + png.base64EncodedString()
    }

    @Test("Device settings tab renders expanded Advanced hardware & WebGL controls cleanly")
    func deviceSettingsAdvancedHardwareAndWebglExpandedRendersCleanly() throws {
        let profileId = "prof-advanced-hw"
        let profile = Profile(
            id: profileId,
            name: "Custom GPU Lab",
            color: "#4f8ef7",
            geometry: WindowGeometry(maxWidth: 1920, maxHeight: 1080, minWidth: nil, minHeight: nil),
            settings: BrowserSettings(
                headless: false,
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
                acceptLanguages: "en-US,en;q=0.9",
                timezone: "America/New_York",
                homepage: "about:blank",
                autoAdjustFromProxyGeo: false,
                hideAutomation: true,
                hardwareConcurrency: 16,
                deviceMemory: 32,
                webglVendor: "Google Inc. (NVIDIA)",
                webglRenderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4080 Direct3D11 vs_5_0 ps_5_0, D3D11)",
                canvasNoise: true,
                audioNoise: false,
                clientRectsNoise: true,
                mediaDevicesSpoof: true,
                noiseSeed: 0xDEAD_BEEF,
                screenWidth: 2560,
                screenHeight: 1440,
                extraArgs: [],
                extensions: []
            ),
            createdAt: "2026-11-30T00:00:00Z",
            updatedAt: "2026-11-30T00:00:00Z"
        )
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-adv-hw-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        model.seedPreviewState(profiles: [profile])

        let view = ProfileDetailView(
            model: model,
            profileId: profileId,
            initialTab: .browser,
            initialShowAdvancedDevice: true
        )
        let darkImage = try capture(
            view.background(Palette.void).environment(\.colorScheme, .dark),
            width: 1080,
            height: 920,
            appearance: .darkAqua
        )
        #expect(try sampledColorCount(darkImage) >= 8)

        let lightImage = try capture(
            view.background(Palette.void).environment(\.colorScheme, .light),
            width: 1080,
            height: 920,
            appearance: .aqua
        )
        #expect(try sampledColorCount(lightImage) >= 8)
    }

    @Test("TaskRecipePopover renders all three progressive-disclosure levels cleanly")
    func taskRecipePopoverRendersAllThreeProgressiveDisclosureLevels() throws {
        let checkout = try #require(TaskRecipeCatalog.all.first { $0.id == "buy-cart-checkout" })
        let levels: [AnyView] = [
            AnyView(TaskRecipePopover(onApply: { _ in }, onDismiss: {})),
            AnyView(TaskRecipePopover(initialFamily: .buy, onApply: { _ in }, onDismiss: {})),
            AnyView(TaskRecipePopover(initialFamily: .buy, initialRecipe: checkout, onApply: { _ in }, onDismiss: {})),
        ]
        for view in levels {
            let dark = try capture(view.environment(\.colorScheme, .dark), width: 396, height: 424, appearance: .darkAqua)
            #expect(try sampledColorCount(dark) >= 5)
            let light = try capture(view.environment(\.colorScheme, .light), width: 396, height: 424, appearance: .aqua)
            #expect(try sampledColorCount(light) >= 5)
        }
    }

    @Test("Sidebar folders, WorkspaceOverview tags, TrialStrip, LicenseLoginView sheet, and AgentRunView render cleanly")
    func foldersTrialAndRunViewsRender() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-trackb-render-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        func demo(_ id: String, _ name: String, _ color: String, folder: String?, tags: [String]) -> Profile {
            Profile(
                id: id,
                name: name,
                color: color,
                geometry: WindowGeometry(maxWidth: 1440, maxHeight: 900, minWidth: 1024, minHeight: 700),
                settings: .default,
                createdAt: "2026-11-30T00:00:00Z",
                updatedAt: "2026-12-01T00:00:00Z",
                tags: tags,
                folder: folder
            )
        }

        let autofillApproval = PendingFillApprovalViewModel(
            id: "af-1",
            nonce: "nonce-123",
            presetId: "preset-card-1",
            presetAlias: "studio_visa",
            presetKind: "card",
            presetLabel: "Studio Visa",
            presetSummary: "Visa •••• 4242",
            tier: 3,
            profileId: "p-1",
            taskId: "t-autofill",
            origin: "https://shop.example.com",
            domFormHash: "hash-1",
            fields: [
                ProposedFillFieldModel(
                    fieldKey: "card_number",
                    label: "Card number",
                    selector: "#cc-num",
                    required: true,
                    maskedPreview: "•••• 4242",
                    selectedByDefault: true
                ),
            ],
            guardrails: [],
            hardBlocked: false,
            nonSubmitEnforced: true,
            createdAt: "2026-12-01T00:00:00Z",
            expiresAt: "2026-12-01T01:00:00Z"
        )

        var gateTask = AgentTaskView(
            id: "t-autofill",
            profileId: "p-1",
            state: "awaiting_human",
            task: "Complete checkout details using saved card",
            steps: [
                AgentStep(
                    index: 1,
                    action: AgentAction(action: "navigate", url: "https://shop.example.com", thought: "Opening checkout"),
                    outcome: "Loaded checkout form",
                    label: "Opened checkout",
                    elapsedMs: 320
                ),
            ],
            result: nil,
            error: nil,
            humanGate: HumanGateModel(
                kind: "autofill_approval",
                reason: "Approve filling Studio Visa into fields hosted by js.stripe.com",
                observedUrl: "https://shop.example.com/checkout",
                triggeredAt: "2026-12-01T00:00:00Z",
                leaseExpiresAt: "2026-12-01T01:00:00Z",
                timeoutPolicy: "pause"
            ),
            proofResults: nil,
            usage: TaskUsageViewModel(promptTokens: 420, completionTokens: 80, totalTokens: 500, estimatedCostUsd: 0.0012),
            createdAt: "2026-12-01T00:00:00Z",
            updatedAt: "2026-12-01T00:01:00Z"
        )
        gateTask.phase = "awaiting_human"

        model.seedPreviewState(
            profiles: [
                demo("p-1", "Berlin Research", "#6370F4", folder: "Client A", tags: ["research", "de"]),
                demo("p-2", "Berlin Checkout", "#22C55E", folder: "Client A", tags: ["checkout"]),
                demo("p-3", "Tokyo Storefront", "#F59E0B", folder: "Client B", tags: ["research"]),
                demo("p-4", "Scratch", "#94A3B8", folder: nil, tags: []),
            ],
            agentTasks: [gateTask],
            pendingFillApprovals: [autofillApproval],
            simulateRunningServer: true
        )

        let sidebarImg = try capture(
            CalmProfileSidebar(model: model, nav: .overview).background(Palette.deep).environment(\.colorScheme, .dark),
            width: 220, height: 720
        )
        #expect(try sampledColorCount(sidebarImg) > 20)

        let overviewImg = try capture(
            WorkspaceOverview(model: model, onNavigate: { _ in }).background(Palette.base).environment(\.colorScheme, .dark),
            width: 1080, height: 720
        )
        #expect(try sampledColorCount(overviewImg) > 30)

        let runImg = try capture(
            AgentRunView(model: model, profileId: "p-1", task: gateTask).padding(20).background(Palette.base).environment(\.colorScheme, .dark),
            width: 820, height: 520
        )
        #expect(try sampledColorCount(runImg) > 25)

        let now = Date()
        let stripImg = try capture(
            TrialStrip(expiresAt: now.addingTimeInterval(36 * 3600), now: { now }, onEnterKey: {})
                .background(Palette.base)
                .environment(\.colorScheme, .dark),
            width: 980, height: 56
        )
        #expect(try sampledColorCount(stripImg) > 10)

        let sheetImg = try capture(
            LicenseLoginView(model: model, presentedAsSheet: true)
                .background(Palette.void)
                .environment(\.colorScheme, .dark),
            width: 560, height: 700
        )
        #expect(try sampledColorCount(sheetImg) > 25)

        let vaultHubImg = try capture(
            ContentView(model: model, initialNav: .vaultLogins)
                .background(Palette.base)
                .environment(\.colorScheme, .dark),
            width: 1180, height: 760
        )
        #expect(try sampledColorCount(vaultHubImg) > 30)

        let agentsHubImg = try capture(
            ContentView(model: model, initialNav: .agents)
                .background(Palette.base)
                .environment(\.colorScheme, .dark),
            width: 1180, height: 760
        )
        #expect(try sampledColorCount(agentsHubImg) > 30)

        // Verify v17 Cognitive, Skill Library, Proactive Watchers & Multi-Agent Team Runs render cleanly across all 3 Agents tabs
        model.cognitiveOverview = CognitiveOverviewModel(
            memoryTiers: ThreeTierMemoryStatsModel(
                episodicRaw: 14,
                episodicUnconsolidated: 2,
                semanticFacts: 9,
                proceduralRecipes: 6,
                skillsActive: 3,
                lastConsolidatedAt: "2026-12-03T01:30:00Z"
            ),
            initiativeBudget: InitiativeBudgetSnapshotModel(
                dateUtc: "2026-12-03",
                actionsUsed: 3,
                dailyCap: 15,
                remaining: 12,
                blockedCount: 0,
                updatedAt: "2026-12-03T01:30:00Z"
            ),
            activeTriggersCount: 1,
            resumableCheckpointsCount: 1,
            recentOrchestrationsCount: 1
        )
        model.learnedSkills = [
            AgentSkillModel(
                id: "sk-1",
                name: "stark_price_lookup",
                version: 2,
                description: "Extract configurator pricing cleanly",
                useWhen: "configurator pricing",
                dontUseWhen: "checkout payment",
                originPattern: "https://starkfuture.com",
                parameters: [],
                recipeSteps: ["open configurator", "read summary"],
                guidancePrompt: "Read summary card before done.",
                sourceTaskId: nil,
                successCount: 5,
                failCount: 0,
                decayScore: 0.0,
                lastUsedAt: nil,
                createdAt: "2026-12-03T01:00:00Z",
                updatedAt: "2026-12-03T01:00:00Z"
            ),
        ]
        model.proactiveTriggers = [
            ProactiveTriggerModel(
                id: "tr-1",
                name: "Price Drop Monitor",
                profileId: "p-1",
                kind: "standing_goal",
                goalTemplate: "Check if Stark Varg EX drops below $12,500",
                enabled: true,
                cooldownSecs: 900,
                lastFiredAt: nil,
                fireCount: 2
            ),
        ]
        model.orchestrationRuns = [
            OrchestrationRunModel(
                id: "orch-1",
                profileId: "p-1",
                goal: "Compare Pro vs Enterprise tiers and verify refund policy",
                doneCriteria: "Verified pricing and refund window",
                state: "done",
                maxIterations: 3,
                iterationsUsed: 1,
                maxTokens: 24000,
                tokensUsed: 640,
                planDag: [],
                artifacts: [],
                arbiterNotes: [
                    OrchestrationArbiterNoteModel(
                        key: "shipping_fee",
                        contendingRoles: ["researcher", "operator"],
                        rationale: "Operator verified active promo",
                        resolvedAt: "2026-12-03T01:20:00Z"
                    ),
                ],
                finalResult: "Converged in 1 wave.",
                error: nil,
                createdAt: "2026-12-03T01:19:00Z",
                updatedAt: "2026-12-03T01:20:00Z"
            ),
        ]

        for tab in AgentsStudioTab.allCases {
            let tabImg = try capture(
                AgentsView(model: model, initialStudioTab: tab)
                    .background(Palette.base)
                    .environment(\.colorScheme, .dark),
                width: 1080, height: 860
            )
            #expect(try sampledColorCount(tabImg) > 25)
        }

        let launcherImg = try capture(
            TeamRunLauncherSheet(
                model: model,
                initialSeed: TeamRunStarterTemplate.presets.first?.seed,
                onLaunched: { _, _ in },
                onDismiss: {}
            )
            .environment(\.colorScheme, .dark),
            width: 680, height: 640
        )
        #expect(try sampledColorCount(launcherImg) > 25)

        let workbenchImg = try capture(
            TeamRunProcessReviewView(
                model: model,
                initialRun: model.orchestrationRuns[0],
                loadingTaskId: nil,
                onInspectBrowserTask: { _, _ in },
                onDismiss: {}
            )
            .background(Palette.panel)
            .environment(\.colorScheme, .dark),
            width: 820, height: 680
        )
        #expect(try sampledColorCount(workbenchImg) > 25)

        // Render Unified Run Inspector Drawer, Headless Ticker Strip, and Global Floating Capsule
        let drawerImg = try capture(
            UnifiedRunInspectorDrawer(
                model: model,
                item: .teamRun(model.orchestrationRuns[0]),
                onSelectItem: { _ in },
                onOpenFullReview: { _ in },
                onClose: {}
            )
            .background(Palette.panel)
            .environment(\.colorScheme, .dark),
            width: 420, height: 680
        )
        #expect(try sampledColorCount(drawerImg) > 25)

        let decoder = HollowWireCoding.makeDecoder()
        let liveHeadlessTask = try decoder.decode(
            AgentTaskView.self,
            from: Data("""
            {
              "id": "task-live-headless",
              "profile_id": "p-1",
              "state": "running",
              "task": "Verify live dashboard metrics invisibly",
              "steps": [],
              "result": null,
              "error": null,
              "human_gate": null,
              "proof_results": [],
              "headless": true,
              "created_at": "2026-12-04T08:00:00Z",
              "updated_at": "2026-12-04T08:00:01Z"
            }
            """.utf8)
        )
        model.replaceAgentTask(liveHeadlessTask)

        let tickerImg = try capture(
            HeadlessLiveTickerStrip(
                task: liveHeadlessTask,
                mirrorFrame: nil,
                steerInput: .constant(""),
                onExpandViewport: {},
                onShowWindow: {},
                onSteer: { _ in },
                onStop: {}
            )
            .padding(16)
            .background(Palette.base)
            .environment(\.colorScheme, .dark),
            width: 780, height: 120
        )
        #expect(try sampledColorCount(tickerImg) > 20)

        let capsuleImg = try capture(
            AgentLiveCapsuleOverlay(
                model: model,
                currentNav: .overview,
                onOpenAgents: {},
                onOpenProfile: { _ in }
            )
            .background(Palette.base)
            .environment(\.colorScheme, .dark),
            width: 520, height: 120
        )
        #expect(try sampledColorCount(capsuleImg) > 20)
        await Task.yield()
    }

    @Test @MainActor
    func structuredAgentVerdictViewRendersMarkdownTableAndWorkspaceFindings() async throws {
        let workspace = TaskWorkspaceModel(
            taskId: "t_verdict",
            profileId: "default",
            goal: "Compare pricing across stores",
            milestones: [WorkspaceMilestoneModel(label: "Gather prices", done: true)],
            entities: [
                WorkspaceEntityModel(
                    key: "Shipping",
                    value: "Free 2-day delivery",
                    sourceUrl: "https://example.com/shipping",
                    rawQuote: "Free 2-day delivery",
                    verified: true
                ),
            ],
            updatedAt: "2026-12-04T08:00:00Z"
        )
        let proofs = [
            ProofResultModel(passed: true, detail: "url_contains: example.com"),
        ]
        let sampleVerdict = """
        ### Verdict
        Found a lower price at **B&H Photo** ($949 USD) compared with the Apple Store ($999 USD).

        ### Key Findings & Evidence
        - **Cheapest Option**: $949 USD at B&H Photo
        - **Warranty**: Standard 1-year limited warranty included

        | Store | Price | Availability |
        | --- | --- | --- |
        | Apple Store | $999 | In Stock |
        | B&H Photo | $949 | In Stock |
        """

        for (name, scheme) in [("verdict-dark.png", ColorScheme.dark), ("verdict-light.png", ColorScheme.light)] {
            let appearance: NSAppearance.Name = scheme == .dark ? .darkAqua : .aqua
            let view = StructuredAgentVerdictView(
                title: "Final Verdict",
                promptGoal: "Compare pricing across stores",
                rawText: sampleVerdict,
                isError: false,
                workspace: workspace,
                proofResults: proofs
            )
            .padding(16)
            .background(Palette.base)
            .environment(\.colorScheme, scheme)

            let img = try capture(view, width: 640, height: 420, appearance: appearance)
            #expect(try sampledColorCount(img) > 20)
            try saveIfRequested(img, name: name)
        }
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
