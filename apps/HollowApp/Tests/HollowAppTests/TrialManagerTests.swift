import Foundation
import Testing
@testable import HollowApp

private final class StubTrialURLProtocol: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var handler: ((URLRequest) throws -> (HTTPURLResponse, Data))?

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let handler = Self.handler else {
            client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
            return
        }
        do {
            let (resp, data) = try handler(request)
            client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        } catch {
            client?.urlProtocol(self, didFailWithError: error)
        }
    }

    override func stopLoading() {}
}

@Suite("7-day free trial policy, persistence, and AppModel enforcement", .serialized)
struct TrialManagerTests {
    @Test("TrialPolicy evaluates active, expired, rolled-back clock, and tampered future start")
    func trialPolicyStateAndMerge() {
        let t0 = Date(timeIntervalSince1970: 1_700_000_000)
        #expect(TrialPolicy.state(record: nil, now: t0) == .notStarted)

        let fresh = TrialRecord(startedAt: t0, lastSeenAt: t0)
        let activeState = TrialPolicy.state(record: fresh, now: t0.addingTimeInterval(3600))
        #expect(activeState.isActive)
        #expect(activeState == .active(expiresAt: t0.addingTimeInterval(TrialPolicy.duration)))

        // Elapsed beyond the trial window (7 days) expires the trial.
        #expect(TrialPolicy.state(record: fresh, now: t0.addingTimeInterval(TrialPolicy.duration + 1)) == .expired)

        // Rolling the system clock backward does not buy extra time once lastSeenAt passed expiry.
        let seenPastExpiry = TrialRecord(startedAt: t0, lastSeenAt: t0.addingTimeInterval(TrialPolicy.duration + 60))
        #expect(TrialPolicy.state(record: seenPastExpiry, now: t0.addingTimeInterval(600)) == .expired)

        // Edited future startedAt (>10 min ahead of effectiveNow) counts as expired.
        let tampered = TrialRecord(startedAt: t0.addingTimeInterval(3600), lastSeenAt: t0)
        #expect(TrialPolicy.state(record: tampered, now: t0) == .expired)

        // Merge keeps earliest startedAt and latest lastSeenAt.
        let merged = TrialPolicy.merge([
            nil,
            TrialRecord(startedAt: t0.addingTimeInterval(500), lastSeenAt: t0.addingTimeInterval(2000)),
            TrialRecord(startedAt: t0, lastSeenAt: t0.addingTimeInterval(1000)),
        ])
        #expect(merged == TrialRecord(startedAt: t0, lastSeenAt: t0.addingTimeInterval(2000)))
    }

    @Test("TrialPolicy formats remaining durations cleanly")
    func remainingLabels() {
        let t0 = Date(timeIntervalSince1970: 1_700_000_000)
        #expect(TrialPolicy.remainingLabel(until: t0.addingTimeInterval(86_400 + 5 * 3_600), now: t0) == "1 day 5 h left")
        #expect(TrialPolicy.remainingLabel(until: t0.addingTimeInterval(3 * 3_600 + 10 * 60), now: t0) == "3 h 10 min left")
        #expect(TrialPolicy.remainingLabel(until: t0.addingTimeInterval(20), now: t0) == "1 min left")
    }

