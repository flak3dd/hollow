//
//  AppModel.swift
//  Hollow
//
//  The app's single source of truth.
//
//  It owns the server, mirrors the server's profile list, and remembers which
//  profiles this app launched so it can offer an accurate Stop control and —
//  more importantly — so it can stop them before the server goes away. The
//  server does not reap browsers on exit, so that ordering is the difference
//  between quitting cleanly and leaving a logged-in Chrome running with no
//  parent.
//

import Foundation
import Observation
import AppKit
@preconcurrency import UserNotifications

/// A transient message shown at the top of the window.
struct Banner: Identifiable, Equatable {
    enum Level: Equatable {
        case info, success, failure
    }

    /// Optional trailing action (e.g. Launch after a 409 not-running).
    struct Action: Equatable {
        let title: String
        /// Opaque token the UI maps to a handler (keeps Banner value-typed).
        let id: String
    }

    let id = UUID()
    let level: Level
    let text: String
    var action: Action? = nil
}

enum WorkspaceDataState: Equatable {
    case notLoaded, loading, loaded, failed
}

/// Right edge-to-edge Inspector Drawer lenses (`370pt`, toggled via `⌘I`, switched via `⌘1`–`⌘5`).
enum InspectorLens: String, CaseIterable, Hashable, Identifiable {
    case route
    case hardware
    case coherence
    case cookies
    case agentMemory

    var id: String { rawValue }

    var title: String {
        switch self {
        case .route: "Route"
        case .hardware: "Hardware"
        case .coherence: "Coherence"
        case .cookies: "Cookies"
        case .agentMemory: "Automation"
        }
    }

    var shortTitle: String {
        switch self {
        case .route: "Route"
        case .hardware: "Hardware"
        case .coherence: "Coherence"
        case .cookies: "Cookies"
        case .agentMemory: "Agent"
        }
    }

    var icon: String {
        switch self {
        case .route: "network"
        case .hardware: "cpu"
        case .coherence: "checkmark.shield"
        case .cookies: "tray.full"
        case .agentMemory: "brain.head.profile"
        }
    }

    var shortcut: String {
        switch self {
        case .route: "⌘1"
        case .hardware: "⌘2"
        case .coherence: "⌘3"
        case .cookies: "⌘4"
        case .agentMemory: "⌘5"
        }
    }

    init(tab: ProfileDetailTab) {
        switch tab {
        case .overview: self = .route
        case .browser: self = .hardware
        case .fingerprint: self = .coherence
        case .cookies: self = .cookies
        case .agent: self = .agentMemory
        }
    }

    var profileDetailTab: ProfileDetailTab {
        switch self {
        case .route: .overview
        case .hardware: .browser
        case .coherence: .fingerprint
        case .cookies: .cookies
        case .agentMemory: .agent
        }
    }
}

@MainActor
@Observable
final class AppModel {
    let server: ServerController

    private(set) var profiles: [Profile] = []
    private(set) var proxies: [ProxyView] = []
    private(set) var identities: [GeoIdentity] = []
    /// Whether the main workspace lists completed their latest refresh.
    private(set) var workspaceDataState: WorkspaceDataState = .notLoaded
    /// Recent archive export paths. Kept in memory and mirrored to
    /// `<dataRoot>/recent-archives.json` so Archives → Recent exports survives relaunch.
    private(set) var recentArchives: [ArchiveExport] = []
    /// Recent agent task descriptions (prompts). Mirrored to
    /// `<dataRoot>/agent-prompt-history.json` so Profile → Agent and the Agents hub
    /// can re-run past prompts after relaunch. Newest first; duplicates moved to front.
    private(set) var agentPromptHistory: [String] = []
    private(set) var skin: Skin = .default

    /// Profiles this app has running, mapped to the CDP port they came up on.
    private(set) var running: [String: Int] = [:]

    /// Profiles with a launch or stop in flight, so buttons can be disabled.
    private(set) var busy: Set<String> = []

    /// The last fingerprint report per profile, and which checks are in flight.
    ///
    /// Kept per profile rather than as one report because two profiles can be
    /// running at once with different proxies, and a single slot would overwrite
    /// one profile's answer with another's.
    private(set) var fingerprints: [String: FingerprintReport] = [:]
    private(set) var checkingFingerprint: Set<String> = []
    private(set) var coherenceReports: [String: CoherenceReport] = [:]
    private(set) var checkingCoherence: Set<String> = []
    private(set) var fixingCoherence: Set<String> = []
    private(set) var lastCoherenceFixes: [String: CoherenceFixResult] = [:]
    private(set) var purgingWafTokens: Set<String> = []
    private(set) var coherenceHistory: [String: [MatrixRunRow]] = [:]
    private(set) var proxyTestReports: [String: ProxyTestReport] = [:]

    /// Cookies loaded from a running profile, and which profiles have a load
    /// or import in flight.
    private(set) var cookies: [String: [CookieItem]] = [:]
    private(set) var loadingCookies: Set<String> = []
    private(set) var importingCookies: Set<String> = []
    private(set) var gradingCookies: Set<String> = []
    private(set) var cookieInspections: [String: CookieJarInspection] = [:]
    /// The last import report, so the UI can show what was skipped.
    private(set) var lastImportResult: [String: CookieImportResult] = [:]

    var banner: Banner?
    var selectedProfileId: String?
    /// Cmd/shift multi-select in the sidebar (batch stop/delete).
    var batchSelectedIds: Set<String> = []
    /// Anchor for shift-click range selection.
    var batchAnchorId: String?
    /// ContentView presents the create-profile sheet when true.
    var presentCreateProfile = false
    var presentPairiOSSheet = false
    /// ContentView presents the universal ⌘K Command Palette overlay when true.
    var presentCommandPalette = false
    /// ContentView presents the first-run tour when true (set once if never dismissed).
    var presentFirstRunTour = false
    /// ContentView observes this and selects the Agents sidebar item, then clears it.
    var pendingOpenAgentsHub = false
    /// Optional target sub-tab inside `AgentsView` when opening the Agents hub.
    var pendingAgentsStudioTab: AgentsStudioTab? = nil
    /// ContentView observes this and selects Preferences, then clears it.
    var pendingOpenPreferences = false
    /// ContentView observes this and opens the unified sidebar Vault hub at the requested tab.
    var pendingOpenVaultTab: NavItem? = nil
    /// Presents the compact per-profile AI Instructions & Rules sheet in `ProfileAgentPane`.
    var pendingPresentProfileRules = false
    /// Prefill for Profile → Agent composer; ProfileAgentPane consumes and clears.
    var pendingAgentPrompt: String?
    /// Profile id whose Agent subnav should open; ProfileDetailView consumes and clears.
    var pendingOpenProfileAgent: String?
    /// Target ProfileDetailTab requested from CommandDeck or CommandPalette; ProfileDetailView consumes and clears.
    var pendingProfileDetailTab: (profileId: String, tab: ProfileDetailTab)?
    /// Collapsible right edge-to-edge Inspector Drawer (`370pt`, toggled via `⌘I`).
    var inspectorOpen: Bool = false
    /// Active lens inside the right Inspector Drawer (`⌘1`–`⌘5`).
    var activeInspectorLens: InspectorLens = .route
    /// Optional full-canvas expansion for dense lenses (`Coherence` / `Cookies`) in the Split-Bench.
    var inspectorExpandedCanvas: Bool = false
    /// ContentView observes this to jump straight to the Multi-Session Fleet Operations Grid (`⌘0`).
    var pendingOpenFleetGrid: Bool = false
    /// ContentView observes this and opens a spreadsheet file picker.
    var pendingImportSheet: Bool = false
    /// ContentView observes this to open Settings → Help (`⌘?`).
    var pendingOpenHelp: Bool = false
    /// Incremented by menu bar `⌘I` so ContentView toggles or opens the Inspector Drawer.
    var pendingToggleInspectorSequence: Int = 0
    /// Target lens requested from menu bar `⌘1`–`⌘5`.
    var pendingInspectorLensJump: InspectorLens? = nil
    /// Sequence counter incremented by window-level `⌘S` so any active dirty draft (Profile, Proxy, Identity) commits.
    var saveDraftSequence: Int = 0

    func requestSaveActiveDraft() {
        saveDraftSequence &+= 1
    }
    /// Profile id queued for destructive delete confirmation in `ContentView`.
    var pendingDeleteProfileId: String? = nil
    /// Proxy id whose editor ProxiesView should open with the password field
    /// focused. Set when a launch is blocked by a stored password that no longer
    /// opens; ProxiesView consumes and clears.
    var pendingFixProxyId: String?
    var logRevision: Int = 0

    /// Profile id whose detail draft differs from the saved spec, if any.
    /// ProfileDetailView reports this so nav/quit can confirm discard.
    private(set) var dirtyProfileDraftId: String?
    /// Latest valid unsaved spec for `dirtyProfileDraftId`, auto-saved before
    /// launching from any entry point (sidebar, context menu, cookies tab).
    /// Marked `@ObservationIgnored` so keystroke updates inside ProfileDetailView
    /// do not invalidate `ContentView` and drop `NSTextField`/`NSTextView` focus.
    @ObservationIgnored private(set) var dirtyProfileDraftSpec: ProfileSpec?
    /// True while ProxiesView or IdentitiesView holds unsaved draft edits.
    private(set) var hasDirtyProxyDraft = false
    private(set) var hasDirtyIdentityDraft = false

    // MARK: - License & App Sign-In

    /// Whether this model should read/write the user's macOS Keychain.
    /// True for the real app data root; false for isolated temp-dir tests.
    private let useSystemKeychain: Bool
    /// In-memory key fallback used when `useSystemKeychain` is false (unit tests).
    private var inMemoryAccessKey: String?
    /// Verified active license session, or nil when sign-in is required.
    private(set) var licenseSession: LicenseSession?
    /// True while an online `/api/license/verify` call is in flight.
    private(set) var verifyingLicense = false
    /// Human-readable error shown on the login gate or after revocation.
    private(set) var licenseError: String?
    /// Prefills the email field after sign-out or session expiry.
    private(set) var lastAttemptedLicenseEmail: String?

    var isLicensed: Bool {
        licenseSession?.isWithinOfflineGracePeriod == true
    }

    // MARK: - Free Trial

    /// Earliest known trial start (Keychain, data root and server merged).
    private(set) var trialRecord: TrialRecord?
    /// Keychain stand-in when `useSystemKeychain` is false (unit tests).
    private var inMemoryTrialRecord: TrialRecord?
    private(set) var startingTrial = false
    /// Injected so tests can move the clock; the app uses the real time.
    var now: () -> Date = { Date() }
    /// Hash of this Mac's hardware UUID; tests pass a fixed value.
    var trialDeviceId: () -> String = { DeviceIdentity.trialDeviceId() }

    var trialState: TrialState {
        TrialPolicy.state(record: trialRecord, now: now())
    }

    /// The workspace opens for a verified licence or a running free trial.
    /// After the trial ends the gate asks for a purchase or an Access Key;
    /// profiles and data are left exactly as they were.
    var canUseApp: Bool {
        isLicensed || trialState.isActive
    }

    /// Injection keeps previews and UI tests away from the user's real data
    /// directory while preserving the normal application default.
    init(server: ServerController = ServerController(), useSystemKeychain: Bool? = nil) {
        self.server = server
        let noKeychainEnv = ["1", "true", "yes", "on"].contains(
            ProcessInfo.processInfo.environment["HOLLOW_NO_KEYCHAIN"]?
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .lowercased() ?? ""
        )
        self.useSystemKeychain = useSystemKeychain
            ?? (!noKeychainEnv && server.dataRoot.standardizedFileURL == ServerController.defaultDataRoot().standardizedFileURL)
        recentArchives = Self.loadRecentArchives(from: server.dataRoot)
        agentPromptHistory = Self.loadAgentPromptHistory(from: server.dataRoot)

        // Restore cached verified license only if both metadata and sealed key exist.
        if let saved = LicensePersistence.load(from: server.dataRoot) {
            lastAttemptedLicenseEmail = saved.email
            let storedKey = self.useSystemKeychain
                ? LicenseKeychain.load(in: server.dataRoot)
                : inMemoryAccessKey
            if let key = storedKey, !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                if saved.isWithinOfflineGracePeriod {
                    licenseSession = saved
                } else {
                    licenseError = "Please sign in or connect to the internet to re-verify your Hollow Access Key."
                }
            }
        }

        if licenseSession == nil {
            loadTrialRecord()
        }

