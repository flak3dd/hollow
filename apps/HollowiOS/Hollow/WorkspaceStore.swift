import Foundation
import LocalAuthentication
import Observation
import SwiftUI

enum WorkspaceMode: String {
    case disconnected, sample, live
}

enum ConnectionState: Equatable {
    case idle, checking, online, failed(String)
}

struct LogEntry: Identifiable, Hashable {
    enum Level: String { case info = "INFO", ok = "OK", warn = "WARN", error = "ERR" }
    let id = UUID()
    let date: Date
    let level: Level
    let message: String
}

/// Single source of truth for the workspace. In `.live` it talks to the user's
/// Hollow server; in `.sample` everything happens in memory and nothing is saved.
@Observable
final class WorkspaceStore {
    private(set) var mode: WorkspaceMode = .disconnected
    private(set) var connection: ConnectionState = .idle
    private(set) var serverURL: String = ""
    private(set) var hostName: String = ""
    private(set) var hasToken = false
    private(set) var liveSSEConnected = false

    var profiles: [Profile] = []
    var proxies: [ProxyView] = []
    var identities: [GeoIdentity] = []
    var tasks: [AgentTaskView] = []
    var recipes: [AgentRecipe] = []
    var playbooks: [PlaybookSummary] = []
    var schedules: [ScheduleEntry] = []
    var batches: [FleetBatch] = []
    var cognitiveOverview: CognitiveOverview? = nil
    var skills: [LearnedSkill] = []
    var triggers: [ProactiveTrigger] = []
    var orchestrations: [OrchestrationRun] = []
    var autofillPresets: [AutofillPreset] = []
    var pendingFillApprovals: [PendingFillApproval] = []
    var autofillReceipts: [AutofillReceipt] = []
    var running: [String: Int] = [:]
    var busy: Set<String> = []
    var lastLaunch: [String: Launched] = [:]
    var exports: [ArchiveExport] = []
    private(set) var log: [LogEntry] = []
    private(set) var lastRefresh: Date?
    private(set) var isRefreshing = false

    private var client: APIClient?
    private var sseTask: Task<Void, Never>?
    private static let urlKey = "hollow.server.url"
    private static let hostNameKey = "hollow.server.hostName"
    private static let modeKey = "hollow.mode"

    init() {
        serverURL = UserDefaults.standard.string(forKey: Self.urlKey) ?? ""
        hostName = UserDefaults.standard.string(forKey: Self.hostNameKey) ?? ""
        let token = Keychain.read()
        hasToken = !(token ?? "").isEmpty
        let saved = WorkspaceMode(rawValue: UserDefaults.standard.string(forKey: Self.modeKey) ?? "") ?? .disconnected
        switch saved {
        case .live:
            if let url = Self.normalize(serverURL), let token, !token.isEmpty {
                client = APIClient(baseURL: url, token: token)
                mode = .live
                connection = .checking
                startSSE()
            }
        case .sample:
            loadSample()
        case .disconnected:
            break
        }
        append(.info, "Hollow for iPhone started")
    }

    // MARK: Derived

    var liveCount: Int { running.count }
    var liveTaskCount: Int { tasks.filter(\.isLive).count + pendingFillApprovals.count }
    var isSample: Bool { mode == .sample }
    var hasWorkspace: Bool { mode != .disconnected }
    var transportKind: TransportKind { TransportKind.detect(from: serverURL) }
    var serverHost: String {
        if !hostName.isEmpty { return hostName }
        return Self.normalize(serverURL)?.host() ?? "—"
    }
    var serverPort: String {
        if let port = Self.normalize(serverURL)?.port { return String(port) }
        return transportKind.isEncrypted ? "443" : "—"
    }

    func isLive(_ id: String) -> Bool { running[id] != nil }
    func isBusy(_ id: String) -> Bool { busy.contains(id) }
    func proxy(_ id: String?) -> ProxyView? { id.flatMap { pid in proxies.first { $0.id == pid } } }
    func identity(_ id: String?) -> GeoIdentity? { id.flatMap { iid in identities.first { $0.id == iid } } }
    func profile(_ id: String) -> Profile? { profiles.first { $0.id == id } }
    func tasks(for profileId: String) -> [AgentTaskView] { tasks.filter { $0.profileId == profileId } }

    // MARK: Connection

    static func normalize(_ raw: String) -> URL? {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty else { return nil }
        if !s.lowercased().hasPrefix("http://") && !s.lowercased().hasPrefix("https://") { s = "http://" + s }
        while s.hasSuffix("/") { s.removeLast() }
        guard let url = URL(string: s), url.host() != nil else { return nil }
        return url
    }

    /// Probes `/healthz` with the token; accepts either a `hollow://pair?...` URI
    /// or an HTTPS tunnel / LAN URL + `hlw_tok_` token.
    func connect(urlString: String, token rawToken: String?, hostDisplayName: String? = nil) async throws {
        if let pair = PairingPayload.parse(urlString) {
            try await connect(urlString: pair.baseURL, token: pair.token, hostDisplayName: pair.hostName)
            return
        }
        guard let url = Self.normalize(urlString) else {
            throw HollowAPIError.transport("That doesn't look like a server address. Paste a hollow://pair link, an https:// tunnel address, or try http://192.168.1.20:8787")
        }
        let typed = rawToken?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let token = typed.isEmpty ? (Keychain.read() ?? "") : typed
        guard !token.isEmpty else {
            throw HollowAPIError.transport("Paste your paired hlw_tok_ companion token or a hollow://pair URI from Hollow Desktop.")
        }
        connection = .checking
        let candidate = APIClient(baseURL: url, token: token)
        append(.info, "GET \(candidate.endpointURL("/healthz").absoluteString)")
        do {
            try await candidate.health()
        } catch let error as HollowAPIError {
            let message = error.isUnauthorized ? "The server rejected the token." : (error.errorDescription ?? "Failed")
            connection = .failed(message)
            append(.error, "healthz: \(message)")
            throw HollowAPIError.transport(message)
        }
        Keychain.write(token)
        hasToken = true
        serverURL = url.absoluteString
        hostName = hostDisplayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        UserDefaults.standard.set(serverURL, forKey: Self.urlKey)
        UserDefaults.standard.set(hostName, forKey: Self.hostNameKey)
        UserDefaults.standard.set(WorkspaceMode.live.rawValue, forKey: Self.modeKey)
        client = candidate
        mode = .live
        connection = .online
        clearData()
        append(.ok, "Connected to \(serverHost) via \(transportKind.label)")
        await refresh()
        startSSE()
    }

