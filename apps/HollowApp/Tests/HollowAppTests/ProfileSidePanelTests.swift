import Foundation
import Testing
@testable import HollowApp

@Suite("Route, Device and Health panels")
struct ProfileSidePanelTests {
    private func report(_ json: String) throws -> CoherenceReport {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return try d.decode(CoherenceReport.self, from: Data(json.utf8))
    }

    private var settings: BrowserSettings {
        BrowserSettings(
            headless: false, userAgent: nil, acceptLanguages: "en-AU", timezone: "Australia/Melbourne", homepage: nil,
            autoAdjustFromProxyGeo: false, hideAutomation: false, hardwareConcurrency: nil, deviceMemory: nil,
            webglVendor: nil, webglRenderer: nil, canvasNoise: true, audioNoise: false, clientRectsNoise: true,
            mediaDevicesSpoof: false, noiseSeed: 1, screenWidth: nil, screenHeight: nil, extraArgs: [], extensions: []
        )
    }

    private func draft(proxyId: String? = nil, identityId: String? = nil, required: Bool = false) -> ProfileDraft {
        var d = ProfileDraft()
        d.proxyId = proxyId
        d.identityId = identityId
        d.proxyRequired = required
        d.settings = settings
        return d
    }

    private let proxy = ProxyView(id: "px", name: "Berlin Residential", kind: .socks5, host: "10.0.0.2", port: 1080,
                                  socksRemoteDns: true, expectedCountry: "DE", expectedIp: nil, hasCredentials: false)
    private let identity = GeoIdentity(id: "id", timezone: "Europe/Berlin", timezoneOffsetMinutes: 60, language: "de-DE",
                                       languages: ["de-DE", "de"], latitude: 52.5, longitude: 13.4, accuracyMetres: 50,
                                       claimedOs: .windows)

    private func value(_ facts: [PanelFact], _ label: String) -> String? { facts.first { $0.label == label }?.value }

    @Test("Health shows nothing until a check has run, then the real score and band")
    func healthUsesTheAuditOnly() throws {
        let none = ProfilePanelFacts.health(nil)
        #expect(none.score == nil && none.band == nil && none.findings.isEmpty)
        #expect(none.summary.contains("No setup check yet"))

        let before = ProfilePanelFacts.health(try report(RealCoherenceFixtures.before))
        #expect(before.score == 49 && before.band == .veto)
        #expect(before.findings.count == 4 && before.autoFixable == 4)
        #expect(before.summary == "4 findings, 4 fixable in one click.")

        let after = ProfilePanelFacts.health(try report(RealCoherenceFixtures.after))
        #expect(after.score == 78 && after.band == .ready)
        #expect(after.summary == "No findings.")
    }

    @Test("Route with no proxy says direct, and shows this Mac's locale only when nothing is set")
    func routeDirect() {
        let f = ProfilePanelFacts.route(draft: draft(), proxy: nil, identity: nil, isRunning: false, exitRoute: nil, lastProxyTest: nil)
        #expect(value(f, "Proxy") == "Direct (no proxy)")
        #expect(value(f, "Direct launch") == "Allowed")
        #expect(value(f, "Exit IP") == nil, "no exit IP row unless the browser is running")
        #expect(value(f, "Timezone") == "Australia/Melbourne")
        #expect(value(f, "Last proxy test") == nil)
    }

    @Test("Route with a proxy and identity shows what will apply at launch")
    func routeWithProxy() {
        let test = ProxyTestReport(ok: true, stage: "done", tcpMs: 12, totalMs: 340, tcpOk: true, tunnelOk: true, authUsed: false,
                                   egress: ProxyEgress(ip: "185.220.101.42", country: "DE", city: "Berlin", asn: nil),
                                   expectationsMatched: true, message: "ok")
        let f = ProfilePanelFacts.route(
            draft: draft(proxyId: "px", identityId: "id"), proxy: proxy, identity: identity, isRunning: true,
            exitRoute: ExitRoute.resolve(ip: "185.220.101.42", lastTest: test), lastProxyTest: test
        )
        #expect(value(f, "Proxy") == "Berlin Residential · socks5://10.0.0.2:1080")
        #expect(value(f, "Exit IP")?.contains("185.220.101.42") == true)
        #expect(value(f, "Last proxy test") == "Passed · 185.220.101.42 · Berlin · DE · 340 ms")
        #expect(value(f, "Direct launch") == "Blocked (proxy required)")
        #expect(value(f, "Timezone") == "Europe/Berlin", "an attached identity wins at launch")
        #expect(value(f, "Languages") == "de-DE,de")

        let untested = ProfilePanelFacts.route(draft: draft(proxyId: "px"), proxy: proxy, identity: nil, isRunning: true,
                                               exitRoute: nil, lastProxyTest: nil)
        #expect(value(untested, "Exit IP") == "Not observed yet")
        #expect(value(untested, "Last proxy test") == "Not tested in this session")
    }

    @Test("Device reports the saved settings and only claims a live match after a live check")
    func deviceFacts() {
        let f = ProfilePanelFacts.device(settings: settings, identity: identity, fingerprint: nil)
        #expect(value(f, "Claimed OS") == "Windows")
        #expect(value(f, "GPU (WebGL)") == "Not overridden")
        #expect(value(f, "Compute") == "Not overridden")
        #expect(value(f, "Screen") == "This Mac's")
        #expect(value(f, "Privacy noise") == "On (2 of 4)")
        #expect(value(f, "Automation") == "Visible to pages")
        #expect(value(f, "Live check") == "Not run (needs a running browser)")
    }
}
