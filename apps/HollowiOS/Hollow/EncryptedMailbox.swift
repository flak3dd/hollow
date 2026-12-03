import CryptoKit
import Foundation
import Security

// MARK: - Pure-Swift XChaCha20-Poly1305 (100% wire-compatible with `hollow_store::SecretBox`)

nonisolated enum MailboxCryptoError: LocalizedError, Sendable {
    case invalidKey
    case invalidHex
    case invalidFormat
    case sealFailed
    case authenticationFailed
    case invalidUTF8

    var errorDescription: String? {
        switch self {
        case .invalidKey: "Invalid 256-bit mailbox key."
        case .invalidHex: "Malformed hex encoding in mailbox payload."
        case .invalidFormat: "Unsupported mailbox envelope format."
        case .sealFailed: "Could not encrypt mailbox payload."
        case .authenticationFailed: "Mailbox authentication tag verification failed."
        case .invalidUTF8: "Decrypted mailbox payload is not valid UTF-8."
        }
    }
}

/// Implements `XChaCha20-Poly1305` (`draft-irtf-cfrg-xchacha`) atop Apple `CryptoKit.ChaChaPoly`,
/// matching `hollow_store::SecretBox` (`"v1:<24B nonce hex><ciphertext + 16B tag hex>"`) byte-for-byte.
nonisolated struct XChaCha20Poly1305Box: Sendable {
    let keyBytes: [UInt8]

    init(keyBytes: [UInt8]) throws {
        guard keyBytes.count == 32 else { throw MailboxCryptoError.invalidKey }
        self.keyBytes = keyBytes
    }

    init(hexKey: String) throws {
        guard let decoded = Self.hexDecode(hexKey), decoded.count == 32 else {
            throw MailboxCryptoError.invalidKey
        }
        self.keyBytes = decoded
    }

    func seal(aad: String, plaintext: String, fixedNonce: [UInt8]? = nil) throws -> String {
        let nonce: [UInt8]
        if let fixedNonce {
            guard fixedNonce.count == 24 else { throw MailboxCryptoError.sealFailed }
            nonce = fixedNonce
        } else {
            var random = [UInt8](repeating: 0, count: 24)
            guard SecRandomCopyBytes(kSecRandomDefault, random.count, &random) == errSecSuccess else {
                throw MailboxCryptoError.sealFailed
            }
            nonce = random
        }

        let subkey = Self.hchacha20(key: keyBytes, nonce16: Array(nonce[0..<16]))
        var ietfNonceBytes = [UInt8](repeating: 0, count: 12)
        for i in 0..<8 { ietfNonceBytes[4 + i] = nonce[16 + i] }

        let chachaNonce = try ChaChaPoly.Nonce(data: Data(ietfNonceBytes))
        let sealed = try ChaChaPoly.seal(
            Data(plaintext.utf8),
            using: SymmetricKey(data: Data(subkey)),
            nonce: chachaNonce,
            authenticating: Data(aad.utf8)
        )

        var blob = Data(capacity: 24 + sealed.ciphertext.count + sealed.tag.count)
        blob.append(contentsOf: nonce)
        blob.append(sealed.ciphertext)
        blob.append(sealed.tag)
        return "v1:" + Self.hexEncode(blob)
    }

    func open(aad: String, sealed: String) throws -> String {
        guard sealed.hasPrefix("v1:") else { throw MailboxCryptoError.invalidFormat }
        let hexBody = String(sealed.dropFirst(3))
        guard let blob = Self.hexDecode(hexBody), blob.count >= 40 else {
            throw MailboxCryptoError.invalidHex
        }
        let nonce = Array(blob[0..<24])
        let ciphertext = Data(blob[24..<(blob.count - 16)])
        let tag = Data(blob[(blob.count - 16)..<blob.count])

        let subkey = Self.hchacha20(key: keyBytes, nonce16: Array(nonce[0..<16]))
        var ietfNonceBytes = [UInt8](repeating: 0, count: 12)
        for i in 0..<8 { ietfNonceBytes[4 + i] = nonce[16 + i] }

        do {
            let box = try ChaChaPoly.SealedBox(
                nonce: ChaChaPoly.Nonce(data: Data(ietfNonceBytes)),
                ciphertext: ciphertext,
                tag: tag
            )
            let pt = try ChaChaPoly.open(
                box,
                using: SymmetricKey(data: Data(subkey)),
                authenticating: Data(aad.utf8)
            )
            guard let text = String(data: pt, encoding: .utf8) else {
                throw MailboxCryptoError.invalidUTF8
            }
            return text
        } catch let e as MailboxCryptoError {
            throw e
        } catch {
            throw MailboxCryptoError.authenticationFailed
        }
    }

    /// Pure-Swift `HChaCha20` 256-bit subkey derivation (`draft-irtf-cfrg-xchacha` §2.2).
    static func hchacha20(key: [UInt8], nonce16: [UInt8]) -> [UInt8] {
        precondition(key.count == 32 && nonce16.count == 16)
        func loadLE32(_ src: [UInt8], _ offset: Int) -> UInt32 {
            UInt32(src[offset])
                | (UInt32(src[offset + 1]) << 8)
                | (UInt32(src[offset + 2]) << 16)
                | (UInt32(src[offset + 3]) << 24)
        }
        func rotl(_ v: UInt32, _ c: UInt32) -> UInt32 { (v << c) | (v >> (32 - c)) }
        func qr(_ s: inout [UInt32], _ a: Int, _ b: Int, _ c: Int, _ d: Int) {
            s[a] = s[a] &+ s[b]; s[d] ^= s[a]; s[d] = rotl(s[d], 16)
            s[c] = s[c] &+ s[d]; s[b] ^= s[c]; s[b] = rotl(s[b], 12)
            s[a] = s[a] &+ s[b]; s[d] ^= s[a]; s[d] = rotl(s[d], 8)
            s[c] = s[c] &+ s[d]; s[b] ^= s[c]; s[b] = rotl(s[b], 7)
        }

        var state: [UInt32] = [
            0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574,
            loadLE32(key, 0), loadLE32(key, 4), loadLE32(key, 8), loadLE32(key, 12),
            loadLE32(key, 16), loadLE32(key, 20), loadLE32(key, 24), loadLE32(key, 28),
            loadLE32(nonce16, 0), loadLE32(nonce16, 4), loadLE32(nonce16, 8), loadLE32(nonce16, 12),
        ]

        for _ in 0..<10 {
            qr(&state, 0, 4, 8, 12)
            qr(&state, 1, 5, 9, 13)
            qr(&state, 2, 6, 10, 14)
            qr(&state, 3, 7, 11, 15)
            qr(&state, 0, 5, 10, 15)
            qr(&state, 1, 6, 11, 12)
            qr(&state, 2, 7, 8, 13)
            qr(&state, 3, 4, 9, 14)
        }

        let words = [state[0], state[1], state[2], state[3], state[12], state[13], state[14], state[15]]
        var out = [UInt8](repeating: 0, count: 32)
        for (i, w) in words.enumerated() {
            out[i * 4] = UInt8(truncatingIfNeeded: w)
            out[i * 4 + 1] = UInt8(truncatingIfNeeded: w >> 8)
            out[i * 4 + 2] = UInt8(truncatingIfNeeded: w >> 16)
            out[i * 4 + 3] = UInt8(truncatingIfNeeded: w >> 24)
        }
        return out
    }

    static func hexEncode<D: DataProtocol>(_ bytes: D) -> String {
        let alphabet = Array("0123456789abcdef".utf8)
        var out = [UInt8]()
        out.reserveCapacity(bytes.count * 2)
        for b in bytes {
            out.append(alphabet[Int(b >> 4)])
            out.append(alphabet[Int(b & 0x0F)])
        }
        return String(decoding: out, as: UTF8.self)
    }

    static func hexDecode(_ hex: String) -> [UInt8]? {
        let utf8 = Array(hex.trimmingCharacters(in: .whitespacesAndNewlines).utf8)
        guard utf8.count.isMultiple(of: 2) else { return nil }
        func nibble(_ c: UInt8) -> UInt8? {
            switch c {
            case 48...57: c - 48
            case 65...70: c - 55
            case 97...102: c - 87
            default: nil
            }
        }
        var out = [UInt8]()
        out.reserveCapacity(utf8.count / 2)
        var i = 0
        while i < utf8.count {
            guard let hi = nibble(utf8[i]), let lo = nibble(utf8[i + 1]) else { return nil }
            out.append((hi << 4) | lo)
            i += 2
        }
        return out
    }
}

