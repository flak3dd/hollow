import CryptoKit
import Foundation
import Network
import Observation

// MARK: - Hollow Carry: the offline copy and the action queue
//
// After every successful sync the phone keeps a copy of the workspace on disk,
// so the app opens with real data when the Mac can't be reached. Writes made
// while it is unreachable go into the outbox and are replayed, oldest first,
// with the same `Idempotency-Key` they were first sent with.

/// Thrown by actions that return a value when they were queued instead of run.
nonisolated struct ActionQueuedError: LocalizedError, Sendable {
    let message: String
    var errorDescription: String? { message }
}

// MARK: - Offline copy

nonisolated struct WorkspaceSnapshot: Codable, Sendable {
    static let currentSchema = 1

    var schemaVersion: Int = WorkspaceSnapshot.currentSchema
    var scope: String
    var savedAt: Date
    var profiles: [Profile]
    var proxies: [ProxyView]
    var identities: [GeoIdentity]
    var tasks: [AgentTaskView]
    var recipes: [AgentRecipe]
    var playbooks: [PlaybookSummary]
    var schedules: [ScheduleEntry]
    var batches: [FleetBatch]
    var running: [RunningEntry]

    nonisolated struct RunningEntry: Codable, Sendable {
        let profileId: String
        let port: Int
    }
}

/// One file per server under Application Support/Hollow, readable only after
/// the phone has been unlocked once since it started.
nonisolated enum LocalStore {
    private static var folder: URL? {
        guard let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        let dir = base.appending(path: "Hollow", directoryHint: .isDirectory)
        if !FileManager.default.fileExists(atPath: dir.path()) {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            var mutable = dir
            try? mutable.setResourceValues(values)
        }
        return dir
    }

    static func hash(_ scope: String) -> String {
        SHA256.hash(data: Data(scope.utf8)).prefix(10).map { String(format: "%02x", $0) }.joined()
    }

    static func url(_ name: String) -> URL? { folder?.appending(path: name) }

    private static func snapshotURL(_ scope: String) -> URL? { url("workspace-\(hash(scope)).json") }

    private static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        return e
    }()

    private static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }()

    static func write(_ data: Data, to url: URL) {
        try? data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    static func save(_ snapshot: WorkspaceSnapshot) {
        guard let url = snapshotURL(snapshot.scope), let data = try? encoder.encode(snapshot) else { return }
        write(data, to: url)
    }

    static func load(scope: String) -> WorkspaceSnapshot? {
        guard let url = snapshotURL(scope), let data = try? Data(contentsOf: url) else { return nil }
        guard let snap = try? decoder.decode(WorkspaceSnapshot.self, from: data),
              snap.schemaVersion == WorkspaceSnapshot.currentSchema, snap.scope == scope else {
            // An older or unreadable copy is thrown away; the next sync writes a fresh one.
            try? FileManager.default.removeItem(at: url)
            return nil
        }
        return snap
    }

    static func delete(scope: String) {
        guard let url = snapshotURL(scope) else { return }
        try? FileManager.default.removeItem(at: url)
    }

    static func encode<T: Encodable>(_ value: T) -> Data? { try? encoder.encode(value) }
    static func decode<T: Decodable>(_ type: T.Type, from data: Data) -> T? { try? decoder.decode(type, from: data) }
}

// MARK: - Queued actions

nonisolated struct OutboxAction: Codable, Sendable, Identifiable, Hashable {
    enum Kind: String, Codable, Sendable {
        case launch, stop, fixCoherence, updateProfile, startTask
        case approve, skip, pause, cancelTask, setMaxSteps, toggleSchedule
        case deleteProfile, purgeWaf

        /// Never runs without the user confirming it in Pending actions.
        var isDestructive: Bool { self == .deleteProfile || self == .purgeWaf }

        var symbol: String {
            switch self {
            case .launch: "play.fill"
            case .stop: "stop.fill"
            case .fixCoherence: "wand.and.stars"
            case .updateProfile: "slider.horizontal.3"
            case .startTask: "sparkles"
            case .approve: "checkmark.seal.fill"
            case .skip: "forward.fill"
            case .pause: "pause.fill"
            case .cancelTask: "xmark.circle.fill"
            case .setMaxSteps: "plus.circle.fill"
            case .toggleSchedule: "calendar.badge.clock"
            case .deleteProfile: "trash.fill"
            case .purgeWaf: "flame.fill"
            }
        }
    }

    enum State: String, Codable, Sendable {
        case queued, inFlight, done, failed, blocked, needsConfirmation

        var label: String {
            switch self {
            case .queued: "Waiting"
            case .inFlight: "Sending"
            case .done: "Sent"
            case .failed: "Failed"
            case .blocked: "Stopped"
            case .needsConfirmation: "Needs confirmation"
            }
        }
    }

    /// Also the `Idempotency-Key`, so a replay never runs twice on the server.
    var id: UUID
    var kind: Kind
    var scope: String
    var host: String
    var profileId: String?
    var taskId: String?
    var method: String
    var path: String
    var body: Data?
    var label: String
    var createdAt: Date
    var state: State
    var attempts: Int = 0
    var lastError: String?
    var lastAttemptAt: Date?
    var doneAt: Date?
    /// True once sealed and dropped into the node's Zero-Knowledge Cloud Mailbox.
    var deliveredViaMailbox: Bool = false

    var needsAttention: Bool { state == .failed || state == .blocked || state == .needsConfirmation }
    var isPending: Bool { state != .done }
}

