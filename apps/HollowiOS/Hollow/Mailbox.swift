import CryptoKit
import Foundation
import Observation

// MARK: - Crypto (matches hollow/crates/store/src/crypto.rs SecretBox)

/// XChaCha20-Poly1305 built from HChaCha20 + CryptoKit's IETF ChaCha20-Poly1305,
/// sealed in the server's `v1:<hex(nonce24 || ciphertext || tag16)>` format.
nonisolated enum MailboxCrypto {
    enum Failure: Error { case badKey, badBox, authentication }

    static func hchacha20(key: [UInt8], nonce16: [UInt8]) -> [UInt8] {
        precondition(key.count == 32 && nonce16.count == 16)
        func word(_ b: [UInt8], _ i: Int) -> UInt32 {
            UInt32(b[i]) | UInt32(b[i + 1]) << 8 | UInt32(b[i + 2]) << 16 | UInt32(b[i + 3]) << 24
        }
        var s: [UInt32] = [0x6170_7865, 0x3320_646E, 0x7962_2D32, 0x6B20_6574]
        for i in 0..<8 { s.append(word(key, i * 4)) }
        for i in 0..<4 { s.append(word(nonce16, i * 4)) }
        func rotl(_ v: UInt32, _ c: UInt32) -> UInt32 { (v << c) | (v >> (32 - c)) }
        func qr(_ a: Int, _ b: Int, _ c: Int, _ d: Int) {
            s[a] = s[a] &+ s[b]; s[d] = rotl(s[d] ^ s[a], 16)
            s[c] = s[c] &+ s[d]; s[b] = rotl(s[b] ^ s[c], 12)
            s[a] = s[a] &+ s[b]; s[d] = rotl(s[d] ^ s[a], 8)
            s[c] = s[c] &+ s[d]; s[b] = rotl(s[b] ^ s[c], 7)
        }
        for _ in 0..<10 {
            qr(0, 4, 8, 12); qr(1, 5, 9, 13); qr(2, 6, 10, 14); qr(3, 7, 11, 15)
            qr(0, 5, 10, 15); qr(1, 6, 11, 12); qr(2, 7, 8, 13); qr(3, 4, 9, 14)
        }
        var out: [UInt8] = []
        out.reserveCapacity(32)
        for w in [s[0], s[1], s[2], s[3], s[12], s[13], s[14], s[15]] {
            out += [UInt8(w & 0xFF), UInt8(w >> 8 & 0xFF), UInt8(w >> 16 & 0xFF), UInt8(w >> 24)]
        }
        return out
    }

    private static func ietf(key: Data, nonce: Data) throws -> (SymmetricKey, ChaChaPoly.Nonce) {
        guard key.count == 32, nonce.count == 24 else { throw Failure.badKey }
        let sub = hchacha20(key: [UInt8](key), nonce16: [UInt8](nonce.prefix(16)))
        let n = try ChaChaPoly.Nonce(data: Data(count: 4) + nonce.suffix(8))
        return (SymmetricKey(data: sub), n)
    }

    /// Returns ciphertext || tag.
    static func seal(key: Data, nonce: Data, aad: Data, plaintext: Data) throws -> Data {
        let (k, n) = try ietf(key: key, nonce: nonce)
        let box = try ChaChaPoly.seal(plaintext, using: k, nonce: n, authenticating: aad)
        return box.ciphertext + box.tag
    }

    static func open(key: Data, nonce: Data, aad: Data, sealed: Data) throws -> Data {
        guard sealed.count >= 16 else { throw Failure.badBox }
        let (k, n) = try ietf(key: key, nonce: nonce)
        do {
            let box = try ChaChaPoly.SealedBox(nonce: n, ciphertext: sealed.dropLast(16), tag: sealed.suffix(16))
            return try ChaChaPoly.open(box, using: k, authenticating: aad)
        } catch { throw Failure.authentication }
    }

    /// `SecretBox::seal`: `"v1:" + hex(nonce || ciphertext || tag)`.
    static func sealBox(key: Data, aad: String, plaintext: Data, nonce fixed: Data? = nil) throws -> String {
        let nonce = fixed ?? randomNonce()
        let sealed = try seal(key: key, nonce: nonce, aad: Data(aad.utf8), plaintext: plaintext)
        return "v1:" + (nonce + sealed).hexString
    }

    static func openBox(key: Data, aad: String, box: String) throws -> Data {
        guard box.hasPrefix("v1:"), let raw = Data(hex: String(box.dropFirst(3))), raw.count >= 40 else { throw Failure.badBox }
        return try open(key: key, nonce: raw.prefix(24), aad: Data(aad.utf8), sealed: raw.dropFirst(24))
    }

    static func randomNonce() -> Data {
        var bytes = [UInt8](repeating: 0, count: 24)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        return Data(bytes)
    }

    /// Single-block HKDF-SHA256, as `hkdf_sha256` in crypto.rs.
    static func hkdf(salt: String, ikm: Data, info: String) -> Data {
        let prk = Data(HMAC<SHA256>.authenticationCode(for: ikm, using: SymmetricKey(data: Data(salt.utf8))))
        return Data(HMAC<SHA256>.authenticationCode(for: Data(info.utf8) + Data([1]), using: SymmetricKey(data: prk)))
    }

    /// The machine derives this from its vault encryption key and puts only this in the pairing link.
    static func mailboxKey(fromMaster master: Data) -> Data {
        hkdf(salt: "hollow-zk-subkey-v1", ikm: master, info: "mailbox-xchacha20poly1305-v1")
    }

    // MARK: Self-test (values from docs/mailbox-vectors.json, made by docs/mailbox-vectors.py)

    /// Checks HChaCha20 and XChaCha20-Poly1305 against draft-irtf-cfrg-xchacha
    /// and the mailbox envelope samples. Runs once per launch, on demand.
    static let selfTestPassed: Bool = runSelfTest()

    private static func runSelfTest() -> Bool {
        // HChaCha20 (draft §2.2.1)
        let h = hchacha20(key: (0..<32).map { UInt8($0) }, nonce16: [UInt8](Data(hex: "000000090000004a0000000031415927")!))
        guard Data(h).hexString == "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc" else { return false }

        // XChaCha20-Poly1305 (draft §A.3.1): tag
        let pt = Data("Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".utf8)
        guard let sealed = try? seal(key: Data((0x80...0x9F).map { UInt8($0) }), nonce: Data((0x40...0x57).map { UInt8($0) }),
                                     aad: Data(hex: "50515253c0c1c2c3c4c5c6c7")!, plaintext: pt),
              sealed.suffix(16).hexString == "c0875924c1c7987947deafd8780acf49",
              sealed.prefix(8).hexString == "bd6d179d3e83d43b" else { return false }

        // Mailbox key derivation and the message sample
        let key = mailboxKey(fromMaster: Data(repeating: 0x11, count: 32))
        guard key.hexString == Vector.mailboxKey else { return false }
        guard let box = try? sealBox(key: key, aad: Vector.aad, plaintext: Data(Vector.plaintext.utf8),
                                     nonce: Data((0..<24).map { UInt8($0) })),
              box == Vector.ciphertext,
              let opened = try? openBox(key: key, aad: Vector.aad, box: Vector.ciphertext),
              String(decoding: opened, as: UTF8.self) == Vector.plaintext else { return false }
        // A wrong AAD must fail.
        if (try? openBox(key: key, aad: Vector.aad + "x", box: Vector.ciphertext)) != nil { return false }
        return true
    }

    private enum Vector {
        static let mailboxKey = "4a4d8f0f084bca7b78f7efa46482e77f108f51d3cf6234df9dd87d1f627c3a4e"
        static let aad = "hollow-mailbox-v1|t_demo|node_mini|ph_7f3a|1"
        static let plaintext = #"{"v":1,"action_id":"6F1D2C3B-0A4E-4F5A-9B8C-7D6E5F4A3B2C","idempotency_key":"6F1D2C3B-0A4E-4F5A-9B8C-7D6E5F4A3B2C","kind":"launch","method":"POST","path":"/profiles/p_1/launch","body":null,"created_at":"2026-12-03T07:00:00Z","device":"ph_7f3a","seq":1}"#
        static let ciphertext = "v1:000102030405060708090a0b0c0d0e0f1011121314151617f497eb37c0041e688820613a7ec3938343aa821c0c93665d2e346ae18645c8a4607becadd342ff341cc31667ebb93d1fad87e454e14c328a191582b9e41ea7ed01c01bbd275822e2f2bcbdb444af4f1945dd960300233640c5c2cd95158326c23694bb46371d88d0c0106b88b3c6315e4e2ac0ba28c58e07c0e3ac75cf4529b6e6c995ca31c002eacf79928c1da2e93a68be60482c378bade5af1a2c9bd591e9ee44780f896982e8b595d4c0dae47bafdaba540546ab55ed1fef12ef59133a6d1e7219c8e0b5b9e93cbb8ede3bd44d7c350180eeeb90e8a041bc4a7d1a95c3be70c11b22df0bf3d7969046bdef95790c3d29dc700c01d665f78b63a9c6d48dbb10c160a59a1a12e42cc2fca7"
    }
}