        server.onUnexpectedExit = { [weak self] message in
            guard let self else { return }
            self.running.removeAll()
            self.busy.removeAll()
            self.checkingFingerprint.removeAll()
            self.loadingCookies.removeAll()
            self.importingCookies.removeAll()
            self.cleanupAgentTasks()
            self.banner = Banner(level: .failure, text: message)
        }
    }

    @discardableResult
    func signInWithLicense(
        email: String,
        accessKey: String,
        verifyEndpoint: URL = LicenseClient.defaultVerifyURL,
        session: URLSession = .shared
    ) async -> Bool {
        let normEmail = LicenseClient.normalizeEmail(email)
        let normKey = LicenseClient.normalizeAccessKey(accessKey)
        lastAttemptedLicenseEmail = normEmail
        licenseError = nil

        guard LicenseClient.isValidEmail(normEmail) else {
            licenseError = LicenseError.invalidEmail.localizedDescription
            return false
        }
        guard LicenseClient.isValidAccessKeyFormat(normKey) else {
            licenseError = LicenseError.invalidKeyFormat.localizedDescription
            return false
        }

        verifyingLicense = true
        defer { verifyingLicense = false }

        do {
            let reply = try await LicenseClient.verify(
                email: normEmail,
                accessKey: normKey,
                endpoint: verifyEndpoint,
                session: session
            )
            guard reply.valid else {
                licenseError = reply.message ?? "Your Access Key could not be verified (\(reply.status))."
                return false
            }

            if useSystemKeychain {
                _ = LicenseKeychain.save(normKey, in: server.dataRoot)
            } else {
                inMemoryAccessKey = normKey
            }

            let prefix = reply.keyPrefix ?? String(normKey.prefix(8))
            let verifiedSession = LicenseSession(
                email: normEmail,
                keyPrefix: prefix,
                plan: reply.plan ?? "hollow-macos",
                status: reply.status,
                customerEmailMasked: reply.customerEmailMasked,
                currentPeriodEnd: reply.currentPeriodEnd,
                cancelAtPeriodEnd: reply.cancelAtPeriodEnd ?? false,
                lastVerifiedAt: Date()
            )
            licenseSession = verifiedSession
            LicensePersistence.save(verifiedSession, in: server.dataRoot)
            banner = Banner(level: .success, text: "Signed in as \(normEmail) (\(prefix)…).")

            let autoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer) as? Bool ?? true
            if autoStart && !serverState.isRunning {
                await startServer()
            }
            return true
        } catch {
            licenseError = error.localizedDescription
            return false
        }
    }

    /// Re-verifies the stored Keychain Access Key against hollowbrowser.com.
    /// Network outages honor the 7-day offline grace window; explicit server
    /// revocations immediately sign out and stop the local server.
    func verifyStoredLicenseInBackground(
        interactive: Bool = false,
        verifyEndpoint: URL = LicenseClient.defaultVerifyURL,
        session: URLSession = .shared
    ) async {
        guard let current = licenseSession else { return }
        let storedKey = useSystemKeychain
            ? LicenseKeychain.load(in: server.dataRoot)
            : inMemoryAccessKey
        guard let key = storedKey, !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            await signOutLicense(reason: "Stored Access Key was missing. Please sign in again.")
            return
        }

        verifyingLicense = true
        defer { verifyingLicense = false }

        do {
            let reply = try await LicenseClient.verify(
                email: current.email,
                accessKey: key,
                endpoint: verifyEndpoint,
                session: session
            )
            if reply.valid {
                let refreshed = LicenseSession(
                    email: current.email,
                    keyPrefix: reply.keyPrefix ?? current.keyPrefix,
                    plan: reply.plan ?? current.plan,
                    status: reply.status,
                    customerEmailMasked: reply.customerEmailMasked ?? current.customerEmailMasked,
                    currentPeriodEnd: reply.currentPeriodEnd ?? current.currentPeriodEnd,
                    cancelAtPeriodEnd: reply.cancelAtPeriodEnd ?? current.cancelAtPeriodEnd,
                    lastVerifiedAt: Date()
                )
                licenseSession = refreshed
                LicensePersistence.save(refreshed, in: server.dataRoot)
                if interactive {
                    banner = Banner(level: .success, text: "Access Key verified (\(refreshed.keyPrefix)… · \(refreshed.status)).")
                }
            } else {
                await signOutLicense(
                    reason: reply.message ?? "Your Hollow Access Key is no longer active (\(reply.status))."
                )
            }
        } catch {
            if interactive {
                banner = Banner(level: .failure, text: error.localizedDescription)
            } else if !current.isWithinOfflineGracePeriod {
                await signOutLicense(
                    reason: "Offline grace period expired. Connect to the internet to verify your Access Key."
                )
            }
        }
    }

    private func loadTrialRecord() {
        let keychainCopy = useSystemKeychain ? TrialKeychain.load() : inMemoryTrialRecord
        trialRecord = TrialPolicy.merge([TrialPersistence.load(from: server.dataRoot), keychainCopy])
        if trialRecord != nil { touchTrial() }
    }

    private func persistTrial(_ record: TrialRecord, updateBackup: Bool = true) {
        trialRecord = record
        TrialPersistence.save(record, in: server.dataRoot)
        if useSystemKeychain {
            if updateBackup {
                TrialKeychain.save(record)
            }
        } else {
            inMemoryTrialRecord = record
        }
    }

    /// Moves lastSeenAt forward (never back), so a rolled-back clock can't
    /// buy extra trial time.
    func touchTrial() {
        guard !isLicensed, var record = trialRecord else { return }
        let current = now()
        guard current > record.lastSeenAt else { return }
        record.lastSeenAt = current
        persistTrial(record, updateBackup: false)
    }

    /// Starts the free trial (`TrialPolicy.trialDays` days) (no card). The local start is written first so
    /// the trial works offline; the server's first-seen time for this Mac then
    /// wins if it is earlier, which is what stops a reinstall restarting it.
    @discardableResult
    func startTrial(
        endpoint: URL = TrialClient.defaultStartURL,
        session: URLSession = .shared
    ) async -> Bool {
        guard !isLicensed else { return true }
        startingTrial = true
        defer { startingTrial = false }
        if trialRecord == nil {
            let start = now()
            persistTrial(TrialRecord(startedAt: start, lastSeenAt: start))
        }
        await syncTrialWithServer(endpoint: endpoint, session: session)
        guard trialState.isActive else {
            licenseError = "The free trial on this Mac has already ended. Buy Hollow or enter your Access Key to continue."
            return false
        }
        licenseError = nil
        if case let .active(expiresAt) = trialState {
            banner = Banner(
                level: .success,
                text: "Free trial started: \(TrialPolicy.remainingLabel(until: expiresAt, now: now()))."
            )
        }
        let autoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer) as? Bool ?? true
        if autoStart && !serverState.isRunning {
            await startServer()
        }
        return true
    }

    /// Best effort: offline or a server error keeps the local record.
    func syncTrialWithServer(
        endpoint: URL = TrialClient.defaultStartURL,
        session: URLSession = .shared
    ) async {
        guard let local = trialRecord, !isLicensed else { return }
        guard let reply = try? await TrialClient.start(
            deviceId: trialDeviceId(),
            endpoint: endpoint,
            session: session
        ), let serverStart = reply.startedDate else { return }
        let serverSeen = reply.serverDate ?? now()
        guard let merged = TrialPolicy.merge([
            local,
            // The server's clock counts as a sighting, so winding the Mac's
            // clock back doesn't extend the trial while online.
            TrialRecord(startedAt: serverStart, lastSeenAt: serverSeen),
        ]) else { return }
        if merged != local { persistTrial(merged) }
    }

    /// Called on a timer while the workspace is open. When the trial runs out
    /// the browsers and server stop and the gate appears; nothing is deleted.
    func enforceTrial() async {
        guard !isLicensed else { return }
        touchTrial()
        guard trialRecord != nil, !trialState.isActive else { return }
        if licenseError == nil {
            licenseError = "Your \(TrialPolicy.trialDays)-day free trial has ended. Your profiles and data are kept. Buy Hollow or enter your Access Key to continue."
        }
        if serverState.isRunning {
            await shutdown()
        }
    }

    func signOutLicense(reason: String? = nil) async {
        if let email = licenseSession?.email {
            lastAttemptedLicenseEmail = email
        }
        await shutdown()
        if useSystemKeychain {
            LicenseKeychain.delete(in: server.dataRoot)
        } else {
            inMemoryAccessKey = nil
        }
        LicensePersistence.delete(in: server.dataRoot)
        licenseSession = nil
        licenseError = reason
    }

    var serverState: ServerState { server.state }

    var hasCurrentWorkspaceData: Bool {
        serverState.isRunning && workspaceDataState == .loaded
    }

    var selectedProfile: Profile? {
        profiles.first { $0.id == selectedProfileId }
    }

    #if DEBUG
    /// Populates in-memory state for deterministic UI snapshot tests without
    /// spawning `hollow-api`.
    func seedPreviewState(
        profiles: [Profile],
        proxies: [ProxyView] = [],
        identities: [GeoIdentity] = [],
        running: [String: Int] = [:],
        agentConfig: AgentConfigView? = nil,
        agentConfigHealth: AgentConfigHealth? = nil,
        agentTasks: [AgentTaskView] = [],
        fingerprints: [String: FingerprintReport] = [:],
        coherenceReports: [String: CoherenceReport] = [:],
        lastCoherenceFixes: [String: CoherenceFixResult] = [:],
        cookies: [String: [CookieItem]] = [:],
        cookieInspections: [String: CookieJarInspection] = [:],
        agentMirrorFrames: [String: AgentMirrorFrameModel] = [:],
        harnessStatus: HarnessStatusViewModel? = nil,
        autofillPresets: [AutofillPresetViewModel] = [],
        pendingFillApprovals: [PendingFillApprovalViewModel] = [],
        autofillReceipts: [AutofillReceiptViewModel] = [],
        simulateRunningServer: Bool = false,
        inspectorOpen: Bool? = nil,
        activeInspectorLens: InspectorLens? = nil,
        inspectorExpandedCanvas: Bool? = nil,
        batchSelectedIds: Set<String>? = nil
    ) {
        self.profiles = profiles
        self.proxies = proxies
        self.identities = identities
        self.running = running
        self.agentConfig = agentConfig
        self.agentConfigHealth = agentConfigHealth
        self.agentTasks = agentTasks
        self.fingerprints = fingerprints
        self.coherenceReports = coherenceReports
        self.lastCoherenceFixes = lastCoherenceFixes
        self.cookies = cookies
        self.cookieInspections = cookieInspections
        self.agentMirrorFrames = agentMirrorFrames
        self.harnessStatus = harnessStatus
        self.autofillPresets = autofillPresets
        self.pendingFillApprovals = pendingFillApprovals
        self.autofillReceipts = autofillReceipts
        self.workspaceDataState = .loaded
        self.selectedProfileId = profiles.first?.id
        if let inspectorOpen { self.inspectorOpen = inspectorOpen }
        if let activeInspectorLens { self.activeInspectorLens = activeInspectorLens }
        if let inspectorExpandedCanvas { self.inspectorExpandedCanvas = inspectorExpandedCanvas }
        if let batchSelectedIds { self.batchSelectedIds = batchSelectedIds }
        self.licenseSession = LicenseSession(
            email: "preview@hollowbrowser.com",
            keyPrefix: "HLW-PRVW",
            plan: "hollow-macos",
            status: "active",
            customerEmailMasked: "p***@hollowbrowser.com",
            currentPeriodEnd: nil,
            cancelAtPeriodEnd: false,
            lastVerifiedAt: Date()
        )
        if simulateRunningServer {
            self.server.seedRunningForPreview()
        }
    }
    #endif

    // MARK: - Server

    func startServer() async {
        await server.start()
        switch server.state {
        case .running:
            banner = Banner(level: .success, text: "Server running.")
            await refresh()
            // Tasks live in hollow-api; UI only mirrors. Reattach after (re)start.
            await syncAgentTasksFromServer()
        case let .failed(reason):
            banner = Banner(level: .failure, text: reason)
        default:
            break
        }
    }

    /// Stops every browser this app launched, then the server.
    ///
    /// The order is the whole point: SIGINT-ing the server while a browser is
    /// still up strands it, and the user has no way back to it.
    func stopServer() async {
        await stopAllBrowsers()
        cleanupAgentTasks()
        await server.stop()
        running.removeAll()
        banner = Banner(level: .info, text: "Server stopped.")
    }

    /// Ordered stop then start — for binary/token swaps without quitting the app.
    func restartServer() async {
        let wasRunning = serverState.isRunning
        if wasRunning {
            await stopAllBrowsers()
            cleanupAgentTasks()
            await server.stop()
            running.removeAll()
        }
        await server.start()
        switch server.state {
        case .running:
            banner = Banner(level: .success, text: wasRunning ? "Server restarted." : "Server running.")
            await refresh()
            await syncAgentTasksFromServer()
        case let .failed(reason):
            banner = Banner(level: .failure, text: reason)
        default:
            break
        }
    }

    // MARK: - Refreshing

    func refresh() async {
        guard let api = server.api else {
            workspaceDataState = serverState.isRunning ? .failed : .notLoaded
            profiles = []
            proxies = []
            identities = []
            running.removeAll()
            return
        }
        workspaceDataState = .loading
        do {
            async let fetchedProfiles = api.listProfiles()
            async let fetchedProxies = api.listProxies()
            async let fetchedIdentities = api.listIdentities()
            profiles = try await fetchedProfiles
            proxies = try await fetchedProxies
            identities = (try? await fetchedIdentities) ?? identities
            if let skin = try? await api.getSkin() { self.skin = skin }
            if let cfg = try? await api.getAgentConfig() { self.agentConfig = cfg }
            if let probes = try? await api.listProxyProbes() {
                for (id, report) in probes {
                    proxyTestReports[id] = report
                }
            }
            await syncRunningFromServer()
            for port in running.values {
                server.noteBrowserLaunched(onDebugPort: port)
            }
            syncSelection()
            workspaceDataState = .loaded
        } catch {
            workspaceDataState = .failed
            report(error, doing: "load your data")
        }
    }

    /// Reconciles `running` and `server.browserPorts` with the server's live
    /// browser registry (`GET /running`), so browsers started by Agent tasks or
    /// MCP — or closed directly in Chrome — stay in sync with the UI.
    func syncRunningFromServer() async {
        guard let api = server.api, let live = try? await api.listRunning() else { return }
        let previousIds = Set(running.keys)
        let currentIds = Set(live.keys)
        for id in previousIds.subtracting(currentIds) {
            forgetBrowser(for: id)
        }
        for (id, port) in live {
            let wasRunning = running[id] != nil
            running[id] = port
            server.noteBrowserLaunched(onDebugPort: port)
            if !wasRunning, cookies[id] == nil, let listed = try? await api.listCookies(profileId: id) {
                cookies[id] = listed
            }
        }
    }

    private func syncSelection() {
        if let selectedProfileId, profiles.contains(where: { $0.id == selectedProfileId }) { return }
        selectedProfileId = profiles.first?.id
    }

    // MARK: - Profiles

    func select(_ profile: Profile) {
        selectedProfileId = profile.id
    }

    /// Open a profile's Agent tab, optionally prefilling the composer prompt.
    func openProfileAgent(profileId: String, prompt: String? = nil) {
        if let prompt {
            let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
            pendingAgentPrompt = trimmed.isEmpty ? nil : trimmed
        }
        pendingOpenProfileAgent = profileId
        selectedProfileId = profileId
    }

    /// Open a profile directly at a specific pipeline stage / detail tab.
    func openProfileStage(profileId: String, tab: ProfileDetailTab) {
        if tab == .agent {
            pendingOpenProfileAgent = profileId
            inspectorExpandedCanvas = false
        } else {
            activeInspectorLens = InspectorLens(tab: tab)
            inspectorOpen = true
            inspectorExpandedCanvas = false
        }
        pendingProfileDetailTab = (profileId: profileId, tab: tab)
        selectedProfileId = profileId
    }

    /// Toggle the collapsible 370pt Right Inspector Drawer (`⌘I`).
    func toggleInspector() {
        inspectorOpen.toggle()
        if !inspectorOpen {
            inspectorExpandedCanvas = false
        }
    }

    /// Open a specific Inspector Drawer lens (`⌘1`–`⌘4`), or present Profile Rules for `.agentMemory`.
    func openInspector(lens: InspectorLens, expanded: Bool = false) {
        if lens == .agentMemory {
            pendingPresentProfileRules = true
            return
        }
        activeInspectorLens = lens
        inspectorOpen = true
        inspectorExpandedCanvas = expanded
    }

    func openAgentsHub(tab: AgentsStudioTab = .activity) {
        pendingAgentsStudioTab = tab
        pendingOpenAgentsHub = true
    }

    func openVaultHub(tab: NavItem = .vaultLogins) {
        pendingOpenVaultTab = tab
    }

    /// Toggle the universal ⌘K Command Palette overlay.
    func toggleCommandPalette() {
        presentCommandPalette.toggle()
    }

    func noteProfileDraftDirty(profileId: String, dirty: Bool, spec: ProfileSpec? = nil) {
        if dirty {
            if dirtyProfileDraftId != profileId {
                dirtyProfileDraftId = profileId
            }
            dirtyProfileDraftSpec = spec
        } else if dirtyProfileDraftId == profileId {
            dirtyProfileDraftId = nil
            dirtyProfileDraftSpec = nil
        }
    }

    func noteProxyDraftDirty(_ dirty: Bool) {
        hasDirtyProxyDraft = dirty
    }

    func noteIdentityDraftDirty(_ dirty: Bool) {
        hasDirtyIdentityDraft = dirty
    }

    var hasDirtyProfileDraft: Bool { dirtyProfileDraftId != nil }
    var hasAnyDirtyDraft: Bool { hasDirtyProfileDraft || hasDirtyProxyDraft || hasDirtyIdentityDraft }

    /// Stops every live browser without stopping the API server.
    func stopAllLiveBrowsers() async {
        let count = running.count
        guard server.api != nil else {
            banner = Banner(level: .failure, text: "Could not request browser stops because the server is unavailable.")
            return
        }
        await stopAllBrowsers()
        if count > 0 {
            banner = Banner(level: .info, text: "Attempted to stop \(count) tracked browser\(count == 1 ? "" : "s"). Failures may not be reported; check server status and logs.")
        }
    }

    /// Opens the create-profile dialog (C10). Prefer this over inventing a name silently.
    func requestCreateProfile() {
        guard serverState.isRunning else { return }
        presentCreateProfile = true
    }

    /// Instant create with a unique default name (kept for empty-state fallbacks).
    func createProfile() async {
        await createProfile(
            name: uniqueName(basedOn: "New profile"),
            color: nil,
            proxyId: nil
        )
    }

    @discardableResult
    func createProfile(
        name: String,
        color: String?,
        proxyId: String?,
        homepage: String? = nil,
        identityId: String? = nil,
        hardwarePreset: HardwareFootprintPreset? = nil,
        agentPresence: AgentPresenceMode = .whisper
    ) async -> Profile? {
        guard let api = server.api else { return nil }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = trimmed.isEmpty ? uniqueName(basedOn: "New profile") : uniqueName(basedOn: trimmed)
        var settings = BrowserSettings.default
        settings.agentPresence = agentPresence
        if let homepage {
            let trimmedHomepage = homepage.trimmingCharacters(in: .whitespacesAndNewlines)
            settings.homepage = trimmedHomepage.isEmpty ? nil : trimmedHomepage
        }
        var geometry = WindowGeometry(maxWidth: nil, maxHeight: nil, minWidth: nil, minHeight: nil)
        if let hardwarePreset {
            hardwarePreset.apply(to: &settings, geometry: &geometry, enableNoise: false)
        }
        let spec = ProfileSpec(
            name: finalName,
            color: color,
            geometry: (geometry.maxWidth == nil && geometry.maxHeight == nil) ? nil : geometry,
            settings: settings,
            proxyId: proxyId,
            identityId: identityId
        )
        do {
            let created = try await api.createProfile(spec)
            await refresh()
            selectedProfileId = created.id
            clearBatchSelection()
            banner = Banner(level: .success, text: "Created \(created.name).")
            return created
        } catch {
            report(error, doing: "create that profile")
            return nil
        }
    }

    // MARK: - Batch selection

    func clearBatchSelection() {
        batchSelectedIds = []
        batchAnchorId = nil
    }

    func setBatchSelection(_ ids: Set<String>, anchor: String?) {
        batchSelectedIds = ids
        batchAnchorId = anchor
    }

    func toggleBatchSelection(id: String) {
        if batchSelectedIds.contains(id) {
            batchSelectedIds.remove(id)
        } else {
            batchSelectedIds.insert(id)
        }
        batchAnchorId = id
    }

    /// Launches all selected stopped profiles sequentially without blocking on one failure.
    func launchProfiles(ids: Set<String>, themed: Bool = false) async {
        guard server.api != nil else {
            banner = Banner(level: .failure, text: "Start the local server before launching profiles.")
            return
        }
        let targets = profiles.filter { ids.contains($0.id) && running[$0.id] == nil }
        guard !targets.isEmpty else {
            banner = Banner(level: .info, text: "All selected profiles are already running.")
            return
        }
        for profile in targets {
            await launch(profileId: profile.id, themed: themed)
        }
    }

    /// Runs 10-gate coherence audits across the selected profiles.
    func auditCoherenceBatch(ids: Set<String>) async {
        guard server.api != nil else {
            banner = Banner(level: .failure, text: "Start the local server to audit coherence.")
            return
        }
        let targets = profiles.filter { ids.contains($0.id) }
        guard !targets.isEmpty else { return }
        for profile in targets {
            await auditCoherence(profileId: profile.id)
        }
        banner = Banner(
            level: .success,
            text: "Completed coherence audits for \(targets.count) profile\(targets.count == 1 ? "" : "s")."
        )
    }

    /// Dispatches an autonomous mission prompt in parallel across all selected profiles.
    func dispatchBatchMission(ids: Set<String>, prompt: String) async {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        guard server.api != nil else {
            banner = Banner(level: .failure, text: "Start the local server to dispatch fleet missions.")
            return
        }
        let targets = profiles.filter { ids.contains($0.id) }
        guard !targets.isEmpty else { return }
        for profile in targets {
            await startAgentTask(
                profileId: profile.id,
                task: trimmed,
                url: nil,
                maxSteps: nil,
                credentials: [],
                requireActionApproval: false
            )
        }
        banner = Banner(
            level: .success,
            text: "Dispatched autonomous mission to \(targets.count) profile\(targets.count == 1 ? "" : "s")."
        )
    }

    /// Stops only the given profile ids that are currently live.
    func stopProfiles(ids: Set<String>) async {
        guard let api = server.api else { return }
        let live = ids.filter { running[$0] != nil }
        guard !live.isEmpty else {
            banner = Banner(level: .info, text: "None of the selected profiles are running.")
            return
        }
        for id in live {
            busy.insert(id)
            _ = try? await api.stop(profileId: id)
            forgetBrowser(for: id)
            busy.remove(id)
        }
        banner = Banner(
            level: .info,
            text: "Stopped \(live.count) browser\(live.count == 1 ? "" : "s")."
        )
    }

    /// Deletes the given profiles (stops live ones first). Caller confirms.
    func deleteProfiles(ids: Set<String>) async {
        guard let api = server.api else { return }
        var deleted = 0
        for id in ids {
            guard let profile = profiles.first(where: { $0.id == id }) else { continue }
            busy.insert(id)
            defer { busy.remove(id) }
            if running[id] != nil {
                _ = try? await api.stop(profileId: id)
                forgetBrowser(for: id)
            }
            do {
                try await api.deleteProfile(id: id)
                noteProfileDraftDirty(profileId: id, dirty: false)
                if pendingDeleteProfileId == id {
                    pendingDeleteProfileId = nil
                }
                deleted += 1
                _ = profile
            } catch {
                report(error, doing: "delete \(profile.name)")
                await refresh()
                return
            }
        }
        clearBatchSelection()
        await refresh()
        if deleted > 0 {
            banner = Banner(
                level: .info,
                text: "Deleted \(deleted) profile\(deleted == 1 ? "" : "s")."
            )
        }
    }

    /// Moves profiles into a folder (nil = unfiled). Works on running profiles
    /// too: a folder changes nothing about the browser.
    func moveProfiles(_ ids: Set<String>, toFolder folder: String?) async {
        let target = folder.flatMap(ProfileOrganisation.cleanFolder)
        let targetIds = profiles.filter { ids.contains($0.id) }.map(\.id)
        var changed = 0
        for id in targetIds {
            guard let profile = profiles.first(where: { $0.id == id }), profile.folder != target else { continue }
            var draft = ProfileDraft(profile: profile)
            draft.folder = target
            if await save(profileId: id, spec: draft.spec) { changed += 1 }
        }
        banner = Banner(level: .success, text: "Moved \(changed) profile\(changed == 1 ? "" : "s") to \(target ?? "Unfiled").")
    }

    /// Adds or removes one tag on several profiles.
    func setTag(_ tag: String, on ids: Set<String>, present: Bool) async {
        guard let clean = ProfileOrganisation.parseTags(tag).first else { return }
        let targetIds = profiles.filter { ids.contains($0.id) }.map(\.id)
        var changed = 0
        for id in targetIds {
            guard let profile = profiles.first(where: { $0.id == id }) else { continue }
            let next = present
                ? ProfileOrganisation.normalizeTags(profile.tags + [clean])
                : profile.tags.filter { $0.lowercased() != clean.lowercased() }
            guard next != profile.tags else { continue }
            var draft = ProfileDraft(profile: profile)
            draft.tags = next
            if await save(profileId: id, spec: draft.spec) { changed += 1 }
        }
        banner = Banner(level: .success, text: "\(present ? "Tagged" : "Untagged") \(changed) profile\(changed == 1 ? "" : "s") \(present ? "with" : "from") \(clean).")
    }

    /// Client-side clone: create a new profile from an existing one's spec.
    func duplicateProfile(id: String) async {
        guard let api = server.api, let profile = profiles.first(where: { $0.id == id }) else { return }
        let draft = ProfileDraft(profile: profile)
        var spec = draft.spec
        var clonedSettings = spec.settings
        if clonedSettings?.canvasNoise == true
            || clonedSettings?.audioNoise == true
            || clonedSettings?.clientRectsNoise == true
            || clonedSettings?.mediaDevicesSpoof == true
            || clonedSettings?.noiseSeed != nil
        {
            clonedSettings?.noiseSeed = HardwareFootprintPreset.randomSeed()
        }
        spec = ProfileSpec(
            name: uniqueName(basedOn: "\(profile.name) copy"),
            color: spec.color,
            geometry: spec.geometry,
            settings: clonedSettings,
            proxyId: spec.proxyId,
            identityId: spec.identityId
        )
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            let created = try await api.createProfile(spec)
            await refresh()
            selectedProfileId = created.id
            banner = Banner(level: .success, text: "Duplicated as \(created.name).")
        } catch {
            report(error, doing: "duplicate that profile")
        }
    }

    /// Writes a spec. Every field is sent, because the server replaces rather
    /// than merges: an omitted key would come back as the default, not as what
    /// it was.
    @discardableResult
    func save(profileId: String, spec: ProfileSpec) async -> Bool {
        guard let api = server.api else { return false }
        busy.insert(profileId)
        defer { busy.remove(profileId) }
        do {
            let updated = try await api.updateProfile(id: profileId, spec: spec)
            await refresh()
            selectedProfileId = updated.id
            noteProfileDraftDirty(profileId: profileId, dirty: false)
            banner = Banner(level: .success, text: "Saved \(updated.name).")
            return true
        } catch {
            report(error, doing: "save that profile")
            return false
        }
    }

    func requestDeleteProfile(id: String) {
        guard profiles.contains(where: { $0.id == id }) else { return }
        pendingDeleteProfileId = id
    }

    func deleteProfile(id: String) async {
        guard let api = server.api, let profile = profiles.first(where: { $0.id == id }) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            if running[id] != nil {
                _ = try? await api.stop(profileId: id)
                forgetBrowser(for: id)
            }
            try await api.deleteProfile(id: id)
            noteProfileDraftDirty(profileId: id, dirty: false)
            if pendingDeleteProfileId == id {
                pendingDeleteProfileId = nil
            }
            await refresh()
            banner = Banner(level: .info, text: "Deleted \(profile.name).")
        } catch {
            report(error, doing: "delete that profile")
        }
    }

    private func uniqueName(basedOn base: String) -> String {
        let existing = Set(profiles.map { $0.name })
        guard existing.contains(base) else { return base }
        var n = 2
        while existing.contains("\(base) \(n)") { n += 1 }
        return "\(base) \(n)"
    }

    // MARK: - Proxies

    /// Creates or replaces a proxy from a draft.
    ///
    /// The draft decides whether it is an insert or an update, so the editor
    /// only has to hand over one thing. `fixingCredentials` says this save is
    /// the remedy for a launch 409 ("re-enter that proxy's password"), which
    /// the editor knows because the 409 deep-linked it here; when set, and a
    /// profile is selected, the success banner offers to relaunch that profile
    /// rather than making the user find its Launch button again.
    @discardableResult
    func save(_ draft: ProxyDraft, fixingCredentials: Bool = false) async -> ProxyView? {
        guard let api = server.api else { return nil }
        guard let input = draft.input else {
            banner = Banner(
                level: .failure,
                text: draft.validationMessage ?? "That proxy is not complete yet."
            )
            return nil
        }
        busy.insert(draft.id ?? "new-proxy")
        defer { busy.remove(draft.id ?? "new-proxy") }
        do {
            let saved: ProxyView
            if let id = draft.id {
                saved = try await api.updateProxy(id: id, input: input)
            } else {
                saved = try await api.createProxy(input)
                if let draftReport = proxyTestReports.removeValue(forKey: "draft") {
                    proxyTestReports[saved.id] = draftReport
                }
            }
            await refresh()
            // A fix for a launch 409: the password the launch was blocked on
            // has just been re-entered, so offer to finish the job rather than
            // leaving the user to find the profile and its Launch button again.
            // Not armed for a plain edit of an unrelated proxy: a "Relaunch"
            // that retries a launch the user never attempted reads as a
            // non-sequitur.
            if fixingCredentials, saved.hasCredentials, let profileId = selectedProfileId {
                pendingFixProxyId = nil
                let profileName =
                    profiles.first { $0.id == profileId }?.name ?? "the profile"
                banner = Banner(
                    level: .success,
                    text: "Saved \(saved.name) with the new password.",
                    action: Banner.Action(
                        title: "Relaunch \(profileName)",
                        id: "relaunchAfterProxyFix:\(profileId)"
                    )
                )
                return saved
            }
            if fixingCredentials, !saved.hasCredentials {
                banner = Banner(
                    level: .info,
                    text: "Saved \(saved.name) without credentials. Enter a username and password if this proxy requires authentication."
                )
                return saved
            }
            banner = Banner(level: .success, text: "Saved \(saved.name).")
            return saved
        } catch {
            report(error, doing: "save that proxy")
            return nil
        }
    }

    func deleteProxy(id: String) async {
        guard let api = server.api, let proxy = proxies.first(where: { $0.id == id }) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await api.deleteProxy(id: id)
            proxyTestReports.removeValue(forKey: id)
            await refresh()
            banner = Banner(level: .info, text: "Deleted \(proxy.name).")
        } catch {
            report(error, doing: "delete that proxy")
        }
    }

    /// True when a profile still points at this proxy. Deleting it would either
    /// fail on the server or silently drop those profiles onto a direct
    /// connection, so the editor asks first.
    func proxyInUse(_ id: String) -> [Profile] {
        profiles.filter { $0.proxyId == id }
    }


    /// Probes a saved proxy through the local server: verifies TCP reachability,
    /// stored credentials, HTTP CONNECT / SOCKS5 handshake, live exit IP/geo,
    /// and configured country/IP expectations.
    @discardableResult
    func testProxy(id: String) async -> ProxyTestReport? {
        guard let proxy = proxies.first(where: { $0.id == id }) else { return nil }
        guard let api = server.api else {
            banner = Banner(
                level: .failure,
                text: "Start the local server to test \(proxy.name) (credentials, tunnel & exit IP)."
            )
            return nil
        }
        let key = "proxy-test"
        busy.insert(key)
        defer { busy.remove(key) }
        banner = Banner(level: .info, text: "Testing \(proxy.name) (auth, tunnel & exit IP)…")
        do {
            let report = try await api.testProxy(id: id)
            proxyTestReports[id] = report
            banner = Banner(
                level: report.ok ? .success : .failure,
                text: "\(proxy.name): \(report.message)",
                action: report.ok ? nil : Banner.Action(title: "Edit", id: "openProxies")
            )
            return report
        } catch {
            report(error, doing: "test \(proxy.name)")
            return nil
        }
    }

    /// Probes the current proxy editor draft (saved with edits or brand-new)
    /// through the local server, preserving sealed credentials when editing an
    /// existing proxy with `preserveStoredCredentials` enabled.
    @discardableResult
    func testProxy(draft: ProxyDraft) async -> ProxyTestReport? {
        let displayName = draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? (draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "draft proxy" : draft.host.trimmingCharacters(in: .whitespacesAndNewlines))
            : draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let api = server.api else {
            banner = Banner(
                level: .failure,
                text: "Start the local server to test \(displayName) (credentials, tunnel & exit IP)."
            )
            return nil
        }
        guard let input = draft.testInput else {
            banner = Banner(
                level: .failure,
                text: draft.testValidationMessage ?? "Proxy draft is incomplete."
            )
            return nil
        }
        let reportKey = draft.id ?? "draft"
        let key = "proxy-test"
        busy.insert(key)
        defer { busy.remove(key) }
        banner = Banner(level: .info, text: "Testing \(displayName) (auth, tunnel & exit IP)…")
        do {
            let report: ProxyTestReport
            if let id = draft.id {
                report = try await api.testProxy(id: id, draft: input)
            } else {
                report = try await api.testProxyDraft(input)
            }
            proxyTestReports[reportKey] = report
            banner = Banner(
                level: report.ok ? .success : .failure,
                text: "\(displayName): \(report.message)"
            )
            return report
        } catch {
            report(error, doing: "test \(displayName)")
            return nil
        }
    }

    func clearProxyTestReport(forKey key: String) {
        proxyTestReports.removeValue(forKey: key)
    }

    // MARK: - Identities

    @discardableResult
    func saveIdentity(_ draft: IdentityDraft) async -> GeoIdentity? {
        guard let api = server.api else { return nil }
        guard let input = draft.input else {
            banner = Banner(level: .failure, text: draft.validationMessage ?? "That identity is not complete yet.")
            return nil
        }
        let busyKey = draft.id ?? "new-identity"
        busy.insert(busyKey)
        defer { busy.remove(busyKey) }
        do {
            let saved: GeoIdentity
            if let id = draft.id {
                saved = try await api.updateIdentity(id: id, input: input)
            } else {
                saved = try await api.createIdentity(input)
            }
            await refresh()
            banner = Banner(level: .success, text: "Saved identity \(saved.timezone).")
            return saved
        } catch {
            report(error, doing: "save that identity")
            return nil
        }
    }

    func deleteIdentity(id: String) async {
        guard let api = server.api else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await api.deleteIdentity(id: id)
            await refresh()
            banner = Banner(level: .info, text: "Deleted identity.")
        } catch {
            report(error, doing: "delete that identity")
        }
    }

    func identityInUse(_ id: String) -> [Profile] {
        profiles.filter { $0.identityId == id }
    }

    // MARK: - Archives

    @discardableResult
    func exportArchive(profileId: String) async -> ArchiveExport? {
        guard let api = server.api else { return nil }
        busy.insert(profileId)
        defer { busy.remove(profileId) }
        do {
            let result = try await api.exportProfileArchive(profileId: profileId)
            recentArchives.insert(result, at: 0)
            if recentArchives.count > 20 { recentArchives = Array(recentArchives.prefix(20)) }
            Self.persistRecentArchives(recentArchives, to: server.dataRoot)
            banner = Banner(level: .success, text: "Exported archive (\(result.bytes) bytes).")
            return result
        } catch {
            report(error, doing: "export that archive")
            return nil
        }
    }

    func inspectArchive(path: String) async -> ArchiveInspectView? {
        guard let api = server.api else { return nil }
        do {
            return try await api.inspectArchive(path: path)
        } catch {
            report(error, doing: "inspect that archive")
            return nil
        }
    }

    @discardableResult
    func importArchive(path: String) async -> Profile? {
        guard let api = server.api else { return nil }
        busy.insert("archive-import")
        defer { busy.remove("archive-import") }
        do {
            let profile = try await api.importArchive(path: path)
            await refresh()
            selectedProfileId = profile.id
            banner = Banner(level: .success, text: "Imported \(profile.name). Attachments were cleared.")
            return profile
        } catch {
            report(error, doing: "import that archive")
            return nil
        }
    }

    // MARK: - Launch

    func launchSelected(themed: Bool = false) async {
        guard let id = selectedProfileId else { return }
        await launch(profileId: id, themed: themed)
    }

    func launch(profileId: String, themed: Bool = false) async {
        // Persist any pending unsaved edits (e.g. newly selected proxy) before
        // launching so sidebar / context-menu / cookies-tab launches always use
        // the proxy currently shown in the profile editor.
        if dirtyProfileDraftId == profileId, let pendingSpec = dirtyProfileDraftSpec {
            guard await save(profileId: profileId, spec: pendingSpec) else { return }
        }
        guard let api = server.api,
              let profile = profiles.first(where: { $0.id == profileId }) else { return }
        busy.insert(profile.id)
        defer { busy.remove(profile.id) }
        do {
            let result = try await api.launch(profileId: profile.id, themed: themed)
            running[profile.id] = result.debugPort
            server.noteBrowserLaunched(onDebugPort: result.debugPort)
            if let idx = profiles.firstIndex(where: { $0.id == profile.id }) {
                profiles[idx].observedEgressIp = result.egressIp
            }
            let themeNote = result.themed ? " · themed" : ""
            let egressNote = result.egressIp.map { " · egress \($0)" } ?? ""
            banner = Banner(
                level: .success,
                text: "Launched \(profile.name) on \(result.engine) (port \(result.debugPort))\(egressNote)\(themeNote)."
            )
            // The launch drained any staged cookie import into the jar, so a
            // "staged for the next launch" report is now describing something
            // that has already happened and would read as still pending. The
            // list is re-read at the same time: the cookies exist now, and
            // seeing them is the whole point of having staged them. Silent on
            // failure — a browser that cannot be listed this second is not a
            // launch failure, and replacing the launch banner with a cookie
            // error would say that it was.
            if lastImportResult[profile.id]?.staged == true {
                lastImportResult.removeValue(forKey: profile.id)
            }
            if let listed = try? await api.listCookies(profileId: profile.id) {
                cookies[profile.id] = listed
            }
        } catch {
            if let error = error as? HollowAPIError, error.isConflict {
                await syncRunningFromServer()
            }
            report(error, doing: themed ? "launch that profile themed" : "launch that profile")
        }
    }

    func stopSelected() async {
        guard let id = selectedProfileId else { return }
        await stop(profileId: id)
    }

    func stop(profileId: String) async {
        guard let api = server.api,
              let profile = profiles.first(where: { $0.id == profileId }) else { return }
        busy.insert(profile.id)
        defer { busy.remove(profile.id) }
        do {
            try await api.stop(profileId: profile.id)
            forgetBrowser(for: profile.id)
            banner = Banner(level: .info, text: "Stopped \(profile.name).")
        } catch {
            // A 409 means the server does not think it is running. That is the
            // state the user wanted, so clear the local flag and say so rather
            // than presenting an error.
            if let error = error as? HollowAPIError, error.isConflict {
                forgetBrowser(for: profile.id)
                banner = Banner(level: .info, text: "\(profile.name) was not running.")
            } else {
                report(error, doing: "stop that profile")
            }
        }
    }

    private func forgetBrowser(for id: String) {
        if let port = running.removeValue(forKey: id) {
            server.noteBrowserStopped(onDebugPort: port)
            // A report describes one particular browser process. Keeping it
            // after a stop would leave a stale "all clear" on screen for a
            // profile that is not running, which is exactly the confident
            // wrong answer the fingerprint view exists to avoid.
            fingerprints.removeValue(forKey: id)
            cookies.removeValue(forKey: id)
            lastImportResult.removeValue(forKey: id)
        }
    }

    private func stopAllBrowsers() async {
        guard let api = server.api, !running.isEmpty else { return }
        for id in running.keys {
            // Best effort: one stubborn profile must not keep the app alive.
            _ = try? await api.stop(profileId: id)
            forgetBrowser(for: id)
        }
    }

    // MARK: - Fingerprint

    /// Probes a running profile and stores what it found.
    ///
    /// Deliberately not automatic on launch. The probe costs a CDP round trip
    /// and evaluates script in the page, so running it unasked would be a side
    /// effect of pressing Launch. A user asking "is this browser coherent" is a
    /// question they should have to ask.
    func inspectFingerprint(profileId: String) async {
        guard let api = server.api else { return }
        guard running[profileId] != nil else {
            banner = Banner(
                level: .info,
                text: "Launch that profile first — there is nothing to inspect until it is running."
            )
            return
        }
        checkingFingerprint.insert(profileId)
        defer { checkingFingerprint.remove(profileId) }
        do {
            fingerprints[profileId] = try await api.fingerprint(profileId: profileId)
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            banner = Banner(level: .failure, text: "Could not inspect that profile: \(message)")
        }
    }

    /// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit (works offline & live).
    func auditCoherence(profileId: String) async {
        guard let api = server.api else { return }
        checkingCoherence.insert(profileId)
        defer { checkingCoherence.remove(profileId) }
        do {
            coherenceReports[profileId] = try await api.coherenceAudit(profileId: profileId)
            if let rows = try? await api.listCoherenceHistory(profileId: profileId) {
                coherenceHistory[profileId] = rows
            }
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            banner = Banner(level: .failure, text: "Could not run coherence audit: \(message)")
        }
    }

    /// Reads the stored fingerprint lab. This does not launch a browser.
    func fingerprintLab(profileId: String) async -> FingerprintLab? {
        guard let api = server.api else { return nil }
        do {
            return try await api.fingerprintLab(profileId: profileId)
        } catch {
            return nil
        }
    }

    /// Creates profiles from a spreadsheet (`name,proxy,country,blueprint`).
    func importProfileSheet(csv: String) async {
        guard let api = server.api else { return }
        busy.insert("sheet-import")
        defer { busy.remove("sheet-import") }
        do {
            let result = try await api.importProfileSheet(csv: csv)
            await refresh()
            if let first = result.created.first {
                selectedProfileId = first.id
            }
            let created = result.created.count
            let failed = result.errors.count
            if created == 0 && failed == 0 {
                banner = Banner(level: .info, text: "That spreadsheet had no profile rows.")
            } else if failed == 0 {
                banner = Banner(level: .success, text: "Created \(created) profile\(created == 1 ? "" : "s") from the spreadsheet.")
            } else {
                let first = result.errors.first.map { " Line \($0.line): \($0.message)" } ?? ""
                banner = Banner(
                    level: created == 0 ? .failure : .info,
                    text: "Created \(created), skipped \(failed).\(first)"
                )
            }
        } catch {
            report(error, doing: "import that spreadsheet")
        }
    }

    /// Copies a redacted coherence receipt. Cookies and full IP addresses stay out of the pasteboard.
    func copyCoherenceReceipt(profileId: String) async {
        guard let api = server.api else { return }
        do {
            let text = try await api.coherenceReceipt(profileId: profileId)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            banner = Banner(level: .success, text: "Coherence receipt copied. Cookies and full IP addresses are left out.")
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            banner = Banner(level: .failure, text: "Could not copy the coherence receipt: \(message)")
        }
    }

    func loadCoherenceHistory(profileId: String) async {
        guard let api = server.api else { return }
        if let rows = try? await api.listCoherenceHistory(profileId: profileId) {
            coherenceHistory[profileId] = rows
        }
    }

    func setProfileLifecycle(
        profileId: String,
        state: ProfileLifecycleState,
        cooldownMinutes: Int? = nil
    ) async {
        guard let api = server.api else { return }
        busy.insert(profileId)
        defer { busy.remove(profileId) }
        do {
            let updated = try await api.setProfileLifecycle(
                profileId: profileId,
                state: state,
                cooldownMinutes: cooldownMinutes
            )
            if let idx = profiles.firstIndex(where: { $0.id == updated.id }) {
                profiles[idx] = updated
            }
            banner = Banner(
                level: state == .burned ? .info : .success,
                text: "Set \(updated.name) lifecycle to \(state.label)."
            )
        } catch {
            report(error, doing: "update profile lifecycle")
        }
    }

    /// Automatically updates browser config settings to repair auto-fixable coherence & hygiene findings.
    @discardableResult
    func fixCoherence(profileId: String) async -> CoherenceFixResult? {
        guard let api = server.api else { return nil }
        let prevHideAutomation = profiles.first(where: { $0.id == profileId })?.settings.hideAutomation ?? true
        let prevIdentitiesReloadNeeded = profiles.first(where: { $0.id == profileId })?.identityId != nil
        fixingCoherence.insert(profileId)
        defer { fixingCoherence.remove(profileId) }
        do {
            let result = try await api.fixCoherence(profileId: profileId)
            if let idx = profiles.firstIndex(where: { $0.id == result.profile.id }) {
                profiles[idx] = result.profile
            }
            coherenceReports[profileId] = result.report
            lastCoherenceFixes[profileId] = result
            if prevIdentitiesReloadNeeded, let freshIdentities = try? await api.listIdentities() {
                identities = freshIdentities
            }
            if let rows = try? await api.listCoherenceHistory(profileId: profileId) {
                coherenceHistory[profileId] = rows
            }
            if running[profileId] != nil && (fingerprints[profileId] != nil || result.report.liveCdpIncluded) {
                if let refreshedFp = try? await api.fingerprint(profileId: profileId) {
                    fingerprints[profileId] = refreshedFp
                }
            }
            let count = result.appliedFixes.count
            let needsRestartForFlags = running[profileId] != nil
                && !prevHideAutomation
                && result.profile.settings.hideAutomation
            let restartHint = needsRestartForFlags ? " Restart the browser to apply launch flags." : ""
            banner = Banner(
                level: .success,
                text: count == 0
                    ? "No auto-fixable browser config changes needed (\(String(format: "%.1f", result.afterScore))/100)."
                    : "Quick Fix applied \(count) update(s): score \(String(format: "%.1f", result.beforeScore)) → \(String(format: "%.1f", result.afterScore)).\(restartHint)"
            )
            return result
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            banner = Banner(level: .failure, text: "Could not apply Quick Fix: \(message)")
            return nil
        }
    }

    /// Selectively purges stale WAF clearance tokens while preserving site login cookies.
    func purgeWafTokens(profileId: String) async {
        guard let api = server.api else { return }
        purgingWafTokens.insert(profileId)
        defer { purgingWafTokens.remove(profileId) }
        do {
            let result = try await api.purgeWafTokens(profileId: profileId)
            let n = result.purged.count
            banner = Banner(
                level: .success,
                text: n == 0
                    ? "No WAF clearance tokens found (\(result.preservedCookieCount) cookies preserved)."
                    : "Purged \(n) WAF clearance token(s) while preserving \(result.preservedCookieCount) site cookie(s)."
            )
            // Re-run coherence audit so the score & G5 gate update immediately.
            await auditCoherence(profileId: profileId)
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            banner = Banner(level: .failure, text: "Could not purge WAF tokens: \(message)")
        }
    }

    // MARK: - Cookies

    /// Loads cookies from a running profile's browser.
    ///
    /// Like fingerprint, this requires a running browser and a CDP round trip.
    /// The result is cached per profile and cleared on stop.
    func loadCookies(profileId: String, silent: Bool = false) async {
        guard let api = server.api else { return }
        if running[profileId] == nil {
            await syncRunningFromServer()
        }
        guard running[profileId] != nil else {
            if !silent {
                banner = Banner(
                    level: .info,
                    text: "Launch that profile first — cookies come from its running browser."
                )
            }
            return
        }
        loadingCookies.insert(profileId)
        defer { loadingCookies.remove(profileId) }
        do {
            let listed = try await api.listCookies(profileId: profileId)
            cookies[profileId] = listed
            if !silent {
                let domainCount = Set(listed.map(\.domain)).count
                banner = Banner(
                    level: .success,
                    text: "Loaded \(listed.count) cookie\(listed.count == 1 ? "" : "s") across \(domainCount) domain\(domainCount == 1 ? "" : "s")."
                )
            }
        } catch {
            if !silent {
                report(error, doing: "load cookies")
            }
        }
    }

    /// Imports cookies from a file (Netscape `cookies.txt` or JSON), running
    /// or not.
    ///
    /// The server detects the format. The result includes both what was accepted
    /// and what was refused, so the UI can explain partial imports. A stopped
    /// profile stages the import and applies it at the next launch, so a live
    /// browser is not a precondition.
    func importCookies(profileId: String, fileData: Data) async {
        guard let api = server.api else { return }
        importingCookies.insert(profileId)
        defer { importingCookies.remove(profileId) }
        do {
            let result = try await api.importCookies(profileId: profileId, fileData: fileData)
            lastImportResult[profileId] = result
            if running[profileId] != nil {
                // Refresh the list to show the newly imported cookies. Only
                // when a browser is up: a staged import has no jar to list,
                // and re-listing would replace the view with "no cookies" —
                // the wrong answer for an import that worked.
                cookies[profileId] = try await api.listCookies(profileId: profileId)
            }
            let skippedNote = result.skipped.isEmpty
                ? ""
                : " (\(result.skipped.count) skipped)"
            if result.staged {
                banner = Banner(
                    level: .success,
                    text: "Staged for the next launch\(skippedNote)."
                )
            } else {
                banner = Banner(
                    level: .success,
                    text: "Imported \(result.cookies.count) cookie\(result.cookies.count == 1 ? "" : "s")\(skippedNote)."
                )
            }
        } catch {
            report(error, doing: "import cookies")
        }
    }

    /// Grades a Netscape or JSON cookie file (`A`–`D`) before import.
    func inspectCookieJar(profileId: String, fileData: Data) async {
        guard let api = server.api else { return }
        gradingCookies.insert(profileId)
        defer { gradingCookies.remove(profileId) }
        do {
            let report = try await api.inspectCookieJar(fileData: fileData, stripWaf: true)
            cookieInspections[profileId] = report
            banner = Banner(
                level: (report.grade == "A" || report.grade == "B") ? .success : .info,
                text: "Cookie jar graded \(report.grade) (\(String(format: "%.1f", report.score))/100 · \(report.validCookies) valid)."
            )
        } catch {
            report(error, doing: "grade cookie jar")
        }
    }

    /// Removes one cookie by name and domain.
    func deleteCookie(profileId: String, name: String, domain: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteCookie(profileId: profileId, name: name, domain: domain)
            cookies[profileId]?.removeAll { $0.name == name && $0.domain == domain }
        } catch {
            report(error, doing: "delete that cookie")
        }
    }

    /// Clears every cookie for a profile.
    func clearCookies(profileId: String) async {
        guard let api = server.api else { return }
        do {
            try await api.clearCookies(profileId: profileId)
            cookies[profileId] = []
            banner = Banner(level: .info, text: "Cleared all cookies.")
        } catch {
            report(error, doing: "clear cookies")
        }
    }

    /// Fetches the cookie jar for export. Returns `nil` on failure (banner set).
    func exportCookies(profileId: String, format: CookieExportFormat) async -> Data? {
        guard let api = server.api else { return nil }
        guard running[profileId] != nil else {
            banner = Banner(
                level: .info,
                text: "Launch that profile first — cookies come from its running browser."
            )
            return nil
        }
        do {
            return try await api.exportCookies(profileId: profileId, format: format)
        } catch {
            report(error, doing: "export cookies")
            return nil
        }
    }

    // MARK: - Agent

    private(set) var agentTasks: [AgentTaskView] = []
    private(set) var agentConfig: AgentConfigView?
    private(set) var agentConfigHealth: AgentConfigHealth?
    private(set) var checkingAgentHealth = false
    private(set) var agentBusy: Set<String> = []
    private(set) var profileTabs: [String: [ProfileTabView]] = [:]
    private(set) var profileOriginTrust: [String: [OriginTrustModel]] = [:]
    private(set) var vaultSecretChips: [VaultSecretChipView] = []
    private(set) var autofillPresets: [AutofillPresetViewModel] = []
    private(set) var pendingFillApprovals: [PendingFillApprovalViewModel] = []
    private(set) var autofillReceipts: [AutofillReceiptViewModel] = []
    private(set) var cardTransactions: [CardTransactionViewModel] = []
    private(set) var savedPlaybooks: [PlaybookSummaryView] = []
    private(set) var fleetBatches: [BatchViewModel] = []
    private(set) var agentSchedules: [ScheduleViewModel] = []
    private(set) var agentBudget: AgentBudgetModel?
    private(set) var harnessStatus: HarnessStatusViewModel?
    private(set) var installingHarness = false
    private(set) var signingInGrok = false
    private var grokLoginPollTask: Task<Void, Never>?
    private(set) var scopedTokens: [ScopedTokenViewModel] = []
    var agentActivityLogs: [AgentActivityLogEntryModel] = []
    var lastMintedScopedToken: String?
    private(set) var stagedUploadFiles: [String] = []
    private(set) var isAgentSSEConnected: Bool = false
    private(set) var agentPollingTask: Task<Void, Never>?
    private var agentEventStreamTask: Task<Void, Never>?
    private var notifiedGateTaskIds: Set<String> = []
    /// Bumps whenever a new poll loop starts so a cancelled loop cannot clear a newer one.
    private var agentPollGeneration: Int = 0
    /// Bumps whenever the SSE stream starts or cleans up so a cancelled stream task's defer block cannot clear a newer one.
    private var agentSSEGeneration: UInt64 = 0

    /// Tasks currently paused in `awaiting_human` across any profile (`#11`).
    var awaitingHumanTasks: [AgentTaskView] {
        agentTasks.filter(\.isAwaitingHuman)
    }

    func loadAgentConfig() async {
        guard let api = server.api else { return }
        do {
            agentConfig = try await api.getAgentConfig()
        } catch {
            agentConfig = nil
        }
        agentBudget = try? await api.getAgentBudget()
        harnessStatus = try? await api.getHarnessStatus()
    }

    func saveAgentConfig(_ input: AgentConfigInput) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to save automation configuration.")
            return
        }
        do {
            agentConfig = try await api.setAgentConfig(input)
            agentConfigHealth = nil
        } catch {
            report(error, doing: "save automation configuration")
        }
    }

    func updateSavedPlaybooks(_ list: [PlaybookSummaryView]) {
        savedPlaybooks = list
    }

    func refreshHarnessStatus() async {
        guard let api = server.api else { return }
        harnessStatus = try? await api.getHarnessStatus()
    }

    func installGrokBuildHarness(version: String? = nil) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server before installing Grok Build.")
            return
        }
        installingHarness = true
        defer { installingHarness = false }
        do {
            let status = try await api.installHarness(version: version)
            harnessStatus = status
            banner = Banner(
                level: .success,
                text: "Installed & verified \(status.badgeText)."
            )
        } catch {
            report(error, doing: "install Grok Build harness")
        }
    }

    func startGrokXaiLogin(mode: String = "oauth") async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server before signing in with Grok.")
            return
        }
        signingInGrok = true
        defer { signingInGrok = false }
        do {
            let auth = try await api.startGrokLogin(mode: mode)
            harnessStatus?.grokAuth = auth
            if let rawUrl = auth.authUrl, let url = URL(string: rawUrl) {
                NSWorkspace.shared.open(url)
            }
            beginPollingGrokLogin()
        } catch {
            report(error, doing: "start Grok xAI sign-in")
        }
    }

    func logoutGrokXai() async {
        grokLoginPollTask?.cancel()
        grokLoginPollTask = nil
        guard let api = server.api else { return }
        do {
            let auth = try await api.logoutGrok()
            harnessStatus?.grokAuth = auth
            await loadAgentConfig()
            await refreshHarnessStatus()
            banner = Banner(level: .info, text: "Signed out of Grok xAI account.")
        } catch {
            report(error, doing: "sign out of Grok xAI")
        }
    }

    private func beginPollingGrokLogin() {
        grokLoginPollTask?.cancel()
        grokLoginPollTask = Task { @MainActor [weak self] in
            guard let self else { return }
            for _ in 0..<180 {
                if Task.isCancelled { return }
                try? await Task.sleep(for: .milliseconds(1500))
                if Task.isCancelled { return }
                guard let api = self.server.api,
                      let next = try? await api.getGrokAuthStatus() else {
                    continue
                }
                self.harnessStatus?.grokAuth = next
                if next.signedIn {
                    await self.loadAgentConfig()
                    await self.refreshHarnessStatus()
                    await self.checkAgentConfigHealth()
                    self.banner = Banner(
                        level: .success,
                        text: "Signed in with Grok (\(next.accountLabel ?? "xAI Account")). Ready for browser automation."
                    )
                    return
                }
                if !next.isAwaitingBrowser {
                    return
                }
            }
        }
    }

    /// Refreshes open `@Tab` chips, `@vault:<alias>` chips, learned site trust, staged uploads, Playbooks, and Mirror frame.
    func loadAgentCopilotContext(profileId: String) async {
        refreshStagedUploadFiles()
        guard let api = server.api else { return }
        if let tabs = try? await api.listProfileTabs(profileId: profileId) {
            profileTabs[profileId] = tabs
        }
        if let trust = try? await api.listProfileOriginTrust(profileId: profileId) {
            profileOriginTrust[profileId] = trust
        }
        if let secrets = try? await api.listVaultSecretChips() {
            vaultSecretChips = secrets
        }
        if let presets = try? await api.listAutofillPresets() {
            autofillPresets = presets
        }
        if let playbooks = try? await api.listPlaybooks() {
            savedPlaybooks = playbooks
        }
        if let status = try? await api.getHarnessStatus() {
            harnessStatus = status
        }
        if let mirror = try? await api.getProfileAgentMirror(profileId: profileId) {
            agentMirrorFrames[profileId] = mirror
        }
    }

    /// Refreshes global Agents hub collections (Vault, Playbooks, Batches, Schedules, Harness, Budget, API Keys).
    func loadAgentsStudioData() async {
        refreshStagedUploadFiles()
        guard let api = server.api else { return }
        if let budget = try? await api.getAgentBudget() {
            agentBudget = budget
        }
        if let status = try? await api.getHarnessStatus() {
            harnessStatus = status
        }
        if let secrets = try? await api.listVaultSecretChips() {
            vaultSecretChips = secrets
        }
        if let playbooks = try? await api.listPlaybooks() {
            savedPlaybooks = playbooks
        }
        if let batches = try? await api.listBatches() {
            fleetBatches = batches
        }
        if let schedules = try? await api.listSchedules() {
            agentSchedules = schedules
        }
        if let tokens = try? await api.listScopedTokens() {
            scopedTokens = tokens
        }
        if let activity = try? await api.listAgentActivity(limit: 120) {
            agentActivityLogs = activity
        }
        await refreshAutofillVault()
    }

    func refreshAutofillVault() async {
        guard let api = server.api else { return }
        if let presets = try? await api.listAutofillPresets() {
            autofillPresets = presets
        }
        if let approvals = try? await api.listAutofillApprovals() {
            pendingFillApprovals = approvals
        }
        if let receipts = try? await api.listAutofillReceipts() {
            autofillReceipts = receipts
        }
        if let txs = try? await api.listCardTransactions() {
            cardTransactions = txs
        }
    }

    func recordCardTransactionOutcome(_ input: CardTransactionInputModel) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected.")
            return
        }
        do {
            let res = try await api.recordCardTransaction(input)
            await refreshAutofillVault()
            banner = Banner(
                level: res.transaction.outcome == "approved" ? .success : .info,
                text: "Recorded card outcome (\(res.transaction.outcome)) · status: \(res.cardStatus ?? "ready")."
            )
        } catch {
            report(error, doing: "record card transaction")
        }
    }

    func resetCardVelocityCooldown(cardId: String, profileId: String? = nil) async {
        guard let api = server.api else { return }
        do {
            let updated = try await api.resetCardCooldown(cardId: cardId, profileId: profileId)
            await refreshAutofillVault()
            banner = Banner(level: .success, text: "Cleared G9 velocity cooldown on \(updated.label).")
        } catch {
            report(error, doing: "reset card cooldown")
        }
    }

    func saveAutofillPreset(_ input: AutofillPresetInputModel, existingId: String? = nil) async -> Bool {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to save encrypted cards and presets.")
            return false
        }
        do {
            let saved: AutofillPresetViewModel
            if let existingId {
                saved = try await api.updateAutofillPreset(id: existingId, input: input)
            } else {
                saved = try await api.createAutofillPreset(input)
            }
            await refreshAutofillVault()
            banner = Banner(level: .success, text: "Saved \(saved.label) (\(saved.handle)).")
            return true
        } catch {
            report(error, doing: "save autofill preset")
            return false
        }
    }

    func deleteAutofillPreset(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteAutofillPreset(id: id)
            autofillPresets.removeAll { $0.id == id }
            banner = Banner(level: .info, text: "Deleted encrypted preset.")
        } catch {
            report(error, doing: "delete autofill preset")
        }
    }

    func autofillTemplateCsvData(kind: String?) async -> Data? {
        if let api = server.api, let data = try? await api.downloadAutofillPresetsTemplateCsv(kind: kind) {
            return data
        }
        return Data(Self.offlineAutofillTemplateCsv(kind: kind).utf8)
    }

    func importAutofillPresetsCsv(
        csv: String,
        defaultKind: String? = nil,
        duplicateMode: VaultCsvDuplicateMode = .skip
    ) async -> AutofillCsvImportResultModel? {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to import encrypted vault presets from CSV.")
            return nil
        }
        do {
            let result = try await api.importAutofillPresetsCsv(
                csv: csv,
                defaultKind: defaultKind,
                duplicateMode: duplicateMode
            )
            await refreshAutofillVault()
            let saved = result.created.count + result.updated.count
            let skipped = result.skipped.count
            let failed = result.errors.count
            if failed == 0 && skipped == 0 {
                banner = Banner(level: .success, text: "Imported \(saved) encrypted vault item\(saved == 1 ? "" : "s") from CSV.")
            } else {
                let level: Banner.Level = saved > 0 ? .info : .failure
                banner = Banner(level: level, text: "Vault CSV import: \(saved) saved, \(skipped) skipped, \(failed) error\(failed == 1 ? "" : "s").")
            }
            return result
        } catch {
            report(error, doing: "import vault presets CSV")
            return nil
        }
    }

    func approvePendingFill(
        _ approval: PendingFillApprovalViewModel,
        selectedFields: [String]
    ) async -> Bool {
        guard let api = server.api else { return false }
        do {
            let res = try await api.approveAutofillRequest(
                id: approval.id,
                body: ApproveFillBodyModel(
                    nonce: approval.nonce,
                    selectedFields: selectedFields,
                    currentOrigin: approval.origin,
                    currentVisibleTotal: approval.visibleTotal,
                    currentDomFormHash: approval.domFormHash,
                    approvalSource: "desktop"
                )
            )
            await refreshAutofillVault()
            let note = res.postCardClickFrozen
                ? "Filled \(approval.presetLabel) (\(res.fieldsFilled.count) field(s)). Non-submit freeze active — review checkout and click Pay yourself."
                : "Filled \(approval.presetLabel) (\(res.fieldsFilled.count) field(s)) with Post-Fill Redaction active."
            banner = Banner(level: .success, text: note)
            return true
        } catch {
            report(error, doing: "approve fill")
            await refreshAutofillVault()
            return false
        }
    }

    func rejectPendingFill(_ approval: PendingFillApprovalViewModel) async {
        guard let api = server.api else { return }
        do {
            _ = try await api.rejectAutofillRequest(
                id: approval.id,
                body: RejectFillBodyModel(reason: "Declined by operator on desktop", approvalSource: "desktop")
            )
            await refreshAutofillVault()
            banner = Banner(level: .info, text: "Declined fill request for \(approval.presetLabel).")
        } catch {
            report(error, doing: "reject fill")
        }
    }

    /// Lists files currently staged inside `<dataRoot>/task-uploads` for sandboxed `upload_file` actions.
    func refreshStagedUploadFiles() {
        let dir = server.dataRoot.appendingPathComponent("task-uploads", isDirectory: true)
        let names = (try? FileManager.default.contentsOfDirectory(atPath: dir.path))?
            .filter { !$0.hasPrefix(".") }
            .sorted() ?? []
        stagedUploadFiles = names
    }

    /// Copies a user-selected file into `<dataRoot>/task-uploads/` so `upload_file` can attach it safely.
    @discardableResult
    func stageTaskUploadFile(from sourceURL: URL) -> String? {
        let dir = server.dataRoot.appendingPathComponent("task-uploads", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let safeName = sourceURL.lastPathComponent.replacingOccurrences(of: "/", with: "_")
            let dst = dir.appendingPathComponent(safeName)
            if FileManager.default.fileExists(atPath: dst.path) {
                try FileManager.default.removeItem(at: dst)
            }
            try FileManager.default.copyItem(at: sourceURL, to: dst)
            refreshStagedUploadFiles()
            banner = Banner(level: .success, text: "Staged \(safeName) in task-uploads sandbox.")
            return safeName
        } catch {
            banner = Banner(level: .failure, text: "Could not stage upload file: \(error.localizedDescription)")
            return nil
        }
    }

    func removeStagedUploadFile(name: String) {
        let dst = server.dataRoot
            .appendingPathComponent("task-uploads", isDirectory: true)
            .appendingPathComponent(name)
        try? FileManager.default.removeItem(at: dst)
        refreshStagedUploadFiles()
    }

    /// Updates a profile's 3-Stop Calm-Browser Presence Dial (`Whisper` / `Co-Pilot` / `Cockpit`)
    /// and pushes the new mode live to any running browser window for that profile.
    func setProfileAgentPresence(profileId: String, mode: AgentPresenceMode) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to change agent presence.")
            return
        }
        guard let idx = profiles.firstIndex(where: { $0.id == profileId }) else { return }
        var settings = profiles[idx].settings
        guard settings.agentPresence != mode else { return }
        settings.agentPresence = mode
        let p = profiles[idx]
        let spec = ProfileSpec(
            name: p.name,
            color: p.color,
            geometry: p.geometry,
            settings: settings,
            proxyId: p.proxyId,
            identityId: p.identityId,
            proxyRequired: p.proxyRequired
        )
        do {
            let updated = try await api.updateProfile(id: profileId, spec: spec)
            if let currentIdx = profiles.firstIndex(where: { $0.id == profileId }) {
                profiles[currentIdx] = updated
            }
        } catch {
            report(error, doing: "update agent presence mode")
        }
    }

    /// Saves a per-browser default step limit (`1...200`, or `nil` for the 24-step default)
    /// directly onto the profile's `BrowserSettings`.
    func setProfileDefaultMaxSteps(profileId: String, maxSteps: Int?) async {
        guard let api = server.api else { return }
        guard let idx = profiles.firstIndex(where: { $0.id == profileId }) else { return }
        let normalized = maxSteps.map { max(1, min($0, 200)) }
        var settings = profiles[idx].settings
        guard settings.defaultMaxSteps != normalized else { return }
        settings.defaultMaxSteps = normalized
        let p = profiles[idx]
        let spec = ProfileSpec(
            name: p.name,
            color: p.color,
            geometry: p.geometry,
            settings: settings,
            proxyId: p.proxyId,
            identityId: p.identityId,
            proxyRequired: p.proxyRequired
        )
        do {
            let updated = try await api.updateProfile(id: profileId, spec: spec)
            if let currentIdx = profiles.firstIndex(where: { $0.id == profileId }) {
                profiles[currentIdx] = updated
            }
        } catch {
            report(error, doing: "update browser step limit")
        }
    }

    /// Resets learned per-site autonomy trust for a profile (or a single origin).
    func resetProfileOriginTrust(profileId: String, origin: String? = nil) async {
        guard let api = server.api else { return }
        do {
            try await api.resetProfileOriginTrust(profileId: profileId, origin: origin)
            profileOriginTrust[profileId] = (try? await api.listProfileOriginTrust(profileId: profileId)) ?? []
            banner = Banner(level: .info, text: "Reset learned site trust to Confirm.")
        } catch {
            report(error, doing: "reset site trust")
        }
    }

    func checkAgentConfigHealth() async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to test the model endpoint.")
            return
        }
        checkingAgentHealth = true
        defer { checkingAgentHealth = false }
        do {
            let health = try await api.getAgentConfigHealth()
            agentConfigHealth = health
            if health.reachable {
                banner = Banner(
                    level: .success,
                    text: "Model endpoint reachable (\(health.model) · \(health.latencyMs) ms)."
                )
            } else {
                banner = Banner(
                    level: .failure,
                    text: health.error ?? "Model endpoint is unreachable."
                )
            }
        } catch {
            report(error, doing: "test the model endpoint")
        }
    }

    func saveAgentConfig(modelInput: String, baseUrlInput: String, apiKeyInput: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to save agent configuration.")
            return
        }
        do {
            let input = AgentConfigInput(
                baseUrl: baseUrlInput.isEmpty ? nil : baseUrlInput,
                model: modelInput.isEmpty ? nil : modelInput,
                apiKey: apiKeyInput.isEmpty ? nil : apiKeyInput,
                endpoints: nil,
                activeEndpointId: nil
            )
            agentConfig = try await api.setAgentConfig(input)
            agentConfigHealth = nil
            banner = Banner(level: .success, text: "Agent configuration saved.")
        } catch {
            report(error, doing: "save agent configuration")
        }
    }

    /// Replaces the local-endpoint catalogue and/or selects the active one.
    func saveAgentEndpoints(endpoints: [LocalEndpointInput], activeEndpointId: String?) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to save agent configuration.")
            return
        }
        do {
            let input = AgentConfigInput(
                baseUrl: nil,
                model: nil,
                apiKey: nil,
                endpoints: endpoints,
                activeEndpointId: activeEndpointId
            )
            agentConfig = try await api.setAgentConfig(input)
            agentConfigHealth = nil
            banner = Banner(level: .success, text: "Local endpoints saved.")
        } catch {
            report(error, doing: "save local agent endpoints")
        }
    }

    /// Selects which saved local endpoint local agent tasks use.
    func setActiveAgentEndpoint(id: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to change the active endpoint.")
            return
        }
        do {
            let input = AgentConfigInput(
                baseUrl: nil,
                model: nil,
                apiKey: nil,
                endpoints: nil,
                activeEndpointId: id
            )
            agentConfig = try await api.setAgentConfig(input)
            if let h = agentConfig?.defaultHeadless {
                UserDefaults.standard.set(h, forKey: HollowPrefs.agentHeadless)
            }
            agentConfigHealth = nil
        } catch {
            report(error, doing: "select active agent endpoint")
        }
    }

    func setDefaultAgentHeadless(_ enabled: Bool) async {
        UserDefaults.standard.set(enabled, forKey: HollowPrefs.agentHeadless)
        guard let api = server.api else { return }
        do {
            agentConfig = try await api.setAgentConfig(AgentConfigInput(defaultHeadless: enabled))
            banner = Banner(
                level: .success,
                text: enabled
                    ? "Agent tasks will now launch headless by default."
                    : "Agent tasks will now open visible browser windows by default."
            )
        } catch {
            report(error, doing: "update headless default")
        }
    }

    func replaceAgentTask(_ task: AgentTaskView) {
        if let i = agentTasks.firstIndex(where: { $0.id == task.id }) {
            agentTasks[i] = task
        } else {
            agentTasks.insert(task, at: 0)
        }
        ensureAgentTaskPolling()
    }

    /// Starts a local agent task on hollow-api.
    ///
    /// Ownership: the API process runs the loop (`tokio::spawn`). This app only
    /// mirrors status. Closing Profile → Agent, switching tabs, or minimizing
    /// must **not** cancel the run — only ``cancelAgentTask`` / Stop does.
    func startAgentTask(
        profileId: String,
        task: String,
        url: String?,
        maxSteps: Int? = nil,
        credentials: [SiteCredentialModel],
        requireActionApproval: Bool = false,
        autoApprove: Bool = false,
        targetTabId: String? = nil,
        closureTier: String? = nil,
        inputRealism: String? = nil,
        proofs: [ProofSpecInputModel]? = nil,
        humanTimeoutSecs: Int? = nil,
        headless: Bool? = nil
    ) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        guard profiles.contains(where: { $0.id == profileId }) else {
            banner = Banner(level: .failure, text: "That profile does not exist.")
            return
        }
        agentBusy.insert(profileId)
        defer { agentBusy.remove(profileId) }
        do {
            let timeout = humanTimeoutSecs
                ?? (UserDefaults.standard.object(forKey: HollowPrefs.agentHumanTimeoutSecs) as? Int)
                ?? 3600
            let spec = AgentTaskSpec(
                task: task,
                url: url,
                maxSteps: maxSteps,
                credentials: credentials,
                closureTier: closureTier,
                inputRealism: inputRealism,
                proofs: (proofs?.isEmpty == false) ? proofs : nil,
                requireActionApproval: autoApprove ? false : requireActionApproval,
                autoApprove: autoApprove,
                targetTabId: targetTabId,
                humanTimeoutSecs: timeout,
                headless: headless
            )
            let created = try await api.startTask(profileId: profileId, spec: spec)
            if let i = agentTasks.firstIndex(where: { $0.id == created.id }) {
                agentTasks[i] = created
            } else {
                agentTasks.insert(created, at: 0)
            }
            recordAgentPrompt(task)
            banner = Banner(level: .success, text: "Agent task started — runs until Cancel or it finishes.")
            await syncRunningFromServer()
            refreshAgentTaskLoop()
        } catch {
            report(error, doing: "start that agent task")
        }
    }

    /// Explicit user Stop/Cancel. The only UI path that asks hollow-api to end a live task.
    func cancelAgentTask(id: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let updated = try await api.cancelTask(id: id)
            if let i = agentTasks.firstIndex(where: { $0.id == id }) {
                agentTasks[i] = updated
            }
            banner = Banner(level: .info, text: "Task cancelled.")
        } catch {
            report(error, doing: "cancel that task")
        }
    }

    /// Resumes a task paused in `awaiting_human` (`POST /tasks/{id}/resume`).
    func resumeAgentTask(id: String, operatorNote: String? = nil) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let trimmed = operatorNote?.trimmingCharacters(in: .whitespacesAndNewlines)
            let updated = try await api.resumeTask(
                id: id,
                operatorNote: (trimmed?.isEmpty == false) ? trimmed : nil
            )
            if let i = agentTasks.firstIndex(where: { $0.id == id }) {
                agentTasks[i] = updated
            }
            banner = Banner(level: .success, text: "Task resumed after operator review.")
            ensureAgentTaskPolling()
        } catch {
            report(error, doing: "resume that task")
        }
    }

    /// Yields a running task to the human operator (`POST /tasks/{id}/yield`) for shared browser control.
    func yieldAgentTask(id: String, reason: String? = nil) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let updated = try await api.yieldTask(id: id, reason: reason)
            if let i = agentTasks.firstIndex(where: { $0.id == id }) {
                agentTasks[i] = updated
            }
            banner = Banner(level: .info, text: "Task yielded — interact freely in the browser, then click Continue.")
            updateHumanGatePresence(current: agentTasks)
            ensureAgentTaskPolling()
        } catch {
            report(error, doing: "yield that task")
        }
    }

    /// Injects a live operator guidance note into the running task's next observation (`POST /tasks/{id}/nudge`).
    func nudgeAgentTask(id: String, message: String) async -> Bool {
        let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return false
        }
        do {
            let updated = try await api.nudgeTask(id: id, message: trimmed)
            if let i = agentTasks.firstIndex(where: { $0.id == id }) {
                agentTasks[i] = updated
            }
            banner = Banner(level: .info, text: "Queued operator nudge for the next step.")
            return true
        } catch {
            report(error, doing: "nudge that running task")
            return false
        }
    }

    /// Runs a saved or demonstration-recorded Hybrid Playbook against `profileId`.
    func runSavedPlaybook(
        profileId: String,
        playbook: PlaybookSummaryView,
        params: [String: String] = [:]
    ) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to run playbooks.")
            return
        }
        agentBusy.insert(profileId)
        defer { agentBusy.remove(profileId) }
        banner = Banner(level: .info, text: "Running playbook “\(playbook.name)”…")
        do {
            let out = try await api.runPlaybook(
                profileId: profileId,
                playbookId: playbook.id,
                params: params
            )
            if out.passed {
                banner = Banner(level: .success, text: "Playbook “\(playbook.name)” completed.")
            } else {
                banner = Banner(level: .failure, text: out.error ?? "Playbook “\(playbook.name)” failed.")
            }
            if let playbooks = try? await api.listPlaybooks() {
                savedPlaybooks = playbooks
            }
            await syncRunningFromServer()
        } catch {
            report(error, doing: "run playbook \(playbook.name)")
        }
    }

    func promotePlaybookHeals(playbookId: String, healIds: [String] = []) async {
        guard let api = server.api else { return }
        do {
            _ = try await api.promotePlaybookHeals(playbookId: playbookId, healIds: healIds)
            savedPlaybooks = (try? await api.listPlaybooks()) ?? savedPlaybooks
            banner = Banner(level: .success, text: "Promoted quarantined selector heals into playbook.")
        } catch {
            report(error, doing: "promote selector heals")
        }
    }

    func discardPlaybookHeals(playbookId: String) async {
        guard let api = server.api else { return }
        do {
            _ = try await api.discardPlaybookHeals(playbookId: playbookId)
            savedPlaybooks = (try? await api.listPlaybooks()) ?? savedPlaybooks
            banner = Banner(level: .info, text: "Discarded quarantined selector heals.")
        } catch {
            report(error, doing: "discard selector heals")
        }
    }

    func deletePlaybook(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deletePlaybook(id: id)
            savedPlaybooks.removeAll { $0.id == id }
            banner = Banner(level: .info, text: "Deleted playbook.")
        } catch {
            report(error, doing: "delete playbook")
        }
    }

    func saveVaultSecret(editingId: String?, input: VaultSecretInputModel) async -> Bool {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to manage Vault secrets.")
            return false
        }
        do {
            if let editingId {
                _ = try await api.updateVaultSecret(id: editingId, input: input)
            } else {
                _ = try await api.createVaultSecret(input)
            }
            vaultSecretChips = (try? await api.listVaultSecretChips()) ?? vaultSecretChips
            banner = Banner(level: .success, text: "Saved Vault entry @vault:\(input.alias).")
            return true
        } catch {
            report(error, doing: "save Vault secret")
            return false
        }
    }

    func deleteVaultSecret(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteVaultSecret(id: id)
            vaultSecretChips.removeAll { $0.id == id }
            banner = Banner(level: .info, text: "Deleted Vault secret.")
        } catch {
            report(error, doing: "delete Vault secret")
        }
    }

    func vaultLoginsTemplateCsvData() async -> Data {
        if let api = server.api, let data = try? await api.downloadVaultSecretsTemplateCsv() {
            return data
        }
        return Data(Self.offlineVaultLoginsTemplateCsv.utf8)
    }

    func importVaultSecretsCsv(
        csv: String,
        duplicateMode: VaultCsvDuplicateMode = .skip
    ) async -> VaultSecretsCsvImportResultModel? {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to import Vault logins from CSV.")
            return nil
        }
        do {
            let result = try await api.importVaultSecretsCsv(csv: csv, duplicateMode: duplicateMode)
            vaultSecretChips = (try? await api.listVaultSecretChips()) ?? vaultSecretChips
            let saved = result.created.count + result.updated.count
            let skipped = result.skipped.count
            let failed = result.errors.count
            if failed == 0 && skipped == 0 {
                banner = Banner(level: .success, text: "Imported \(saved) @vault login\(saved == 1 ? "" : "s") from CSV.")
            } else {
                let level: Banner.Level = saved > 0 ? .info : .failure
                banner = Banner(level: level, text: "Vault logins CSV import: \(saved) saved, \(skipped) skipped, \(failed) error\(failed == 1 ? "" : "s").")
            }
            return result
        } catch {
            report(error, doing: "import Vault logins CSV")
            return nil
        }
    }

    private static let offlineVaultLoginsTemplateCsv = """
        alias,primary_origin,username,password,totp_secret,api_token,allowed_origins,profile,allow_non_password_input
        example_portal,https://portal.example.com,ops@example.com,replace-with-strong-password,JBSWY3DPEHPK3PXP,,https://sso.example.com;https://auth.example.com,,false
        example_github,https://github.com,builder@example.com,replace-with-strong-password,,,,,false
        """

    private static func offlineAutofillTemplateCsv(kind: String?) -> String {
        switch kind {
        case "card":
            return """
            kind,alias,label,cardholder_name,card_number,card_exp_month,card_exp_year,card_cvv,billing_postal_code,billing_country,billing_region,billing_city,issuer_country,max_amount_dollars,allowed_currencies,allowed_merchants,require_known_psp_iframe,profile
            card,example_corp_visa,Example Test Visa,Alex Morgan,4242424242424242,08,2029,123,10001,US,NY,New York,US,250.00,USD;AUD,stripe.com;shop.example.com,true,
            card,example_eu_mc,Example Test Mastercard,Taylor Reid,5555555555554444,11,2030,456,3000,AU,VIC,Melbourne,AU,500.00,AUD,,true,
            """
        case "personal":
            return """
            kind,alias,label,full_name,first_name,last_name,email,phone,address_line1,address_line2,city,state,postal_code,country,date_of_birth,gov_id_number,shipping_notes,profile
            personal,example_home,Home Shipping,Alex Morgan,Alex,Morgan,alex@example.com,+1 555 010 9988,123 Market St,Suite 4B,San Francisco,CA,94105,US,1990-05-14,,Leave with concierge,
            """
        case "entity":
            return """
            kind,alias,label,legal_name,trade_name,tax_id,billing_email,billing_phone,address_line1,address_line2,city,state,postal_code,country,iban,bsb_account,profile
            entity,example_acme,Acme Labs Pty Ltd,Acme Labs Pty Ltd,Acme Cloud,ABN-12345678901,ap@acme.example.com,+61 3 5550 1200,200 Collins St,Level 9,Melbourne,VIC,3000,AU,,062-000 12345678,
            """
        default:
            return """
            kind,alias,label,cardholder_name,card_number,card_exp_month,card_exp_year,card_cvv,billing_postal_code,billing_country,billing_region,billing_city,issuer_country,max_amount_dollars,allowed_currencies,allowed_merchants,require_known_psp_iframe,full_name,email,phone,address_line1,address_line2,city,state,postal_code,country,date_of_birth,gov_id_number,shipping_notes,legal_name,trade_name,tax_id,billing_email,billing_phone,iban,bsb_account,profile
            card,example_corp_visa,Example Test Visa,Alex Morgan,4242424242424242,08,2029,123,10001,US,NY,New York,US,250.00,USD;AUD,stripe.com;shop.example.com,true,,,,,,,,,,,,,,,,,,,,
            personal,example_home,Home Shipping,,,,,,,,,,,,,,,Alex Morgan,alex@example.com,+1 555 010 9988,123 Market St,Suite 4B,San Francisco,CA,94105,US,1990-05-14,,Leave with concierge,,,,,,,,
            entity,example_acme,Acme Labs Pty Ltd,,,,,,,,,,,,,,,,,,,200 Collins St,Level 9,Melbourne,VIC,3000,AU,,,,Acme Labs Pty Ltd,Acme Cloud,ABN-12345678901,ap@acme.example.com,+61 3 5550 1200,,062-000 12345678,
            """
        }
    }

    func startFleetBatch(_ spec: BatchSpecInputModel) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to launch fleet batches.")
            return
        }
        do {
            let created = try await api.startBatch(spec)
            fleetBatches.insert(created, at: 0)
            banner = Banner(level: .success, text: "Started fleet batch “\(created.name)” across \(spec.profileIds.count) profile(s).")
        } catch {
            report(error, doing: "start fleet batch")
        }
    }

    func cancelFleetBatch(id: String) async {
        guard let api = server.api else { return }
        do {
            let updated = try await api.cancelBatch(id: id)
            if let idx = fleetBatches.firstIndex(where: { $0.id == id }) {
                fleetBatches[idx] = updated
            }
            banner = Banner(level: .info, text: "Cancelled fleet batch.")
        } catch {
            report(error, doing: "cancel fleet batch")
        }
    }

    func createAgentSchedule(_ spec: ScheduleSpecModel) async -> Bool {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to create schedules.")
            return false
        }
        do {
            _ = try await api.upsertSchedule(spec)
            agentSchedules = (try? await api.listSchedules()) ?? agentSchedules
            banner = Banner(level: .success, text: "Saved recurring schedule “\(spec.name)”.")
            return true
        } catch {
            report(error, doing: "save schedule")
            return false
        }
    }

    func toggleAgentSchedule(id: String, active: Bool) async {
        guard let api = server.api else { return }
        do {
            let updated = try await api.setScheduleActive(id: id, active: active)
            if let idx = agentSchedules.firstIndex(where: { $0.id == id }) {
                agentSchedules[idx] = updated
            }
        } catch {
            report(error, doing: "toggle schedule")
        }
    }

    func deleteAgentSchedule(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteSchedule(id: id)
            agentSchedules.removeAll { $0.id == id }
            banner = Banner(level: .info, text: "Deleted schedule.")
        } catch {
            report(error, doing: "delete schedule")
        }
    }

    func mintScopedAutomationToken(_ input: ScopedTokenInputModel) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to mint scoped tokens.")
            return
        }
        do {
            let minted = try await api.mintScopedToken(input)
            lastMintedScopedToken = minted.token
            scopedTokens = (try? await api.listScopedTokens()) ?? scopedTokens
            banner = Banner(level: .success, text: "Minted scoped token “\(minted.record.name)” — copy it now (shown once).")
        } catch {
            report(error, doing: "mint scoped token")
        }
    }

    func revokeScopedAutomationToken(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.revokeScopedToken(id: id)
            scopedTokens.removeAll { $0.id == id }
            banner = Banner(level: .info, text: "Revoked scoped token.")
        } catch {
            report(error, doing: "revoke scoped token")
        }
    }

    // MARK: - Zero-Knowledge Cloud Vault

    private(set) var cloudSyncStatus: CloudSyncStatusModel?
    private(set) var cloudLeases: [CloudLeaseModel] = []
    private(set) var lastCloudSyncResult: CloudSyncRunResultModel?
    var generatedCloudVaultKey: String?
    private(set) var cloudSyncBusy = false

    func loadCloudSyncStatus() async {
        guard let api = server.api else { return }
        if let st = try? await api.getCloudSyncStatus() {
            cloudSyncStatus = st
        }
        if let ls = try? await api.listCloudLeases() {
            cloudLeases = ls
        }
    }

    func generateNewCloudVaultKey() async -> String? {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to generate a Vault Secret Key.")
            return nil
        }
        do {
            let gen = try await api.generateCloudVaultKey()
            generatedCloudVaultKey = gen.secretKey
            return gen.secretKey
        } catch {
            report(error, doing: "generate Vault Secret Key")
            return nil
        }
    }

    func saveCloudSyncConfig(_ input: CloudSyncConfigInputModel) async -> Bool {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to configure Cloud Vault.")
            return false
        }
        cloudSyncBusy = true
        defer { cloudSyncBusy = false }
        do {
            cloudSyncStatus = try await api.updateCloudSyncConfig(input)
            cloudLeases = (try? await api.listCloudLeases()) ?? []
            banner = Banner(
                level: .success,
                text: "Saved Zero-Knowledge Cloud Vault configuration (\(input.provider.label))."
            )
            return true
        } catch {
            report(error, doing: "save Cloud Vault configuration")
            return false
        }
    }

    func disconnectCloudVault() async {
        guard let api = server.api else { return }
        do {
            cloudSyncStatus = try await api.disconnectCloudSync()
            cloudLeases = []
            lastCloudSyncResult = nil
            banner = Banner(level: .info, text: "Disconnected Cloud Vault on this Mac. Local data remains intact.")
        } catch {
            report(error, doing: "disconnect Cloud Vault")
        }
    }

    func pushToCloudVault() async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to push to Cloud Vault.")
            return
        }
        cloudSyncBusy = true
        defer { cloudSyncBusy = false }
        do {
            let res = try await api.pushCloudSync()
            lastCloudSyncResult = res
            await loadCloudSyncStatus()
            banner = Banner(
                level: .success,
                text: "Pushed encrypted snapshot rev #\(res.revision) (\(res.encryptedBytes) bytes · XChaCha20-Poly1305)."
            )
        } catch {
            report(error, doing: "push encrypted Cloud Vault snapshot")
        }
    }

    func pullFromCloudVault() async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to pull from Cloud Vault.")
            return
        }
        cloudSyncBusy = true
        defer { cloudSyncBusy = false }
        do {
            let res = try await api.pullCloudSync()
            lastCloudSyncResult = res
            await refresh()
            await loadAgentsStudioData()
            await loadCloudSyncStatus()
            banner = Banner(
                level: .success,
                text: "Pulled & re-sealed snapshot rev #\(res.revision) (\(res.counts.profiles) profiles, \(res.counts.playbooks) playbooks, \(res.counts.vaultSecrets) vault secrets)."
            )
        } catch {
            report(error, doing: "pull encrypted Cloud Vault snapshot")
        }
    }

    func forceReleaseCloudLease(profileId: String) async {
        guard let api = server.api else { return }
        do {
            try await api.forceReleaseCloudLease(profileId: profileId)
            cloudLeases = (try? await api.listCloudLeases()) ?? []
            banner = Banner(level: .info, text: "Released remote Cloud Vault lease.")
        } catch {
            report(error, doing: "release Cloud Vault lease")
        }
    }

    // MARK: - Mirrored Focus Browser

    private(set) var agentMirrorFrames: [String: AgentMirrorFrameModel] = [:]

    func refreshProfileAgentMirror(profileId: String) async {
        guard let api = server.api else { return }
        if let mirror = try? await api.getProfileAgentMirror(profileId: profileId) {
            agentMirrorFrames[profileId] = mirror
        }
    }

    /// Pull the API registry into the UI mirror (live + finished within process lifetime).
    func listAgentTasks() async {
        await syncAgentTasksFromServer(reportErrors: true)
    }

    /// Reattach: refresh from hollow-api and subscribe to live SSE (falling back to polling on stream failure).
    /// Safe to call from any pane `onAppear`; does not cancel runs.
    func syncAgentTasksFromServer(reportErrors: Bool = false) async {
        guard let api = server.api else { return }
        do {
            let latest = try await api.listTasks()
            agentTasks = latest
            if let budget = try? await api.getAgentBudget() {
                agentBudget = budget
            }
            updateHumanGatePresence(current: latest)
            ensureAgentEventStream()
            ensureAgentTaskPolling()
        } catch {
            if reportErrors {
                report(error, doing: "list agent tasks")
            }
        }
    }

    /// Maintains a live `GET /agent/events` SSE connection while `hollow-api` is running (`#9`),
    /// delivering instant step, workspace, human-gate, and completion updates without poll latency.
    func ensureAgentEventStream() {
        guard server.api != nil else { return }
        if agentEventStreamTask != nil { return }
        agentSSEGeneration &+= 1
        let gen = agentSSEGeneration
        agentEventStreamTask = Task { [weak self] in
            defer {
                Task { @MainActor in
                    guard let self, self.agentSSEGeneration == gen else { return }
                    self.isAgentSSEConnected = false
                    self.agentEventStreamTask = nil
                }
            }
            let sseDecoder = JSONDecoder()
            sseDecoder.keyDecodingStrategy = .convertFromSnakeCase
            while !Task.isCancelled {
                guard let self, let api = await MainActor.run(body: {
                    self.agentSSEGeneration == gen ? self.server.api : nil
                }) else { return }
                do {
                    try await api.streamAgentEvents(
                        onConnected: {
                            await MainActor.run {
                                guard self.agentSSEGeneration == gen else { return }
                                self.isAgentSSEConnected = true
                            }
                        },
                        onEvent: { eventName, dataString in
                            guard await MainActor.run(body: { self.agentSSEGeneration == gen }) else { return }
                            await self.handleAgentSSEFrame(
                                eventName: eventName,
                                dataString: dataString,
                                decoder: sseDecoder
                            )
                        }
                    )
                } catch {
                    await MainActor.run {
                        guard self.agentSSEGeneration == gen else { return }
                        self.isAgentSSEConnected = false
                        if self.agentTasks.contains(where: \.isLive) {
                            self.refreshAgentTaskLoop()
                        }
                    }
                }
                if Task.isCancelled { return }
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private func handleAgentSSEFrame(
        eventName: String,
        dataString: String,
        decoder: JSONDecoder
    ) async {
        guard let api = server.api else { return }
        if eventName == "active_tasks",
           let snap = try? decoder.decode([AgentTaskView].self, from: Data(dataString.utf8)) {
            for item in snap {
                if let idx = agentTasks.firstIndex(where: { $0.id == item.id }) {
                    agentTasks[idx] = item
                } else {
                    agentTasks.insert(item, at: 0)
                }
            }
            updateHumanGatePresence(current: agentTasks)
            return
        }

        guard let ev = try? decoder.decode(AgentSSEEventModel.self, from: Data(dataString.utf8)) else {
            return
        }
        let wasLive = agentTasks.first(where: { $0.id == ev.taskId })?.isLive ?? true
        if let refreshed = try? await api.getTask(id: ev.taskId) {
            if let idx = agentTasks.firstIndex(where: { $0.id == refreshed.id }) {
                agentTasks[idx] = refreshed
            } else {
                agentTasks.insert(refreshed, at: 0)
            }
            updateHumanGatePresence(current: agentTasks)
            if wasLive && !refreshed.isLive {
                announceCompletedTask(refreshed)
                await syncRunningFromServer()
                if let budget = try? await api.getAgentBudget() {
                    agentBudget = budget
                }
                if let mirror = try? await api.getProfileAgentMirror(profileId: refreshed.profileId) {
                    agentMirrorFrames[refreshed.profileId] = mirror
                }
            } else if ev.kind == "step_recorded" {
                if let budget = try? await api.getAgentBudget() {
                    agentBudget = budget
                }
            }
        }
    }

    private func announceCompletedTask(_ task: AgentTaskView) {
        var action: Banner.Action? = nil
        if task.isFailed {
            let lower = task.summary.lowercased()
            if (lower.contains("407")
                || lower.contains("requires authentication")
                || lower.contains("rejected its stored")
                || lower.contains("re-enter the proxy's password")
                || lower.contains("proxy")),
               let profile = profiles.first(where: { $0.id == task.profileId }),
               let proxyId = profile.proxyId,
               let proxy = proxies.first(where: { $0.id == proxyId }) {
                action = Banner.Action(
                    title: "Fix \(proxy.name)…",
                    id: "fixProxyCredentials:\(proxy.id)"
                )
            }
        }
        banner = Banner(
            level: task.isFailed ? .failure : .success,
            text: "Agent task completed: \(task.summary)",
            action: action
        )
    }

    /// Updates the macOS Dock badge, actionable banner, and user notification when tasks
    /// enter or leave `awaiting_human` (`#11` Human-Gate Presence).
    private func updateHumanGatePresence(current: [AgentTaskView]) {
        let gated = current.filter(\.isAwaitingHuman)
        let gatedIds = Set(gated.map(\.id))
        notifiedGateTaskIds.formIntersection(gatedIds)

        // Safely update Dock badge when NSApp is initialized in bundled app runtime.
        if Bundle.main.bundleURL.pathExtension == "app" {
            NSApp?.dockTile.badgeLabel = gated.isEmpty ? nil : "\(gated.count)"
        }

        for task in gated where !notifiedGateTaskIds.contains(task.id) {
            notifiedGateTaskIds.insert(task.id)
            let pName = profiles.first(where: { $0.id == task.profileId })?.name ?? "Profile"
            let reason = task.humanGate?.reason ?? "Operator review required"
            banner = Banner(
                level: .info,
                text: "\(pName) awaiting review: \(reason)",
                action: Banner.Action(
                    title: "Review & Approve",
                    id: "openAwaitingTask:\(task.profileId)"
                )
            )
            postHumanGateSystemNotificationIfBundled(
                taskId: task.id,
                profileName: pName,
                reason: reason
            )
        }
    }

    private func postHumanGateSystemNotificationIfBundled(
        taskId: String,
        profileName: String,
        reason: String
    ) {
        // Guard strictly so `swift test` unbundled XCTest/Swift-Testing runners never invoke UNUserNotificationCenter.
        guard Bundle.main.bundleURL.pathExtension == "app",
              Bundle.main.bundleIdentifier != nil else {
            return
        }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { granted, _ in
            guard granted else { return }
            let content = UNMutableNotificationContent()
            content.title = "Hollow · \(profileName) Needs Review"
            content.body = reason
            content.sound = .default
            let req = UNNotificationRequest(
                identifier: "hollow-gate-\(taskId)",
                content: content,
                trigger: nil
            )
            UNUserNotificationCenter.current().add(req)
        }
    }

    /// Kick the fallback live-task poll loop if SSE is disconnected while any task is running.
    /// Cancelling this Swift poll Task never cancels the hollow-api run.
    func ensureAgentTaskPolling() {
        ensureAgentEventStream()
        guard agentTasks.contains(where: { $0.isLive }) else { return }
        if isAgentSSEConnected { return }
        if agentPollingTask != nil { return }
        refreshAgentTaskLoop()
    }

    private func refreshAgentTaskLoop() {
        guard server.api != nil else { return }
        agentPollGeneration += 1
        let generation = agentPollGeneration
        agentPollingTask?.cancel()
        agentPollingTask = Task { [weak self] in
            defer {
                Task { @MainActor in
                    guard let self else { return }
                    if self.agentPollGeneration == generation {
                        self.agentPollingTask = nil
                    }
                }
            }
            while true {
                if Task.isCancelled { return }
                guard let self else { return }
                if await MainActor.run(body: { self.isAgentSSEConnected }) { return }
                guard let api = self.server.api else { return }
                let previouslyLive: Set<String> = await MainActor.run {
                    Set(self.agentTasks.filter(\.isLive).map(\.id))
                }
                do {
                    let latest = try await api.listTasks()
                    await self.syncRunningFromServer()
                    await MainActor.run {
                        self.agentTasks = latest
                        self.updateHumanGatePresence(current: latest)
                        for task in latest where previouslyLive.contains(task.id) && !task.isLive {
                            self.announceCompletedTask(task)
                        }
                    }
                } catch {
                    // Transient blip: keep polling while we still believe something is live.
                }
                let hasLive = await MainActor.run { self.agentTasks.contains(where: \.isLive) }
                if !hasLive { return }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    /// Clears the UI mirror when the API process is going away. Does not send cancel
    /// RPCs — stopping hollow-api ends in-memory tasks with the process.
    func cleanupAgentTasks() {
        agentPollGeneration += 1
        agentSSEGeneration &+= 1
        agentPollingTask?.cancel()
        agentPollingTask = nil
        agentEventStreamTask?.cancel()
        agentEventStreamTask = nil
        isAgentSSEConnected = false
        notifiedGateTaskIds.removeAll()
        if Bundle.main.bundleURL.pathExtension == "app" {
            NSApp?.dockTile.badgeLabel = nil
        }
        agentTasks = []
        agentBusy = []
    }

    // MARK: - Appearance


    func setSkin(_ skin: Skin) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "Start the server to save appearance.")
            return
        }
        do {
            self.skin = try await api.setSkin(skin)
            banner = Banner(level: .success, text: "Appearance saved.")
        } catch {
            report(error, doing: "save the appearance")
        }
    }

    // MARK: - Shutdown

    /// Called when the window closes. Browsers first, then the server.
    func shutdown() async {
        await stopAllBrowsers()
        await server.stop()
    }

    // MARK: - Reporting

    private func report(_ error: any Error, doing verb: String) {
        let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
        let lower = message.lowercased()
        var action: Banner.Action? = nil
        if let apiErr = error as? HollowAPIError {
            switch apiErr {
            case let .proxyCredential(_, _, proxyId, proxyName):
                // Launch was blocked by a stored password that no longer opens.
                // The fix is two clicks away: open that proxy's editor with
                // the password field focused. The banner keeps the sentence too
                // — the button is the shortcut, not the whole story.
                action = Banner.Action(
                    title: "Fix \(proxyName)…",
                    id: "fixProxyCredentials:\(proxyId)"
                )
            case let .server(status, _) where status == 409:
                if lower.contains("not running") || lower.contains("stopped") {
                    action = Banner.Action(title: "Launch", id: "launchSelected")
                } else if lower.contains("already") && lower.contains("running") {
                    action = Banner.Action(title: "Stop", id: "stopSelected")
                } else if lower.contains("proxy") {
                    action = Banner.Action(title: "Proxies", id: "openProxies")
                }
            case .server:
                break
            case .transport(_):
                if !serverState.isRunning {
                    action = Banner.Action(title: "Start server", id: "startServer")
                } else {
                    action = Banner.Action(title: "Refresh", id: "refresh")
                }
            }
        } else if !serverState.isRunning {
            action = Banner.Action(title: "Start server", id: "startServer")
        }
        banner = Banner(level: .failure, text: "Could not \(verb): \(message)", action: action)
    }

    /// Destination keys the shell maps onto `NavItem` for banner actions.
    enum BannerNav: String, Sendable {
        case proxies, preferences, help
    }

    /// Maps banner action ids to behaviour. Returns a nav hint the shell may apply.
    @discardableResult
    func handleBannerAction(_ action: Banner.Action) -> BannerNav? {
        switch action.id {
        case "launchSelected":
            let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
            Task { await launchSelected(themed: themed) }
            return nil
        case "stopSelected":
            Task { await stopSelected() }
            return nil
        case "startServer":
            Task { await startServer() }
            return nil
        case "refresh":
            Task { await refresh() }
            return nil
        case let id where id.hasPrefix("relaunchAfterProxyFix:"):
            let profileId = String(id.dropFirst("relaunchAfterProxyFix:".count))
            selectedProfileId = profileId
            let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
            Task { await launchSelected(themed: themed) }
            return nil
        case "openProxies":
            return .proxies
        case let id where id.hasPrefix("fixProxyCredentials:"):
            // Remembered, not just navigated: the profile that failed to launch
            // is still selected, and once the password is re-entered the offer
            // to relaunch has to name what it will retry.
            let proxyId = String(id.dropFirst("fixProxyCredentials:".count))
            pendingFixProxyId = proxyId
            return .proxies
        case "openPreferences":
            return .preferences
        case "openHelp":
            return .help
        case let id where id.hasPrefix("openAwaitingTask:"):
            let profileId = String(id.dropFirst("openAwaitingTask:".count))
            openProfileAgent(profileId: profileId)
            return nil
        default:
            return nil
        }
    }

    // MARK: - Recent archives (disk)

    private static let recentArchivesFile = "recent-archives.json"

    private static func recentArchivesURL(in dataRoot: URL) -> URL {
        dataRoot.appending(path: recentArchivesFile)
    }

    private static func loadRecentArchives(from dataRoot: URL) -> [ArchiveExport] {
        let url = recentArchivesURL(in: dataRoot)
        guard let data = try? Data(contentsOf: url),
              let decoded = try? JSONDecoder().decode([ArchiveExport].self, from: data) else {
            return []
        }
        return Array(decoded.prefix(20))
    }

    private static func persistRecentArchives(_ items: [ArchiveExport], to dataRoot: URL) {
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        let url = recentArchivesURL(in: dataRoot)
        guard let data = try? JSONEncoder().encode(Array(items.prefix(20))) else { return }
        try? data.write(to: url, options: .atomic)
    }

    // MARK: - Agent prompt history (disk)

    /// Records a started task description. Skips blanks and consecutive duplicates.
    func recordAgentPrompt(_ task: String) {
        let next = AgentPromptHistoryLogic.recording(task, into: agentPromptHistory)
        guard next != agentPromptHistory else { return }
        agentPromptHistory = next
        Self.persistAgentPromptHistory(agentPromptHistory, to: server.dataRoot)
    }

    /// Clears the local prompt history list (not server run records).
    func clearAgentPromptHistory() {
        guard !agentPromptHistory.isEmpty else { return }
        agentPromptHistory = []
        Self.persistAgentPromptHistory(agentPromptHistory, to: server.dataRoot)
    }

    private static let agentPromptHistoryFile = "agent-prompt-history.json"

    private static func agentPromptHistoryURL(in dataRoot: URL) -> URL {
        dataRoot.appending(path: agentPromptHistoryFile)
    }

    private static func loadAgentPromptHistory(from dataRoot: URL) -> [String] {
        let url = agentPromptHistoryURL(in: dataRoot)
        guard let data = try? Data(contentsOf: url),
              let decoded = try? JSONDecoder().decode([String].self, from: data) else {
            return []
        }
        return Array(decoded.prefix(AgentPromptHistoryLogic.maxEntries))
    }

    private static func persistAgentPromptHistory(_ items: [String], to dataRoot: URL) {
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        let url = agentPromptHistoryURL(in: dataRoot)
        guard let data = try? JSONEncoder().encode(Array(items.prefix(AgentPromptHistoryLogic.maxEntries))) else { return }
        try? data.write(to: url, options: .atomic)
    }
}

/// Pure helpers for agent prompt history (unit-tested).
enum AgentPromptHistoryLogic {
    /// Cap for persisted prompt descriptions (newest first).
    static let maxEntries = 40

    /// Insert trimmed prompt at front; skip empty; drop prior equal entries (move-to-front); cap length.
    static func recording(_ prompt: String, into existing: [String], maxEntries: Int = maxEntries) -> [String] {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return existing }
        if existing.first == trimmed { return existing }
        var next = existing.filter { $0 != trimmed }
        next.insert(trimmed, at: 0)
        if next.count > maxEntries {
            next = Array(next.prefix(maxEntries))
        }
        return next
    }
}

/// The editable copy of a profile.
///
/// A value type, so editing is free of side effects and Cancel is a matter of
/// dropping the draft rather than refetching.
struct ProfileDraft: Equatable {
    var id: String?
    var name: String = ""
    var color: String = "#adb1eb"
    var geometry = WindowGeometry(maxWidth: 1512, maxHeight: 982, minWidth: nil, minHeight: nil)
    var settings = BrowserSettings.default
    var proxyId: String?
    var identityId: String?
    var proxyRequired: Bool = false
    var engine: ProfileEngine = .vendored
    /// What the tag and folder fields hold while typing; cleaned on save.
    var tagsText = ""
    var folderText = ""
    var tags: [String] {
        get { ProfileOrganisation.parseTags(tagsText) }
        set { tagsText = newValue.joined(separator: ", ") }
    }
    var folder: String? {
        get { ProfileOrganisation.cleanFolder(folderText) }
        set { folderText = newValue ?? "" }
    }
    /// What the server last had, so tags/folder are only sent when changed.
    private var savedTags: [String] = []
    private var savedFolder: String?

    init() {}

    init(profile: Profile) {
        tags = profile.tags
        folder = profile.folder
        savedTags = profile.tags
        savedFolder = profile.folder
        id = profile.id
        name = profile.name
        color = profile.color
        geometry = profile.geometry
        settings = profile.settings
        proxyId = profile.proxyId
        identityId = profile.identityId
        proxyRequired = profile.proxyRequired
        engine = profile.engine
    }

    mutating func selectProxy(_ next: String?) {
        proxyId = next
        if next != nil {
            proxyRequired = true
        }
    }

    /// The `ProfileSpec` the API expects.
    ///
    /// Everything is sent, not just what changed: the server applies settings
    /// as a replacement. Attachment ids are always encoded (nil → JSON null) so
    /// selecting Proxy/Identity → None actually clears on the server.
    var spec: ProfileSpec {
        let sanitizedGeometry = WindowGeometry(
            maxWidth: (geometry.maxWidth ?? 0) > 0 ? geometry.maxWidth : 1512,
            maxHeight: (geometry.maxHeight ?? 0) > 0 ? geometry.maxHeight : 982,
            minWidth: geometry.minWidth.flatMap { $0 > 0 ? $0 : nil },
            minHeight: geometry.minHeight.flatMap { $0 > 0 ? $0 : nil }
        )
        var spec = ProfileSpec(
            name: name.trimmingCharacters(in: .whitespacesAndNewlines),
            color: color.isEmpty ? nil : color,
            geometry: sanitizedGeometry,
            settings: settings,
            proxyId: proxyId,
            identityId: identityId,
            proxyRequired: proxyId != nil ? true : proxyRequired,
            engine: engine
        )
        if tags != savedTags { spec.tags = tags }
        if folder != savedFolder {
            spec.sendsFolder = true
            spec.folder = folder
        }
        return spec
    }

    var isValid: Bool {
        guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return false
        }
        let maxW = geometry.maxWidth ?? 1512
        let maxH = geometry.maxHeight ?? 982
        guard maxW > 0, maxH > 0 else { return false }
        if let minW = geometry.minWidth, (minW <= 0 || minW > maxW) { return false }
        if let minH = geometry.minHeight, (minH <= 0 || minH > maxH) { return false }
        return true
    }
}