    @Test("TrialPersistence round-trips trial.json and DeviceIdentity hashes deterministically")
    func persistenceAndDeviceId() throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-trial-persist-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }

        let start = Date(timeIntervalSince1970: 1_700_000_000)
        let seen = Date(timeIntervalSince1970: 1_700_003_600)
        let record = TrialRecord(startedAt: start, lastSeenAt: seen)
        TrialPersistence.save(record, in: root)
        let loaded = try #require(TrialPersistence.load(from: root))
        #expect(loaded == record)

        let h1 = DeviceIdentity.trialDeviceId(platformUUID: "TEST-UUID-1234")
        let h2 = DeviceIdentity.trialDeviceId(platformUUID: "TEST-UUID-1234")
        #expect(h1 == h2)
        #expect(h1.count == 64)
        #expect(!h1.lowercased().contains("test-uuid"))
    }

    @Test("AppModel startTrial works offline, merges earlier server start, and enforces expiry")
    @MainActor
    func appModelTrialLifecycle() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-trial-model-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let savedAutoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer)
        UserDefaults.standard.set(false, forKey: HollowPrefs.autoStartServer)
        defer {
            if let savedAutoStart {
                UserDefaults.standard.set(savedAutoStart, forKey: HollowPrefs.autoStartServer)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.autoStartServer)
            }
        }

        var currentClock = Date(timeIntervalSince1970: 1_700_100_000)
        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        model.now = { currentClock }
        model.trialDeviceId = { "fixed-device-hash-0001" }

        #expect(!model.canUseApp)
        #expect(model.trialState == .notStarted)

        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubTrialURLProtocol.self]
        let session = URLSession(configuration: config)
        let endpoint = URL(string: "https://test.hollow.local/api/trial/start")!

        // 1. Offline start succeeds using local trial record.
        StubTrialURLProtocol.handler = nil
        let startedOffline = await model.startTrial(endpoint: endpoint, session: session)
        #expect(startedOffline)
        #expect(model.canUseApp)
        #expect(model.trialState.isActive)

        // 2. Server returns an earlier first-seen start -> merged record adopts earlier start.
        let earlierStart = currentClock.addingTimeInterval(-24 * 3600)
        let fmt = ISO8601DateFormatter()
        StubTrialURLProtocol.handler = { req in
            let body = """
            {
              "startedAt": "\(fmt.string(from: earlierStart))",
              "expiresAt": "\(fmt.string(from: earlierStart.addingTimeInterval(TrialPolicy.duration)))",
              "serverTime": "\(fmt.string(from: currentClock))",
              "trialDays": 7,
              "active": true
            }
            """
            let resp = HTTPURLResponse(url: req.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
            return (resp, Data(body.utf8))
        }
        await model.syncTrialWithServer(endpoint: endpoint, session: session)
        #expect(model.trialRecord?.startedAt == earlierStart)
        #expect(model.canUseApp)

        // 3. Advance clock past the trial window -> enforceTrial marks expired and gates workspace.
        currentClock = earlierStart.addingTimeInterval(TrialPolicy.duration + 120)
        await model.enforceTrial()
        #expect(model.trialState == .expired)
        #expect(!model.canUseApp)
        #expect(model.licenseError?.contains("ended") == true)
    }

    @Test("Paid lifetime LicenseSession status stays active within offline grace window")
    func lifetimePaidLicenseSessionIsActive() {
        let paidSession = LicenseSession(
            email: "buyer@example.com",
            keyPrefix: "HLW-LIFE",
            plan: "hollow-macos",
            status: "paid",
            customerEmailMasked: "b***@example.com",
            currentPeriodEnd: nil,
            cancelAtPeriodEnd: false,
            lastVerifiedAt: Date()
        )
        #expect(paidSession.isActiveStatus)
        #expect(paidSession.isWithinOfflineGracePeriod)
        #expect(LicenseClient.buyURL == LicenseClient.subscribeURL)
    }

    @Test("LicenseKeychain seals Access Keys with AES-256-GCM at 0600 without plaintext on disk")
    func licenseKeychainSealsWithoutPlaintext() throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-license-seal-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }

        let key = "HLW-ABCD-2345-EFGH-6789"
        #expect(LicenseKeychain.load(in: root) == nil)
        #expect(LicenseKeychain.save(key, in: root))
        #expect(LicenseKeychain.load(in: root) == key)

        let sealedURL = root.appending(path: "license-key.sealed")
        let rawBytes = try Data(contentsOf: sealedURL)
        #expect(!rawBytes.isEmpty)
        #expect(String(data: rawBytes, encoding: .utf8)?.contains("HLW-") != true)

        let attrs = try FileManager.default.attributesOfItem(atPath: sealedURL.path)
        let perms = (attrs[.posixPermissions] as? NSNumber)?.intValue ?? 0
        #expect((perms & 0o777) == 0o600)

        LicenseKeychain.delete(in: root)
        #expect(LicenseKeychain.load(in: root) == nil)
    }
}
