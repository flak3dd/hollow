import CryptoKit
import Foundation
import Observation
import SwiftUI

// MARK: - What a machine's token may do

/// Mirrors `ScopedTokenCapabilitiesInput` in hollow-api (`crates/api/src/vault.rs`).
nonisolated enum Capability: String, Codable, CaseIterable, Sendable, Identifiable {
    case observe
    case sessionAct = "session_act"
    case runTasks = "run_tasks"
    case runPlaybooks = "run_playbooks"
    case runBatches = "run_batches"
    case manageProfiles = "manage_profiles"
    case deleteProfiles = "delete_profiles"
    case manageProxies = "manage_proxies"
    case manageCookies = "manage_cookies"
    case manageVault = "manage_vault"
    case fingerprint
    case appearance

    var id: String { rawValue }

    var label: String {
        switch self {
        case .observe: "See profiles and runs"
        case .sessionAct: "Launch and drive browsers"
        case .runTasks: "Run agents"
        case .runPlaybooks: "Run playbooks"
        case .runBatches: "Run batches"
        case .manageProfiles: "Edit profiles and schedules"
        case .deleteProfiles: "Delete profiles"
        case .manageProxies: "Manage proxies"
        case .manageCookies: "Manage cookies"
        case .manageVault: "Manage the vault"
        case .fingerprint: "Fingerprint and coherence"
        case .appearance: "Change appearance"
        }
    }

    var symbol: String {
        switch self {
        case .observe: "eye"
        case .sessionAct: "macwindow"
        case .runTasks: "sparkles"
        case .runPlaybooks: "list.bullet.rectangle"
        case .runBatches: "square.stack.3d.up"
        case .manageProfiles: "slider.horizontal.3"
        case .deleteProfiles: "trash"
        case .manageProxies: "network"
        case .manageCookies: "birthday.cake"
        case .manageVault: "lock.rectangle"
        case .fingerprint: "touchid"
        case .appearance: "paintpalette"
        }
    }

    /// What `POST /companion/pair` mints today (`http/mod.rs`, `pair_companion_device`).
    static let companionDefault: Set<Capability> = [
        .observe, .sessionAct, .runTasks, .runPlaybooks, .runBatches,
        .manageProfiles, .manageProxies, .fingerprint,
    ]

    /// Accepts `run_tasks`, `run-tasks`, `runTasks`; `all` or `*` for every capability.
    static func parseList(_ raw: String) -> Set<Capability> {
        var out: Set<Capability> = []
        for part in raw.split(whereSeparator: { $0 == "," || $0 == " " || $0 == "+" }) {
            let s = part.lowercased().replacingOccurrences(of: "-", with: "_")
            if s == "all" || s == "*" { return Set(allCases) }
            if let c = Capability(rawValue: s) { out.insert(c); continue }
            if let c = allCases.first(where: { $0.rawValue.replacingOccurrences(of: "_", with: "") == s }) { out.insert(c) }
        }
        return out
    }
}

extension OutboxAction.Kind {
    /// Any one of these lets the server accept the request (same OR rules as
    /// `scoped_token_allows` in hollow-api).
    nonisolated var requires: Set<Capability> {
        switch self {
        case .launch, .stop: [.sessionAct, .runTasks, .runPlaybooks]
        case .fixCoherence: [.manageProfiles, .fingerprint]
        case .updateProfile, .toggleSchedule: [.manageProfiles]
        case .deleteProfile: [.deleteProfiles]
        case .purgeWaf: [.manageCookies, .fingerprint, .manageProfiles]
        case .startTask, .approve, .skip, .pause, .cancelTask, .setMaxSteps: [.runTasks]
        }
    }

    nonisolated var verb: String {
        switch self {
        case .launch: "launch browsers"
        case .stop: "stop browsers"
        case .fixCoherence: "fix coherence"
        case .updateProfile: "edit profiles"
        case .startTask: "start agents"
        case .approve, .skip, .pause, .cancelTask, .setMaxSteps: "control agents"
        case .toggleSchedule: "change schedules"
        case .deleteProfile: "delete profiles"
        case .purgeWaf: "purge cookies"
        }
    }
}