nonisolated extension Data {
    var hexString: String { map { String(format: "%02x", $0) }.joined() }

    init?(hex: String) {
        let chars = Array(hex.utf8)
        guard chars.count % 2 == 0 else { return nil }
        var out = Data(capacity: chars.count / 2)
        func nibble(_ c: UInt8) -> UInt8? {
            switch c {
            case 48...57: c - 48
            case 97...102: c - 87
            case 65...70: c - 55
            default: nil
            }
        }
        var i = 0
        while i < chars.count {
            guard let hi = nibble(chars[i]), let lo = nibble(chars[i + 1]) else { return nil }
            out.append(hi << 4 | lo)
            i += 2
        }
        self = out
    }

    init?(base64URL: String) {
        var s = base64URL.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        self.init(base64Encoded: s)
    }
}

// MARK: - Pairing block

/// The `mailbox=` value in a pairing link: base64url JSON (plain JSON accepted).
/// Holds a secret token and key, so it lives in the Keychain only.
nonisolated struct MailboxConfig: Codable, Equatable, Sendable {
    struct Wake: Codable, Equatable, Sendable {
        var mac: String
        var broadcast: String?
    }

    var v: Int
    /// Hollow Cloud base, e.g. https://vault.hollowbrowser.com
    var endpoint: String
    var tenant: String
    /// Hollow Cloud token limited to this tenant's `mailbox/` keys.
    var token: String
    /// 64 hex chars: the mailbox key, never the vault key.
    var key: String
    /// The machine's node id (its Hollow Cloud device id).
    var node: String
    /// This iPhone's id, assigned by the machine when it minted the link.
    var device: String
    var alwaysOn: Bool?
    var wake: Wake?

    enum CodingKeys: String, CodingKey {
        case v, endpoint, tenant, token, key, node, device, wake
        case alwaysOn = "always_on"
    }

    var keyData: Data? { Data(hex: key).flatMap { $0.count == 32 ? $0 : nil } }
    var baseURL: URL? {
        var s = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.lowercased().hasPrefix("https://") else { return nil }
        while s.hasSuffix("/") { s.removeLast() }
        return URL(string: s)
    }

    static func parse(_ raw: String) -> MailboxConfig? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let data = trimmed.hasPrefix("{") ? Data(trimmed.utf8) : Data(base64URL: trimmed)
        guard let data, let c = try? JSONDecoder().decode(MailboxConfig.self, from: data),
              c.v == 1, c.keyData != nil, c.baseURL != nil,
              !c.tenant.isEmpty, !c.token.isEmpty, !c.node.isEmpty, !c.device.isEmpty,
              [c.tenant, c.node, c.device].allSatisfy(Self.isSafeSegment) else { return nil }
        return c
    }

    /// Path segments go straight into Hollow Cloud keys.
    static func isSafeSegment(_ s: String) -> Bool {
        s.count <= 128 && s.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || "-_.".unicodeScalars.contains($0) }
    }

    var summary: MailboxSummary {
        MailboxSummary(host: baseURL?.host() ?? endpoint, tenant: tenant, node: node, device: device,
                       alwaysOn: alwaysOn ?? false, canBeWoken: wake != nil)
    }
}

