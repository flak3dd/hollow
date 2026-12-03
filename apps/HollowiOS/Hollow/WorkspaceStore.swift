import Foundation
import LocalAuthentication
import Observation
import SwiftUI

enum WorkspaceMode: String {
    case disconnected, sample, live
}

enum ConnectionState: Equatable {
    case idle, checking, online
    /// Token or configuration problem; retrying alone won't fix it.
    case failed(String)
    /// The server can't be reached; the saved copy stays on screen and writes are queued.
    case offline(String)
    /// The server answered with a temporary error (5xx, tunnel down).
    case degraded(String)

    var isOffline: Bool { if case .offline = self { return true }; return false }
    var needsRetry: Bool {
        switch self {
        case .failed, .offline, .degraded: true
        default: false
        }
    }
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

    /// The open workspace, for notification actions, Siri and the Live Activity.
    static weak var current: WorkspaceStore?

    /// Set when an alert or the Live Activity asks to open a task.
    var openTaskRequest: String?

    var profiles: [Profile] = [] {
        didSet {
            IntentCache.save(profiles: profiles.map { .init(id: $0.id, name: $0.name, prompt: nil) })
        }
    }
    var proxies: [ProxyView] = []
    var identities: [GeoIdentity] = []
    var tasks: [AgentTaskView] = [] {
        didSet { tasksChanged(from: oldValue) }
    }
    var recipes: [AgentRecipe] = [] {
        didSet {
            guard recipes != oldValue else { return }
            IntentCache.save(routines: recipes.map { .init(id: $0.id, name: $0.name, prompt: $0.prompt) })
            HollowShortcuts.updateAppShortcutParameters()
        }
    }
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
    /// True while the screen shows the saved offline copy rather than fresh data.
    private(set) var showingSavedCopy = false
    /// Short confirmation shown at the bottom of the screen ("Launch queued…").
    var toast: String?

    private var client: APIClient?
    private var sseTask: Task<Void, Never>?
    private static let urlKey = "hollow.server.url"
    private static let hostNameKey = "hollow.server.hostName"
    private static let modeKey = "hollow.mode"

