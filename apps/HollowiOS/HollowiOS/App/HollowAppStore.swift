//
//  HollowAppStore.swift
//  HollowiOS
//
//  Central Swift 6 @MainActor @Observable store powering both Mode A (Paired
//  Desktop Companion + Agent Cockpit) and Mode B (On-Device Isolated WKWebView
//  Browser + Keychain @vault / RFC 6238 TOTP).
//

import ActivityKit
import Foundation
import HollowKit
import SwiftUI
import WebKit

public enum HollowTab: String, CaseIterable, Identifiable, Hashable, Sendable {
    case fleet
    case cockpit
    case browser
    case vault

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .fleet: "Fleet"
        case .cockpit: "Cockpit"
        case .browser: "Browser"
        case .vault: "Vault"
        }
    }

    public var systemImage: String {
        switch self {
        case .fleet: "hexagon.fill"
        case .cockpit: "sparkles.rectangle.stack.fill"
        case .browser: "safari.fill"
        case .vault: "lock.shield.fill"
        }
    }
}

public enum HollowAppearanceChoice: String, CaseIterable, Identifiable, Sendable {
    case dark
    case light
    case system

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .dark: "Midnight Atlas"
        case .light: "Pearl Alabaster"
        case .system: "System"
        }
    }

    public var colorScheme: ColorScheme? {
        switch self {
        case .dark: .dark
        case .light: .light
        case .system: nil
        }
    }
}

@MainActor
@Observable
public final class HollowAppStore {
    // Navigation & UI
    public var selectedTab: HollowTab = .fleet
    public var appearance: HollowAppearanceChoice = .dark {
        didSet { UserDefaults.standard.set(appearance.rawValue, forKey: Keys.appearance) }
    }
    public var appLockEnabled: Bool = false {
        didSet { UserDefaults.standard.set(appLockEnabled, forKey: Keys.appLock) }
    }
    public var isLocked: Bool = false
    public var toastMessage: String?
    public var errorBanner: String?

    // Mode A — Companion Host & Fleet State
    public var pairedHosts: [PairedHost] = []
    public var activeHostId: UUID?
    public var isDemoMode: Bool = true
    public var hostConnected: Bool = false
    public var hostLatencyMs: Int?
    public var liveSSEConnected: Bool = false
    public var isRefreshing: Bool = false

    public var profiles: [HollowProfile] = []
    public var runningPids: [String: Int] = [:]
    public var coherenceByProfile: [String: HollowCoherenceReport] = [:]
    public var proxies: [HollowProxy] = []
    public var tasks: [HollowAgentTask] = []
    public var batches: [HollowBatchSummary] = []
    public var remoteVaultSecrets: [HollowVaultSecretSummary] = []
    public var sseFeed: [HollowAgentSSEEvent] = []

    // Mode B — On-Device Isolated Mobile Profiles & Local @vault
    public var mobileProfiles: [MobileProfile] = []
    public var activeMobileProfileId: UUID?
    public var localVaultItems: [LocalVaultItem] = []

    // Deep-link / sheet triggers
    public var focusedHumanGateTaskId: String?

    private var demoSnapshot = HollowDemoSnapshot.initial()
    private var sseTask: Task<Void, Never>?

    private enum Keys {
        static let appearance = "hollow.ios.appearance"
        static let appLock = "hollow.ios.appLock"
        static let pairedHosts = "hollow.ios.pairedHosts"
        static let activeHostId = "hollow.ios.activeHostId"
        static let mobileProfiles = "hollow.ios.mobileProfiles"
        static let localVaultItems = "hollow.ios.localVaultItems"
    }

    public init() {
        if let rawApp = UserDefaults.standard.string(forKey: Keys.appearance),
           let parsed = HollowAppearanceChoice(rawValue: rawApp) {
            appearance = parsed
        }
        appLockEnabled = UserDefaults.standard.bool(forKey: Keys.appLock)
        isLocked = appLockEnabled

        loadPersistedState()
        if pairedHosts.isEmpty {
            applyDemoSnapshot()
        } else {
            activeHostId = pairedHosts.first?.id
            isDemoMode = false
        }
    }

    // MARK: - Computed Helpers

    public var activeHost: PairedHost? {
        guard let id = activeHostId else { return nil }
        return pairedHosts.first(where: { $0.id == id })
    }