/// The editable copy of a proxy.
///
/// The password is the awkward field, and the server's rule is stricter than it
/// first looks. `ProxyInput.password` is write-only — `ProxyView` carries only
/// `has_credentials`, so a sealed secret can never be read back and therefore
/// never resent. The server's documented contract for an update is that
/// credentials are replaced wholesale: omitting the password *removes* the
/// stored one rather than leaving it alone.
///
/// So this draft does two things. It refuses to build a half-configuration,
/// because a username or a password without the other is rejected outright.
/// And it reports `clearsStoredCredentials`, so the editor can make a
/// destructive save ask first rather than quietly wiping a secret the user
/// never saw.
struct ProxyDraft: Equatable {
    var id: String?
    var name: String = ""
    var kind: ProxyKind = .http
    var host: String = ""
    var port: String = ""
    var username: String = ""
    var password: String = ""
    var socksRemoteDns: Bool = false
    var expectedCountry: String = ""
    var expectedIp: String = ""

    /// True when the server is holding a sealed password for this proxy. The
    /// value itself is not available, so the field cannot be prefilled.
    var hadStoredCredentials: Bool = false

    /// When `true` on an existing credentialed proxy and both credential fields
    /// are left blank, saving (or testing) instructs the server to preserve its
    /// sealed credentials rather than clearing them. Defaults to `false` in the
    /// empty initializer and `true` in `init(proxy:)` when `proxy.hasCredentials`.
    var preserveStoredCredentials: Bool = false