// MARK: - Pairing link extras

/// Optional fields a `hollow://pair` link can carry beyond `url`, `token` and `host`.
nonisolated struct MachineLinkInfo: Equatable, Sendable {
    var nodeId: String?
    var nodeName: String?
    var scopes: Set<Capability>?
    var certSHA256: String?
    /// The raw `mailbox=` block (base64url JSON). Moved to the Keychain on pairing.
    var mailbox: String?
    var expiresAt: String?
    /// True for links minted by `POST /companion/pair` (`v=1`, `hlw_tok_`).
    var isCompanionLink = false

    static let none = MachineLinkInfo()

    static func parse(_ items: [URLQueryItem], token: String?) -> MachineLinkInfo {
        func value(_ names: String...) -> String? {
            items.first { names.contains($0.name.lowercased()) }?.value?
                .trimmingCharacters(in: .whitespacesAndNewlines).nilIfBlank
        }
        var info = MachineLinkInfo()
        info.nodeId = value("node_id", "node")
        info.nodeName = value("node_name")
        info.scopes = value("scopes", "scope").map(Capability.parseList)
        info.certSHA256 = value("pin", "cert_sha256", "cert")
        info.mailbox = value("mailbox", "mbx")
        info.expiresAt = value("exp", "expires_at")
        info.isCompanionLink = value("v") != nil && (token ?? "").hasPrefix("hlw_tok_")
        return info
    }
}

private extension String {
    nonisolated var nilIfBlank: String? { isEmpty ? nil : self }
}

// MARK: - A paired machine

nonisolated struct Machine: Codable, Identifiable, Hashable, Sendable {
    enum ScopeSource: String, Codable, Sendable {
        /// The pairing link listed the scopes.
        case link
        /// A plain Hollow Desktop pairing link: we know what it mints.
        case companionDefault
        /// Pasted token or an upgrade from the single-server app; learned from refusals.
        case unknown
    }

    var id: String
    var name: String
    var url: String
    var scopes: [Capability]
    var scopeSource: ScopeSource
    /// Actions the server refused (403) on this machine, by `OutboxAction.Kind` raw value.
    var refused: [String] = []
    var certSHA256: String?
    /// Legacy: the raw block was briefly saved here. Moved to the Keychain at launch; always nil now.
    var mailbox: String?
    /// Non-secret facts about the mailbox; the token and key stay in the Keychain.
    var mailboxInfo: MailboxSummary?
    var expiresAt: String?
    var pairedAt: Date

    var host: String { URL(string: url)?.host() ?? url }

    func allows(_ kind: OutboxAction.Kind) -> Bool {
        if refused.contains(kind.rawValue) { return false }
        if scopeSource == .unknown { return true }
        return !kind.requires.isDisjoint(with: scopes)
    }

    func has(_ capability: Capability) -> Bool {
        scopeSource == .unknown || scopes.contains(capability)
    }

    func refusalReason(_ kind: OutboxAction.Kind) -> String? {
        guard !allows(kind) else { return nil }
        if refused.contains(kind.rawValue) {
            return "\(name) refused this last time: its token isn't allowed to \(kind.verb). Pair again with more access, or re-check in Settings › Machines."
        }
        let need = kind.requires.map(\.rawValue).sorted().joined(separator: " or ")
        return "\(name)'s token isn't allowed to \(kind.verb). Pair again with the \(need) scope."
    }

    /// Stable id for links without `node_id`: host, port and certificate.
    static func derivedId(url: URL, cert: String?) -> String {
        let port = url.port.map(String.init) ?? (url.scheme == "https" ? "443" : "80")
        let seed = "\(url.host()?.lowercased() ?? ""):\(port)|\(cert?.lowercased() ?? "")"
        let digest = SHA256.hash(data: Data(seed.utf8))
        return "n-" + digest.prefix(6).map { String(format: "%02x", $0) }.joined()
    }
}