    public var activeMobileProfile: MobileProfile? {
        if let id = activeMobileProfileId,
           let match = mobileProfiles.first(where: { $0.id == id }) {
            return match
        }
        return mobileProfiles.first
    }

    public var pendingHumanGateTask: HollowAgentTask? {
        tasks.first(where: { $0.isAwaitingHuman })
    }

    public var runningCount: Int {
        runningPids.count
    }

    public func profileName(for profileId: String) -> String {
        profiles.first(where: { $0.id == profileId })?.name ?? "Profile"
    }

    public func proxy(for proxyId: String?) -> HollowProxy? {
        guard let proxyId else { return nil }
        return proxies.first(where: { $0.id == proxyId })
    }

    public func makeClient() -> HollowCompanionClient? {
        guard !isDemoMode,
              let host = activeHost,
              let url = URL(string: host.baseUrl),
              let token = HollowKeychain.getString(account: host.keychainAccount),
              !token.isEmpty else {
            return nil
        }
        return HollowCompanionClient(baseURL: url, token: token, certSha256: host.certSha256)
    }

    // MARK: - Persistence

    private func loadPersistedState() {
        let dec = JSONDecoder()
        if let data = UserDefaults.standard.data(forKey: Keys.pairedHosts),
           let hosts = try? dec.decode([PairedHost].self, from: data) {
            pairedHosts = hosts
        }
        if let data = UserDefaults.standard.data(forKey: Keys.mobileProfiles),
           let loaded = try? dec.decode([MobileProfile].self, from: data), !loaded.isEmpty {
            mobileProfiles = loaded
        } else {
            mobileProfiles = demoSnapshot.mobileProfiles
        }
        activeMobileProfileId = mobileProfiles.first?.id

        if let data = UserDefaults.standard.data(forKey: Keys.localVaultItems),
           let items = try? dec.decode([LocalVaultItem].self, from: data), !items.isEmpty {
            localVaultItems = items
        } else {
            localVaultItems = demoSnapshot.localVaultItems
            seedDemoVaultSecretsIfAbsent()
        }
    }

    private func persistHosts() {
        if let data = try? JSONEncoder().encode(pairedHosts) {
            UserDefaults.standard.set(data, forKey: Keys.pairedHosts)
        }
    }

    private func persistMobileProfiles() {
        if let data = try? JSONEncoder().encode(mobileProfiles) {
            UserDefaults.standard.set(data, forKey: Keys.mobileProfiles)
        }
    }

    private func persistLocalVaultItems() {
        if let data = try? JSONEncoder().encode(localVaultItems) {
            UserDefaults.standard.set(data, forKey: Keys.localVaultItems)
        }
    }

    private func seedDemoVaultSecretsIfAbsent() {
        // RFC 6238 demo Base32 TOTP secret (non-sensitive test key) so the TOTP
        // authenticator ring works live out of the box on Simulator & App Review.
        for item in localVaultItems {
            let pwKey = vaultPasswordAccount(item.id)
            if HollowKeychain.getString(account: pwKey) == nil {
                HollowKeychain.setString("HollowDemo!2026", account: pwKey)
            }
            let totpKey = vaultTotpAccount(item.id)
            if item.hasTotp && HollowKeychain.getString(account: totpKey) == nil {
                HollowKeychain.setString("JBSWY3DPEHPK3PXP", account: totpKey)
            }
        }
    }

    public func vaultPasswordAccount(_ id: UUID) -> String { "vault.password.\(id.uuidString)" }
    public func vaultTotpAccount(_ id: UUID) -> String { "vault.totp.\(id.uuidString)" }
    public func mobileProxyPasswordAccount(_ id: UUID) -> String { "mobile.proxy.password.\(id.uuidString)" }

    // MARK: - Demo Mode & Pairing

    public func applyDemoSnapshot() {
        isDemoMode = true
        hostConnected = true
        hostLatencyMs = 4
        liveSSEConnected = true
        profiles = demoSnapshot.profiles
        runningPids = demoSnapshot.runningPids
        coherenceByProfile = demoSnapshot.coherenceByProfile
        proxies = demoSnapshot.proxies
        tasks = demoSnapshot.tasks
        batches = demoSnapshot.batches
        remoteVaultSecrets = demoSnapshot.vaultSecrets
    }