    init() {}

    init(proxy: ProxyView) {
        id = proxy.id
        name = proxy.name
        kind = proxy.kind
        host = proxy.host
        port = String(proxy.port)
        socksRemoteDns = proxy.kind == .socks5 ? true : proxy.socksRemoteDns
        expectedCountry = proxy.expectedCountry ?? ""
        expectedIp = proxy.expectedIp ?? ""
        hadStoredCredentials = proxy.hasCredentials
        preserveStoredCredentials = proxy.hasCredentials
    }

    var isNew: Bool { id == nil }

    /// Captures the connection- and auth-relevant fields so the editor can
    /// clear a stale proxy probe result when any of them change.
    var probeFingerprint: String {
        let h = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let p = port.trimmingCharacters(in: .whitespacesAndNewlines)
        let u = username.trimmingCharacters(in: .whitespacesAndNewlines)
        return "\(kind.rawValue)|\(h)|\(p)|\(socksRemoteDns)|\(u)|\(password)|\(preserveStoredCredentials)"
    }

    /// Parsed port, or `nil` when the field is not a number in `1...65535`.
    var parsedPort: Int? {
        guard let value = Int(port.trimmingCharacters(in: .whitespaces)),
              (1...65535).contains(value) else { return nil }
        return value
    }

    /// True when saving this draft as it stands would destroy a sealed password
    /// the user cannot see. The editor gates the save on confirming it.
    var clearsStoredCredentials: Bool {
        !isNew && hadStoredCredentials && !preserveStoredCredentials && password.isEmpty && input != nil
    }