/// What the app may keep in UserDefaults about a machine's mailbox: no secrets.
nonisolated struct MailboxSummary: Codable, Hashable, Sendable {
    var host: String
    var tenant: String
    var node: String
    var device: String
    var alwaysOn: Bool
    var canBeWoken: Bool
}

// MARK: - Wire format

nonisolated struct MailboxEnvelope: Codable, Sendable {
    var format = "hollow-mailbox-v1"
    var tenantId: String
    var nodeId: String
    var deviceId: String
    var seq: Int?
    var sentAt: String
    var ciphertext: String

    enum CodingKeys: String, CodingKey {
        case format, seq, ciphertext
        case tenantId = "tenant_id", nodeId = "node_id", deviceId = "device_id", sentAt = "sent_at"
    }
}

nonisolated struct MailboxMessage: Codable, Sendable {
    var v = 1
    var actionId: String
    var idempotencyKey: String
    var kind: String
    var method: String
    var path: String
    /// Standard base64 of the request body, or null.
    var body: String?
    var createdAt: String
    var device: String
    var seq: Int

    enum CodingKeys: String, CodingKey {
        case v, kind, method, path, body, device, seq
        case actionId = "action_id", idempotencyKey = "idempotency_key", createdAt = "created_at"
    }
}

nonisolated struct MailboxReceipts: Codable, Sendable {
    struct Receipt: Codable, Sendable {
        var actionId: String
        var seq: Int
        /// done | duplicate | failed | refused | expired
        var status: String
        var httpStatus: Int?
        var message: String?
        var at: String?

        enum CodingKeys: String, CodingKey {
            case seq, status, message, at
            case actionId = "action_id", httpStatus = "http_status"
        }
    }

    var v: Int
    var nodeId: String
    var ackedSeq: Int
    var updatedAt: String?
    var receipts: [Receipt]

    enum CodingKeys: String, CodingKey {
        case v, receipts
        case nodeId = "node_id", ackedSeq = "acked_seq", updatedAt = "updated_at"
    }
}

