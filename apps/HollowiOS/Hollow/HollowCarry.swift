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
        /// Encrypted into the machine's Hollow Cloud mailbox; waiting for its receipt.
        case mailed

        var label: String {
            switch self {
            case .queued: "Waiting"
            case .mailed: "In mailbox"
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
    /// Mailbox sequence number, once mailed.
    var mailSeq: Int?
    var mailedAt: Date?
    /// Set when the user retries an action the server already answered with a
    /// definite failure: the server keeps 4xx answers for 24 h under the old key,
    /// so the retry needs a new one. The action id (and receipts) stay the same.
    var retryKey: UUID?

    /// Sent as `Idempotency-Key`, directly and inside mailbox messages.
    var idempotencyKey: String { (retryKey ?? id).uuidString }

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
                if a.state == .inFlight { a.state = a.mailSeq != nil ? .mailed : .queued }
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
            // Only a definite failure (a stored 4xx or a failed receipt) gets a new key.
            // Anything that may already have run keeps its key, so it can't run twice.
            if $0.state == .failed { $0.retryKey = UUID() }
            $0.mailSeq = nil; $0.mailedAt = nil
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

    // MARK: Mailbox

    /// Waiting actions that may go to the mailbox, oldest first. Never ones that need confirmation.
    func mailable(scope: String) -> [OutboxAction] {
        expireOld()
        return actions.filter { $0.scope == scope && $0.state == .queued }
    }

    func hasMailed(scope: String) -> Bool { actions.contains { $0.scope == scope && $0.state == .mailed } }

    func markMailed(_ id: UUID, seq: Int) {
        update(id) {
            guard $0.state == .queued else { return }
            $0.state = .mailed; $0.mailSeq = seq; $0.mailedAt = .now; $0.lastError = nil
        }
    }

    /// Mailed actions the machine has read past (`acked_seq`) without writing a receipt for
    /// go back in line. That happens when a PUT reached Hollow Cloud but its answer was lost,
    /// so the same seq was used again. Their key is unchanged, so they can't run twice.
    @discardableResult
    func requeueUnacknowledged(scope: String, ackedSeq: Int, receiptIds: Set<String>) -> Int {
        var count = 0
        for a in actions where a.scope == scope && a.state == .mailed {
            guard let seq = a.mailSeq, seq <= ackedSeq, !receiptIds.contains("\(a.id.uuidString.uppercased())#\(seq)") else { continue }
            update(a.id) { $0.state = .queued; $0.mailSeq = nil; $0.mailedAt = nil }
            count += 1
        }
        return count
    }

    /// Settles an action from a machine's mailbox receipt. Returns its kind when it changed.
    /// A receipt only counts for the attempt it answers (same action id and seq), so an old
    /// "failed" receipt can't settle a retry that was mailed again under a new seq.
    func applyReceipt(_ id: UUID, scope: String, seq: Int, status: String, httpStatus: Int?, message: String?) -> OutboxAction.Kind? {
        guard let a = actions.first(where: { $0.id == id && $0.scope == scope }),
              a.state == .mailed || a.state == .queued, a.mailSeq == seq else { return nil }
        let code = httpStatus.map { " (HTTP \($0))" } ?? ""
        update(id) {
            switch status {
            case "done", "duplicate":
                $0.state = .done; $0.doneAt = .now; $0.lastError = nil
            case "refused":
                $0.state = .blocked
                $0.lastError = "The machine's token isn't allowed to do this. \(message ?? "")\(code)"
            case "expired":
                $0.state = .blocked
                $0.lastError = "The machine picked this up more than 24 hours later, so it held it back. Tap Retry to send it anyway."
            default:
                $0.state = .failed
                $0.lastError = (message ?? "The machine couldn't run it.") + code
            }
        }
        prune()
        return a.kind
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
        // Mailed actions go direct too once the machine answers: the same Idempotency-Key
        // means the mailbox worker and this replay can't both run it.
        while let next = actions.first(where: { $0.scope == scope && ($0.state == .queued || $0.state == .mailed) }) {
            let id = next.id
            let waitingState = next.state
            update(id) { $0.state = .inFlight; $0.attempts += 1; $0.lastAttemptAt = .now }
            do {
                try await client.keyed(next.idempotencyKey).replay(method: next.method, path: next.path, body: next.body,
                                                              long: next.kind == .launch || next.kind == .stop)
                update(id) { $0.state = .done; $0.lastError = nil; $0.doneAt = .now }
                sent += 1
            } catch let error as HollowAPIError {
                let message = error.errorDescription ?? "Failed"
                if error.isRetryable {
                    update(id) { $0.state = waitingState; $0.lastError = message }
                    prune()
                    return .stoppedUnreachable(message)
                }
                update(id) {
                    $0.state = error.isUnauthorized ? .blocked : .failed
                    $0.lastError = error.isUnauthorized ? "This Mac's token isn't allowed to do this. \(message)" : message
                }
            } catch {
                update(id) { $0.state = waitingState; $0.lastError = error.localizedDescription }
                prune()
                return .stoppedUnreachable(error.localizedDescription)
            }
        }
        prune()
        return sent > 0 ? .sent(sent) : .idle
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