// MARK: - Domain-Separated Encrypted Node Mailbox (`hollow-mailbox-v1`)

/// Mirrors `CompanionMailboxGrant` in `crates/api/src/cloud_sync.rs`.
/// Stored strictly in the iOS Keychain per paired machine (never in `UserDefaults`).
nonisolated struct CompanionMailboxGrant: Codable, Equatable, Sendable {
    let format: String
    let provider: String
    let tenantId: String
    let endpointUrl: String
    var s3Bucket: String?
    var s3Region: String?
    var localFolderPath: String?
    var accountToken: String?
    let targetNodeId: String
    let mailboxKeyHex: String

    var isSupportedFromPhone: Bool {
        format == "hollow-mailbox-v1"
            && provider == "hollow_cloud"
            && !tenantId.isEmpty
            && !endpointUrl.isEmpty
            && mailboxKeyHex.count == 64
    }

    static func decodeFromPairingParam(_ raw: String) -> CompanionMailboxGrant? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let jsonData: Data?
        if trimmed.hasPrefix("{") {
            jsonData = Data(trimmed.utf8)
        } else {
            var b64 = trimmed
                .replacingOccurrences(of: "-", with: "+")
                .replacingOccurrences(of: "_", with: "/")
            let rem = b64.count % 4
            if rem > 0 { b64 += String(repeating: "=", count: 4 - rem) }
            jsonData = Data(base64Encoded: b64)
        }
        guard let data = jsonData else { return nil }
        let dec = JSONDecoder()
        dec.keyDecodingStrategy = .convertFromSnakeCase
        return try? dec.decode(CompanionMailboxGrant.self, from: data)
    }
}