    public func switchToDemoMode() {
        sseTask?.cancel()
        sseTask = nil
        activeHostId = nil
        applyDemoSnapshot()
        showToast("Switched to Demo Workspace")
    }

    @discardableResult
    public func pair(rawPayload: String) async -> Bool {
        guard let payload = CompanionPairingPayload.parse(rawPayload),
              let url = URL(string: payload.baseUrl) else {
            errorBanner = "Invalid Hollow pairing QR or URL."
            return false
        }

        let probe = HollowCompanionClient(baseURL: url, token: payload.token, certSha256: payload.certSha256)
        let started = Date()
        var lastError: Error?
        // Fresh Cloudflare Quick Tunnels can take 1–2s for mobile DNS propagation;
        // retry briefly before failing a newly scanned QR code.
        for attempt in 0..<3 {
            do {
                try await probe.health()
                hostLatencyMs = max(1, Int(Date().timeIntervalSince(started) * 1000))
                lastError = nil
                break
            } catch {
                lastError = error
                if attempt < 2 {
                    try? await Task.sleep(for: .milliseconds(900))
                }
            }
        }
        if let lastError {
            errorBanner = "Could not reach \(payload.hostName): \(lastError.localizedDescription)"
            return false
        }

        let host = PairedHost(
            name: payload.hostName,
            baseUrl: payload.baseUrl,
            certSha256: payload.certSha256,
            pairedAt: Date(),
            lastSeenAt: Date()
        )
        HollowKeychain.setString(payload.token, account: host.keychainAccount)
        pairedHosts.removeAll(where: { $0.baseUrl == host.baseUrl })
        pairedHosts.insert(host, at: 0)
        persistHosts()

        activeHostId = host.id
        isDemoMode = false
        hostConnected = true
        errorBanner = nil
        showToast("Paired with \(host.name)")
        await refreshAll()
        startSSE()
        return true
    }

    public func selectHost(_ host: PairedHost) async {
        activeHostId = host.id
        isDemoMode = false
        await refreshAll()
        startSSE()
    }

    public func removeHost(_ host: PairedHost) {
        HollowKeychain.delete(account: host.keychainAccount)
        pairedHosts.removeAll(where: { $0.id == host.id })
        persistHosts()
        if activeHostId == host.id {
            if let next = pairedHosts.first {
                activeHostId = next.id
                Task { await refreshAll() }
            } else {
                switchToDemoMode()
            }
        }
    }

    public func handleDeepLink(_ url: URL) async {
        guard url.scheme?.lowercased() == "hollow" else { return }
        if url.host?.lowercased() == "pair" {
            let ok = await pair(rawPayload: url.absoluteString)
            if ok { selectedTab = .fleet }
        } else if url.host?.lowercased() == "task" {
            let parts = url.pathComponents.filter { $0 != "/" }
            if let tid = parts.first {
                focusedHumanGateTaskId = tid
                selectedTab = .cockpit
            }
        }
    }

    // MARK: - Refresh & SSE

    public func refreshAll() async {
        if isDemoMode {
            applyDemoSnapshot()
            return
        }
        guard let client = makeClient() else {
            hostConnected = false
            return
        }
        isRefreshing = true
        defer { isRefreshing = false }

        let start = Date()
        do {
            async let p = client.listProfiles()
            async let r = client.listRunning()
            async let px = client.listProxies()
            async let t = client.listTasks()
            async let b = client.listBatches()
            async let v = client.listVaultSecrets()

            let (fetchedProfiles, fetchedRunning, fetchedProxies, fetchedTasks, fetchedBatches, fetchedVault) =
                try await (p, r, px, t, b, v)

            profiles = fetchedProfiles
            runningPids = fetchedRunning
            proxies = fetchedProxies
            tasks = fetchedTasks
            batches = fetchedBatches
            remoteVaultSecrets = fetchedVault
            hostConnected = true
            hostLatencyMs = max(1, Int(Date().timeIntervalSince(start) * 1000))
            errorBanner = nil

            // Fetch coherence audits concurrently for up to 12 profiles.
            for prof in fetchedProfiles.prefix(12) {
                if let report = try? await client.coherence(profileId: prof.id) {
                    coherenceByProfile[prof.id] = report
                }
            }
            syncLiveActivityIfNeeded()
        } catch {
            hostConnected = false
            errorBanner = error.localizedDescription
        }
    }