nonisolated enum MailboxError: LocalizedError, Sendable {
    case notConfigured, unreachable(String), server(Int), unreadable

    var errorDescription: String? {
        switch self {
        case .notConfigured: "The mailbox isn't set up for this machine."
        case let .unreachable(m): "Can't reach Hollow Cloud: \(m)"
        case let .server(code) where code == 401 || code == 403: "Hollow Cloud refused the mailbox token (HTTP \(code)). Pair the machine again."
        case let .server(code): "Hollow Cloud answered HTTP \(code)."
        case .unreadable: "A mailbox reply couldn't be opened with this iPhone's key."
        }
    }
}

// MARK: - Hollow Cloud client

/// Talks to `{endpoint}/v1/vaults/{tenant}/mailbox/...` the same way cloud sync
/// talks to `snapshot` and `leases/…`: bearer token, octet-stream bodies, 404 = missing.
nonisolated struct MailboxClient: Sendable {
    let config: MailboxConfig

    private static let session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 15
        c.timeoutIntervalForResource = 30
        return URLSession(configuration: c)
    }()

    static let iso: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    static func messageAAD(_ c: MailboxConfig, seq: Int) -> String {
        "hollow-mailbox-v1|\(c.tenant)|\(c.node)|\(c.device)|\(seq)"
    }

    static func receiptsAAD(_ c: MailboxConfig) -> String {
        "hollow-mailbox-v1|\(c.tenant)|phone|\(c.device)|\(c.node)|receipts"
    }

    private func url(_ key: String) throws -> URL {
        guard let base = config.baseURL else { throw MailboxError.notConfigured }
        return base.appending(path: "v1/vaults/\(config.tenant)/\(key)")
    }

    /// Encrypts and stores one message at `mailbox/{node}/{device}-{seq}`.
    func put(_ message: MailboxMessage) async throws {
        guard let key = config.keyData else { throw MailboxError.notConfigured }
        let plain = try JSONEncoder().encode(message)
        let box = try MailboxCrypto.sealBox(key: key, aad: Self.messageAAD(config, seq: message.seq), plaintext: plain)
        let envelope = MailboxEnvelope(tenantId: config.tenant, nodeId: config.node, deviceId: config.device,
                                       seq: message.seq, sentAt: Self.iso.string(from: .now), ciphertext: box)
        var req = URLRequest(url: try url("mailbox/\(config.node)/\(config.device)-\(message.seq)"))
        req.httpMethod = "PUT"
        req.setValue("Bearer \(config.token)", forHTTPHeaderField: "Authorization")
        req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONEncoder().encode(envelope)
        let status = try await send(req).1
        guard (200..<300).contains(status) else { throw MailboxError.server(status) }
    }

    /// Reads and opens `mailbox/phone/{device}/{node}`. Nil when the machine hasn't written any yet.
    func receipts() async throws -> MailboxReceipts? {
        guard let key = config.keyData else { throw MailboxError.notConfigured }
        var req = URLRequest(url: try url("mailbox/phone/\(config.device)/\(config.node)"))
        req.httpMethod = "GET"
        req.setValue("Bearer \(config.token)", forHTTPHeaderField: "Authorization")
        let (data, status) = try await send(req)
        if status == 404 { return nil }
        guard (200..<300).contains(status) else { throw MailboxError.server(status) }
        guard let env = try? JSONDecoder().decode(MailboxEnvelope.self, from: data),
              env.format == "hollow-mailbox-v1", env.tenantId == config.tenant, env.nodeId == config.node,
              let plain = try? MailboxCrypto.openBox(key: key, aad: Self.receiptsAAD(config), box: env.ciphertext),
              let r = try? JSONDecoder().decode(MailboxReceipts.self, from: plain), r.nodeId == config.node
        else { throw MailboxError.unreadable }
        return r
    }

    private func send(_ req: URLRequest) async throws -> (Data, Int) {
        do {
            let (data, resp) = try await Self.session.data(for: req)
            return (data, (resp as? HTTPURLResponse)?.statusCode ?? 0)
        } catch {
            throw MailboxError.unreachable(error.localizedDescription)
        }
    }
}

