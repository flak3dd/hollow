//
//  TrialManager.swift
//  Hollow
//
//  7-day free trial: no card, no account. The trial start is kept in three
//  places and the earliest wins:
//    1. macOS Keychain (survives deleting the app or its data folder),
//    2. <dataRoot>/trial.json,
//    3. hollowbrowser.com/api/trial/start, keyed by a hash of this Mac's
//       hardware UUID (survives a Keychain wipe or a reinstall).
//  Rolling the clock back gains nothing: elapsed time is measured from the
//  latest moment the app has ever seen.
//

import CryptoKit
import Foundation
import IOKit

struct TrialRecord: Codable, Equatable, Sendable {
    var startedAt: Date
    var lastSeenAt: Date
}

enum TrialState: Equatable, Sendable {
    case notStarted
    case active(expiresAt: Date)
    case expired

    var isActive: Bool {
        if case .active = self { return true }
        return false
    }
}

enum TrialPolicy {
    static let trialDays = 7
    static let duration: TimeInterval = TimeInterval(trialDays) * 24 * 60 * 60
    /// A start this far beyond the latest-seen time can only come from an
    /// edited record, so it counts as expired rather than as a fresh trial.
    static let futureStartTolerance: TimeInterval = 10 * 60

    static func state(record: TrialRecord?, now: Date) -> TrialState {
        guard let record else { return .notStarted }
        let effectiveNow = max(now, record.lastSeenAt)
        if record.startedAt > effectiveNow.addingTimeInterval(futureStartTolerance) {
            return .expired
        }
        let expiresAt = record.startedAt.addingTimeInterval(duration)
        return effectiveNow < expiresAt ? .active(expiresAt: expiresAt) : .expired
    }

    /// Earliest start and latest sighting across every copy.
    static func merge(_ records: [TrialRecord?]) -> TrialRecord? {
        let present = records.compactMap { $0 }
        guard let first = present.first else { return nil }
        return present.dropFirst().reduce(first) { acc, next in
            TrialRecord(
                startedAt: min(acc.startedAt, next.startedAt),
                lastSeenAt: max(acc.lastSeenAt, next.lastSeenAt)
            )
        }
    }

    /// "1 day 5 h left", "3 h 10 min left", "4 min left".
    static func remainingLabel(until expiresAt: Date, now: Date) -> String {
        let seconds = max(0, Int(expiresAt.timeIntervalSince(now)))
        let days = seconds / 86_400
        let hours = (seconds % 86_400) / 3_600
        let minutes = (seconds % 3_600) / 60
        if days > 0 { return "\(days) day\(days == 1 ? "" : "s") \(hours) h left" }
        if hours > 0 { return "\(hours) h \(minutes) min left" }
        return "\(max(minutes, 1)) min left"
    }
}

/// Wire response from `POST /api/trial/start`.
struct TrialStartResponse: Decodable, Equatable, Sendable {
    let startedAt: String
    let expiresAt: String
    let serverTime: String?
    let trialDays: Int?
    let active: Bool

    var startedDate: Date? { TrialClient.parseDate(startedAt) }
    var serverDate: Date? { serverTime.flatMap(TrialClient.parseDate) }
}