    public func startSSE() {
        sseTask?.cancel()
        guard !isDemoMode, let client = makeClient() else { return }
        sseTask = Task { [weak self] in
            guard let self else { return }
            while !Task.isCancelled {
                do {
                    self.liveSSEConnected = true
                    for try await event in client.streamAgentEvents() {
                        if Task.isCancelled { break }
                        self.sseFeed.insert(event, at: 0)
                        if self.sseFeed.count > 60 {
                            self.sseFeed.removeLast(self.sseFeed.count - 60)
                        }
                        if let refreshed = try? await client.listTasks() {
                            self.tasks = refreshed
                            self.syncLiveActivityIfNeeded()
                        }
                    }
                } catch {
                    self.liveSSEConnected = false
                }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    public func stopSSE() {
        sseTask?.cancel()
        sseTask = nil
        liveSSEConnected = false
    }

    // MARK: - Profile Actions

    public func toggleLaunch(profile: HollowProfile) async {
        let isRunning = runningPids[profile.id] != nil
        if isDemoMode {
            if isRunning {
                demoSnapshot.runningPids.removeValue(forKey: profile.id)
                showToast("Stopped \(profile.name)")
            } else {
                demoSnapshot.runningPids[profile.id] = Int.random(in: 42000...49000)
                showToast("Launched \(profile.name)")
            }
            applyDemoSnapshot()
            return
        }
        guard let client = makeClient() else { return }
        do {
            if isRunning {
                try await client.stopProfile(id: profile.id)
                showToast("Stopped \(profile.name)")
            } else {
                try await client.launchProfile(id: profile.id)
                showToast("Launched \(profile.name)")
            }
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    public func autoFix(profile: HollowProfile) async {
        if isDemoMode {
            if let res = demoSnapshot.applyAutoFix(profileId: profile.id) {
                applyDemoSnapshot()
                showToast("Auto-fixed \(profile.name): \(Int(res.beforeScore)) → \(Int(res.afterScore))/100")
            }
            return
        }
        guard let client = makeClient() else { return }
        do {
            let res = try await client.autoFixCoherence(profileId: profile.id)
            coherenceByProfile[profile.id] = res.report
            showToast("Auto-fixed \(profile.name): \(Int(res.beforeScore)) → \(Int(res.afterScore))/100")
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    // MARK: - Agent Cockpit Actions

    public func startAgentTask(profileId: String, prompt: String, url: String?, closureTier: String) async {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        if isDemoMode {
            let now = ISO8601DateFormatter().string(from: Date())
            let newTask = HollowAgentTask(
                id: "task-\(UUID().uuidString.prefix(8))",
                profileId: profileId,
                state: closureTier == "human_gate" ? "awaiting_human" : "running",
                task: trimmed,
                steps: [
                    HollowAgentStep(
                        index: 1,
                        action: HollowAgentAction(action: "navigate", url: url ?? "https://hollowbrowser.com"),
                        outcome: "Opened target page inside isolated profile",
                        durationMs: 520
                    )
                ],
                humanGate: closureTier == "human_gate" ? HollowHumanGate(
                    kind: "action_approval",
                    reason: "Confirm sensitive step for: \(trimmed)",
                    observedUrl: url ?? "https://store.example.eu/checkout",
                    triggeredAt: now,
                    leaseExpiresAt: ISO8601DateFormatter().string(from: Date().addingTimeInterval(600))
                ) : nil,
                createdAt: now,
                updatedAt: now
            )
            demoSnapshot.tasks.insert(newTask, at: 0)
            applyDemoSnapshot()
            syncLiveActivityIfNeeded()
            showToast("Started agent on \(profileName(for: profileId))")
            return
        }

        guard let client = makeClient() else { return }
        do {
            let spec = HollowAgentTaskSpec(
                task: trimmed,
                url: url?.isEmpty == false ? url : nil,
                closureTier: closureTier
            )
            _ = try await client.startTask(profileId: profileId, spec: spec)
            showToast("Started task on \(profileName(for: profileId))")
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    public func approveHumanGate(task: HollowAgentTask, note: String? = nil) async {
        let authenticated = await HollowBiometrics.authenticate(
            reason: "Approve Hollow agent action: \(task.humanGate?.reason ?? task.task)"
        )
        guard authenticated else {
            showToast("Face ID verification cancelled")
            return
        }

        if isDemoMode {
            if let idx = demoSnapshot.tasks.firstIndex(where: { $0.id == task.id }) {
                demoSnapshot.tasks[idx].state = "done"
                demoSnapshot.tasks[idx].humanGate = nil
                demoSnapshot.tasks[idx].steps.append(
                    HollowAgentStep(
                        index: demoSnapshot.tasks[idx].steps.count + 1,
                        action: HollowAgentAction(action: "click", reference: "confirm_pay_btn"),
                        outcome: "Operator approved via Face ID · Completed cleanly" + (note.map { " (\($0))" } ?? ""),
                        durationMs: 390
                    )
                )
                demoSnapshot.tasks[idx].result = "Approved via Face ID · Completed cleanly"
                applyDemoSnapshot()
                syncLiveActivityIfNeeded()
                showToast("Approved & completed")
            }
            return
        }

        guard let client = makeClient() else { return }
        do {
            _ = try await client.resumeTask(taskId: task.id, operatorNote: note)
            showToast("Approved & resumed")
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    public func steerTask(_ task: HollowAgentTask, message: String) async {
        let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        if isDemoMode {
            if let idx = demoSnapshot.tasks.firstIndex(where: { $0.id == task.id }) {
                demoSnapshot.tasks[idx].steps.append(
                    HollowAgentStep(
                        index: demoSnapshot.tasks[idx].steps.count + 1,
                        action: HollowAgentAction(action: "steer", value: trimmed),
                        outcome: "Live Steer injected: \"\(trimmed)\"",
                        durationMs: 90
                    )
                )
                applyDemoSnapshot()
                showToast("Live Steer sent")
            }
            return
        }

        guard let client = makeClient() else { return }
        do {
            _ = try await client.nudgeTask(taskId: task.id, message: trimmed)
            showToast("Live Steer sent")
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    public func cancelTask(_ task: HollowAgentTask) async {
        if isDemoMode {
            if let idx = demoSnapshot.tasks.firstIndex(where: { $0.id == task.id }) {
                demoSnapshot.tasks[idx].state = "cancelled"
                demoSnapshot.tasks[idx].humanGate = nil
                applyDemoSnapshot()
                syncLiveActivityIfNeeded()
                showToast("Task cancelled")
            }
            return
        }
        guard let client = makeClient() else { return }
        do {
            try await client.cancelTask(taskId: task.id)
            showToast("Task cancelled")
            await refreshAll()
        } catch {
            errorBanner = error.localizedDescription
        }
    }

    // MARK: - Mode B: On-Device Mobile Profiles & Local @vault

    public func createMobileProfile(
        name: String,
        regionCode: String,
        timezone: String,
        homepage: String,
        proxyKind: HollowProxyKind?,
        proxyHost: String,
        proxyPort: Int?,
        proxyUsername: String,
        proxyPassword: String,
        autoPurgeWaf: Bool
    ) {
        let id = UUID()
        var proxyConfig: MobileProxyConfig?
        let hostTrimmed = proxyHost.trimmingCharacters(in: .whitespacesAndNewlines)
        if let kind = proxyKind, !hostTrimmed.isEmpty, let port = proxyPort, (1...65535).contains(port) {
            let secretId = proxyPassword.isEmpty ? nil : mobileProxyPasswordAccount(id)
            if let secretId {
                HollowKeychain.setString(proxyPassword, account: secretId)
            }
            proxyConfig = MobileProxyConfig(
                kind: kind,
                host: hostTrimmed,
                port: port,
                username: proxyUsername.isEmpty ? nil : proxyUsername,
                keychainSecretId: secretId
            )
        }
        let profile = MobileProfile(
            id: id,
            name: name.trimmingCharacters(in: .whitespacesAndNewlines),
            regionCode: regionCode.uppercased(),
            timezone: timezone,
            homepage: homepage.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "https://hollowbrowser.com" : homepage,
            proxy: proxyConfig,
            autoPurgeWafCookies: autoPurgeWaf
        )
        mobileProfiles.insert(profile, at: 0)
        activeMobileProfileId = profile.id
        persistMobileProfiles()
        showToast("Created isolated profile \(profile.name)")
    }

    public func deleteMobileProfile(_ profile: MobileProfile) async {
        mobileProfiles.removeAll(where: { $0.id == profile.id })
        if activeMobileProfileId == profile.id {
            activeMobileProfileId = mobileProfiles.first?.id
        }
        if let secretId = profile.proxy?.keychainSecretId {
            HollowKeychain.delete(account: secretId)
        }
        persistMobileProfiles()
        try? await WKWebsiteDataStore.remove(forIdentifier: profile.id)
        showToast("Deleted container \(profile.name)")
    }

    public func openInMobileBrowser(_ profile: MobileProfile) {
        activeMobileProfileId = profile.id
        if let idx = mobileProfiles.firstIndex(where: { $0.id == profile.id }) {
            mobileProfiles[idx].lastUsedAt = Date()
            persistMobileProfiles()
        }
        selectedTab = .browser
    }

    public func addLocalVaultItem(alias: String, origin: String, username: String, password: String, totpSecret: String) {
        let cleanAlias = alias.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanAlias.isEmpty else { return }
        let item = LocalVaultItem(
            alias: cleanAlias,
            origin: origin.trimmingCharacters(in: .whitespacesAndNewlines),
            username: username.trimmingCharacters(in: .whitespacesAndNewlines),
            hasPassword: !password.isEmpty,
            hasTotp: !totpSecret.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        )
        if !password.isEmpty {
            HollowKeychain.setString(password, account: vaultPasswordAccount(item.id))
        }
        if item.hasTotp {
            HollowKeychain.setString(totpSecret.trimmingCharacters(in: .whitespacesAndNewlines), account: vaultTotpAccount(item.id))
        }
        localVaultItems.insert(item, at: 0)
        persistLocalVaultItems()
        showToast("Sealed @vault:\(item.alias) in Keychain")
    }

    public func deleteLocalVaultItem(_ item: LocalVaultItem) {
        HollowKeychain.delete(account: vaultPasswordAccount(item.id))
        HollowKeychain.delete(account: vaultTotpAccount(item.id))
        localVaultItems.removeAll(where: { $0.id == item.id })
        persistLocalVaultItems()
    }

    public func totpCode(for item: LocalVaultItem, at date: Date = Date()) -> HollowTOTP.CodeResult? {
        guard item.hasTotp,
              let secret = HollowKeychain.getString(account: vaultTotpAccount(item.id)) else {
            return nil
        }
        return HollowTOTP.generate(secret: secret, at: date)
    }

    // MARK: - Live Activities (Dynamic Island & Lock Screen)

    public func syncLiveActivityIfNeeded() {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        guard let active = tasks.first(where: { $0.isAwaitingHuman || $0.isLive }) else {
            Task {
                for activity in Activity<HollowAgentActivityAttributes>.activities {
                    await activity.end(nil, dismissalPolicy: .immediate)
                }
            }
            return
        }

        let state = HollowAgentActivityAttributes.ContentState(
            status: active.state,
            stepCount: active.steps.count,
            currentAction: active.steps.last?.outcome ?? active.task,
            gateReason: active.humanGate?.reason,
            progress: active.isAwaitingHuman ? 0.85 : min(0.9, Double(max(1, active.steps.count)) / 8.0)
        )

        if let existing = Activity<HollowAgentActivityAttributes>.activities.first(where: { $0.attributes.taskId == active.id }) {
            Task {
                await existing.update(ActivityContent(state: state, staleDate: Date().addingTimeInterval(300)))
            }
        } else {
            let attrs = HollowAgentActivityAttributes(
                taskId: active.id,
                profileName: profileName(for: active.profileId),
                taskSummary: active.task
            )
            _ = try? Activity.request(
                attributes: attrs,
                content: ActivityContent(state: state, staleDate: Date().addingTimeInterval(300)),
                pushType: nil
            )
        }
    }

    // MARK: - Feedback & App Lock

    public func unlockApp() async {
        let ok = await HollowBiometrics.authenticate(reason: "Unlock Hollow Browser")
        if ok { isLocked = false }
    }

    public func showToast(_ message: String) {
        toastMessage = message
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2.8))
            if self?.toastMessage == message {
                self?.toastMessage = nil
            }
        }
    }
}