    @discardableResult
    func connectWithPairingURI(_ raw: String) async throws -> Bool {
        if let pairing = HollowPairing.parse(raw) {
            _ = try await pairing.apply(to: self)
            return true
        }
        guard let pair = PairingPayload.parse(raw) else { return false }
        try await connect(urlString: pair.baseURL, token: pair.token, hostDisplayName: pair.hostName)
        return true
    }

    func useSample() {
        stopSSE()
        client = nil
        UserDefaults.standard.set(WorkspaceMode.sample.rawValue, forKey: Self.modeKey)
        loadSample()
        append(.info, "Opened the sample workspace. Changes are not saved.")
        publishWidgetSnapshot()
    }

    func disconnect(forgetToken: Bool = false) {
        stopSSE()
        client = nil
        mode = .disconnected
        connection = .idle
        clearData()
        if forgetToken {
            Keychain.delete()
            hasToken = false
            hostName = ""
            UserDefaults.standard.removeObject(forKey: Self.hostNameKey)
        }
        UserDefaults.standard.set(WorkspaceMode.disconnected.rawValue, forKey: Self.modeKey)
        append(.info, forgetToken ? "Disconnected and forgot the token" : "Disconnected")
        publishWidgetSnapshot()
    }

    // MARK: Real-Time SSE Streaming (Mac <-> iPhone instant updates)

    func startSSE() {
        stopSSE()
        guard mode == .live, let client else { return }
        sseTask = Task { [weak self] in
            while !Task.isCancelled {
                do {
                    await MainActor.run { self?.liveSSEConnected = true }
                    for try await event in client.streamEvents() {
                        if Task.isCancelled { break }
                        await MainActor.run {
                            self?.append(.info, "SSE \(event.kind)" + (event.detail.map { ": \($0)" } ?? ""))
                        }
                        await self?.poll()
                    }
                } catch {
                    await MainActor.run { self?.liveSSEConnected = false }
                }
                if Task.isCancelled { break }
                try? await Task.sleep(for: .seconds(4))
            }
            await MainActor.run { self?.liveSSEConnected = false }
        }
    }

    func stopSSE() {
        sseTask?.cancel()
        sseTask = nil
        liveSSEConnected = false
    }

    private func clearData() {
        profiles = []; proxies = []; identities = []; tasks = []
        autofillPresets = []; pendingFillApprovals = []; autofillReceipts = []
        running = [:]; busy = []; lastLaunch = [:]; exports = []
    }

    // MARK: Refresh

    func refresh() async {
        switch mode {
        case .disconnected:
            publishWidgetSnapshot()
            return
        case .sample:
            lastRefresh = .now
            publishWidgetSnapshot()
            return
        case .live: break
        }
        guard let client, !isRefreshing else { return }
        isRefreshing = true
        defer { isRefreshing = false }
        do {
            async let p = client.listProfiles()
            async let r = client.listRunning()
            async let x = client.listProxies()
            async let i = client.listIdentities()
            async let t = client.listTasks()
            let (profiles, running, proxies, identities) = try await (p, r, x, i)
            let tasks = (try? await t) ?? []
            let fetchedPresets = (try? await client.listAutofillPresets()) ?? autofillPresets
            let fetchedApprovals = (try? await client.listPendingFillApprovals()) ?? []
            let fetchedReceipts = (try? await client.listAutofillReceipts()) ?? autofillReceipts
            let fetchedRecipes = (try? await client.listRecipes()) ?? recipes
            let fetchedPlaybooks = (try? await client.listPlaybooks()) ?? playbooks
            let fetchedSchedules = (try? await client.listSchedules()) ?? schedules
            let fetchedBatches = (try? await client.listBatches()) ?? batches
            let fetchedCog = (try? await client.cognitiveOverview()) ?? cognitiveOverview
            let fetchedSkills = (try? await client.listSkills()) ?? skills
            let fetchedTriggers = (try? await client.listTriggers()) ?? triggers
            let fetchedOrchs = (try? await client.listOrchestrations()) ?? orchestrations
            withAnimation(.snappy) {
                self.profiles = profiles.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
                self.running = running
                self.proxies = proxies
                self.identities = identities
                self.tasks = tasks.sorted { $0.createdAt > $1.createdAt }
                self.autofillPresets = fetchedPresets
                self.pendingFillApprovals = fetchedApprovals
                self.autofillReceipts = fetchedReceipts
                self.recipes = fetchedRecipes
                self.playbooks = fetchedPlaybooks
                self.schedules = fetchedSchedules
                self.batches = fetchedBatches
                self.cognitiveOverview = fetchedCog
                self.skills = fetchedSkills
                self.triggers = fetchedTriggers
                self.orchestrations = fetchedOrchs
            }
            connection = .online
            lastRefresh = .now
            publishWidgetSnapshot()
        } catch {
            let message = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
            connection = .failed(message)
            append(.error, "refresh: \(message)")
            publishWidgetSnapshot()
        }
    }