nonisolated struct MachineHealth: Equatable, Sendable {
    enum Status: Equatable, Sendable { case unknown, healthy, unreachable, unauthorized, trouble }
    var status: Status = .unknown
    var latencyMs: Int?
    var running: Int?
    var checkedAt: Date?
    var message: String?

    var isUp: Bool { status == .healthy }
    var isSlow: Bool { (latencyMs ?? 0) > 900 }

    var label: String {
        switch status {
        case .unknown: "Not checked"
        case .healthy: isSlow ? "Slow" : "Healthy"
        case .unreachable: "Offline"
        case .unauthorized: "Token refused"
        case .trouble: "Having trouble"
        }
    }

    @MainActor var tint: Color {
        switch status {
        case .unknown: Palette.textTertiary
        case .healthy: isSlow ? Palette.starting : Palette.live
        case .unreachable, .unauthorized: Palette.failed
        case .trouble: Palette.starting
        }
    }
}

// MARK: - Registry

/// Every Hollow machine this iPhone is paired with. Each one keeps its own
/// token in the Keychain; the open one is mirrored into the legacy entry so
/// Siri, notification buttons and the widget keep following it.
@Observable
final class MachineRegistry {
    static let shared = MachineRegistry()

    private(set) var machines: [Machine] = []
    private(set) var health: [String: MachineHealth] = [:]
    private(set) var isChecking = false
    /// Machine to always open. Nil means automatic: open the fastest one that is up.
    private(set) var pinnedId: String?

    private static let listKey = "hollow.machines.v1"
    private static let pinKey = "hollow.machines.pin"

    private init() {
        if let data = UserDefaults.standard.data(forKey: Self.listKey),
           let saved = try? JSONDecoder().decode([Machine].self, from: data) {
            machines = saved
        }
        pinnedId = UserDefaults.standard.string(forKey: Self.pinKey)
        migrateSingleServer()
        moveMailboxBlocksToKeychain()
    }

    /// Builds before the mailbox kept the raw block (with its token and key) in UserDefaults.
    private func moveMailboxBlocksToKeychain() {
        var changed = false
        for i in machines.indices {
            guard let raw = machines[i].mailbox else { continue }
            if let config = MailboxConfig.parse(raw) {
                Keychain.writeMailbox(raw, machine: machines[i].id)
                machines[i].mailboxInfo = config.summary
            }
            machines[i].mailbox = nil
            changed = true
        }
        if changed { save() }
    }

    /// The app used to keep one server; it becomes the first machine without re-pairing.
    private func migrateSingleServer() {
        guard machines.isEmpty,
              let raw = UserDefaults.standard.string(forKey: "hollow.server.url"),
              let url = WorkspaceStore.normalize(raw),
              let token = Keychain.read(), !token.isEmpty else { return }
        let name = UserDefaults.standard.string(forKey: "hollow.server.hostName")?.nilIfBlank ?? url.host() ?? "Mac"
        let machine = Machine(id: Machine.derivedId(url: url, cert: nil), name: name, url: url.absoluteString,
                              scopes: Capability.allCases, scopeSource: .unknown, pairedAt: .now)
        Keychain.write(token, machine: machine.id)
        machines = [machine]
        save()
    }

    private func save() {
        if let data = try? JSONEncoder().encode(machines) {
            UserDefaults.standard.set(data, forKey: Self.listKey)
        }
    }

    func machine(id: String?) -> Machine? { id.flatMap { i in machines.first { $0.id == i } } }
    func machine(url: String) -> Machine? { machines.first { $0.url == url } }
    func token(for machine: Machine) -> String? { Keychain.read(machine: machine.id) }

    func client(for machine: Machine) -> APIClient? {
        guard let url = WorkspaceStore.normalize(machine.url), let token = token(for: machine), !token.isEmpty else { return nil }
        return APIClient(baseURL: url, token: token)
    }