enum TrialClient {
    static var defaultStartURL: URL {
        let env = ProcessInfo.processInfo.environment
        if let raw = env["HOLLOW_TRIAL_API_URL"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !raw.isEmpty, let url = URL(string: raw) {
            return url
        }
        // A dev or test license server (HOLLOW_LICENSE_API_URL) gets the trial
        // call too, so local runs never touch hollowbrowser.com.
        if let raw = env["HOLLOW_LICENSE_API_URL"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !raw.isEmpty, var parts = URLComponents(string: raw) {
            parts.path = "/api/trial/start"
            parts.query = nil
            if let url = parts.url { return url }
        }
        return URL(string: "https://hollowbrowser.com/api/trial/start")!
    }

    static func parseDate(_ raw: String) -> Date? {
        let withFraction = ISO8601DateFormatter()
        withFraction.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = withFraction.date(from: raw) { return date }
        return ISO8601DateFormatter().date(from: raw)
    }

    static func start(
        deviceId: String,
        endpoint: URL = defaultStartURL,
        session: URLSession = .shared
    ) async throws -> TrialStartResponse {
        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.timeoutInterval = 10
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.httpBody = try JSONSerialization.data(withJSONObject: ["deviceId": deviceId])
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw URLError(.badServerResponse)
        }
        return try JSONDecoder().decode(TrialStartResponse.self, from: data)
    }
}

enum DeviceIdentity {
    /// SHA-256 of this Mac's IOPlatformUUID, so the raw hardware id never
    /// leaves the machine. Falls back to a random id kept in the trial
    /// Keychain item if IOKit gives nothing.
    static func trialDeviceId(platformUUID: String? = platformUUID()) -> String {
        let source = platformUUID ?? fallbackId()
        let digest = SHA256.hash(data: Data("hollow-device-v1:\(source)".utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    static func platformUUID() -> String? {
        let service = IOServiceGetMatchingService(
            kIOMainPortDefault,
            IOServiceMatching("IOPlatformExpertDevice")
        )
        guard service != 0 else { return nil }
        defer { IOObjectRelease(service) }
        let value = IORegistryEntryCreateCFProperty(
            service,
            kIOPlatformUUIDKey as CFString,
            kCFAllocatorDefault,
            0
        )?.takeRetainedValue()
        return value as? String
    }

    private static func fallbackId() -> String {
        if let saved = TrialKeychain.loadFallbackDeviceId() { return saved }
        let fresh = UUID().uuidString
        TrialKeychain.saveFallbackDeviceId(fresh)
        return fresh
    }
}

/// Hardware-bound AES-256-GCM backup copy outside `<dataRoot>` (`~/Library/Preferences/dev.hollow.app.trial.sealed`).
/// Outlives deleting the app's data folder without calling legacy macOS `SecItem`
/// (`login.keychain-db`), so `securityd` never prompts on periodic refreshes or rebuilds.
enum TrialKeychain {
    private static let hkdfSalt = Data("dev.hollow.app.trial.v2".utf8)

    private static var storeDirectory: URL {
        let lib = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask).first
            ?? URL(filePath: NSHomeDirectory()).appending(path: "Library")
        return lib.appending(path: "Preferences")
    }

    private static func fileURL(account: String) -> URL {
        storeDirectory.appending(path: "dev.hollow.app.\(account).sealed")
    }

    private static func deriveKey(account: String) -> SymmetricKey {
        let hw = DeviceIdentity.platformUUID() ?? "hollow-local-mac-fallback"
        let ikm = SymmetricKey(data: Data("hollow-trial-ikm-v2:\(hw)".utf8))
        return HKDF<SHA256>.deriveKey(
            inputKeyMaterial: ikm,
            salt: hkdfSalt,
            info: Data(account.utf8),
            outputByteCount: 32
        )
    }

    static func load() -> TrialRecord? {
        guard let data = read(account: "trial-record") else { return nil }
        return TrialPersistence.decode(data)
    }

    static func save(_ record: TrialRecord) {
        guard let data = TrialPersistence.encode(record) else { return }
        write(data, account: "trial-record")
    }

    static func loadFallbackDeviceId() -> String? {
        read(account: "fallback-device-id").flatMap { String(data: $0, encoding: .utf8) }
    }

    static func saveFallbackDeviceId(_ id: String) {
        write(Data(id.utf8), account: "fallback-device-id")
    }

    private static func read(account: String) -> Data? {
        let url = fileURL(account: account)
        guard let combined = try? Data(contentsOf: url), !combined.isEmpty,
              let box = try? AES.GCM.SealedBox(combined: combined),
              let plain = try? AES.GCM.open(
                box,
                using: deriveKey(account: account),
                authenticating: Data(account.utf8)
              ) else {
            return nil
        }
        return plain
    }

    private static func write(_ data: Data, account: String) {
        guard let box = try? AES.GCM.seal(
            data,
            using: deriveKey(account: account),
            authenticating: Data(account.utf8)
        ), let combined = box.combined else {
            return
        }
        try? FileManager.default.createDirectory(at: storeDirectory, withIntermediateDirectories: true)
        let url = fileURL(account: account)
        try? combined.write(to: url, options: .atomic)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }
}

/// Trial copy under the app's data root.
enum TrialPersistence {
    static func fileURL(in dataRoot: URL) -> URL {
        dataRoot.appending(path: "trial.json")
    }

    static func load(from dataRoot: URL) -> TrialRecord? {
        guard let data = try? Data(contentsOf: fileURL(in: dataRoot)) else { return nil }
        return decode(data)
    }

    static func save(_ record: TrialRecord, in dataRoot: URL) {
        guard let data = encode(record) else { return }
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        let url = fileURL(in: dataRoot)
        try? data.write(to: url, options: .atomic)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }

    static func encode(_ record: TrialRecord) -> Data? {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.sortedKeys]
        return try? encoder.encode(record)
    }

    static func decode(_ data: Data) -> TrialRecord? {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try? decoder.decode(TrialRecord.self, from: data)
    }
}
