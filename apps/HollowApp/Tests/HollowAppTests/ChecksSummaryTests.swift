import Foundation
import Testing
@testable import HollowApp

@Suite("Checks summary")
struct ChecksSummaryTests {
    @Test("Nothing run shows no badge")
    func nothingRun() {
        #expect(ChecksSummary(setup: .notRun, live: .notRun).badge == nil)
    }

    @Test("A passing live check never reads OK while the setup check hasn't run")
    func liveOnlyIsNotOK() {
        let s = ChecksSummary(setup: .notRun, live: .coherent)
        #expect(s.badge == .init(text: "NOT RUN", tone: .neutral))
        #expect(s.setupTitle == "Setup not checked yet")
        #expect(s.liveTitle == "Live check passed")
    }

    @Test("Both passing reads OK")
    func bothPass() {
        #expect(ChecksSummary(setup: .ready(score: 91), live: .coherent).badge == .init(text: "OK", tone: .good))
        #expect(ChecksSummary(setup: .ready(score: 91), live: .notRun).badge == .init(text: "OK", tone: .good))
    }

    @Test("The badge is the worse of the two and counts both")
    func worstOfBoth() {
        #expect(ChecksSummary(setup: .caution(score: 62, findings: 3), live: .coherent).badge == .init(text: "!3", tone: .warning))
        #expect(ChecksSummary(setup: .ready(score: 90), live: .findings(count: 2, fatal: true)).badge == .init(text: "!2", tone: .bad))
        #expect(ChecksSummary(setup: .blocked(score: 14, findings: 1), live: .findings(count: 1, fatal: false)).badge == .init(text: "!2", tone: .bad))
    }

    @Test("Scores read as whole numbers")
    func wholeScores() {
        #expect(ChecksSummary(setup: .caution(score: 62, findings: 1), live: .notRun).setupDetail == "Score 62 / 100 · 1 finding")
    }
}

@Suite("Launch progress")
struct LaunchProgressTests {
    @Test("Stages name the route and the time spent")
    func labels() {
        let t0 = Date(timeIntervalSince1970: 0)
        #expect(LaunchProgress(stage: .starting, startedAt: t0, via: "Berlin").label(now: t0.addingTimeInterval(3)) == "Starting browser through Berlin… · 3s")
        #expect(LaunchProgress(stage: .starting, startedAt: t0, via: nil).label(now: t0) == "Starting browser…")
        #expect(LaunchProgress(stage: .saving, startedAt: t0, via: nil).label(now: t0) == "Saving changes…")
    }

    @Test("Exit country only shows when the proxy test saw the same IP")
    func exitRoute() {
        let egress = ProxyEgress(ip: "1.2.3.4", country: "DE", city: nil, asn: nil)
        let report = ProxyTestReport(ok: true, stage: "done", tcpMs: 1, totalMs: 2, tcpOk: true, tunnelOk: true, authUsed: false, egress: egress, expectationsMatched: nil, message: "")
        #expect(ExitRoute.resolve(ip: "1.2.3.4", lastTest: report)?.label == "1.2.3.4 · DE")
        #expect(ExitRoute.resolve(ip: "5.6.7.8", lastTest: report)?.label == "5.6.7.8")
        #expect(ExitRoute.resolve(ip: nil, lastTest: report) == nil)
    }
}

@Suite("Check wording")
struct CheckWordingTests {
    @Test("Severities read as what they mean for the user")
    func severities() {
        #expect(CheckWording.severityLabel("fatal") == "Blocks launch")
        #expect(CheckWording.severityLabel("Warning") == "Worth fixing")
        #expect(CheckWording.severityLabel("info") == "Note")
    }

    @Test("Scores are whole numbers")
    func scores() {
        #expect(CheckWording.score(62.0) == "62")
        #expect(CheckWording.score(87.6) == "88")
    }

    @Test("Every finding the app can't fix gets a next step")
    func manualFixes() {
        #expect(CheckWording.manualFix(id: "socks_remote_dns_disabled", category: "network").contains("remote DNS"))
        #expect(!CheckWording.manualFix(id: "something_new", category: "geo").isEmpty)
    }
}

@Suite("Quick jump")
struct QuickJumpTests {
    private let items = [
        QuickJumpItem(id: "profile:1", title: "Uber Eats", subtitle: "Profile", icon: "", kind: .profile),
        QuickJumpItem(id: "profile:2", title: "Berlin research", subtitle: "Profile · running", icon: "", kind: .profile),
        QuickJumpItem(id: "nav:proxies", title: "Proxies", subtitle: "Screen", icon: "", kind: .screen),
    ]

    @Test("Prefix matches come first")
    func prefixFirst() {
        #expect(QuickJump.filter(items, query: "ber").map(\.id) == ["profile:2", "profile:1"])
    }