/// Persistent, FIFO action queue shared by the app, notifications, Siri and the
/// Live Activity buttons.
@Observable
final class Outbox {
    static let shared = Outbox()

    /// Queued actions older than this stop and wait for a manual retry.
    static let maxAge: TimeInterval = 24 * 3600

    private(set) var actions: [OutboxAction] = []
    private(set) var isDraining = false

    private let fileName = "outbox.json"

    private init() {
        if let url = LocalStore.url(fileName), let data = try? Data(contentsOf: url),
           let saved = LocalStore.decode([OutboxAction].self, from: data) {
            // Anything cut off mid-send goes back in line; its key keeps the replay safe.
            actions = saved.map { a in
                var a = a
                if a.state == .inFlight { a.state = .queued }
                return a
            }
        }
        prune()
    }

    func pending(scope: String) -> [OutboxAction] { actions.filter { $0.scope == scope && $0.isPending } }
    func all(scope: String) -> [OutboxAction] { actions.filter { $0.scope == scope } }
    func activeCount(scope: String) -> Int { pending(scope: scope).count }
    func attentionCount(scope: String) -> Int { actions.filter { $0.scope == scope && $0.needsAttention }.count }

    /// Adds an action. A second launch or stop of the same profile, or the same
    /// task command twice, reuses the one already waiting.
    @discardableResult
    func enqueue(_ action: OutboxAction) -> OutboxAction {
        if let existing = actions.first(where: {
            $0.scope == action.scope && $0.kind == action.kind && ($0.state == .queued || $0.state == .needsConfirmation)
                && $0.method == action.method && $0.path == action.path && $0.body == action.body
        }) {
            return existing
        }
        var a = action
        if a.kind.isDestructive { a.state = .needsConfirmation }
        actions.append(a)
        save()
        return a
    }

    func retry(_ id: UUID) {
        update(id) {
            $0.state = .queued
            $0.lastError = nil
            // A manual retry restarts the 24-hour clock.
            $0.createdAt = .now
        }
    }

    func confirm(_ id: UUID) {
        update(id) { $0.state = .queued; $0.lastError = nil; $0.createdAt = .now }
    }

    func cancel(_ id: UUID) {
        actions.removeAll { $0.id == id && $0.state != .inFlight }
        save()
    }

    func clearFinished(scope: String) {
        actions.removeAll { $0.scope == scope && ($0.state == .done || $0.state == .failed) }
        save()
    }

    func removeAll(scope: String) {
        actions.removeAll { $0.scope == scope }
        save()
    }

    enum DrainOutcome: Equatable { case idle, sent(Int), stoppedUnreachable(String) }

    /// Sends waiting actions for `scope`, oldest first. Stops at the first one
    /// the server can't be reached for, leaving it and the rest in line.
    func drain(client: APIClient, scope: String) async -> DrainOutcome {
        guard !isDraining else { return .idle }
        isDraining = true
        defer { isDraining = false }
        var sent = 0
        expireOld()
        while let next = actions.first(where: { $0.scope == scope && $0.state == .queued }) {
            let id = next.id
            update(id) { $0.state = .inFlight; $0.attempts += 1; $0.lastAttemptAt = .now }
            do {
                try await client.keyed(id.uuidString).replay(method: next.method, path: next.path, body: next.body,
                                                              long: next.kind == .launch || next.kind == .stop)
                update(id) { $0.state = .done; $0.lastError = nil; $0.doneAt = .now }
                sent += 1
            } catch let error as HollowAPIError {
                let message = error.errorDescription ?? "Failed"
                if error.isRetryable {
                    update(id) { $0.state = .queued; $0.lastError = message }
                    prune()
                    return .stoppedUnreachable(message)
                }
                update(id) {
                    $0.state = error.isUnauthorized ? .blocked : .failed
                    $0.lastError = error.isUnauthorized ? "This Mac's token isn't allowed to do this. \(message)" : message
                }
            } catch {
                update(id) { $0.state = .queued; $0.lastError = error.localizedDescription }
                prune()
                return .stoppedUnreachable(error.localizedDescription)
            }
        }
        prune()
        return sent > 0 ? .sent(sent) : .idle
    }