    // MARK: Home Screen widget

    /// Writes the widget snapshot into the shared App Group so the
    /// StatusWidget can show the workspace at a glance.
    private func publishWidgetSnapshot() {
        let kind: WidgetSnapshot.StatusKind = switch mode {
        case .sample: .sample
        case .disconnected: .idle
        case .live:
            switch connection {
            case .online: .live
            case .checking: .checking
            case .failed: .failed
            case .idle: .checking
            }
        }
        let host = mode == .sample ? "Sample workspace" : serverHost
        WidgetPublisher.publish(statusKind: kind, host: host, profileCount: profiles.count, liveCount: running.count)
    }

    /// Light poll: running map and agent tasks.
    func poll() async {
        switch mode {
        case .disconnected: return
        case .sample: advanceSampleTasks()
        case .live:
            guard let client else { return }
            if case .failed = connection {
                await refresh()
                return
            }
            if let r = try? await client.listRunning() {
                if r != running {
                    withAnimation(.snappy) { running = r }
                    publishWidgetSnapshot()
                }
            }
            if liveTaskCount > 0 || tasks.isEmpty, let t = try? await client.listTasks() {
                tasks = t.sorted { $0.createdAt > $1.createdAt }
            }
            if let approvals = try? await client.listPendingFillApprovals(), approvals != pendingFillApprovals {
                withAnimation(.snappy) { pendingFillApprovals = approvals }
            }
        }
    }

    // MARK: Logging

    func append(_ level: LogEntry.Level, _ message: String) {
        log.append(LogEntry(date: .now, level: level, message: message))
        if log.count > 400 { log.removeFirst(log.count - 400) }
    }

    func clearLog() { log.removeAll() }

    private func live() throws -> APIClient {
        guard mode == .live, let client else { throw HollowAPIError.transport("Not connected to a Hollow server.") }
        return client
    }

    private func run<T>(_ label: String, _ op: (APIClient) async throws -> T) async throws -> T {
        let c = try live()
        append(.info, label)
        do {
            let value = try await op(c)
            append(.ok, "\(label): done")
            return value
        } catch {
            let message = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
            append((error as? HollowAPIError)?.isConflict == true ? .warn : .error, "\(label): \(message)")
            throw error
        }
    }

    private func sampleDelay(_ seconds: Double = 0.5) async {
        try? await Task.sleep(for: .seconds(seconds))
    }

    // MARK: Profiles

