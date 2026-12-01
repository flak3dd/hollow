//
//  ChecksSummary.swift
//  Hollow
//
//  Two different checks live under the Checks tab: the setup check (the
//  coherence audit of saved settings, which runs without a browser) and the
//  live check (a probe of the running browser's fingerprint). Showing them as
//  one status produced contradictions such as "Not checked yet" beside
//  "Live fingerprint coherent" and an OK tab badge. This type keeps them apart
//  and derives the one badge from both, in a form tests can pin down.
//

import Foundation

struct ChecksSummary: Equatable {
    enum Setup: Equatable {
        case notRun
        case ready(score: Int)
        case caution(score: Int, findings: Int)
        case blocked(score: Int, findings: Int)
    }

    enum Live: Equatable {
        case notRun
        case coherent
        case findings(count: Int, fatal: Bool)
    }

    enum BadgeTone: Equatable { case good, warning, bad, neutral }

    struct Badge: Equatable {
        let text: String
        let tone: BadgeTone
    }

    let setup: Setup
    let live: Live

    init(setup: Setup, live: Live) {
        self.setup = setup
        self.live = live
    }

    init(coherence: CoherenceReport?, fingerprint: FingerprintReport?) {
        if let coherence {
            let score = Int(coherence.score.rounded())
            let n = coherence.auditFindings.count
            switch coherence.band {
            case .ready: setup = n == 0 ? .ready(score: score) : .caution(score: score, findings: n)
            case .caution: setup = .caution(score: score, findings: n)
            case .veto: setup = .blocked(score: score, findings: n)
            }
        } else {
            setup = .notRun
        }
        if let fingerprint, fingerprint.verified {
            live = fingerprint.findings.isEmpty
                ? .coherent
                : .findings(count: fingerprint.findings.count, fatal: fingerprint.fatalCount > 0)
        } else {
            live = .notRun
        }
    }

    var setupTitle: String {
        switch setup {
        case .notRun: "Setup not checked yet"
        case .ready: "Setup ready"
        case .caution: "Setup worth fixing"
        case .blocked: "Setup blocks launch"
        }
    }

    var setupDetail: String {
        switch setup {
        case .notRun: "Looks for problems in the saved settings, such as a time zone that doesn't match the proxy. No browser needed."
        case let .ready(score): "Score \(score) / 100 · nothing to fix"
        case let .caution(score, n): "Score \(score) / 100 · \(n) finding\(n == 1 ? "" : "s")"
        case let .blocked(score, n): "Score \(score) / 100 · \(n) finding\(n == 1 ? "" : "s")"
        }
    }

    var liveTitle: String {
        switch live {
        case .notRun: "Live check not run"
        case .coherent: "Live check passed"
        case let .findings(n, _): "Live check: \(n) finding\(n == 1 ? "" : "s")"
        }
    }

    var liveDetail: String {
        switch live {
        case .notRun: "Inspects the running browser. Launch the profile, then run it."
        case .coherent: "The running browser looks like an ordinary one."
        case .findings: "The running browser shows signals that set it apart."
        }
    }

    /// The tab badge: the worse of the two checks. The setup check is the one
    /// every profile can run, so until it has run the badge never says OK.
    var badge: Badge? {
        var problems = 0
        var bad = false
        switch setup {
        case let .caution(_, n): problems += max(n, 1)
        case let .blocked(_, n): problems += max(n, 1); bad = true
        default: break
        }
        if case let .findings(n, fatal) = live {
            problems += n
            bad = bad || fatal
        }
        if problems > 0 { return Badge(text: "!\(problems)", tone: bad ? .bad : .warning) }
        if setup == .notRun {
            return live == .notRun ? nil : Badge(text: "NOT RUN", tone: .neutral)
        }
        return Badge(text: "OK", tone: .good)
    }

    var accessibilityLabel: String {
        "Checks, \(setupTitle), \(liveTitle)"
    }
}