    /// Adds a newly paired machine, or refreshes the one with the same id or address.
    @discardableResult
    func upsert(url: URL, token: String, link: MachineLinkInfo, name fallbackName: String?) -> Machine {
        let id = link.nodeId ?? Machine.derivedId(url: url, cert: link.certSHA256)
        let existingIndex = machines.firstIndex { $0.id == id } ?? machines.firstIndex { $0.url == url.absoluteString }
        let scopes: [Capability]
        let source: Machine.ScopeSource
        if let s = link.scopes, !s.isEmpty {
            scopes = Capability.allCases.filter(s.contains); source = .link
        } else if link.isCompanionLink {
            scopes = Capability.allCases.filter(Capability.companionDefault.contains); source = .companionDefault
        } else {
            scopes = Capability.allCases; source = .unknown
        }
        let name = link.nodeName ?? fallbackName?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfBlank
            ?? (existingIndex.map { machines[$0].name }) ?? url.host() ?? "Hollow"
        var machine = Machine(id: id, name: name, url: url.absoluteString, scopes: scopes, scopeSource: source,
                              refused: [], certSHA256: link.certSHA256, mailbox: nil,
                              expiresAt: link.expiresAt, pairedAt: .now)
        // A new mailbox block replaces the old one; a link without one keeps what was paired before.
        let previousId = existingIndex.map { machines[$0].id }
        if let raw = link.mailbox, let config = MailboxConfig.parse(raw) {
            Keychain.writeMailbox(raw, machine: id)
            machine.mailboxInfo = config.summary
        } else if let i = existingIndex, let info = machines[i].mailboxInfo,
                  let raw = Keychain.readMailbox(machine: machines[i].id) {
            Keychain.writeMailbox(raw, machine: id)
            machine.mailboxInfo = info
        }
        if let i = existingIndex {
            if let previousId, previousId != id {
                Keychain.delete(machine: previousId)
                Keychain.deleteMailbox(machine: previousId)
            }
            machines[i] = machine
        } else {
            machines.append(machine)
        }
        Keychain.write(token, machine: id)
        save()
        return machine
    }

    func rename(_ id: String, to name: String) {
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty, let i = machines.firstIndex(where: { $0.id == id }) else { return }
        machines[i].name = clean
        save()
    }

    /// Forgets the machine, its token, its saved copy and its queue.
    func remove(_ id: String) {
        guard let m = machine(id: id) else { return }
        MailboxRelay.shared.forget(id, config: MailboxRelay.shared.config(for: m))
        Keychain.deleteMailbox(machine: id)
        Keychain.delete(machine: id)
        LocalStore.delete(scope: m.url)
        Outbox.shared.removeAll(scope: m.url)
        machines.removeAll { $0.id == id }
        health[id] = nil
        if pinnedId == id { pin(nil) }
        save()
    }

    func pin(_ id: String?) {
        pinnedId = id
        UserDefaults.standard.set(id, forKey: Self.pinKey)
    }

    func noteRefused(_ kind: OutboxAction.Kind, url: String) {
        guard let i = machines.firstIndex(where: { $0.url == url }), !machines[i].refused.contains(kind.rawValue) else { return }
        machines[i].refused.append(kind.rawValue)
        save()
    }

    func clearRefusals(_ id: String) {
        guard let i = machines.firstIndex(where: { $0.id == id }) else { return }
        machines[i].refused = []
        save()
    }

    // MARK: Health

    /// Fastest machine that answered, or the pinned one.
    var preferred: Machine? {
        if let pinned = machine(id: pinnedId) { return pinned }
        return machines
            .filter { health[$0.id]?.isUp == true }
            .min { (health[$0.id]?.latencyMs ?? .max) < (health[$1.id]?.latencyMs ?? .max) }
    }

    func check(_ machine: Machine) async {
        guard let client = client(for: machine) else {
            health[machine.id] = MachineHealth(status: .unauthorized, checkedAt: .now, message: "No token saved for this machine.")
            return
        }
        health[machine.id] = await Self.probe(client)
    }

    func checkAll() async {
        guard !isChecking, !machines.isEmpty else { return }
        isChecking = true
        defer { isChecking = false }
        let targets = machines.compactMap { m in client(for: m).map { (m.id, $0) } }
        await withTaskGroup(of: (String, MachineHealth).self) { group in
            for (id, client) in targets {
                group.addTask { (id, await Self.probe(client)) }
            }
            for await (id, h) in group { health[id] = h }
        }
    }