    @Test("Subtitles match too, and an empty query lists everything")
    func subtitles() {
        #expect(QuickJump.filter(items, query: "running").map(\.id) == ["profile:2"])
        #expect(QuickJump.filter(items, query: "  ").count == 3)
    }
}

@Suite("Fleet table")
struct FleetRowTests {
    private func row(_ id: String, live: Bool, proxy: String) -> FleetRow {
        FleetRow(id: id, name: id, status: live ? "Running" : "Stopped", statusRank: live ? 0 : 1, proxy: proxy, exit: "—", score: -1, scoreText: "Not run", updated: "")
    }

    @Test("Filters pick the right rows")
    func filters() {
        let rows = [row("a", live: true, proxy: "Berlin"), row("b", live: false, proxy: "Direct"), row("c", live: false, proxy: "Paris")]
        #expect(FleetRow.apply(.running, to: rows, needsFixes: []).map(\.id) == ["a"])
        #expect(FleetRow.apply(.stopped, to: rows, needsFixes: []).map(\.id) == ["b", "c"])
        #expect(FleetRow.apply(.noProxy, to: rows, needsFixes: []).map(\.id) == ["b"])
        #expect(FleetRow.apply(.needsFixes, to: rows, needsFixes: ["c"]).map(\.id) == ["c"])
        #expect(FleetRow.apply(.all, to: rows, needsFixes: []).count == 3)
    }
}

@Suite("First-run setup")
struct FirstRunSetupTests {
    @Test("Steps tick off from real state; optional steps don't count")
    func progress() {
        let fresh = FirstRunSetup(hasProfile: false, hasProxy: false, launchedOrChecked: false)
        #expect(fresh.requiredDone == 0 && fresh.requiredCount == 2)
        let half = FirstRunSetup(hasProfile: true, hasProxy: false, launchedOrChecked: false)
        #expect(half.requiredDone == 1)
        #expect(half.steps[1].optional && !half.steps[1].done)
        #expect(FirstRunSetup(hasProfile: true, hasProxy: true, launchedOrChecked: true).requiredDone == 2)
    }
}

@Suite("Create profile defaults")
struct CreateProfileDefaultsTests {
    @Test("Suggested name is visible and never collides")
    func suggested() {
        #expect(CreateProfileSheet.suggestedName(existing: []) == "Profile 1")
        #expect(CreateProfileSheet.suggestedName(existing: ["Work", "Shop"]) == "Profile 3")
        #expect(CreateProfileSheet.suggestedName(existing: ["profile 2", "x"]) == "Profile 3")
    }
}

@Suite("Window state")
struct WindowStateTests {
    @Test("Every screen round-trips through its scene-storage key")
    func navRoundTrip() {
        let items: [NavItem] = [.overview, .server, .profile("abc-123"), .allProfiles, .proxies, .identities,
                                .archives, .agents, .appearance, .preferences, .log, .help]
        for item in items { #expect(NavItem(storageKey: item.storageKey) == item) }
        #expect(NavItem(storageKey: "nonsense") == nil)
        #expect(NavItem(storageKey: "profile:") == nil)
    }

    @Test("Sidebar width is clamped to a usable range")
    func sidebarClamp() {
        #expect(SidebarLayout.clamp(50) == 200)
        #expect(SidebarLayout.clamp(999) == 380)
        #expect(SidebarLayout.clamp(260) == 260)
    }
}

@Suite("Drop import")
struct DropImportTests {
    @Test("Proxy lists parse the common forms and skip junk")
    func proxyList() {
        let text = """
        # my proxies
        1.2.3.4:8080
        proxy.example.com:3128:alice:s3cret
        socks5h://bob:pw@10.0.0.2:1080

        http://example.net:80
        not a proxy
        host:99999
        """
        let r = ProxyListParser.parse(text)
        #expect(r.proxies.count == 4)
        #expect(r.skipped == 2)
        #expect(r.proxies[0] == .init(kind: .http, host: "1.2.3.4", port: 8080, username: nil, password: nil))
        #expect(r.proxies[1].username == "alice" && r.proxies[1].password == "s3cret")
        #expect(r.proxies[2].kind == .socks5 && r.proxies[2].username == "bob" && r.proxies[2].port == 1080)
        #expect(r.proxies[3].name == "example.net:80")
    }

    @Test("Only archive files are imported from a window drop")
    func archives() {
        #expect(DropImport.isArchive(URL(fileURLWithPath: "/tmp/a.hollow")))
        #expect(DropImport.isArchive(URL(fileURLWithPath: "/tmp/a.ZIP")))
        #expect(!DropImport.isArchive(URL(fileURLWithPath: "/tmp/cookies.json")))
        #expect(!DropImport.isArchive(URL(string: "https://example.com/a.zip")!))
    }
}