    /// Seals waiting actions into the sleeping node's Zero-Knowledge Cloud Mailbox
    /// (`XChaCha20-Poly1305`) and reconciles any completed receipts.
    func deliverViaMailbox(scope: String, grant: CompanionMailboxGrant) async -> Int {
        guard grant.isSupportedFromPhone else { return 0 }
        var sealedCount = 0

        // 1. Check encrypted receipts for previously sealed items.
        let waitingForReceipt = actions.filter { $0.scope == scope && $0.state == .queued && $0.deliveredViaMailbox }
        for item in waitingForReceipt {
            if let receipt = try? await EncryptedMailboxClient.fetchReceipt(actionId: item.id.uuidString, grant: grant) {
                if receipt.status == "applied" || receipt.status == "deduped_replay" {
                    update(item.id) { $0.state = .done; $0.lastError = nil; $0.doneAt = .now }
                } else if receipt.status == "forbidden" {
                    update(item.id) { $0.state = .blocked; $0.lastError = receipt.error ?? "Token lacked scope for mailbox action." }
                } else {
                    update(item.id) { $0.state = .failed; $0.lastError = receipt.error ?? "Mailbox execution failed on node." }
                }
            }
        }

        // 2. Seal newly queued items into `mailbox/<node_id>/`.
        let candidates = actions.filter {
            $0.scope == scope && $0.state == .queued && !$0.deliveredViaMailbox
                && EncryptedMailboxClient.makeQueuedEnvelopeJSON(for: $0) != nil
        }
        for item in candidates {
            do {
                try await EncryptedMailboxClient.deliver(action: item, grant: grant)
                update(item.id) {
                    $0.deliveredViaMailbox = true
                    $0.lastAttemptAt = .now
                }
                sealedCount += 1
            } catch {
                // Keep queued for direct HTTP replay or next mailbox attempt.
                break
            }
        }
        prune()
        return sealedCount
    }

    private func expireOld() {
        let cutoff = Date.now.addingTimeInterval(-Self.maxAge)
        var changed = false
        for i in actions.indices where actions[i].state == .queued && actions[i].createdAt < cutoff {
            actions[i].state = .blocked
            actions[i].lastError = "Waited more than 24 hours, so it was held back. Tap Retry to send it anyway."
            changed = true
        }
        if changed { save() }
    }

    private func update(_ id: UUID, _ change: (inout OutboxAction) -> Void) {
        guard let i = actions.firstIndex(where: { $0.id == id }) else { return }
        change(&actions[i])
        save()
    }

    /// Sent actions stay visible for 10 minutes; the list never grows past 200.
    private func prune() {
        let cutoff = Date.now.addingTimeInterval(-600)
        let before = actions.count
        actions.removeAll { $0.state == .done && ($0.doneAt ?? $0.createdAt) < cutoff }
        if actions.count > 200 { actions.removeFirst(actions.count - 200) }
        if actions.count != before { save() }
    }

    private func save() {
        guard let url = LocalStore.url(fileName), let data = LocalStore.encode(actions) else { return }
        LocalStore.write(data, to: url)
    }
}

// MARK: - Network path

/// Watches the phone's own network. When it comes back, the store re-syncs
/// and sends what is waiting; when it drops, the store goes offline at once.
final class NetworkWatcher {
    static let shared = NetworkWatcher()

    private let monitor = NWPathMonitor()
    private(set) var isSatisfied = true
    var onChange: ((Bool) -> Void)?

    private init() {
        monitor.pathUpdateHandler = { [weak self] path in
            let ok = path.status == .satisfied
            Task { @MainActor in
                guard let self, self.isSatisfied != ok else { return }
                self.isSatisfied = ok
                self.onChange?(ok)
            }
        }
        monitor.start(queue: DispatchQueue(label: "com.hollowbrowser.ios.network"))
    }
}