    private var hostHasInvalidCharacters: Bool {
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmedHost.unicodeScalars.contains {
            CharacterSet.whitespacesAndNewlines.contains($0) || CharacterSet.controlCharacters.contains($0)
        }
    }

    /// The `ProxyInput` the API expects, or `nil` when the draft is not yet
    /// sendable.
    var input: ProxyInput? {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty,
              !trimmedHost.isEmpty,
              !hostHasInvalidCharacters,
              let port = parsedPort
        else {
            return nil
        }

        let trimmedUser = username.trimmingCharacters(in: .whitespacesAndNewlines)
        // A username and a password travel together or not at all. The server
        // rejects either half, so there is no point building the request.
        guard trimmedUser.isEmpty == password.isEmpty else { return nil }

        let keepExisting = !isNew && hadStoredCredentials && preserveStoredCredentials && trimmedUser.isEmpty && password.isEmpty

        return ProxyInput(
            name: trimmedName,
            kind: kind,
            host: trimmedHost,
            port: port,
            username: trimmedUser.isEmpty ? nil : trimmedUser,
            password: password.isEmpty ? nil : password,
            socksRemoteDns: kind == .socks5 ? true : false,
            expectedCountry: optional(expectedCountry),
            expectedIp: optional(expectedIp),
            preserveCredentials: keepExisting
        )
    }