// MARK: - Relay: mails queued actions, applies receipts, asks for wake-ups

@Observable
final class MailboxRelay {
    static let shared = MailboxRelay()

    struct Status: Equatable {
        var lastMailedAt: Date?
        var lastReceiptAt: Date?
        var ackedSeq: Int?
        var lastError: String?
    }

    private(set) var status: [String: Status] = [:]
    private var busy: Set<String> = []

    private init() {}

    // MARK: Config storage

    func config(for machine: Machine) -> MailboxConfig? {
        guard machine.mailboxInfo != nil, let raw = Keychain.readMailbox(machine: machine.id) else { return nil }
        return MailboxConfig.parse(raw)
    }

    private func seqKey(_ c: MailboxConfig) -> String { "hollow.mailbox.seq.\(c.node).\(c.device)" }

    /// Last seq written successfully; the next one is never below what the machine acknowledged.
    private func nextSeq(_ c: MailboxConfig, machineId: String) -> Int {
        max(UserDefaults.standard.integer(forKey: seqKey(c)), status[machineId]?.ackedSeq ?? 0) + 1
    }

    func forget(_ machineId: String, config: MailboxConfig?) {
        if let config { UserDefaults.standard.removeObject(forKey: seqKey(config)) }
        status[machineId] = nil
    }

    // MARK: Sending

    /// Mails `queued` actions of a machine that can't be reached directly.
    /// Actions waiting for confirmation are never mailed. Returns how many went out.
    @discardableResult
    func mailQueued(for machine: Machine) async -> Int {
        guard let config = config(for: machine), !busy.contains(machine.id) else { return 0 }
        busy.insert(machine.id)
        defer { busy.remove(machine.id) }
        // Receipts first, so the seq floor and finished actions are current.
        await refreshReceipts(machine, config: config)
        let client = MailboxClient(config: config)
        var mailed = 0
        for action in Outbox.shared.mailable(scope: machine.url) {
            let seq = nextSeq(config, machineId: machine.id)
            let message = MailboxMessage(
                actionId: action.id.uuidString, idempotencyKey: action.idempotencyKey, kind: action.kind.rawValue,
                method: action.method, path: action.path, body: action.body?.base64EncodedString(),
                createdAt: MailboxClient.iso.string(from: action.createdAt), device: config.device, seq: seq)
            do {
                try await client.put(message)
                UserDefaults.standard.set(seq, forKey: seqKey(config))
                Outbox.shared.markMailed(action.id, seq: seq)
                mailed += 1
                status[machine.id, default: Status()].lastMailedAt = .now
                status[machine.id, default: Status()].lastError = nil
            } catch {
                status[machine.id, default: Status()].lastError = error.localizedDescription
                break
            }
        }
        return mailed
    }