    /// Times `/healthz`, then reads `/running` with the token to prove it still works.
    nonisolated static func probe(_ client: APIClient) async -> MachineHealth {
        let clock = ContinuousClock()
        let start = clock.now
        do {
            try await client.health()
        } catch let e as HollowAPIError {
            return MachineHealth(status: e.isUnreachable ? .unreachable : (e.isUnauthorized ? .unauthorized : .trouble),
                                 checkedAt: .now, message: e.errorDescription)
        } catch {
            return MachineHealth(status: .unreachable, checkedAt: .now, message: error.localizedDescription)
        }
        let elapsed = clock.now - start
        let ms = Int(elapsed.components.seconds * 1000 + elapsed.components.attoseconds / 1_000_000_000_000_000)
        do {
            let running = try await client.listRunning()
            return MachineHealth(status: .healthy, latencyMs: ms, running: running.count, checkedAt: .now)
        } catch let e as HollowAPIError {
            return MachineHealth(status: e.isUnauthorized ? .unauthorized : (e.isUnreachable ? .unreachable : .trouble),
                                 latencyMs: ms, checkedAt: .now, message: e.errorDescription)
        } catch {
            return MachineHealth(status: .trouble, latencyMs: ms, checkedAt: .now, message: error.localizedDescription)
        }
    }

    /// Sends what's queued for machines other than the open one, when they're up.
    func drainOthers(except openURL: String) async -> [(String, Int)] {
        var sent: [(String, Int)] = []
        for m in machines where m.url != openURL && health[m.id]?.isUp == true
            && Outbox.shared.activeCount(scope: m.url) > 0 {
            guard let client = client(for: m) else { continue }
            if case .sent(let n) = await Outbox.shared.drain(client: client, scope: m.url) { sent.append((m.name, n)) }
        }
        return sent
    }

    var totalRunning: Int { machines.reduce(0) { $0 + (health[$1.id]?.running ?? 0) } }
}

// MARK: - Pairing self-test (DEBUG)

/// Checks this code against `docs/pairing-vectors.json`, the values the server
/// spec (§6) asks hollow-api to reproduce. Printed at launch in debug builds.
enum PairingSelfTest {
    static func run() -> [String] {
        var failures: [String] = []
        let ids: [(String, String?, String)] = [
            ("http://192.168.1.20:8787", nil, "n-f8f2e356ca40"),
            ("192.168.1.20:8787/", nil, "n-f8f2e356ca40"),
            ("https://mac-studio.tailnet.ts.net", nil, "n-ba7d725727db"),
            ("https://Mac-Studio.tailnet.ts.net:443", nil, "n-ba7d725727db"),
            ("https://abc-def.trycloudflare.com", "AB12CD34EF56", "n-8afea6a654c2"),
            ("http://nas.local", nil, "n-6287be943f05"),
        ]
        for (raw, cert, want) in ids {
            guard let url = WorkspaceStore.normalize(raw) else { failures.append("normalize \(raw)"); continue }
            let got = Machine.derivedId(url: url, cert: cert)
            if got != want { failures.append("id \(raw) got \(got)") }
        }
        let scopes: [(String, [String])] = [
            ("observe,session_act,run_tasks", ["observe", "session_act", "run_tasks"]),
            ("run-tasks runTasks", ["run_tasks"]),
            ("observe+manage_vault+bogus", ["observe", "manage_vault"]),
            ("sessionAct, FINGERPRINT", ["session_act", "fingerprint"]),
            ("all", Capability.allCases.map(\.rawValue)),
            ("*", Capability.allCases.map(\.rawValue)),
            ("nothing_known", []),
        ]
        for (raw, want) in scopes {
            let parsed = Capability.parseList(raw)
            let got = Capability.allCases.filter(parsed.contains).map(\.rawValue)
            if got != want { failures.append("scopes \(raw) got \(got)") }
        }
        return failures
    }
}