    init() {
        defer { Self.current = self }
        _ = MachineRegistry.shared  // upgrades the single saved server into the machine list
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
                loadSnapshot()
                startSSE()
            }
        case .sample:
            loadSample()
        case .disconnected:
            break
        }
        append(.info, "Hollow for iPhone started")
        NetworkWatcher.shared.onChange = { [weak self] ok in
            guard let self, self.mode == .live else { return }
            if ok {
                self.append(.info, "Network back. Syncing and sending queued actions.")
                Task { await self.refresh() }
            } else {
                self.connection = .offline("This iPhone has no network connection.")
                self.append(.warn, "Network lost. Showing the saved copy.")
                self.publishWidgetSnapshot()
            }
        }
    }

    // MARK: Offline copy & queue

    var isOffline: Bool { mode == .live && connection.isOffline }
    var queueScope: String { serverURL }
    var pendingActions: [OutboxAction] { mode == .live ? Outbox.shared.pending(scope: queueScope) : [] }
    var pendingCount: Int { mode == .live ? Outbox.shared.activeCount(scope: queueScope) : 0 }
    var attentionCount: Int { mode == .live ? Outbox.shared.attentionCount(scope: queueScope) : 0 }

    private func loadSnapshot() {
        guard let snap = LocalStore.load(scope: serverURL) else { return }
        profiles = snap.profiles
        proxies = snap.proxies
        identities = snap.identities
        tasks = snap.tasks
        recipes = snap.recipes
        playbooks = snap.playbooks
        schedules = snap.schedules
        batches = snap.batches
        running = Dictionary(snap.running.map { ($0.profileId, $0.port) }, uniquingKeysWith: { a, _ in a })
        lastRefresh = snap.savedAt
        showingSavedCopy = true
        append(.info, "Opened the saved copy from \(snap.savedAt.formatted(date: .abbreviated, time: .shortened))")
    }

    private func saveSnapshot() {
        guard mode == .live, !serverURL.isEmpty else { return }
        let snap = WorkspaceSnapshot(
            scope: serverURL, savedAt: .now, profiles: profiles, proxies: proxies, identities: identities,
            tasks: Array(tasks.prefix(50)), recipes: recipes, playbooks: playbooks, schedules: schedules, batches: batches,
            running: running.map { .init(profileId: $0.key, port: $0.value) })
        LocalStore.save(snap)
    }

    /// Records a write to replay later. Returns the message for the toast.
    @discardableResult
    private func enqueue(_ kind: OutboxAction.Kind, label: String, method: String, path: String, body: Data? = nil,
                         profileId: String? = nil, taskId: String? = nil, key: UUID = UUID()) -> String {
        let action = Outbox.shared.enqueue(OutboxAction(
            id: key, kind: kind, scope: queueScope, host: serverHost, profileId: profileId, taskId: taskId,
            method: method, path: path, body: body, label: label, createdAt: .now, state: .queued))
        let hasMailbox = activeMachine.flatMap { MachineRegistry.shared.mailboxGrant(for: $0) }?.isSupportedFromPhone == true
        let message = action.state == .needsConfirmation
            ? "\(label) is waiting for your confirmation in Pending actions."
            : (hasMailbox
                ? "\(label) queued and sealing to \(serverHost)'s Cloud Mailbox."
                : "\(label) queued. It runs when \(serverHost) is reachable.")
        append(.warn, "Queued: \(label)")
        withAnimation(.snappy) { toast = message }
        if action.state == .queued, hasMailbox {
            Task { _ = await self.sealPendingToMailbox() }
        }
        return message
    }

    @discardableResult
    func sealPendingToMailbox() async -> Int {
        guard mode == .live,
              let m = activeMachine,
              let grant = MachineRegistry.shared.mailboxGrant(for: m),
              grant.isSupportedFromPhone else { return 0 }
        let sealed = await Outbox.shared.deliverViaMailbox(scope: queueScope, grant: grant)
        if sealed > 0 {
            append(.ok, "Sealed \(sealed) queued action\(sealed == 1 ? "" : "s") into \(serverHost)'s Cloud Mailbox")
        }
        return sealed
    }

    /// Runs a write now, or queues it when the server can't be reached.
    /// Returns nil when it was queued. Destructive kinds are never sent
    /// straight from the queue: they wait for confirmation.
    private func runOrQueue<T>(_ kind: OutboxAction.Kind, label: String, method: String, path: String, body: Data? = nil,
                               profileId: String? = nil, taskId: String? = nil,
                               _ op: (APIClient) async throws -> T) async throws -> T? {
        _ = try live()
        if let reason = refusalReason(kind) { throw HollowAPIError.server(status: 403, message: reason) }
        let key = UUID()
        if isOffline {
            enqueue(kind, label: label, method: method, path: path, body: body, profileId: profileId, taskId: taskId, key: key)
            return nil
        }
        do {
            return try await run("\(method) \(path)") { try await op($0.keyed(key.uuidString)) }
        } catch let error as HollowAPIError where error.isRetryable {
            noteUnreachable(error)
            enqueue(kind, label: label, method: method, path: path, body: body, profileId: profileId, taskId: taskId, key: key)
            return nil
        } catch let error as HollowAPIError {
            // Learn what this machine's token can't do, so the button greys out next time.
            if case let .server(status, _) = error, status == 403 { MachineRegistry.shared.noteRefused(kind, url: serverURL) }
            throw error
        }
    }

    private func noteUnreachable(_ error: HollowAPIError) {
        let message = error.errorDescription ?? "Can't reach the server."
        connection = error.isUnreachable ? .offline(message) : .degraded(message)
        publishWidgetSnapshot()
    }

    /// Sends waiting actions for this server, then re-syncs if anything went out.
    func drainOutbox() async {
        guard mode == .live, let client, connection == .online else { return }
        let outcome = await Outbox.shared.drain(client: client, scope: queueScope)
        switch outcome {
        case .idle: break
        case .sent(let n):
            append(.ok, "Sent \(n) queued action\(n == 1 ? "" : "s")")
            withAnimation(.snappy) { toast = "Sent \(n) queued action\(n == 1 ? "" : "s") to \(serverHost)." }
            await reload()
        case .stoppedUnreachable(let message):
            append(.warn, "Queue paused: \(message)")
            connection = .offline(message)
            publishWidgetSnapshot()
        }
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
    func connect(urlString: String, token rawToken: String?, hostDisplayName: String? = nil,
                 link: MachineLinkInfo = .none) async throws {
        if let pair = PairingPayload.parse(urlString) {
            try await connect(urlString: pair.baseURL, token: pair.token, hostDisplayName: pair.hostName, link: pair.link)
            return
        }
        guard let url = Self.normalize(urlString) else {
            throw HollowAPIError.transport("That doesn't look like a server address. Paste a hollow://pair link, an https:// tunnel address, or try http://192.168.1.20:8787")
        }
        let typed = rawToken?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        // Without a typed token, reuse the one saved for this address (never another machine's).
        let saved = MachineRegistry.shared.machine(url: url.absoluteString).flatMap { MachineRegistry.shared.token(for: $0) }
            ?? (url.absoluteString == serverURL ? Keychain.read() : nil)
        let token = typed.isEmpty ? (saved ?? "") : typed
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
        // Pairing adds a machine; the others stay paired.
        let fetchedInfo = try? await candidate.nodeInfo()
        var effectiveLink = link
        if let fetchedInfo {
            if effectiveLink.nodeId == nil { effectiveLink.nodeId = fetchedInfo.nodeId }
            if effectiveLink.nodeName == nil && hostDisplayName == nil { effectiveLink.nodeName = fetchedInfo.nodeName }
            if effectiveLink.role == nil { effectiveLink.role = fetchedInfo.role }
        }
        let machine = MachineRegistry.shared.upsert(url: url, token: token, link: effectiveLink, name: hostDisplayName)
        if let fetchedInfo {
            MachineRegistry.shared.applyNodeInfo(fetchedInfo, to: machine.id, allowDefaultRename: hostDisplayName == nil)
        }
        let resolvedMachine = MachineRegistry.shared.machine(id: machine.id) ?? machine
        activate(resolvedMachine, client: candidate)
        connection = .online
        append(.ok, "Connected to \(serverHost) via \(transportKind.label)")
        await refresh()
        startSSE()
        Task { await MachineRegistry.shared.check(machine) }
    }

    /// Makes `machine` the open workspace and mirrors it into the legacy keys
    /// that Siri, alert buttons and the widget read.
    private func activate(_ machine: Machine, client newClient: APIClient) {
        stopSSE()
        Keychain.write(newClient.token)
        hasToken = true
        serverURL = machine.url
        hostName = machine.name
        UserDefaults.standard.set(serverURL, forKey: Self.urlKey)
        UserDefaults.standard.set(hostName, forKey: Self.hostNameKey)
        UserDefaults.standard.set(WorkspaceMode.live.rawValue, forKey: Self.modeKey)
        client = newClient
        mode = .live
        clearData()
        loadSnapshot()
    }

    // MARK: Machines

    var machines: MachineRegistry { MachineRegistry.shared }
    var activeMachine: Machine? { mode == .live ? MachineRegistry.shared.machine(url: serverURL) : nil }

    /// Whether the open machine's token allows this action. Sample mode allows everything.
    func can(_ kind: OutboxAction.Kind) -> Bool { activeMachine?.allows(kind) ?? true }
    func refusalReason(_ kind: OutboxAction.Kind) -> String? { activeMachine?.refusalReason(kind) }

    /// Opens another paired machine straight away, from its saved copy if it's offline.
    func open(_ machine: Machine) async {
        guard machine.url != serverURL || mode != .live else { return }
        guard let c = MachineRegistry.shared.client(for: machine) else {
            withAnimation(.snappy) { toast = "No token saved for \(machine.name). Pair it again." }
            return
        }
        activate(machine, client: c)
        let h = MachineRegistry.shared.health[machine.id]
        connection = h?.status == .unreachable ? .offline(h?.message ?? "\(machine.name) can't be reached.") : .checking
        append(.info, "Switched to \(machine.name)")
        publishWidgetSnapshot()
        await refresh()
        startSSE()
    }

    func renameMachine(_ machine: Machine, to name: String) {
        MachineRegistry.shared.rename(machine.id, to: name)
        if machine.url == serverURL, let m = MachineRegistry.shared.machine(id: machine.id) {
            hostName = m.name
            UserDefaults.standard.set(hostName, forKey: Self.hostNameKey)
            publishWidgetSnapshot()
        }
    }

    /// Unpairs a machine. If it was open, the next one opens, or the app goes back to Welcome.
    func forgetMachine(_ machine: Machine) async {
        let wasOpen = machine.url == serverURL && mode == .live
        MachineRegistry.shared.remove(machine.id)
        append(.info, "Removed \(machine.name)")
        guard wasOpen else { return }
        if let next = MachineRegistry.shared.preferred ?? MachineRegistry.shared.machines.first {
            serverURL = ""
            await open(next)
        } else {
            disconnect(forgetToken: true)
        }
    }

    /// Checks every machine, sends what's queued for the ones that are up, and
    /// in automatic mode moves off the open machine when it's down and another is up.
    func checkMachines() async {
        let registry = MachineRegistry.shared
        await registry.checkAll()
        for (name, n) in await registry.drainOthers(except: serverURL) {
            append(.ok, "Sent \(n) queued action\(n == 1 ? "" : "s") to \(name)")
            withAnimation(.snappy) { toast = "Sent \(n) queued action\(n == 1 ? "" : "s") to \(name)." }
        }
        guard mode == .live, registry.pinnedId == nil, let open = activeMachine,
              registry.health[open.id]?.status == .unreachable,
              let better = registry.preferred, better.id != open.id else { return }
        append(.warn, "\(open.name) is offline; opening \(better.name)")
        await self.open(better)
        withAnimation(.snappy) { toast = "\(open.name) is offline, so Hollow opened \(better.name)." }
    }

    @discardableResult
    func connectWithPairingURI(_ raw: String) async throws -> Bool {
        if let pairing = HollowPairing.parse(raw) {
            _ = try await pairing.apply(to: self)
            return true
        }
        guard let pair = PairingPayload.parse(raw) else { return false }
        try await connect(urlString: pair.baseURL, token: pair.token, hostDisplayName: pair.hostName, link: pair.link)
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
            // The saved copy and the queue belong to this token; drop them too.
            if let m = MachineRegistry.shared.machine(url: serverURL) { MachineRegistry.shared.remove(m.id) }
            LocalStore.delete(scope: serverURL)
            Outbox.shared.removeAll(scope: serverURL)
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
        recipes = []; playbooks = []; schedules = []; batches = []
        autofillPresets = []; pendingFillApprovals = []; autofillReceipts = []
        running = [:]; busy = []; lastLaunch = [:]; exports = []
        lastRefresh = nil; showingSavedCopy = false
    }

    // MARK: Refresh

    /// Syncs with the server; when it answers, sends whatever was queued.
    func refresh() async {
        await reload()
        if mode == .live, connection == .online, Outbox.shared.activeCount(scope: queueScope) > 0 {
            await drainOutbox()
        }
    }

    private func reload() async {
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
            if let info = try? await client.nodeInfo(), let m = activeMachine {
                MachineRegistry.shared.applyNodeInfo(info, to: m.id)
            }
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
            showingSavedCopy = false
            saveSnapshot()
            publishWidgetSnapshot()
        } catch {
            let apiError = error as? HollowAPIError
            let message = apiError?.errorDescription ?? error.localizedDescription
            if let apiError, apiError.isUnreachable {
                connection = .offline(message)
            } else if let apiError, apiError.isUnauthorized {
                connection = .failed("The server rejected the token. \(message)")
            } else {
                connection = .degraded(message)
            }
            // Server wins when it answers; until then the last good copy stays on screen.
            if profiles.isEmpty, !showingSavedCopy { loadSnapshot() }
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
            case .checking, .degraded: .checking
            case .failed, .offline: .failed
            case .idle: .checking
            }
        }
        let host = mode == .sample ? "Sample workspace" : serverHost
        WidgetPublisher.publish(statusKind: kind, host: host, profileCount: profiles.count, liveCount: running.count,
                                taskLiveCount: tasks.filter(\.isLive).count,
                                waitingCount: tasks.filter { $0.state == "awaiting_human" }.count + pendingFillApprovals.count)
    }

    /// Alerts, Live Activities, the widget and the spend check all follow the task list.
    private func tasksChanged(from old: [AgentTaskView]) {
        // Skip while the store is still being created (before the app finishes launching).
        guard Self.current === self, old != tasks else { return }
        AgentAlerts.shared.observe(old: old, new: tasks) { [weak self] pid in
            self?.profile(pid)?.name ?? "Agent"
        }
        LiveActivities.shared.sync(tasks: tasks) { [weak self] pid in
            let p = self?.profile(pid)
            return (p?.name ?? "Agent", p?.color ?? "#7496FF")
        }
        AgentAlerts.shared.checkSpend(today: spendToday)
        publishWidgetSnapshot()
    }

    /// Raises a task's step limit by `extra`, loading the task first if needed.
    @discardableResult
    func addTaskSteps(id: String, extra: Int) async throws -> Int {
        if tasks.first(where: { $0.id == id }) == nil { await reloadTask(id: id) }
        if tasks.first(where: { $0.id == id }) == nil, mode == .live, let client {
            let t = try await client.getTask(id: id)
            tasks.insert(t, at: 0)
        }
        let current = tasks.first(where: { $0.id == id })?.maxSteps ?? 24
        let next = min(200, current + extra)
        try await setTaskMaxSteps(id: id, maxSteps: next)
        return next
    }

    /// Light poll: running map and agent tasks.
    func poll() async {
        switch mode {
        case .disconnected: return
        case .sample: advanceSampleTasks()
        case .live:
            guard let client else { return }
            if connection.needsRetry || connection == .checking {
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
        if isOffline {
            // Reads and live-only actions can't wait in the queue: say so instead of spinning.
            throw HollowAPIError.unreachable("\(serverHost) can't be reached right now. This needs a live connection to your Mac and can't be queued.")
        }
        append(.info, label)
        do {
            let value = try await op(c)
            append(.ok, "\(label): done")
            if connection != .online, mode == .live { connection = .online; publishWidgetSnapshot() }
            return value
        } catch let error as HollowAPIError where error.isUnreachable {
            noteUnreachable(error)
            append(.error, "\(label): \(error.errorDescription ?? "unreachable")")
            throw error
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
            guard let updated = try await runOrQueue(.updateProfile, label: "Save \(spec.name)", method: "PATCH", path: "/profiles/\(id)",
                                                     body: try APIClient.encodeBody(spec), profileId: id,
                                                     { try await $0.updateProfile(id: id, spec: spec) }) else {
                if let i = profiles.firstIndex(where: { $0.id == id }) {
                    var p = profiles[i]
                    p.name = spec.name
                    p.color = spec.color ?? p.color
                    p.settings = spec.settings ?? p.settings
                    p.proxyId = spec.proxyId
                    p.identityId = spec.identityId
                    p.proxyRequired = spec.proxyRequired ?? p.proxyRequired
                    p.updatedAt = Self.now()
                    profiles[i] = p
                    saveSnapshot()
                }
                return
            }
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
            let name = profile(id)?.name ?? "profile"
            // Offline, a delete waits in Pending actions for an explicit confirmation.
            guard try await runOrQueue(.deleteProfile, label: "Delete \(name)", method: "DELETE", path: "/profiles/\(id)", profileId: id,
                                       { try await $0.deleteProfile(id: id) }) != nil else { return }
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
            guard let launched = try await runOrQueue(.launch, label: "Launch \(profile(id)?.name ?? "profile")", method: "POST",
                                                      path: "/profiles/\(id)/launch", body: try APIClient.encodeBody(["themed": false]),
                                                      profileId: id, { try await $0.launch(profileId: id) }) else { return }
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
            guard try await runOrQueue(.stop, label: "Stop \(profile(id)?.name ?? "profile")", method: "POST", path: "/profiles/\(id)/stop",
                                       profileId: id, { try await $0.stop(profileId: id) }) != nil else { return }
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
        if isOffline, let prof = profile(profileId) {
            append(.info, "On-device coherence audit for \(prof.name)")
            return OnDeviceCoherenceValidator.evaluate(
                profile: prof,
                proxy: proxy(prof.proxyId),
                identity: identity(prof.identityId),
                siblings: profiles
            )
        }
        do {
            return try await run("GET /profiles/\(profileId)/coherence") { try await $0.coherence(profileId: profileId) }
        } catch let error as HollowAPIError where error.isUnreachable {
            if let prof = profile(profileId) {
                append(.warn, "Node unreachable — evaluated coherence on this iPhone")
                return OnDeviceCoherenceValidator.evaluate(
                    profile: prof,
                    proxy: proxy(prof.proxyId),
                    identity: identity(prof.identityId),
                    siblings: profiles
                )
            }
            throw error
        }
    }

    func fixCoherence(profileId: String) async throws -> CoherenceFixResult {
        if mode == .sample {
            await sampleDelay(1.0)
            let before = SampleData.report(for: profile(profileId), hasProxy: profile(profileId)?.proxyId != nil, hasIdentity: profile(profileId)?.identityId != nil)
            var updatedProf = profile(profileId)
            if var p = updatedProf {
                let (repaired, _) = OnDeviceCoherenceValidator.applyAutoFixes(
                    profile: p,
                    proxy: proxy(p.proxyId),
                    identity: identity(p.identityId)
                )
                p = repaired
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
            return CoherenceFixResult(
                profile: updatedProf,
                appliedFixes: before.auditFindings.filter(\.autoFixable).map(\.title),
                beforeScore: before.score,
                afterScore: after.score,
                report: after
            )
        }
        let offlineBefore = profile(profileId).map { prof in
            OnDeviceCoherenceValidator.evaluate(
                profile: prof,
                proxy: proxy(prof.proxyId),
                identity: identity(prof.identityId),
                siblings: profiles
            )
        }
        guard let result = try await runOrQueue(.fixCoherence, label: "Fix \(profile(profileId)?.name ?? "profile")", method: "POST",
                                                path: "/profiles/\(profileId)/coherence/fix", profileId: profileId,
                                                { try await $0.fixCoherence(profileId: profileId) }) else {
            if let prof = profile(profileId), let before = offlineBefore {
                let (repaired, applied) = OnDeviceCoherenceValidator.applyAutoFixes(
                    profile: prof,
                    proxy: proxy(prof.proxyId),
                    identity: identity(prof.identityId)
                )
                if let idx = profiles.firstIndex(where: { $0.id == profileId }) {
                    profiles[idx] = repaired
                    saveSnapshot()
                }
                let after = OnDeviceCoherenceValidator.evaluate(
                    profile: repaired,
                    proxy: proxy(repaired.proxyId),
                    identity: identity(repaired.identityId),
                    siblings: profiles
                )
                return CoherenceFixResult(
                    profile: repaired,
                    appliedFixes: applied,
                    beforeScore: before.score,
                    afterScore: after.score,
                    report: after
                )
            }
            throw ActionQueuedError(message: toast ?? "Fix queued. It runs when your Mac is reachable.")
        }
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
        guard let result = try await runOrQueue(.purgeWaf, label: "Purge WAF tokens for \(profile(profileId)?.name ?? "profile")",
                                                method: "POST", path: "/profiles/\(profileId)/cookies/purge-waf", profileId: profileId,
                                                { try await $0.purgeWaf(profileId: profileId) }) else {
            throw ActionQueuedError(message: toast ?? "Purge is waiting for your confirmation in Pending actions.")
        }
        return result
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
        if isOffline, let p = proxy(id) {
            append(.info, "Probing \(p.name) directly from this iPhone")
            let cred = ProxyCredentialStore.read(proxyId: id, scope: phoneScope)
            return await OnDeviceProxyProber.probe(proxy: p, credential: cred)
        }
        do {
            return try await run("POST /proxies/\(id)/test") { try await $0.testProxy(id: id) }
        } catch let error as HollowAPIError where error.isUnreachable {
            if let p = proxy(id) {
                append(.warn, "Node unreachable — probing \(p.name) from this iPhone")
                let cred = ProxyCredentialStore.read(proxyId: id, scope: phoneScope)
                return await OnDeviceProxyProber.probe(proxy: p, credential: cred)
            }
            throw error
        }
    }

    func testProxyDraft(_ input: ProxyInput) async throws -> ProxyTestReport {
        if mode == .sample {
            await sampleDelay(1.6)
            return SampleData.proxyReport(for: ProxyView(id: "draft", name: input.name, kind: input.kind, host: input.host, port: input.port, expectedCountry: input.expectedCountry))
        }
        let draftView = ProxyView(
            id: "draft",
            name: input.name.isEmpty ? "\(input.host):\(input.port)" : input.name,
            kind: input.kind,
            host: input.host,
            port: input.port,
            socksRemoteDns: input.socksRemoteDns,
            expectedCountry: input.expectedCountry,
            expectedIp: input.expectedIp,
            hasCredentials: !(input.username?.isEmpty ?? true)
        )
        let draftCred = (input.username?.isEmpty == false)
            ? ProxyCredential(username: input.username ?? "", password: input.password ?? "")
            : nil
        if isOffline {
            append(.info, "Probing draft proxy \(draftView.name) from this iPhone")
            return await OnDeviceProxyProber.probe(proxy: draftView, credential: draftCred)
        }
        do {
            return try await run("POST /proxies/test") { try await $0.testProxyDraft(input) }
        } catch let error as HollowAPIError where error.isUnreachable {
            append(.warn, "Node unreachable — probing draft proxy from this iPhone")
            return await OnDeviceProxyProber.probe(proxy: draftView, credential: draftCred)
        }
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
            task = AgentTaskView(id: Self.sampleId("task"), profileId: profileId, state: "queued", task: spec.task,
                                 maxSteps: spec.maxSteps ?? profile(profileId)?.settings.defaultMaxSteps ?? 24, autoApprove: spec.autoApprove,
                                 createdAt: Self.now(), updatedAt: Self.now())
            append(.ok, "Queued agent task (sample)")
        } else {
            if !spec.credentials.isEmpty {
                // Never write site passwords into the on-disk queue.
                task = try await run("POST /profiles/\(profileId)/task") { try await $0.startTask(profileId: profileId, spec: spec) }
            } else {
                guard let started = try await runOrQueue(.startTask, label: "Start \"\(spec.task.prefix(40))\"", method: "POST",
                                                         path: "/profiles/\(profileId)/task", body: try APIClient.encodeBody(spec),
                                                         profileId: profileId, { try await $0.startTask(profileId: profileId, spec: spec) }) else {
                    // No placeholder row: a "queued" task would start a Live Activity for a run that doesn't exist yet.
                    throw ActionQueuedError(message: toast ?? "Task queued. It starts when your Mac is reachable.")
                }
                task = started
            }
        }
        withAnimation(.snappy) { tasks.insert(task, at: 0) }
        return task
    }

    func cancelTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) { $0.state = "cancelled" }
            return
        }
        guard let t = try await runOrQueue(.cancelTask, label: "Cancel task", method: "POST", path: "/tasks/\(id)/cancel", taskId: id,
                                           { try await $0.cancelTask(id: id) }) else { return }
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
        guard let t = try await runOrQueue(.approve, label: "Approve step", method: "POST", path: "/tasks/\(id)/approve", taskId: id,
                                           { try await $0.approveTask(id: id) }) else { return }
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
        guard let t = try await runOrQueue(.setMaxSteps, label: "Step limit \(clamped)", method: "POST", path: "/tasks/\(id)/max-steps",
                                           body: try APIClient.encodeBody(["max_steps": clamped]), taskId: id,
                                           { try await $0.setTaskMaxSteps(id: id, maxSteps: clamped) }) else { return }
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
        guard let t = try await runOrQueue(.skip, label: "Skip step", method: "POST", path: "/tasks/\(id)/skip", taskId: id,
                                           { try await $0.skipTask(id: id) }) else { return }
        replaceTask(id) { $0 = t }
    }

    func pauseTask(id: String) async throws {
        if mode == .sample {
            replaceTask(id) { $0.control = "pause" }
            return
        }
        guard let t = try await runOrQueue(.pause, label: "Pause agent", method: "POST", path: "/tasks/\(id)/pause", taskId: id,
                                           { try await $0.pauseTask(id: id) }) else { return }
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
        let name = schedules.first(where: { $0.id == id })?.name ?? "schedule"
        guard let updated = try await runOrQueue(.toggleSchedule, label: "\(active ? "Turn on" : "Turn off") \(name)", method: "PUT",
                                                 path: "/agent/schedules/\(id)/active", body: try APIClient.encodeBody(["active": active]),
                                                 { try await $0.setScheduleActive(id: id, active: active) }) else { return }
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
        tasks = data.tasks.map { t in
            var t = t
            if t.usage == nil, !t.steps.isEmpty {
                let n = t.steps.count
                t.usage = TaskUsage(promptTokens: n * 1_450, completionTokens: n * 180, totalTokens: n * 1_630, estimatedCostUsd: Double(n) * 0.0047)
            }
            return t
        } + Self.sampleHistory(profileIds: data.profiles.map(\.id))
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
                    var u = t.usage ?? TaskUsage()
                    u.promptTokens += 1_450
                    u.completionTokens += 180
                    u.totalTokens = u.promptTokens + u.completionTokens
                    u.estimatedCostUsd += 0.0047
                    t.usage = u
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
        // Clock skew or a just-stamped time can land a moment in the future: "in 0s" reads wrong.
        if abs(d.timeIntervalSinceNow) < 5 { return "now" }
        let r = RelativeDateTimeFormatter()
        r.unitsStyle = .abbreviated
        return r.localizedString(for: d, relativeTo: .now)
    }
}
