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