    /// Reads the machine's receipts and settles the matching mailed actions.
    @discardableResult
    func refreshReceipts(_ machine: Machine, config given: MailboxConfig? = nil) async -> Int {
        guard let config = given ?? config(for: machine) else { return 0 }
        do {
            guard let r = try await MailboxClient(config: config).receipts() else { return 0 }
            status[machine.id, default: Status()].ackedSeq = r.ackedSeq
            status[machine.id, default: Status()].lastReceiptAt = .now
            status[machine.id, default: Status()].lastError = nil
            var settled = 0
            for receipt in r.receipts {
                guard let id = UUID(uuidString: receipt.actionId),
                      let kind = Outbox.shared.applyReceipt(id, scope: machine.url, seq: receipt.seq, status: receipt.status,
                                                            httpStatus: receipt.httpStatus, message: receipt.message)
                else { continue }
                settled += 1
                if receipt.status == "refused" { MachineRegistry.shared.noteRefused(kind, url: machine.url) }
            }
            let seen = Set(r.receipts.map { "\($0.actionId.uppercased())#\($0.seq)" })
            let requeued = Outbox.shared.requeueUnacknowledged(scope: machine.url, ackedSeq: r.ackedSeq, receiptIds: seen)
            #if DEBUG
            if requeued > 0 { print("mailbox_requeue node=\(config.node) acked=\(r.ackedSeq) count=\(requeued)") }
            #endif
            return settled
        } catch {
            status[machine.id, default: Status()].lastError = error.localizedDescription
            return 0
        }
    }

    /// Runs every ~30 s from `checkMachines`: receipts for every machine with a
    /// mailbox, then mail for the ones that are down. Returns (name, settled) pairs.
    func sync(_ registry: MachineRegistry) async -> [(String, Int)] {
        var settledBy: [(String, Int)] = []
        for m in registry.machines where m.mailboxInfo != nil {
            let h = registry.health[m.id]
            let down = h?.status == .unreachable || h?.status == .trouble
            if Outbox.shared.hasMailed(scope: m.url) {
                let n = await refreshReceipts(m)
                if n > 0 { settledBy.append((m.name, n)) }
            }
            if down { await mailQueued(for: m) }
        }
        return settledBy
    }

    // MARK: Wake

    struct WakeResult { var ok: Bool; var message: String }

    /// Asks another paired machine to send Wake-on-LAN for `target`: directly
    /// when one answers, otherwise through an always-on machine's mailbox.
    func wake(_ target: Machine, registry: MachineRegistry) async -> WakeResult {
        guard let targetConfig = config(for: target), let wake = targetConfig.wake else {
            return WakeResult(ok: false, message: "\(target.name)'s pairing didn't include its Wake-on-LAN address.")
        }
        var payload: [String: String] = ["mac": wake.mac, "node_id": target.id]
        if let b = wake.broadcast { payload["broadcast"] = b }
        let body = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
        let others = registry.machines.filter { $0.id != target.id }

        // 1. A machine that answers right now.
        let up = others.filter { registry.health[$0.id]?.isUp == true }
            .sorted { ($0.mailboxInfo?.alwaysOn == true ? 0 : 1) < ($1.mailboxInfo?.alwaysOn == true ? 0 : 1) }
        for relay in up {
            guard let client = registry.client(for: relay) else { continue }
            do {
                try await client.keyed(UUID().uuidString).replay(method: "POST", path: "/node/wake", body: body)
                return WakeResult(ok: true, message: "\(relay.name) sent the wake signal to \(target.name). It usually answers within a minute.")
            } catch let e as HollowAPIError {
                if case let .server(status, _) = e, status == 404 || status == 405 { continue }
                if e.isUnreachable { continue }
                return WakeResult(ok: false, message: "\(relay.name) couldn't send it: \(e.errorDescription ?? "failed").")
            } catch { continue }
        }

        // 2. An always-on machine's mailbox.
        for relay in others where relay.mailboxInfo?.alwaysOn == true {
            guard let c = config(for: relay) else { continue }
            let seq = nextSeq(c, machineId: relay.id)
            let id = UUID().uuidString
            let msg = MailboxMessage(actionId: id, idempotencyKey: id, kind: "wake", method: "POST", path: "/node/wake",
                                     body: body?.base64EncodedString(), createdAt: MailboxClient.iso.string(from: .now),
                                     device: c.device, seq: seq)
            do {
                try await MailboxClient(config: c).put(msg)
                UserDefaults.standard.set(seq, forKey: seqKey(c))
                status[relay.id, default: Status()].lastMailedAt = .now
                return WakeResult(ok: true, message: "Left a wake request in \(relay.name)'s mailbox. It goes out the next time \(relay.name) checks in.")
            } catch {
                status[relay.id, default: Status()].lastError = error.localizedDescription
            }
        }
        return WakeResult(ok: false, message: "No other machine could send the wake signal. Pair an always-on machine (a NAS or a Docker box) on the same network as \(target.name).")
    }
}