    /// Payload suitable for probing a draft even before the user has typed a
    /// display name.
    var testInput: ProxyInput? {
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedHost.isEmpty,
              !hostHasInvalidCharacters,
              let port = parsedPort
        else {
            return nil
        }
        let trimmedUser = username.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmedUser.isEmpty == password.isEmpty else { return nil }

        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let keepExisting = !isNew && hadStoredCredentials && preserveStoredCredentials && trimmedUser.isEmpty && password.isEmpty

        return ProxyInput(
            name: trimmedName.isEmpty ? trimmedHost : trimmedName,
            kind: kind,
            host: trimmedHost,
            port: port,
            username: trimmedUser.isEmpty ? nil : trimmedUser,
            password: password.isEmpty ? nil : password,
            socksRemoteDns: kind == .socks5 ? true : false,
            expectedCountry: optional(expectedCountry),
            expectedIp: optional(expectedIp),
            preserveCredentials: keepExisting
        )
    }

    var testValidationMessage: String? {
        if host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "A proxy needs a host." }
        if hostHasInvalidCharacters { return "Host cannot contain whitespace or control characters." }
        if parsedPort == nil { return "The port must be between 1 and 65535." }
        let hasUser = !username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if !password.isEmpty && !hasUser { return "A password needs a username to go with it." }
        if password.isEmpty && hasUser { return "A username needs a password to go with it." }
        return nil
    }

    /// Why the draft cannot be sent, for display next to the disabled button.
    var validationMessage: String? {
        if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "A proxy needs a name." }
        if host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "A proxy needs a host." }
        if hostHasInvalidCharacters { return "Host cannot contain whitespace or control characters." }
        if parsedPort == nil { return "The port must be between 1 and 65535." }
        let hasUser = !username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if !password.isEmpty && !hasUser { return "A password needs a username to go with it." }
        if password.isEmpty && hasUser { return "A username needs a password to go with it." }
        return nil
    }

    private func optional(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// Parses common proxy string formats (`scheme://user:pass@host:port`,
    /// `user:pass@host:port`, `host:port:user:pass`, or `host:port`) and updates
    /// the draft's endpoint and credentials fields in place. Returns `true` when
    /// a valid `host` and `port` (`1...65535`) were extracted.
    @discardableResult
    mutating func applyQuickPaste(_ raw: String) -> Bool {
        var remainder = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !remainder.isEmpty else { return false }

        var parsedKind: ProxyKind?
        var remoteDns: Bool?

        if let schemeRange = remainder.range(of: "://") {
            let scheme = remainder[..<schemeRange.lowerBound].lowercased()
            switch scheme {
            case "socks5":
                parsedKind = .socks5
            case "socks5h":
                parsedKind = .socks5
                remoteDns = true
            case "http", "https":
                parsedKind = .http
            case "wireguard", "wg", "wire_guard":
                parsedKind = .wireGuard
            default:
                return false
            }
            remainder = String(remainder[schemeRange.upperBound...])
        }

        var parsedHost = ""
        var parsedPort = 0
        var parsedUser: String?
        var parsedPass: String?

        if let atIdx = remainder.lastIndex(of: "@") {
            let authPart = String(remainder[..<atIdx])
            var hostPortPart = String(remainder[remainder.index(after: atIdx)...])
            if let slashIdx = hostPortPart.firstIndex(of: "/") {
                hostPortPart = String(hostPortPart[..<slashIdx])
            }
            guard let colonIdx = hostPortPart.lastIndex(of: ":") else { return false }
            let h = String(hostPortPart[..<colonIdx]).trimmingCharacters(in: .whitespaces)
            let pStr = String(hostPortPart[hostPortPart.index(after: colonIdx)...]).trimmingCharacters(in: .whitespaces)
            guard !h.isEmpty, let p = Int(pStr), (1...65535).contains(p) else { return false }
            parsedHost = h
            parsedPort = p

            if let authColon = authPart.firstIndex(of: ":") {
                let u = String(authPart[..<authColon])
                let pw = String(authPart[authPart.index(after: authColon)...])
                if !u.isEmpty && !pw.isEmpty {
                    parsedUser = u.removingPercentEncoding ?? u
                    parsedPass = pw.removingPercentEncoding ?? pw
                }
            }
        } else {
            let parts = remainder.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
            if parts.count == 2 {
                let h = parts[0].trimmingCharacters(in: .whitespaces)
                var portRaw = parts[1]
                if let slashIdx = portRaw.firstIndex(of: "/") {
                    portRaw = String(portRaw[..<slashIdx])
                }
                let pStr = portRaw.trimmingCharacters(in: .whitespaces)
                guard !h.isEmpty, let p = Int(pStr), (1...65535).contains(p) else { return false }
                parsedHost = h
                parsedPort = p
            } else if parts.count >= 4 {
                let h = parts[0].trimmingCharacters(in: .whitespaces)
                let pStr = parts[1].trimmingCharacters(in: .whitespaces)
                let u = parts[2]
                let pw = parts[3...].joined(separator: ":")
                guard !h.isEmpty, let p = Int(pStr), (1...65535).contains(p), !u.isEmpty, !pw.isEmpty else {
                    return false
                }
                parsedHost = h
                parsedPort = p
                parsedUser = u
                parsedPass = pw
            } else {
                return false
            }
        }

        let prevHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        let prevPort = port.trimmingCharacters(in: .whitespacesAndNewlines)
        let endpointChanged =
            prevHost.caseInsensitiveCompare(parsedHost) != .orderedSame
            || prevPort != String(parsedPort)

        if let parsedKind {
            kind = parsedKind
        }
        if parsedKind == .socks5 || kind == .socks5 {
            socksRemoteDns = remoteDns ?? true
        } else if let remoteDns {
            socksRemoteDns = remoteDns
        } else {
            socksRemoteDns = false
        }
        host = parsedHost
        port = String(parsedPort)
        if let parsedUser, let parsedPass {
            username = parsedUser
            password = parsedPass
        } else if endpointChanged {
            preserveStoredCredentials = false
        }
        if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            name = parsedHost
        }
        return true
    }
}