nonisolated struct SealedMailboxEnvelopeWire: Codable, Sendable {
    let format: String
    let tenantId: String
    let targetNode: String
    let actionId: String
    let createdAt: String
    let expiresAt: String
    let senderDevice: String
    let payloadSha256: String
    let ciphertext: String
}

nonisolated struct SealedMailboxIndexWire: Codable, Sendable {
    let format: String
    let tenantId: String
    let targetNode: String
    let updatedAt: String
    let ciphertext: String
}

nonisolated struct SealedMailboxReceiptWire: Codable, Sendable {
    let format: String
    let tenantId: String
    let actionId: String
    let recordedAt: String
    let ciphertext: String
}

nonisolated struct MailboxReceiptOutcome: Codable, Equatable, Sendable {
    let actionId: String
    let status: String
    let executedAt: String
    var error: String?
}

/// Zero-knowledge Encrypted Node Mailbox client for dropping sealed offline commands
/// into a paired node's `HollowCloud` mailbox when the Mac or `hollow-node` is asleep.
nonisolated enum EncryptedMailboxClient {
    private static let session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 15
        c.timeoutIntervalForResource = 25
        return URLSession(configuration: c)
    }()

    static func cmdAAD(tenantId: String, targetNode: String, actionId: String) -> String {
        "hollow-mailbox-v1|\(tenantId)|cmd|\(targetNode)|\(actionId)"
    }

    static func idxAAD(tenantId: String, targetNode: String) -> String {
        "hollow-mailbox-v1|\(tenantId)|idx|\(targetNode)"
    }

    static func rcptAAD(tenantId: String, actionId: String) -> String {
        "hollow-mailbox-v1|\(tenantId)|rcpt|\(actionId)"
    }

    /// Converts an `OutboxAction` into the server's `QueuedActionEnvelope` JSON if supported by the mailbox.
    static func makeQueuedEnvelopeJSON(for action: OutboxAction) -> String? {
        guard !action.kind.isDestructive else { return nil }
        let created = ISO8601DateFormatter().string(from: action.createdAt)
        var obj: [String: Any] = [
            "action_id": action.id.uuidString,
            "created_at": created,
        ]

        switch action.kind {
        case .launch:
            guard let pid = action.profileId else { return nil }
            obj["kind"] = "launch_profile"
            obj["profile_id"] = pid
            obj["themed"] = false
        case .stop:
            guard let pid = action.profileId else { return nil }
            obj["kind"] = "stop_profile"
            obj["profile_id"] = pid
        case .fixCoherence:
            guard let pid = action.profileId else { return nil }
            obj["kind"] = "auto_fix_coherence"
            obj["profile_id"] = pid
        case .updateProfile:
            guard let pid = action.profileId,
                  let body = action.body,
                  let patch = try? JSONSerialization.jsonObject(with: body) else { return nil }
            obj["kind"] = "update_profile"
            obj["profile_id"] = pid
            obj["patch"] = patch
        case .startTask:
            guard let pid = action.profileId,
                  let body = action.body,
                  let spec = try? JSONSerialization.jsonObject(with: body) else { return nil }
            obj["kind"] = "start_task"
            obj["profile_id"] = pid
            obj["spec"] = spec
        case .approve, .skip, .pause, .cancelTask:
            guard let tid = action.taskId else { return nil }
            obj["kind"] = "task_control"
            obj["task_id"] = tid
            obj["operation"] = switch action.kind {
            case .approve: "approve"
            case .skip: "skip"
            case .pause: "pause"
            default: "cancel"
            }
        case .setMaxSteps:
            guard let tid = action.taskId,
                  let body = action.body,
                  let dict = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
                  let steps = dict["max_steps"] as? Int else { return nil }
            obj["kind"] = "task_control"
            obj["task_id"] = tid
            obj["operation"] = "max_steps"
            obj["max_steps"] = steps
        case .toggleSchedule, .deleteProfile, .purgeWaf:
            return nil
        }

        guard let data = try? JSONSerialization.data(withJSONObject: obj),
              let json = String(data: data, encoding: .utf8) else { return nil }
        return json
    }

    /// Seals `action` with `XChaCha20-Poly1305` and uploads it to `mailbox/<node_id>/` on Hollow Cloud.
    static func deliver(action: OutboxAction, grant: CompanionMailboxGrant, senderDevice: String = "Hollow iPhone") async throws {
        guard grant.isSupportedFromPhone else {
            throw MailboxCryptoError.invalidFormat
        }
        guard let plaintext = makeQueuedEnvelopeJSON(for: action) else {
            throw MailboxCryptoError.invalidFormat
        }
        let box = try XChaCha20Poly1305Box(hexKey: grant.mailboxKeyHex)
        let targetNode = sanitizeBucket(grant.targetNodeId)
        let actionId = action.id.uuidString
        let now = Date.now
        let iso = ISO8601DateFormatter()
        let createdAt = iso.string(from: now)
        let expiresAt = iso.string(from: now.addingTimeInterval(7 * 86_400))
        let sha = SHA256.hash(data: Data(plaintext.utf8)).map { String(format: "%02x", $0) }.joined()
        let ciphertext = try box.seal(
            aad: cmdAAD(tenantId: grant.tenantId, targetNode: targetNode, actionId: actionId),
            plaintext: plaintext
        )

        let envelope = SealedMailboxEnvelopeWire(
            format: "hollow-mailbox-v1",
            tenantId: grant.tenantId,
            targetNode: targetNode,
            actionId: actionId,
            createdAt: createdAt,
            expiresAt: expiresAt,
            senderDevice: senderDevice,
            payloadSha256: sha,
            ciphertext: ciphertext
        )
        let enc = JSONEncoder()
        enc.keyEncodingStrategy = .convertToSnakeCase
        let envBytes = try enc.encode(envelope)
        try await putObject(grant: grant, relKey: "mailbox/\(targetNode)/msg_\(actionId)", body: envBytes)

        var existingIds = (try? await readIndex(grant: grant, box: box, bucket: targetNode)) ?? []
        if !existingIds.contains(actionId) {
            existingIds.append(actionId)
            if existingIds.count > 128 {
                existingIds.removeFirst(existingIds.count - 128)
            }
            let idxPlain = String(data: try JSONSerialization.data(withJSONObject: existingIds), encoding: .utf8) ?? "[]"
            let idxCipher = try box.seal(
                aad: idxAAD(tenantId: grant.tenantId, targetNode: targetNode),
                plaintext: idxPlain
            )
            let idxWire = SealedMailboxIndexWire(
                format: "hollow-mailbox-v1",
                tenantId: grant.tenantId,
                targetNode: targetNode,
                updatedAt: createdAt,
                ciphertext: idxCipher
            )
            let idxBytes = try enc.encode(idxWire)
            try await putObject(grant: grant, relKey: "mailbox/\(targetNode)/index", body: idxBytes)
        }
    }

    static func fetchReceipt(actionId: String, grant: CompanionMailboxGrant) async throws -> MailboxReceiptOutcome? {
        guard grant.isSupportedFromPhone else { return nil }
        let box = try XChaCha20Poly1305Box(hexKey: grant.mailboxKeyHex)
        guard let raw = try await getObject(grant: grant, relKey: "mailbox/receipts/rcpt_\(actionId)") else {
            return nil
        }
        let dec = JSONDecoder()
        dec.keyDecodingStrategy = .convertFromSnakeCase
        let wire = try dec.decode(SealedMailboxReceiptWire.self, from: raw)
        guard wire.format == "hollow-mailbox-v1", wire.tenantId == grant.tenantId else { return nil }
        let pt = try box.open(aad: rcptAAD(tenantId: grant.tenantId, actionId: actionId), sealed: wire.ciphertext)
        return try dec.decode(MailboxReceiptOutcome.self, from: Data(pt.utf8))
    }

    private static func readIndex(grant: CompanionMailboxGrant, box: XChaCha20Poly1305Box, bucket: String) async throws -> [String] {
        guard let raw = try await getObject(grant: grant, relKey: "mailbox/\(bucket)/index") else { return [] }
        let dec = JSONDecoder()
        dec.keyDecodingStrategy = .convertFromSnakeCase
        let wire = try dec.decode(SealedMailboxIndexWire.self, from: raw)
        guard wire.format == "hollow-mailbox-v1", wire.tenantId == grant.tenantId, wire.targetNode == bucket else {
            return []
        }
        let pt = try box.open(aad: idxAAD(tenantId: grant.tenantId, targetNode: bucket), sealed: wire.ciphertext)
        return (try? JSONSerialization.jsonObject(with: Data(pt.utf8)) as? [String]) ?? []
    }

    private static func objectURL(grant: CompanionMailboxGrant, relKey: String) throws -> URL {
        let base = grant.endpointUrl.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let trimmed = relKey.hasSuffix(".json") ? String(relKey.dropLast(5)) : relKey
        guard let url = URL(string: "\(base)/v1/vaults/\(grant.tenantId)/\(trimmed)") else {
            throw URLError(.badURL)
        }
        return url
    }

    private static func getObject(grant: CompanionMailboxGrant, relKey: String) async throws -> Data? {
        var req = URLRequest(url: try objectURL(grant: grant, relKey: relKey))
        req.httpMethod = "GET"
        if let tok = grant.accountToken, !tok.isEmpty {
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
        }
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse else { throw URLError(.badServerResponse) }
        if http.statusCode == 404 { return nil }
        guard (200..<300).contains(http.statusCode) else {
            throw HollowAPIError.server(status: http.statusCode, message: "Hollow Cloud mailbox returned HTTP \(http.statusCode)")
        }
        return data
    }

    private static func putObject(grant: CompanionMailboxGrant, relKey: String, body: Data) async throws {
        var req = URLRequest(url: try objectURL(grant: grant, relKey: relKey))
        req.httpMethod = "PUT"
        req.httpBody = body
        req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        if let tok = grant.accountToken, !tok.isEmpty {
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
        }
        let (_, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 500
            throw HollowAPIError.server(status: code, message: "Hollow Cloud mailbox PUT returned HTTP \(code)")
        }
    }

    private static func sanitizeBucket(_ raw: String) -> String {
        let clean = raw.filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }
        return clean.isEmpty ? "any" : String(clean.prefix(64))
    }
}
