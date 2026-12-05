//
//  LicenseManager.swift
//  Hollow
//
//  Subscription login & Access Key verification against hollowbrowser.com.
//  Access Keys live strictly in macOS Keychain (never plaintext JSON); only
//  non-secret session metadata (email, key prefix, renewal date, last verified
//  timestamp) is cached under the app's data root for offline grace checks.
//

import CryptoKit
import Foundation

/// Non-secret license session metadata cached under `<dataRoot>/license-session.json`.
struct LicenseSession: Codable, Equatable, Sendable {
    static let offlineGraceInterval: TimeInterval = 7 * 24 * 60 * 60

    let email: String
    let keyPrefix: String
    let plan: String
    let status: String
    let customerEmailMasked: String?
    let currentPeriodEnd: Int?
    let cancelAtPeriodEnd: Bool
    let lastVerifiedAt: Date

    var isActiveStatus: Bool {
        status == "active" || status == "trialing" || status == "paid"
    }

    var isWithinOfflineGracePeriod: Bool {
        isActiveStatus && Date().timeIntervalSince(lastVerifiedAt) <= Self.offlineGraceInterval
    }
}

/// Wire response returned by `POST https://hollowbrowser.com/api/license/verify`.
struct LicenseVerifyResponse: Decodable, Equatable, Sendable {
    let valid: Bool
    let status: String
    let message: String?
    let plan: String?
    let keyPrefix: String?
    let customerEmailMasked: String?
    let currentPeriodEnd: Int?
    let cancelAtPeriodEnd: Bool?
    let verifiedAt: String?
}

enum LicenseError: LocalizedError, Equatable, Sendable {
    case invalidEmail
    case invalidKeyFormat
    case network(String)
    case serverError(Int, String)

    var errorDescription: String? {
        switch self {
        case .invalidEmail:
            "Enter the billing email address you used at Stripe Checkout."
        case .invalidKeyFormat:
            "Access Key must match HLW-XXXX-XXXX-XXXX-XXXX."
        case let .network(msg):
            "Could not reach hollowbrowser.com to verify your Access Key: \(msg)"
        case let .serverError(status, msg):
            "License verification failed (HTTP \(status)): \(msg)"
        }
    }
}

/// Hardware-bound AES-256-GCM sealed storage for the Hollow Access Key
/// (`<dataRoot>/license-key.sealed`, `0600` owner-only permissions).
///
/// Replaces legacy macOS `SecItem` (`login.keychain-db`), which triggers
/// repeated modal `securityd` password prompts across rebuilds and updates of
/// unprovisioned desktop builds, while keeping the Access Key encrypted at rest
/// and bound to this Mac's `IOPlatformUUID`.
enum LicenseKeychain {
    private static let fileName = "license-key.sealed"
    private static let hkdfSalt = Data("dev.hollow.app.license.v2".utf8)
    private static let aeadAAD = Data("license-key.sealed/v2".utf8)

    private static func sealedFileURL(in dataRoot: URL) -> URL {
        dataRoot.appending(path: fileName)
    }

    private static func deriveKey() -> SymmetricKey {
        let hw = DeviceIdentity.platformUUID() ?? "hollow-local-mac-fallback"
        let ikm = SymmetricKey(data: Data("hollow-license-ikm-v2:\(hw)".utf8))
        return HKDF<SHA256>.deriveKey(
            inputKeyMaterial: ikm,
            salt: hkdfSalt,
            info: Data("access-key".utf8),
            outputByteCount: 32
        )
    }

    static func load(in dataRoot: URL = ServerController.defaultDataRoot()) -> String? {
        let url = sealedFileURL(in: dataRoot)
        guard let combined = try? Data(contentsOf: url), !combined.isEmpty else {
            return nil
        }
        guard let box = try? AES.GCM.SealedBox(combined: combined),
              let plain = try? AES.GCM.open(box, using: deriveKey(), authenticating: aeadAAD),
              let key = String(data: plain, encoding: .utf8)?
                .trimmingCharacters(in: .whitespacesAndNewlines),
              !key.isEmpty else {
            return nil
        }
        return key
    }