    @discardableResult
    func createProfile(_ spec: ProfileSpec) async throws -> Profile {
        let created: Profile
        if mode == .sample {
            await sampleDelay(0.35)
            created = Profile(id: Self.sampleId("prof"), name: spec.name, identityId: spec.identityId, proxyId: spec.proxyId,
                              proxyRequired: spec.proxyRequired ?? false, color: spec.color ?? "#7496FF",
                              settings: spec.settings ?? BrowserSettings(), createdAt: Self.now(), updatedAt: Self.now())
            append(.ok, "Created profile \(spec.name) (sample)")
        } else {
            created = try await run("POST /profiles") { try await $0.createProfile(spec) }
        }
        withAnimation(.snappy) {
            profiles.append(created)
            profiles.sort { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        }
        return created
    }

    func updateProfile(id: String, spec: ProfileSpec) async throws {
        guard let index = profiles.firstIndex(where: { $0.id == id }) else { return }
        if mode == .sample {
            await sampleDelay(0.3)
            var p = profiles[index]
            p.name = spec.name
            p.color = spec.color ?? p.color
            p.settings = spec.settings ?? p.settings
            p.proxyId = spec.proxyId
            p.identityId = spec.identityId
            p.proxyRequired = spec.proxyRequired ?? p.proxyRequired
            p.updatedAt = Self.now()
            profiles[index] = p
            append(.ok, "Saved \(p.name) (sample)")
        } else {
            let updated = try await run("PATCH /profiles/\(id)") { try await $0.updateProfile(id: id, spec: spec) }
            if let i = profiles.firstIndex(where: { $0.id == id }) { profiles[i] = updated }
        }
    }

    func setProfileDefaultMaxSteps(id: String, maxSteps: Int?) async throws {
        guard let index = profiles.firstIndex(where: { $0.id == id }) else { return }
        var p = profiles[index]
        p.settings.defaultMaxSteps = maxSteps.map { max(1, min($0, 200)) }
        try await updateProfile(id: id, spec: ProfileSpec(profile: p))
    }

    func deleteProfile(id: String) async throws {
        if mode == .sample {
            append(.ok, "Deleted profile (sample)")
        } else {
            try await run("DELETE /profiles/\(id)") { try await $0.deleteProfile(id: id) }
        }
        withAnimation(.snappy) {
            profiles.removeAll { $0.id == id }
            running[id] = nil
        }
        // Drop the phone browser's copy of this profile's cookies and storage too.
        await PhoneBrowserEngine.forget(profileId: id, scope: phoneScope)
    }

    /// Keeps on-phone browser data separate per server (and for the sample workspace).
    var phoneScope: String { mode == .sample ? "sample" : serverURL }

    func launch(id: String) async throws {
        guard !busy.contains(id) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        if mode == .sample {
            if let p = profile(id), p.proxyRequired, p.proxyId == nil {
                append(.warn, "launch \(p.name): proxy required")
                throw HollowAPIError.server(status: 409, message: "This profile requires a proxy. Attach one before launching.")
            }
            await sampleDelay(1.4)
            let port = 9222 + Int.random(in: 0...40)
            let launched = Launched(profileId: id, engine: "chromium", debugPort: port, themed: false,
                                    egressIp: proxy(profile(id)?.proxyId) != nil ? "185.199.\(Int.random(in: 1...254)).\(Int.random(in: 1...254))" : nil)
            lastLaunch[id] = launched
            withAnimation(.snappy) { running[id] = port }
            append(.ok, "Launched \(profile(id)?.name ?? id) on :\(port) (sample)")
        } else {
            let launched = try await run("POST /profiles/\(id)/launch") { try await $0.launch(profileId: id) }
            lastLaunch[id] = launched
            withAnimation(.snappy) { running[id] = launched.debugPort }
            if let r = try? await client?.listRunning() { running = r }
        }
        publishWidgetSnapshot()
    }

    func stop(id: String) async throws {
        guard !busy.contains(id) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        if mode == .sample {
            await sampleDelay(0.8)
            append(.ok, "Stopped \(profile(id)?.name ?? id) (sample)")
        } else {
            try await run("POST /profiles/\(id)/stop") { try await $0.stop(profileId: id) }
        }
        withAnimation(.snappy) { running[id] = nil }
        lastLaunch[id] = nil
        publishWidgetSnapshot()
    }

    func stopAll() async {
        for id in running.keys { try? await stop(id: id) }
    }

    // MARK: Checks

    func coherence(profileId: String) async throws -> CoherenceReport {
        if mode == .sample {
            await sampleDelay(0.9)
            return SampleData.report(for: profile(profileId), hasProxy: profile(profileId)?.proxyId != nil, hasIdentity: profile(profileId)?.identityId != nil)
        }
        return try await run("GET /profiles/\(profileId)/coherence") { try await $0.coherence(profileId: profileId) }
    }

    func fixCoherence(profileId: String) async throws -> CoherenceFixResult {
        if mode == .sample {
            await sampleDelay(1.0)
            let before = SampleData.report(for: profile(profileId), hasProxy: profile(profileId)?.proxyId != nil, hasIdentity: profile(profileId)?.identityId != nil)
            var updatedProf = profile(profileId)
            if var p = updatedProf {
                p.settings.hideAutomation = true
                p.settings.canvasNoise = true
                p.settings.audioNoise = true
                p.settings.clientRectsNoise = true
                p.settings.mediaDevicesSpoof = true
                if p.settings.webglVendor == nil { p.settings.webglVendor = "Google Inc. (Apple)" }
                if p.settings.webglRenderer == nil { p.settings.webglRenderer = "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)" }
                if p.settings.hardwareConcurrency == nil { p.settings.hardwareConcurrency = 8 }
                if p.settings.deviceMemory == nil { p.settings.deviceMemory = 8 }
                if let idx = profiles.firstIndex(where: { $0.id == profileId }) {
                    profiles[idx] = p
                }
                updatedProf = p
            }
            var after = before
            after.auditFindings.removeAll { $0.autoFixable }
            after.score = min(97, before.score + 12.0 * Double(before.autoFixableCount))
            after.band = after.score >= 80 ? "ready" : "caution"
            append(.ok, "Applied \(before.autoFixableCount) fixes (sample)")
            return CoherenceFixResult(profile: updatedProf, appliedFixes: before.auditFindings.filter(\.autoFixable).map(\.title), beforeScore: before.score, afterScore: after.score, report: after)
        }
        let result = try await run("POST /profiles/\(profileId)/coherence/fix") { try await $0.fixCoherence(profileId: profileId) }
        if let fixedProfile = result.profile, let idx = profiles.firstIndex(where: { $0.id == fixedProfile.id }) {
            profiles[idx] = fixedProfile
        }
        await refresh()
        return result
    }

    func purgeWaf(profileId: String) async throws -> WafPurgeResult {
        if mode == .sample {
            await sampleDelay(0.6)
            return WafPurgeResult(purged: [.init(name: "cf_clearance", domain: ".example.com", vendor: "Cloudflare")], preservedCookieCount: 14)
        }
        return try await run("POST /profiles/\(profileId)/cookies/purge-waf") { try await $0.purgeWaf(profileId: profileId) }
    }

    // MARK: Proxies

    func saveProxy(id: String?, input: ProxyInput) async throws {
        if mode == .sample {
            await sampleDelay(0.35)
            let view = ProxyView(id: id ?? Self.sampleId("prx"), name: input.name, kind: input.kind, host: input.host, port: input.port,
                                 socksRemoteDns: input.socksRemoteDns, expectedCountry: input.expectedCountry, expectedIp: input.expectedIp,
                                 hasCredentials: input.username?.isEmpty == false || (input.preserveCredentials && (proxy(id)?.hasCredentials ?? false)))
            upsert(view)
            append(.ok, "Saved proxy \(input.name) (sample)")
            return
        }
        let view: ProxyView
        if let id {
            view = try await run("PUT /proxies/\(id)") { try await $0.updateProxy(id: id, input: input) }
        } else {
            view = try await run("POST /proxies") { try await $0.createProxy(input) }
        }
        upsert(view)
    }

    private func upsert(_ view: ProxyView) {
        withAnimation(.snappy) {
            if let i = proxies.firstIndex(where: { $0.id == view.id }) { proxies[i] = view } else { proxies.append(view) }
        }
    }

    func deleteProxy(id: String) async throws {
        if mode == .live { try await run("DELETE /proxies/\(id)") { try await $0.deleteProxy(id: id) } }
        withAnimation(.snappy) {
            proxies.removeAll { $0.id == id }
            for i in profiles.indices where profiles[i].proxyId == id { profiles[i].proxyId = nil }
        }
    }

    func testProxy(id: String) async throws -> ProxyTestReport {
        if mode == .sample {
            await sampleDelay(1.6)
            return SampleData.proxyReport(for: proxy(id))
        }
        return try await run("POST /proxies/\(id)/test") { try await $0.testProxy(id: id) }
    }

    func testProxyDraft(_ input: ProxyInput) async throws -> ProxyTestReport {
        if mode == .sample {
            await sampleDelay(1.6)
            return SampleData.proxyReport(for: ProxyView(id: "draft", name: input.name, kind: input.kind, host: input.host, port: input.port, expectedCountry: input.expectedCountry))
        }
        return try await run("POST /proxies/test") { try await $0.testProxyDraft(input) }
    }

    // MARK: Identities

    func saveIdentity(id: String?, input: IdentityInput) async throws {
        let saved: GeoIdentity
        if mode == .sample {
            await sampleDelay(0.3)
            saved = GeoIdentity(id: id ?? Self.sampleId("idn"), input: input)
            append(.ok, "Saved identity \(input.timezone) (sample)")
        } else if let id {
            saved = try await run("PUT /identities/\(id)") { try await $0.updateIdentity(id: id, input: input) }
        } else {
            saved = try await run("POST /identities") { try await $0.createIdentity(input) }
        }
        withAnimation(.snappy) {
            if let i = identities.firstIndex(where: { $0.id == saved.id }) { identities[i] = saved } else { identities.append(saved) }
        }
    }

    func deleteIdentity(id: String) async throws {
        if mode == .live { try await run("DELETE /identities/\(id)") { try await $0.deleteIdentity(id: id) } }
        withAnimation(.snappy) {
            identities.removeAll { $0.id == id }
            for i in profiles.indices where profiles[i].identityId == id { profiles[i].identityId = nil }
        }
    }

    // MARK: Archives

    func exportArchive(profileId: String) async throws -> ArchiveExport {
        let result: ArchiveExport
        if mode == .sample {
            await sampleDelay(0.9)
            let name = (profile(profileId)?.name ?? "profile").lowercased().replacingOccurrences(of: " ", with: "-")
            result = ArchiveExport(path: "~/Library/Application Support/Hollow/exports/\(name).hollow", bytes: UInt64.random(in: 2_000_000...48_000_000), sourceProfileId: profileId)
            append(.ok, "Exported \(name) (sample)")
        } else {
            result = try await run("POST /profiles/\(profileId)/export") { try await $0.exportArchive(profileId: profileId) }
        }
        withAnimation(.snappy) { exports.insert(result, at: 0) }
        return result
    }

    func inspectArchive(path: String) async throws -> ArchiveInspectView {
        if mode == .sample {
            await sampleDelay(0.6)
            let name = (path as NSString).lastPathComponent.replacingOccurrences(of: ".hollow", with: "")
            return ArchiveInspectView(manifestVersion: 2, profileName: name.isEmpty ? "Imported" : name.capitalized, sourceProfileId: Self.sampleId("prof"), fileCount: 412, hasIdentity: true, proxyRequired: false)
        }
        return try await run("POST /archives/inspect") { try await $0.inspectArchive(path: path) }
    }

    func importArchive(path: String) async throws -> Profile {
        let created: Profile
        if mode == .sample {
            let info = try await inspectArchive(path: path)
            created = Profile(id: Self.sampleId("prof"), name: info.profileName, color: "#B48CFF", createdAt: Self.now(), updatedAt: Self.now())
            append(.ok, "Imported \(info.profileName) (sample)")
        } else {
            created = try await run("POST /archives/import") { try await $0.importArchive(path: path) }
        }
        withAnimation(.snappy) { profiles.append(created) }
        return created
    }

    // MARK: Agent tasks

    @discardableResult
    func startTask(profileId: String, spec: AgentTaskSpec) async throws -> AgentTaskView {
        let task: AgentTaskView
        if mode == .sample {
            await sampleDelay(0.5)
            task = AgentTaskView(id: Self.sampleId("task"), profileId: profileId, state: "queued", task: spec.task, createdAt: Self.now(), updatedAt: Self.now())
            append(.ok, "Queued agent task (sample)")
        } else {
            task = try await run("POST /profiles/\(profileId)/task") { try await $0.startTask(profileId: profileId, spec: spec) }
        }
        withAnimation(.snappy) { tasks.insert(task, at: 0) }
        return task
    }

    func cancelTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) { $0.state = "cancelled" }
            return
        }
        let t = try await run("POST /tasks/\(id)/cancel") { try await $0.cancelTask(id: id) }
        replaceTask(id) { $0 = t }
    }

    func resumeTask(id: String, note: String?) async throws {
        if mode == .sample {
            replaceTask(id) { $0.state = "running" }
            return
        }
        let t = try await run("POST /tasks/\(id)/resume") { try await $0.resumeTask(id: id, note: note) }
        replaceTask(id) { $0 = t }
    }

    func reloadTask(id: String) async {
        guard mode == .live, let client, let t = try? await client.getTask(id: id) else { return }
        replaceTask(id) { $0 = t }
    }

    func nudgeTask(id: String, message: String) async throws {
        let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        if mode == .sample {
            replaceTask(id) {
                $0.steps.append(AgentStep(index: $0.steps.count, action: AgentAction(action: "steer", value: trimmed), outcome: "Live steer sent (sample)"))
            }
            return
        }
        let t = try await run("POST /tasks/\(id)/nudge") { try await $0.nudgeTask(id: id, message: trimmed) }
        replaceTask(id) { $0 = t }
    }

    func yieldTask(id: String, reason: String? = "Paused from Hollow for iPhone") async throws {
        if mode == .sample {
            replaceTask(id) { $0.state = "awaiting_human" }
            return
        }
        let t = try await run("POST /tasks/\(id)/yield") { try await $0.yieldTask(id: id, reason: reason) }
        replaceTask(id) { $0 = t }
    }

    func approveTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) {
                $0.state = "running"
                $0.pendingApproval = nil
                $0.humanGate = nil
            }
            return
        }
        let t = try await run("POST /tasks/\(id)/approve") { try await $0.approveTask(id: id) }
        replaceTask(id) { $0 = t }
    }

    func setTaskAutoApprove(id: String, enabled: Bool) async throws {
        if mode == .sample {
            replaceTask(id) {
                $0.autoApprove = enabled
                if enabled, $0.state == "awaiting_human" {
                    $0.state = "running"
                    $0.pendingApproval = nil
                    $0.humanGate = nil
                }
            }
            return
        }
        let t = try await run("POST /tasks/\(id)/auto-approve") { try await $0.setTaskAutoApprove(id: id, enabled: enabled) }
        replaceTask(id) { $0 = t }
    }

    func setTaskMaxSteps(id: String, maxSteps: Int) async throws {
        let clamped = max(1, min(maxSteps, 200))
        if mode == .sample {
            replaceTask(id) { $0.maxSteps = clamped }
            return
        }
        let t = try await run("POST /tasks/\(id)/max-steps") { try await $0.setTaskMaxSteps(id: id, maxSteps: clamped) }
        replaceTask(id) { $0 = t }
    }

    func skipTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) {
                $0.state = "running"
                $0.pendingApproval = nil
            }
            return
        }
        let t = try await run("POST /tasks/\(id)/skip") { try await $0.skipTask(id: id) }
        replaceTask(id) { $0 = t }
    }

    func pauseTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) { $0.control = "pause" }
            return
        }
        let t = try await run("POST /tasks/\(id)/pause") { try await $0.pauseTask(id: id) }
        replaceTask(id) { $0 = t }
    }

    func takeoverTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) { $0.control = "takeover" }
            return
        }
        let t = try await run("POST /tasks/\(id)/takeover") { try await $0.takeoverTask(id: id) }
        replaceTask(id) { $0 = t }
    }

    func handbackTask(id: String, note: String? = nil) async throws {
        if mode == .sample {
            replaceTask(id) { $0.control = nil; $0.state = "running" }
            return
        }
        let t = try await run("POST /tasks/\(id)/handback") { try await $0.handbackTask(id: id, note: note) }
        replaceTask(id) { $0 = t }
    }

    func extendTask(id: String, extraSecs: UInt64 = 3600) async throws {
        if mode == .sample { return }
        let t = try await run("POST /tasks/\(id)/extend") { try await $0.extendTask(id: id, extraSecs: extraSecs) }
        replaceTask(id) { $0 = t }
    }

    @discardableResult
    func continueTask(id: String, extraSteps: Int = 10) async throws -> AgentTaskView {
        if mode == .sample {
            let next = AgentTaskView(id: Self.sampleId("task"), profileId: tasks.first?.profileId ?? "prof_a1", state: "running", task: "Continue previous run (+\(extraSteps) steps)", createdAt: Self.now(), updatedAt: Self.now())
            withAnimation(.snappy) { tasks.insert(next, at: 0) }
            return next
        }
        let created = try await run("POST /tasks/\(id)/continue") { try await $0.continueTask(id: id, extraSteps: extraSteps) }
        withAnimation(.snappy) { tasks.insert(created, at: 0) }
        return created
    }

    // MARK: Saved Cards, Routines, Schedules & Cognitive / Team Runs

    func saveCardPreset(_ input: AutofillPresetInput) async throws {
        if mode == .sample {
            let last4 = String((input.cardNumber ?? "4242").suffix(4))
            let created = AutofillPreset(
                id: Self.sampleId("card"),
                kind: "card",
                alias: input.alias,
                label: input.label,
                handle: "{{card:\(input.alias)}}",
                tier: 2,
                profileId: input.profileId,
                countryCode: input.countryCode,
                metadata: AutofillPresetMetadata(cardBrand: "visa", cardLast4: last4, maskedSummary: "Visa •••• \(last4)"),
                createdAt: Self.now(),
                updatedAt: Self.now()
            )
            withAnimation(.snappy) { autofillPresets.insert(created, at: 0) }
            return
        }
        let created = try await run("POST /autofill/presets") { try await $0.createAutofillPreset(input) }
        withAnimation(.snappy) { autofillPresets.insert(created, at: 0) }
    }

    func deleteCardPreset(id: String) async throws {
        if mode == .live {
            try await run("DELETE /autofill/presets/\(id)") { try await $0.deleteAutofillPreset(id: id) }
        }
        withAnimation(.snappy) { autofillPresets.removeAll { $0.id == id } }
    }

    func saveRecipe(name: String, prompt: String) async throws {
        if mode == .sample {
            let created = AgentRecipe(id: Self.sampleId("rcp"), name: name, prompt: prompt, createdAt: Self.now())
            withAnimation(.snappy) { recipes.insert(created, at: 0) }
            return
        }
        let saved = try await run("POST /agent/recipes") { try await $0.upsertRecipe(AgentRecipeInput(name: name, prompt: prompt)) }
        withAnimation(.snappy) {
            if let idx = recipes.firstIndex(where: { $0.id == saved.id }) { recipes[idx] = saved } else { recipes.insert(saved, at: 0) }
        }
    }

    func deleteRecipe(id: String) async throws {
        if mode == .live {
            try await run("DELETE /agent/recipes/\(id)") { try await $0.deleteRecipe(id: id) }
        }
        withAnimation(.snappy) { recipes.removeAll { $0.id == id } }
    }

    func runPlaybook(profileId: String, playbookId: String) async throws -> PlaybookRunResult {
        if mode == .sample {
            await sampleDelay(0.5)
            return PlaybookRunResult(passed: true, summary: "Completed recorded steps (sample)")
        }
        return try await run("POST /profiles/\(profileId)/playbooks/\(playbookId)/run") {
            try await $0.runPlaybook(profileId: profileId, playbookId: playbookId)
        }
    }

    func createSchedule(name: String, profileId: String, task: String, cronish: String, maxSteps: Int? = nil) async throws {
        if mode == .sample {
            let entry = ScheduleEntry(id: Self.sampleId("sch"), name: name, profileId: profileId, task: task, cronish: cronish, active: true)
            withAnimation(.snappy) { schedules.insert(entry, at: 0) }
            return
        }
        let entry = try await run("POST /agent/schedules") {
            try await $0.createSchedule(ScheduleInput(name: name, profileId: profileId, task: task, cronish: cronish, maxSteps: maxSteps))
        }
        withAnimation(.snappy) { schedules.insert(entry, at: 0) }
    }

    func toggleSchedule(id: String, active: Bool) async throws {
        if mode == .sample {
            if let i = schedules.firstIndex(where: { $0.id == id }) { schedules[i].active = active }
            return
        }
        let updated = try await run("POST /agent/schedules/\(id)/active") {
            try await $0.setScheduleActive(id: id, active: active)
        }
        if let i = schedules.firstIndex(where: { $0.id == id }) { schedules[i] = updated }
    }

    func deleteSchedule(id: String) async throws {
        if mode == .live {
            try await run("DELETE /agent/schedules/\(id)") { try await $0.deleteSchedule(id: id) }
        }
        withAnimation(.snappy) { schedules.removeAll { $0.id == id } }
    }

    func cancelBatch(id: String) async throws {
        if mode == .live {
            try await run("POST /batches/\(id)/cancel") { try await $0.cancelBatch(id: id) }
        }
        if let i = batches.firstIndex(where: { $0.id == id }) { batches[i].state = "cancelled" }
    }

    func consolidateMemory() async throws -> SleepConsolidationReport {
        if mode == .sample {
            await sampleDelay(0.4)
            return SleepConsolidationReport(episodesScanned: 6, semanticDistilled: 3, proceduralDistilled: 1)
        }
        let res = try await run("POST /agent/memory/consolidate") { try await $0.consolidateMemory() }
        if let client, let cog = try? await client.cognitiveOverview() { cognitiveOverview = cog }
        return res.consolidation
    }

    func pruneSkills() async throws -> Int {
        if mode == .sample { return 0 }
        let pruned = try await run("POST /agent/skills/prune") { try await $0.pruneSkills() }
        if let client { skills = (try? await client.listSkills()) ?? skills }
        return pruned
    }

    func deleteSkill(id: String) async throws {
        if mode == .live {
            try await run("DELETE /agent/skills/\(id)") { try await $0.deleteSkill(id: id) }
        }
        withAnimation(.snappy) { skills.removeAll { $0.id == id } }
    }

    func createTrigger(name: String, profileId: String, kind: String, target: String, goalTemplate: String) async throws {
        if mode == .sample {
            let t = ProactiveTrigger(id: Self.sampleId("trg"), name: name, profileId: profileId, kind: kind, goalTemplate: goalTemplate, enabled: true, fireCount: 0)
            withAnimation(.snappy) { triggers.insert(t, at: 0) }
            return
        }
        var cond: [String: String] = [:]
        let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            switch kind {
            case "file_changed": cond["path"] = trimmed
            case "webhook_event": cond["event"] = trimmed
            default: cond["url"] = trimmed
            }
        }
        let created = try await run("POST /agent/proactive/triggers") {
            try await $0.upsertTrigger(ProactiveTriggerInput(name: name, profileId: profileId, kind: kind, condition: cond, goalTemplate: goalTemplate))
        }
        withAnimation(.snappy) { triggers.insert(created, at: 0) }
    }

    func deleteTrigger(id: String) async throws {
        if mode == .live {
            try await run("DELETE /agent/proactive/triggers/\(id)") { try await $0.deleteTrigger(id: id) }
        }
        withAnimation(.snappy) { triggers.removeAll { $0.id == id } }
    }

    func updateDailyInitiativeCap(_ cap: Int) async throws {
        if mode == .sample {
            cognitiveOverview?.initiativeBudget.dailyCap = cap
            return
        }
        let snap = try await run("PUT /agent/proactive/budget") { try await $0.setDailyInitiativeCap(cap) }
        cognitiveOverview?.initiativeBudget = snap
    }

    func startTeamRun(profileId: String?, goal: String, url: String?, doneCriteria: String?, executeBrowser: Bool, maxIterations: Int = 3, maxSteps: Int? = nil) async throws {
        if mode == .sample {
            let run = OrchestrationRun(id: Self.sampleId("orch"), profileId: profileId, goal: goal, state: "running", iterationsUsed: 1, maxIterations: maxIterations)
            withAnimation(.snappy) { orchestrations.insert(run, at: 0) }
            return
        }
        let detail = try await run("POST /agent/orchestrate") {
            try await $0.startOrchestration(OrchestrateRequest(
                profileId: profileId,
                goal: goal,
                url: url?.isEmpty == true ? nil : url,
                doneCriteria: doneCriteria?.isEmpty == true ? nil : doneCriteria,
                maxIterations: max(1, min(maxIterations, 12)),
                maxSteps: maxSteps.map { max(1, min($0, 200)) },
                executeBrowser: executeBrowser,
                background: true
            ))
        }
        withAnimation(.snappy) { orchestrations.insert(detail.run, at: 0) }
    }

    func cancelTeamRun(id: String) async throws {
        if mode == .live {
            _ = try await run("POST /agent/orchestrate/\(id)/cancel") { try await $0.cancelOrchestration(id: id) }
        }
        if let i = orchestrations.firstIndex(where: { $0.id == id }) { orchestrations[i].state = "cancelled" }
    }

    func viewportFrame(profileId: String) async throws -> ViewportFrame {
        if mode == .sample {
            throw HollowAPIError.transport("Live Mac screen streaming requires a connected Hollow Mac server.")
        }
        return try await run("GET /profiles/\(profileId)/viewport/frame") { try await $0.viewportFrame(profileId: profileId) }
    }

    // MARK: Encrypted Autofill Approvals (Face ID / Touch ID gated)

    func authenticateBiometric(reason: String) async -> Bool {
        let context = LAContext()
        var authError: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &authError) else {
            return true
        }
        return await withCheckedContinuation { continuation in
            context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { ok, _ in
                continuation.resume(returning: ok)
            }
        }
    }

    func approvePendingFill(_ approval: PendingFillApproval, selectedFields: [String]) async throws -> ExecuteFillResult {
        let ok = await authenticateBiometric(
            reason: "Fill \(approval.presetLabel) (\(approval.presetSummary)) on \(approval.origin) — fill only, never submits"
        )
        guard ok else {
            throw HollowAPIError.transport("Biometric verification cancelled.")
        }
        let body = ApproveFillRequest(
            nonce: approval.nonce,
            selectedFields: selectedFields,
            currentOrigin: approval.origin,
            currentVisibleTotal: approval.visibleTotal,
            currentDomFormHash: approval.domFormHash,
            approvalSource: "ios_face_id"
        )
        let res = try await run("POST /autofill/approvals/\(approval.id)/approve") {
            try await $0.approveFill(id: approval.id, body: body)
        }
        withAnimation(.snappy) {
            pendingFillApprovals.removeAll { $0.id == approval.id }
            autofillReceipts.insert(res.receipt, at: 0)
        }
        return res
    }

    func rejectPendingFill(_ approval: PendingFillApproval) async throws {
        let receipt = try await run("POST /autofill/approvals/\(approval.id)/reject") {
            try await $0.rejectFill(
                id: approval.id,
                body: RejectFillRequest(reason: "Declined on iPhone", approvalSource: "ios_face_id")
            )
        }
        withAnimation(.snappy) {
            pendingFillApprovals.removeAll { $0.id == approval.id }
            autofillReceipts.insert(receipt, at: 0)
        }
    }

    private func replaceTask(_ id: String, _ change: (inout AgentTaskView) -> Void) {
        guard let i = tasks.firstIndex(where: { $0.id == id }) else { return }
        withAnimation(.snappy) {
            change(&tasks[i])
            tasks[i].updatedAt = Self.now()
        }
    }

    // MARK: Sample mode

    private func loadSample() {
        mode = .sample
        connection = .online
        let data = SampleData.make()
        profiles = data.profiles
        proxies = data.proxies
        identities = data.identities
        tasks = data.tasks
        recipes = [
            AgentRecipe(id: "rcp_1", name: "Morning HN Brief", prompt: "Open https://news.ycombinator.com and summarise the top 5 stories.", createdAt: Self.now()),
            AgentRecipe(id: "rcp_2", name: "Verify Exit IP & Geo", prompt: "Open https://ipinfo.io/json and confirm the exit IP country matches this profile.", createdAt: Self.now()),
        ]
        cognitiveOverview = CognitiveOverview(
            memoryTiers: MemoryTierSummary(episodicCount: 14, semanticCount: 6, proceduralCount: 3, unconsolidatedEpisodes: 2),
            activeSkillsCount: 3,
            enabledTriggersCount: 1,
            initiativeBudget: InitiativeBudgetSnapshot(dayUtc: "2026-12-03", actionsUsed: 2, dailyCap: 12)
        )
        skills = [
            LearnedSkill(id: "sk_1", name: "Dismiss Cookie Banner", description: "Rejects optional analytics banners cleanly before acting.", whenToUse: "First visit on EU/UK sites", version: 2, successCount: 9)
        ]
        triggers = [
            ProactiveTrigger(id: "trg_1", name: "Daily Stock Check", profileId: "prof_b2", kind: "standing_goal", goalTemplate: "Check restock status and alert if available.", enabled: true, fireCount: 4)
        ]
        running = data.running
        exports = []
        lastRefresh = .now
    }

    /// Moves sample agent tasks along so the Agents tab feels alive.
    private func advanceSampleTasks() {
        for i in tasks.indices where tasks[i].isLive && tasks[i].state != "awaiting_human" {
            var t = tasks[i]
            switch t.state {
            case "queued": t.state = "launching"
            case "launching": t.state = "running"
            case "running":
                let script = SampleData.agentScript
                if t.steps.count < script.count {
                    let s = script[t.steps.count]
                    t.steps.append(AgentStep(index: t.steps.count, action: s.0, outcome: s.1))
                } else {
                    t.state = "verifying"
                }
            case "verifying":
                t.state = "done"
                t.result = "Finished: the page was reached and the requested information was read."
            default: break
            }
            t.updatedAt = Self.now()
            withAnimation(.snappy) { tasks[i] = t }
        }
    }

    // MARK: Helpers

    static func sampleId(_ prefix: String) -> String {
        "\(prefix)_" + String(UUID().uuidString.lowercased().prefix(8))
    }

    nonisolated static func now() -> String {
        ISO8601DateFormatter().string(from: .now)
    }

    nonisolated static func date(_ iso: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: iso) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: iso)
    }

    nonisolated static func relative(_ iso: String) -> String {
        guard let d = date(iso) else { return "—" }
        let r = RelativeDateTimeFormatter()
        r.unitsStyle = .abbreviated
        return r.localizedString(for: d, relativeTo: .now)
    }
}
