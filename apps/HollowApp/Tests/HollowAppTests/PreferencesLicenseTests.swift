import Foundation
import Testing
@testable import HollowApp

private final class StubLicenseURLProtocol: URLProtocol, @unchecked Sendable {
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

@Suite("Preferences Access Key uses LicenseManager", .serialized)
struct PreferencesLicenseTests {
    @Test("the preferences field rejects hlw_lic_ keys and accepts HLW- keys")
    func formatGateMatchesLicenseClient() {
        let valid = "HLW-ABCD-2345-EFGH-6789"
        #expect(
            PreferencesLicense.rejectionMessage(
                email: "buyer@example.com",
                accessKey: "hlw_lic_abcdefghijklmnopqrst"
            ) == LicenseError.invalidKeyFormat.errorDescription
        )
        #expect(
            PreferencesLicense.rejectionMessage(email: "not-an-email", accessKey: valid)
                == LicenseError.invalidEmail.errorDescription
        )
        #expect(PreferencesLicense.rejectionMessage(email: "buyer@example.com", accessKey: valid) == nil)
        #expect(LicenseClient.isValidAccessKeyFormat(valid))
        #expect(!LicenseClient.isValidAccessKeyFormat("hlw_lic_abcdefghijklmnopqrst"))
        if ProcessInfo.processInfo.environment["HOLLOW_LICENSE_API_URL"] == nil {
            #expect(
                LicenseClient.defaultVerifyURL.absoluteString
                    == "https://hollowbrowser.com/api/license/verify"
            )
        }
    }

    @Test("sign-in posts billing email and HLW Access Key to hollowbrowser.com")
    @MainActor
    func signInUsesLicenseClientContract() async throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-prefs-license-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            StubLicenseURLProtocol.handler = nil
            try? FileManager.default.removeItem(at: root)
        }

        let savedAutoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer)
        UserDefaults.standard.set(false, forKey: HollowPrefs.autoStartServer)
        defer {
            if let savedAutoStart {
                UserDefaults.standard.set(savedAutoStart, forKey: HollowPrefs.autoStartServer)
            } else {
                UserDefaults.standard.removeObject(forKey: HollowPrefs.autoStartServer)
            }
        }

        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        let endpoint = URL(string: "https://hollowbrowser.com/api/license/verify")!
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubLicenseURLProtocol.self]
        let session = URLSession(configuration: config)

        StubLicenseURLProtocol.handler = { _ in
            Issue.record("the licence server must not be called for an hlw_lic_ key")
            throw URLError(.badServerResponse)
        }
        let rejected = await model.signInWithLicense(
            email: "buyer@example.com",
            accessKey: "hlw_lic_abcdefghijklmnopqrstuvwxyz",
            verifyEndpoint: endpoint,
            session: session
        )
        #expect(!rejected)
        #expect(model.licenseError == LicenseError.invalidKeyFormat.errorDescription)
        #expect(!model.isLicensed)

        final class Capture: @unchecked Sendable {
            var request: URLRequest?
            var bodyData: Data = Data()
        }
        let capture = Capture()
        StubLicenseURLProtocol.handler = { req in
            capture.request = req
            if let body = req.httpBody {
                capture.bodyData = body
            } else if let stream = req.httpBodyStream {
                stream.open()
                defer { stream.close() }
                var buf = [UInt8](repeating: 0, count: 4096)
                var out = Data()
                while stream.hasBytesAvailable {
                    let n = stream.read(&buf, maxLength: buf.count)
                    if n <= 0 { break }
                    out.append(buf, count: n)
                }
                capture.bodyData = out
            }
            let body = """
            {"valid":true,"status":"active","plan":"hollow-macos","keyPrefix":"HLW-ABCD","customerEmailMasked":"b***@example.com","currentPeriodEnd":null,"cancelAtPeriodEnd":false,"verifiedAt":"2026-12-05T00:00:00Z"}
            """
            let response = HTTPURLResponse(
                url: req.url!,
                statusCode: 200,
                httpVersion: nil,
                headerFields: ["Content-Type": "application/json"]
            )!
            return (response, Data(body.utf8))
        }

        let ok = await model.signInWithLicense(
            email: " Buyer@Example.com ",
            accessKey: " hlw-abcd-2345-efgh-6789 ",
            verifyEndpoint: endpoint,
            session: session
        )
        #expect(ok)
        #expect(model.isLicensed)
        #expect(model.licenseSession?.email == "buyer@example.com")
        #expect(model.licenseSession?.keyPrefix == "HLW-ABCD")
        #expect(model.licenseSession?.plan == "hollow-macos")

        let request = try #require(capture.request)
        #expect(request.url == endpoint)
        #expect(request.httpMethod == "POST")
        let raw = String(data: capture.bodyData, encoding: .utf8) ?? ""
        #expect(raw.contains("\"email\":\"buyer@example.com\""))
        #expect(raw.contains("\"accessKey\":\"HLW-ABCD-2345-EFGH-6789\""))
        #expect(!raw.contains("licenseKey"))
        #expect(!raw.contains("hlw_lic_"))
        #expect(!raw.contains("hollow.dev"))
    }

    @Test("HollowApp sources do not call hollow.dev")
    func sourcesDoNotUseHollowDev() throws {
        let sources = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appending(path: "Sources")
        let files = try FileManager.default.subpathsOfDirectory(atPath: sources.path)
            .filter { $0.hasSuffix(".swift") }
        #expect(!files.isEmpty)
        for relative in files {
            let text = try String(contentsOf: sources.appending(path: relative), encoding: .utf8)
            #expect(!text.contains("hollow.dev"), "\(relative) still points at hollow.dev")
        }
    }
}