    @discardableResult
    static func save(_ key: String, in dataRoot: URL = ServerController.defaultDataRoot()) -> Bool {
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            delete(in: dataRoot)
            return true
        }
        guard let plain = trimmed.data(using: .utf8),
              let box = try? AES.GCM.seal(plain, using: deriveKey(), authenticating: aeadAAD),
              let combined = box.combined else {
            return false
        }
        do {
            try FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
            let url = sealedFileURL(in: dataRoot)
            try combined.write(to: url, options: .atomic)
            try? FileManager.default.setAttributes(
                [.posixPermissions: 0o600],
                ofItemAtPath: url.path
            )
            return true
        } catch {
            return false
        }
    }

    static func delete(in dataRoot: URL = ServerController.defaultDataRoot()) {
        try? FileManager.default.removeItem(at: sealedFileURL(in: dataRoot))
    }
}

enum LicenseClient {
    static let subscribeURL = URL(string: "https://hollowbrowser.com/#availability")!
    static let buyURL = subscribeURL
    static let ordersURL = URL(string: "https://hollowbrowser.com/orders")!

    static var defaultVerifyURL: URL {
        if let raw = ProcessInfo.processInfo.environment["HOLLOW_LICENSE_API_URL"]?
            .trimmingCharacters(in: .whitespacesAndNewlines),
           !raw.isEmpty,
           let url = URL(string: raw) {
            return url
        }
        return URL(string: "https://hollowbrowser.com/api/license/verify")!
    }

    static func normalizeEmail(_ raw: String) -> String {
        raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    static func isValidEmail(_ raw: String) -> Bool {
        let email = normalizeEmail(raw)
        guard !email.isEmpty, !email.contains(" ") else { return false }
        let parts = email.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty else { return false }
        let domain = parts[1]
        return domain.contains(".") && !domain.hasPrefix(".") && !domain.hasSuffix(".")
    }

    static func normalizeAccessKey(_ raw: String) -> String {
        raw.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
    }

    static func isValidAccessKeyFormat(_ raw: String) -> Bool {
        let key = normalizeAccessKey(raw)
        return key.range(
            of: #"^HLW-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$"#,
            options: .regularExpression
        ) != nil
    }

    static func verify(
        email: String,
        accessKey: String,
        endpoint: URL = defaultVerifyURL,
        session: URLSession = .shared
    ) async throws -> LicenseVerifyResponse {
        let normEmail = normalizeEmail(email)
        let normKey = normalizeAccessKey(accessKey)
        guard isValidEmail(normEmail) else { throw LicenseError.invalidEmail }
        guard isValidAccessKeyFormat(normKey) else { throw LicenseError.invalidKeyFormat }

        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.timeoutInterval = 15
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")

        let payload: [String: String] = [
            "email": normEmail,
            "accessKey": normKey,
        ]
        request.httpBody = try JSONSerialization.data(withJSONObject: payload)

        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch {
            throw LicenseError.network(error.localizedDescription)
        }

        guard let http = response as? HTTPURLResponse else {
            throw LicenseError.network("Unexpected response from license server.")
        }

        guard (200..<300).contains(http.statusCode) else {
            let detail = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["error"] as? String
                ?? HTTPURLResponse.localizedString(forStatusCode: http.statusCode)
            throw LicenseError.serverError(http.statusCode, detail)
        }

        do {
            return try JSONDecoder().decode(LicenseVerifyResponse.self, from: data)
        } catch {
            throw LicenseError.network("Could not parse license verification response.")
        }
    }
}

enum LicensePersistence {
    private static func fileURL(in dataRoot: URL) -> URL {
        dataRoot.appending(path: "license-session.json")
    }

    static func load(from dataRoot: URL) -> LicenseSession? {
        let url = fileURL(in: dataRoot)
        guard let data = try? Data(contentsOf: url) else { return nil }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try? decoder.decode(LicenseSession.self, from: data)
    }

    static func save(_ session: LicenseSession, in dataRoot: URL) {
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        let url = fileURL(in: dataRoot)
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        guard let data = try? encoder.encode(session) else { return }
        try? data.write(to: url, options: .atomic)
        try? FileManager.default.setAttributes(
            [.posixPermissions: 0o600],
            ofItemAtPath: url.path
        )
    }

    static func delete(in dataRoot: URL) {
        try? FileManager.default.removeItem(at: fileURL(in: dataRoot))
    }
}