/// A 1-click city/region preset for `IdentityDraft`.
struct GeoIdentityPreset: Identifiable, Hashable, Sendable {
    let id: String
    let city: String
    let countryCode: String
    let timezone: String
    let timezoneOffsetMinutes: Int
    let language: String
    let languagesCSV: String
    let latitude: String
    let longitude: String

    static let all: [GeoIdentityPreset] = [
        GeoIdentityPreset(
            id: "us-nyc",
            city: "New York",
            countryCode: "US",
            timezone: "America/New_York",
            timezoneOffsetMinutes: -300,
            language: "en-US",
            languagesCSV: "en-US, en",
            latitude: "40.7128",
            longitude: "-74.0060"
        ),
        GeoIdentityPreset(
            id: "us-lax",
            city: "Los Angeles",
            countryCode: "US",
            timezone: "America/Los_Angeles",
            timezoneOffsetMinutes: -480,
            language: "en-US",
            languagesCSV: "en-US, en",
            latitude: "34.0522",
            longitude: "-118.2437"
        ),
        GeoIdentityPreset(
            id: "gb-lon",
            city: "London",
            countryCode: "GB",
            timezone: "Europe/London",
            timezoneOffsetMinutes: 0,
            language: "en-GB",
            languagesCSV: "en-GB, en",
            latitude: "51.5074",
            longitude: "-0.1278"
        ),
        GeoIdentityPreset(
            id: "de-ber",
            city: "Berlin",
            countryCode: "DE",
            timezone: "Europe/Berlin",
            timezoneOffsetMinutes: 60,
            language: "de-DE",
            languagesCSV: "de-DE, de, en-US, en",
            latitude: "52.5200",
            longitude: "13.4050"
        ),
        GeoIdentityPreset(
            id: "nl-ams",
            city: "Amsterdam",
            countryCode: "NL",
            timezone: "Europe/Amsterdam",
            timezoneOffsetMinutes: 60,
            language: "nl-NL",
            languagesCSV: "nl-NL, nl, en-US, en",
            latitude: "52.3676",
            longitude: "4.9041"
        ),
        GeoIdentityPreset(
            id: "fr-par",
            city: "Paris",
            countryCode: "FR",
            timezone: "Europe/Paris",
            timezoneOffsetMinutes: 60,
            language: "fr-FR",
            languagesCSV: "fr-FR, fr, en-US, en",
            latitude: "48.8566",
            longitude: "2.3522"
        ),
        GeoIdentityPreset(
            id: "jp-tyo",
            city: "Tokyo",
            countryCode: "JP",
            timezone: "Asia/Tokyo",
            timezoneOffsetMinutes: 540,
            language: "ja-JP",
            languagesCSV: "ja-JP, ja, en-US, en",
            latitude: "35.6762",
            longitude: "139.6503"
        ),
        GeoIdentityPreset(
            id: "sg-sin",
            city: "Singapore",
            countryCode: "SG",
            timezone: "Asia/Singapore",
            timezoneOffsetMinutes: 480,
            language: "en-SG",
            languagesCSV: "en-SG, en",
            latitude: "1.3521",
            longitude: "103.8198"
        ),
        GeoIdentityPreset(
            id: "au-syd",
            city: "Sydney",
            countryCode: "AU",
            timezone: "Australia/Sydney",
            timezoneOffsetMinutes: 600,
            language: "en-AU",
            languagesCSV: "en-AU, en",
            latitude: "-33.8688",
            longitude: "151.2093"
        ),
        GeoIdentityPreset(
            id: "ca-tor",
            city: "Toronto",
            countryCode: "CA",
            timezone: "America/Toronto",
            timezoneOffsetMinutes: -300,
            language: "en-CA",
            languagesCSV: "en-CA, en",
            latitude: "43.6532",
            longitude: "-79.3832"
        ),
    ]
}


/// Editable copy of a geo identity.
struct IdentityDraft: Equatable {
    var id: String?
    var timezone: String = "Australia/Melbourne"
    var timezoneOffsetMinutes: String = "600"
    var language: String = "en-AU"
    var languagesCSV: String = "en-AU, en"
    var latitude: String = "-37.8136"
    var longitude: String = "144.9631"
    var accuracyMetres: String = "100"
    var claimedOs: ClaimedOs = .macos

    init() {}

    init(identity: GeoIdentity) {
        id = identity.id
        timezone = identity.timezone
        timezoneOffsetMinutes = String(identity.timezoneOffsetMinutes)
        language = identity.language
        languagesCSV = identity.languages.joined(separator: ", ")
        latitude = String(identity.latitude)
        longitude = String(identity.longitude)
        accuracyMetres = String(identity.accuracyMetres)
        claimedOs = identity.claimedOs
    }

    var input: IdentityInput? {
        let tz = timezone.trimmingCharacters(in: .whitespacesAndNewlines)
        let lang = language.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !tz.isEmpty, !lang.isEmpty else { return nil }
        guard let offset = Int(timezoneOffsetMinutes.trimmingCharacters(in: .whitespaces)),
              (-840...840).contains(offset),
              let lat = Double(latitude.trimmingCharacters(in: .whitespaces)),
              lat.isFinite, (-90.0...90.0).contains(lat),
              let lon = Double(longitude.trimmingCharacters(in: .whitespaces)),
              lon.isFinite, (-180.0...180.0).contains(lon),
              let accuracy = UInt32(accuracyMetres.trimmingCharacters(in: .whitespaces))
        else { return nil }
        let langs = languagesCSV
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        return IdentityInput(
            timezone: tz,
            timezoneOffsetMinutes: offset,
            language: lang,
            languages: langs,
            latitude: lat,
            longitude: lon,
            accuracyMetres: accuracy,
            claimedOs: claimedOs
        )
    }

    var validationMessage: String? {
        if timezone.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Timezone is required." }
        if language.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Language is required." }
        guard let offset = Int(timezoneOffsetMinutes.trimmingCharacters(in: .whitespaces)) else {
            return "Offset must be an integer (minutes)."
        }
        if !(-840...840).contains(offset) { return "Timezone offset must be between -840 and 840 minutes." }
        guard let lat = Double(latitude.trimmingCharacters(in: .whitespaces)), lat.isFinite else {
            return "Latitude must be a number."
        }
        if !(-90.0...90.0).contains(lat) { return "Latitude must be between -90 and 90." }
        guard let lon = Double(longitude.trimmingCharacters(in: .whitespaces)), lon.isFinite else {
            return "Longitude must be a number."
        }
        if !(-180.0...180.0).contains(lon) { return "Longitude must be between -180 and 180." }
        if UInt32(accuracyMetres.trimmingCharacters(in: .whitespaces)) == nil { return "Accuracy must be a whole number." }
        return nil
    }

    var title: String {
        let tz = timezone.trimmingCharacters(in: .whitespacesAndNewlines)
        return tz.isEmpty ? "Identity" : tz
    }

    mutating func applyPreset(_ preset: GeoIdentityPreset) {
        timezone = preset.timezone
        timezoneOffsetMinutes = String(preset.timezoneOffsetMinutes)
        language = preset.language
        languagesCSV = preset.languagesCSV
        latitude = preset.latitude
        longitude = preset.longitude
    }
}
