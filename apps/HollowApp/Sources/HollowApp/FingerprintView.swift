//
//  FingerprintView.swift
//  Hollow
//
//  What a running profile's browser gives away about itself.
//
//  This reports, and it never says "looks fine" unless a browser was actually
//  inspected. The three states — checked and clean, checked and dirty, not
//  checked — are rendered as three different things, because a green badge on a
//  profile that was never probed is the most confidently wrong thing this app
//  could put on screen.
//

import AppKit
import SwiftUI

/// One entry in the consistency-check catalog shown to the user.
struct FingerprintCheckInfo: Identifiable, Hashable, Sendable {
    var id: String { check }
    let check: String
    let title: String
    let detail: String
}

/// Stable catalog aligned with `docs/validator-checks.md` / hollow_validator.
enum FingerprintCheckCatalog {
    static let all: [FingerprintCheckInfo] = [
        .init(
            check: "automation.globals",
            title: "Automation globals",
            detail: "Looks for window globals left by automation frameworks (cdc_, Playwright, Selenium, …)."
        ),
        .init(
            check: "automation.webdriver",
            title: "navigator.webdriver",
            detail: "Checks navigator.webdriver — true is fatal; undefined (vs false) is a warning."
        ),
        .init(
            check: "automation.webdriver_attribute",
            title: "document webdriver attribute",
            detail: "Checks whether the document element carries a webdriver attribute."
        ),
        .init(
            check: "automation.iframe_cdc",
            title: "Fresh iframe CDC hooks",
            detail: "Opens a same-origin iframe and checks for cdc_-prefixed instrumentation properties."
        ),
        .init(
            check: "os.headless_user_agent",
            title: "Headless in user agent",
            detail: "User agent must not contain “Headless” unless headless mode is expected."
        ),
        .init(
            check: "os.headless_ua_brands",
            title: "Headless in UA brands",
            detail: "userAgentData brands must not include Headless."
        ),
        .init(
            check: "os.platform_ua_mismatch",
            title: "Platform vs user agent",
            detail: "navigator.platform and the user agent must name the same operating system."
        ),
        .init(
            check: "os.client_hints_ua_mismatch",
            title: "Client hints vs user agent",
            detail: "navigator.userAgentData.platform and the user agent must agree on OS."
        ),
        .init(
            check: "os.unexpected_platform",
            title: "Host OS expectation",
            detail: "Browser OS token should match the host OS Hollow expects for this launch."
        ),
        .init(
            check: "gpu.software_renderer",
            title: "GPU / software renderer",
            detail: "WebGL renderer must not look like a software GPU unless that is expected."
        ),
        .init(
            check: "gpu.os_renderer_mismatch",
            title: "GPU vs user agent OS",
            detail: "WebGL unmasked renderer must agree with the operating system claimed by the user agent."
        ),
        .init(
            check: "gpu.no_debug_renderer_info",
            title: "WebGL debug renderer info",
            detail: "WEBGL_debug_renderer_info should be available."
        ),
        .init(
            check: "gpu.no_renderer",
            title: "WebGL renderer string",
            detail: "A WebGL renderer string should be obtainable."
        ),
        .init(
            check: "os.no_plugins",
            title: "Plugins defined",
            detail: "navigator.plugins should be defined."
        ),
        .init(
            check: "os.empty_plugins",
            title: "Plugins non-empty",
            detail: "navigator.plugins should not be an empty list on a normal desktop Chrome."
        ),
        .init(
            check: "os.no_chrome_object",
            title: "window.chrome",
            detail: "window.chrome should exist in Chrome."
        ),
        .init(
            check: "os.permission_inconsistency",
            title: "Notification permissions",
            detail: "Notification.permission and permissions.query should agree."
        ),
        .init(
            check: "os.hardware_concurrency_zero",
            title: "CPU concurrency",
            detail: "navigator.hardwareConcurrency must not be 0."
        ),
        .init(
            check: "os.hardware_concurrency_absurd",
            title: "CPU concurrency range",
            detail: "navigator.hardwareConcurrency should not be implausibly high."
        ),
        .init(
            check: "os.device_memory",
            title: "Device memory",
            detail: "navigator.deviceMemory should be a positive value when exposed."
        ),
        .init(
            check: "os.touch_points_mismatch",
            title: "Mobile touch points",
            detail: "Mobile user agents should report positive navigator.maxTouchPoints."
        ),
        .init(
            check: "os.no_screen",
            title: "Screen readable",
            detail: "Screen dimensions should be readable."
        ),
        .init(
            check: "os.zero_screen",
            title: "Screen non-zero",
            detail: "Reported screen width/height must not be zero."
        ),
        .init(
            check: "os.avail_wider_than_screen",
            title: "Available screen width",
            detail: "screen.availWidth should not exceed screen.width."
        ),
        .init(
            check: "os.no_languages",
            title: "Languages defined",
            detail: "navigator.languages should be defined."
        ),
        .init(
            check: "os.empty_languages",
            title: "Languages non-empty",
            detail: "navigator.languages should not be empty."
        ),
        .init(
            check: "os.app_version_mismatch",
            title: "appVersion vs user agent",
            detail: "navigator.appVersion should be derived from the user agent the way Chrome does."
        ),
    ]
}

struct FingerprintView: View {
    let profileId: String
    let isRunning: Bool
    let isChecking: Bool
    let report: FingerprintReport?
    let onCheck: () -> Void
    var onOpenBrowserSettings: (() -> Void)? = nil
    var coherence: CoherenceReport? = nil
    var isCheckingCoherence: Bool = false
    var isCheckingExternalCoherence: Bool = false
    var isFixingCoherence: Bool = false
    var lastCoherenceFix: CoherenceFixResult? = nil
    var isPurgingWaf: Bool = false
    var onAuditCoherence: (() -> Void)? = nil
    var onAuditExternalCoherence: (() -> Void)? = nil
    var onFixCoherence: (() -> Void)? = nil
    /// Repairs one finding. Shown as a Fix button on each auto-fixable finding.
    var onFixFinding: ((CoherenceAuditFinding) -> Void)? = nil
    /// The finding being fixed right now, if a single fix is running.
    var fixingFindingId: String? = nil
    /// Why fixes are unavailable (unsaved edits, server stopped); nil when they can run.
    var fixDisabledReason: String? = nil
    var onPurgeWafTokens: (() -> Void)? = nil

    @State private var showAllChecks = false
    @State private var showAllGates = false
    @State private var copiedShortReport = false

    // Hide cached results while stopped or during a new probe. A completed
    // report is the most recent response, not a guarantee about future behavior.
    private var displayReport: FingerprintReport? {
        isRunning && !isChecking ? report : nil
    }

    private var stateLabel: String {
        if isChecking { return "Checking" }
        if !isRunning { return "Browser stopped" }
        guard let report = displayReport else { return "Not checked" }
        if !report.verified { return "Incomplete" }
        return report.findings.isEmpty ? "No findings reported" : "Findings reported"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if onAuditCoherence != nil || coherence != nil {
                coherenceSection
            }

            SectionLabel(text: "Fingerprint inspector", trailing: stateLabel)

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    header
                    blurb
                }
            }

            if let snapshot = displayReport?.snapshot {
                snapshotCard(snapshot)
            }

            if let report = displayReport, !report.findings.isEmpty {
                Card {
                    findingsDetail(report)
                }
            }

            Card {
                checklist
            }
        }
        .onChange(of: profileId) { _, _ in
            showAllChecks = false
        }
    }

    private var coherenceSection: some View {
        let bandColor: Color = switch coherence?.band {
        case .ready: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        case nil: Palette.textDim
        }

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Coherence & hygiene audit",
                trailing: coherence.map { String(format: "%.1f / 100 · %@", $0.score, $0.band.label) } ?? "Pre-launch ready"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .center, spacing: 12) {
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 8) {
                                Text(coherence.map { String(format: "%.1f", $0.score) } ?? "—")
                                    .font(.system(.largeTitle, design: .rounded, weight: .bold))
                                    .foregroundStyle(bandColor)
                                if let band = coherence?.band {
                                    Text(band.label.uppercased())
                                        .font(.system(.footnote, design: .monospaced, weight: .bold))
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 3)
                                        .background(bandColor.opacity(0.16), in: Capsule())
                                        .foregroundStyle(bandColor)
                                }
                            }
                            Text(
                                coherence?.disclaimer
                                    ?? "Checks workspace IP collisions (G6), offline cookie/WAF forensics (G5), geo/locale alignment (G3), and hardware parity (G4)—works even while stopped."
                            )
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        }
                        Spacer(minLength: 8)
                        HStack(spacing: 8) {
                            if let c = coherence, c.autoFixableCount > 0, let onFixCoherence {
                                Button {
                                    onFixCoherence()
                                } label: {
                                    Label(
                                        isFixingCoherence && fixingFindingId == nil
                                            ? "Fixing…"
                                            : "Fix \(c.autoFixableCount)",
                                        systemImage: "wand.and.stars"
                                    )
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                                .disabled(isFixingCoherence || isCheckingCoherence || fixDisabledReason != nil)
                                .help(fixDisabledReason ?? "Fix all \(c.autoFixableCount) automatically")
                                .accessibilityLabel("Fix all \(c.autoFixableCount) fixable findings")
                            }
                            if let onAuditCoherence {
                                Button {
                                    onAuditCoherence()
                                } label: {
                                    Label(isCheckingCoherence ? "Auditing…" : "Run coherence audit", systemImage: "shield.lefthalf.filled")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: false))
                                .disabled(isCheckingCoherence || isFixingCoherence)
                            }
                        }
                    }

                    if let fix = lastCoherenceFix, !fix.appliedFixes.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 8) {
                                Image(systemName: "checkmark.seal.fill")
                                    .foregroundStyle(Palette.live)
                                Text(
                                    String(
                                        format: "Quick Fix applied %d update(s) · %.1f → %.1f / 100",
                                        fix.appliedFixes.count,
                                        fix.beforeScore,
                                        fix.afterScore
                                    )
                                )
                                .font(.system(.callout, weight: .semibold))
                                .foregroundStyle(Palette.live)
                                Spacer()
                            }
                            ForEach(fix.appliedFixes, id: \.self) { item in
                                Text("• \(item)")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }
                        .padding(10)
                        .background(Palette.live.opacity(0.09), in: RoundedRectangle(cornerRadius: 8))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8)
                                .strokeBorder(Palette.live.opacity(0.28), lineWidth: 1)
                        )
                    }

                    if let c = coherence {
                        if !c.shortReport.isEmpty || !c.auditFindings.isEmpty {
                            shortAuditReportBox(c)
                        }

                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], alignment: .leading, spacing: 8) {
                            pillarTile("L1 · IP & Network", score: c.pillars.ipNetwork)
                            pillarTile("L2 · Transport", score: c.pillars.transportWire)
                            pillarTile("L3 · Browser & GPU", score: c.pillars.browserHardware)
                            pillarTile("L4 · Storage", score: c.pillars.storageMaturity)
                        }

                        if !c.externalScores.isEmpty {
                            externalScoresSection(c.externalScores)
                        }

                        let visibleGates = showAllGates
                            ? c.gates
                            : c.gates.filter { $0.status != .pass }
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(showAllGates ? "All coherence gates (\(c.gates.count))" : "Flagged gates (\(visibleGates.count) of \(c.gates.count))")
                                    .font(.system(.subheadline, design: .monospaced, weight: .semibold))
                                    .foregroundStyle(Palette.textDim)
                                Spacer()
                                Button(showAllGates ? "Hide passing gates" : "Show all \(c.gates.count) gates") {
                                    showAllGates.toggle()
                                }
                                .buttonStyle(.plain)
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.accent)
                            }
                            ForEach(visibleGates) { gate in
                                let gc: Color = switch gate.status {
                                case .pass: Palette.live
                                case .caution: Palette.starting
                                case .veto: Palette.failed
                                }
                                HStack(alignment: .top, spacing: 8) {
                                    Text(gate.id)
                                        .font(.system(.footnote, design: .monospaced, weight: .bold))
                                        .frame(width: 26, alignment: .leading)
                                        .foregroundStyle(gc)
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(gate.name)
                                                .font(.system(.callout, weight: .semibold))
                                                .foregroundStyle(Palette.text)
                                            Text(String(format: "%.2f×", gate.multiplier))
                                                .font(.system(.footnote, design: .monospaced, weight: .semibold))
                                                .foregroundStyle(gc)
                                        }
                                        Text(gate.summary)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                        if let remedy = gate.remedy {
                                            Text("Fix: \(remedy)")
                                                .font(Typo.small)
                                                .foregroundStyle(gc)
                                        }
                                    }
                                    Spacer(minLength: 4)
                                }
                                .padding(.vertical, 4)
                            }
                        }

                        if let stage = c.storage.lifecycleStage {
                            let stageTint: Color = switch stage {
                            case .mature: Palette.live
                            case .warming, .dayZeroCold: Palette.starting
                            case .syntheticBurst, .storageDecoupled, .routeRotatedStaleWaf: Palette.failed
                            }
                            HStack(spacing: 6) {
                                Text("Storage Lifecycle:")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                Text(stage.label)
                                    .font(.system(.caption2, design: .monospaced, weight: .semibold))
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(stageTint.opacity(0.16), in: Capsule())
                                    .foregroundStyle(stageTint)
                                Spacer()
                            }
                            .padding(.top, 2)
                        }

                        if !c.storage.wafTokens.isEmpty, let onPurgeWafTokens {
                            HStack {
                                Text("\(c.storage.wafTokens.count) WAF clearance token(s) detected on profile")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.starting)
                                Spacer()
                                Button {
                                    onPurgeWafTokens()
                                } label: {
                                    Label(
                                        isPurgingWaf ? "Purging…" : "Purge Stale WAF Tokens",
                                        systemImage: "sparkles"
                                    )
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: false))
                                .disabled(isPurgingWaf)
                            }
                            .padding(.top, 4)
                        }
                    }
                }
            }
        }
    }

    private func shortAuditReportBox(_ c: CoherenceReport) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 8) {
                Label("Short Audit Report", systemImage: "doc.text.magnifyingglass")
                    .font(.system(.subheadline, design: .monospaced, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Spacer()
                Button {
                    let extLines = c.externalScores.map { ext -> String in
                        if let score = ext.score {
                            return "[EXTERNAL \(ext.source)] \(String(format: "%.1f", score))/100 (\(ext.verdict ?? ext.status.label)) — \(ext.summary)"
                        }
                        return "[EXTERNAL \(ext.source)] \(ext.status.label) — \(ext.summary)"
                    }
                    let lines = [c.shortReport] + extLines + c.auditFindings.map { f in
                        "[\(f.severity.uppercased())] \(f.title): \(f.detail)"
                    }
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(lines.joined(separator: "\n"), forType: .string)
                    copiedShortReport = true
                    Task {
                        try? await Task.sleep(for: .seconds(1.5))
                        copiedShortReport = false
                    }
                } label: {
                    Label(copiedShortReport ? "Copied" : "Copy report", systemImage: copiedShortReport ? "checkmark" : "doc.on.doc")
                        .font(Typo.small)
                }
                .buttonStyle(.plain)
                .foregroundStyle(Palette.accent)
            }

            if !c.shortReport.isEmpty {
                Text(c.shortReport)
                    .font(Typo.small)
                    .foregroundStyle(Palette.text)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if !c.auditFindings.isEmpty {
                VStack(alignment: .leading, spacing: 5) {
                    ForEach(c.auditFindings) { finding in
                        let sc: Color = switch finding.severity {
                        case "fatal": Palette.failed
                        case "warning": Palette.starting
                        default: Palette.accent
                        }
                        HStack(alignment: .top, spacing: 8) {
                            Text(finding.severity.uppercased())
                                .font(.system(.caption2, design: .monospaced, weight: .bold))
                                .padding(.horizontal, 5)
                                .padding(.vertical, 2)
                                .background(sc.opacity(0.16), in: RoundedRectangle(cornerRadius: 4))
                                .foregroundStyle(sc)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(finding.title)
                                        .font(.system(.callout, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    if finding.autoFixable {
                                        Text("AUTO-FIX")
                                            .font(.system(.caption2, design: .monospaced, weight: .bold))
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 1)
                                            .background(Palette.live.opacity(0.16), in: Capsule())
                                            .foregroundStyle(Palette.live)
                                    }
                                }
                                Text(finding.detail)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer(minLength: 4)
                            if finding.autoFixable, let onFixFinding {
                                FindingFixButton(
                                    finding: finding,
                                    isFixingThis: fixingFindingId == finding.id,
                                    busy: isFixingCoherence || isCheckingCoherence,
                                    disabledReason: fixDisabledReason,
                                    action: { onFixFinding(finding) }
                                )
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }
            }
        }
        .padding(10)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.textDim.opacity(0.18), lineWidth: 1)
        )
    }

    private func externalScoresSection(_ sources: [ExternalScoreResult]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 8) {
                Label("External test score sources", systemImage: "globe.badge.chevron.backward")
                    .font(.system(.subheadline, design: .monospaced, weight: .semibold))
                    .foregroundStyle(Palette.textDim)
                Spacer()
                if let onAuditExternalCoherence {
                    Button {
                        onAuditExternalCoherence()
                    } label: {
                        Label(
                            isCheckingExternalCoherence ? "Testing AmIUnique.org…" : "Test on AmIUnique.org",
                            systemImage: isCheckingExternalCoherence ? "hourglass" : "arrow.triangle.2.circlepath"
                        )
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: false, compact: true))
                    .disabled(!isRunning || isCheckingExternalCoherence || isCheckingCoherence || isFixingCoherence)
                    .help(
                        isRunning
                            ? "Run https://amiunique.org/fingerprint inside a background tab of this running profile (~25–35s)"
                            : "Launch this profile first so AmIUnique.org tests its browser and proxy"
                    )
                }
            }

            ForEach(sources) { ext in
                let tint: Color = {
                    switch ext.status {
                    case .ok:
                        guard let score = ext.score else { return Palette.accent }
                        if score >= 75 { return Palette.live }
                        if score >= 50 { return Palette.starting }
                        return Palette.failed
                    case .notRun, .requiresRunningBrowser:
                        return Palette.textDim
                    case .timeout, .error:
                        return Palette.failed
                    }
                }()

                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .center, spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 6) {
                                Text(ext.label)
                                    .font(.system(.callout, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text(ext.source)
                                    .font(.system(.caption2, design: .monospaced))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            if let hash = ext.fingerprintHash, !hash.isEmpty {
                                Text("Hash \(String(hash.prefix(12)))…\(ext.durationMs.map { String(format: " · %.1fs", Double($0) / 1000.0) } ?? "")")
                                    .font(.system(.caption2, design: .monospaced))
                                    .foregroundStyle(Palette.textFaint)
                            }
                        }
                        Spacer(minLength: 8)
                        if let score = ext.score, ext.status == .ok {
                            HStack(spacing: 6) {
                                Text(String(format: "%.1f / 100", score))
                                    .font(.system(.subheadline, design: .monospaced, weight: .bold))
                                    .foregroundStyle(tint)
                                if let verdict = ext.verdict {
                                    Text(verdict.uppercased())
                                        .font(.system(.caption2, design: .monospaced, weight: .bold))
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(tint.opacity(0.16), in: Capsule())
                                        .foregroundStyle(tint)
                                }
                            }
                        } else {
                            Text(ext.status.label.uppercased())
                                .font(.system(.caption2, design: .monospaced, weight: .bold))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(tint.opacity(0.14), in: Capsule())
                                .foregroundStyle(tint)
                        }
                    }

                    Text(ext.summary)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)

                    if !ext.highlights.isEmpty {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 135), spacing: 6)], alignment: .leading, spacing: 6) {
                            ForEach(ext.highlights) { attr in
                                let isRare = attr.category == "rare"
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 4) {
                                        Text(attr.name)
                                            .font(.system(.caption2, design: .monospaced, weight: .semibold))
                                            .foregroundStyle(isRare ? Palette.starting : Palette.textDim)
                                        Spacer(minLength: 2)
                                        Text(String(format: "%.1f%%", attr.similarityPct))
                                            .font(.system(.caption2, design: .monospaced, weight: .bold))
                                            .foregroundStyle(isRare ? Palette.starting : Palette.text)
                                    }
                                    Text(attr.value)
                                        .font(.system(.caption2, design: .monospaced))
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                }
                                .padding(.horizontal, 7)
                                .padding(.vertical, 5)
                                .background(Palette.void.opacity(0.55), in: RoundedRectangle(cornerRadius: 5))
                            }
                        }
                    }

                    if !ext.botFlags.isEmpty {
                        Text("Automation flags: \(ext.botFlags.joined(separator: ", "))")
                            .font(.system(.caption, design: .monospaced, weight: .semibold))
                            .foregroundStyle(Palette.failed)
                    }
                }
                .padding(10)
                .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(tint.opacity(0.28), lineWidth: 1)
                )
            }
        }
    }

    private func pillarTile(_ title: String, score: Double) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.system(.footnote, design: .monospaced, weight: .semibold))
                .foregroundStyle(Palette.textDim)
            Text(String(format: "%.0f / 100", score))
                .font(.system(.body, design: .monospaced, weight: .bold))
                .foregroundStyle(Palette.text)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.void.opacity(0.65), in: RoundedRectangle(cornerRadius: 6))
    }

    private func snapshotCard(_ snapshot: FingerprintSnapshot) -> some View {
        let columns = [GridItem(.adaptive(minimum: 220), spacing: 10)]
        let cpuRam: String = {
            let cores = snapshot.hardwareConcurrency.map { "\($0) cores" } ?? "CPU not reported"
            let ram = snapshot.deviceMemory.map { "\($0.formatted()) GB RAM" } ?? "Memory not reported"
            return "\(cores) · \(ram)"
        }()
        let screenStr: String = {
            if let w = snapshot.screenWidth, let h = snapshot.screenHeight {
                return "\(w) × \(h)"
            }
            return "Not reported"
        }()
        let languages: String = {
            guard let values = snapshot.languages else { return "Languages: not reported" }
            return values.isEmpty ? "Languages: none reported" : "Languages: " + values.joined(separator: ", ")
        }()

        return Card {
            VStack(alignment: .leading, spacing: 10) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 10) {
                        snapshotHeading
                        Spacer(minLength: 8)
                        browserSettingsButton
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        snapshotHeading
                        browserSettingsButton
                    }
                }
                LazyVGrid(columns: columns, alignment: .leading, spacing: 10) {
                    snapshotTile("Platform", value: snapshot.platform ?? "Not reported", detail: snapshot.userAgent.map { "User agent: \($0)" } ?? "User agent: not reported")
                    snapshotTile("CPU & memory", value: cpuRam, detail: snapshot.effectivePluginsCount.map { "Plugins: \($0)" } ?? "Plugins: not reported")
                    snapshotTile("WebGL", value: snapshot.webglVendor ?? "Vendor not reported", detail: snapshot.webglRenderer.map { "Renderer: \($0)" } ?? "Renderer: not reported")
                    snapshotTile("Screen", value: screenStr, detail: languages)
                }
            }
        }
    }

    private var snapshotHeading: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Browser snapshot")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text("Captured in the most recent report. Missing values were not reported.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func snapshotTile(_ label: String, value: String, detail: String?) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(label)
                .font(Typo.small.weight(.medium))
                .foregroundStyle(Palette.textDim)
            Text(value)
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(3)
                    .textSelection(.enabled)
                    .help(detail)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .padding(10)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var header: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 12) {
                headerTitle
                Spacer(minLength: 8)
                checkButton
            }
            VStack(alignment: .leading, spacing: 10) {
                headerTitle
                checkButton
            }
        }
    }

    private var headerTitle: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("Consistency check")
                .font(Typo.title)
                .foregroundStyle(Palette.text)
            Text("Read-only diagnostic of the running browser")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    private var checkButton: some View {
        Button(action: onCheck) {
            Label(isChecking ? "Checking…" : (displayReport == nil ? "Run check" : "Run check again"), systemImage: "checkmark.shield")
        }
        .buttonStyle(SlabButtonStyle(tint: isRunning ? Palette.accent : Palette.textDim, filled: isRunning))
        .disabled(isChecking || !isRunning)
        .help(isRunning ? "Inspect this browser’s reported attributes." : "Launch the profile before running a check.")
    }

    private var blurb: some View {
        VStack(alignment: .leading, spacing: 5) {
            if isChecking {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Checking the running browser…")
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                }
                Text("The previous report is hidden while the new check is in progress.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            } else if !isRunning {
                Label("Browser stopped", systemImage: "pause.circle")
                    .font(Typo.body.weight(.medium))
                    .foregroundStyle(Palette.text)
                Text("Launch this profile to inspect its browser. There is no current live report while it is stopped.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            } else if let report = displayReport {
                if !report.verified {
                    Label("Probe incomplete", systemImage: "exclamationmark.triangle")
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.starting)
                    Text("The browser was not verified; any results below may be incomplete. Run the check again.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else if report.isCoherent {
                    Label("No inconsistencies reported", systemImage: "checkmark.circle")
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                    Text("This diagnostic reflects the most recent probe, not a guarantee of anonymity or detection resistance.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    Label("Findings in the most recent report", systemImage: "exclamationmark.circle")
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                    Text("\(report.fatalCount) fatal · \(report.warningCount) warning · \(report.infoCount) informational. Review the findings below.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            } else {
                Label("Not checked", systemImage: "circle")
                    .font(Typo.body.weight(.medium))
                    .foregroundStyle(Palette.text)
                Text("Run a check to inspect the browser’s reported attributes. This diagnostic does not change the browser’s settings. Errors appear in the app’s status banner.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var checklist: some View {
        let total = FingerprintCheckCatalog.all.count
        return DisclosureGroup(isExpanded: $showAllChecks) {
            VStack(alignment: .leading, spacing: 10) {
                Text("The catalog describes checks; absence of a finding is not a guarantee of coverage.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                ForEach(FingerprintCheckCatalog.all) { info in
                    checkRow(info)
                }
                // Surface checks returned by the server that are not in the local catalog.
                if let report = displayReport {
                    let known = Set(FingerprintCheckCatalog.all.map(\.check))
                    ForEach(report.findings.filter { !known.contains($0.check) }) { finding in
                        checkRow(
                            FingerprintCheckInfo(check: finding.check, title: finding.check, detail: finding.summary),
                            finding: finding
                        )
                    }
                }
            }
            .padding(.top, 10)
        } label: {
            VStack(alignment: .leading, spacing: 3) {
                Text("Check catalog")
                    .font(Typo.body.weight(.medium))
                    .foregroundStyle(Palette.text)
                Text("\(total) locally listed checks · \(showAllChecks ? "Hide details" : "Show details")")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
    }

    private func checkRow(_ info: FingerprintCheckInfo, finding: Finding? = nil) -> some View {
        let matched = finding ?? displayReport?.findings.first(where: { $0.check == info.check })
        let status = rowStatus(for: matched)

        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 8) {
                statusIcon(status)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(alignment: .top, spacing: 6) {
                        Text(info.title)
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.text)
                            .fixedSize(horizontal: false, vertical: true)
                        if let matched {
                            badge(matched.severity)
                        }
                    }
                    Text(status.label)
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(status.color)
                    Text(info.detail)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(info.check)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint.opacity(0.8))
                        .textSelection(.enabled)

                    if let matched {
                        if let observed = matched.observed, let expected = matched.expected {
                            pair("Observed", observed)
                            pair("Expected", expected)
                        } else if let observed = matched.observed {
                            pair("Observed", observed)
                        }
                        if let remedy = matched.remedy {
                            Text(remedy)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
        .padding(.vertical, 3)
    }

    private func findingsDetail(_ report: FingerprintReport) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    findingsHeading(report)
                    Spacer(minLength: 8)
                    browserSettingsButton
                }
                VStack(alignment: .leading, spacing: 8) {
                    findingsHeading(report)
                    browserSettingsButton
                }
            }
            ForEach(report.findings) { finding in
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .top, spacing: 8) {
                        badge(finding.severity)
                        Text(finding.summary)
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.text)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Text(finding.check)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .textSelection(.enabled)
                    if let observed = finding.observed { pair("Observed", observed) }
                    if let expected = finding.expected { pair("Expected", expected) }
                    if let remedy = finding.remedy {
                        Text(remedy)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
                .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
        }
    }

    private func findingsHeading(_ report: FingerprintReport) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("Findings (\(report.findings.count))")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text(report.verified ? "Most recent report" : "Incomplete report")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    @ViewBuilder
    private var browserSettingsButton: some View {
        if let onOpenBrowserSettings {
            Button(action: onOpenBrowserSettings) {
                Label("Open browser settings", systemImage: "slider.horizontal.3")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
        }
    }

    private enum RowStatus {
        case idle, probing, passed, failed, warning, info, incomplete

        var label: String {
            switch self {
            case .idle: "Not checked"
            case .probing: "Checking"
            case .passed: "No finding"
            case .failed, .warning, .info: "Finding"
            case .incomplete: "Incomplete"
            }
        }

        var color: Color {
            switch self {
            case .idle: Palette.textFaint
            case .probing: Palette.starting
            case .passed: Palette.textDim
            case .failed: Palette.failed
            case .warning: Palette.starting
            case .info: Palette.textDim
            case .incomplete: Palette.textDim
            }
        }
    }

    private func rowStatus(for finding: Finding?) -> RowStatus {
        if isChecking { return .probing }
        guard let report = displayReport else { return .idle }
        if !report.verified { return .incomplete }
        if let finding {
            switch finding.severity {
            case .fatal: return .failed
            case .warning: return .warning
            case .info: return .info
            }
        }
        return .passed
    }

    private func statusIcon(_ status: RowStatus) -> some View {
        Group {
            switch status {
            case .idle:
                Image(systemName: "circle")
                    .foregroundStyle(Palette.textFaint)
            case .probing:
                ProgressView().controlSize(.mini)
            case .passed:
                Image(systemName: "circle")
                    .foregroundStyle(Palette.textDim)
            case .failed:
                Image(systemName: "xmark.circle.fill")
                    .foregroundStyle(Palette.failed)
            case .warning:
                Image(systemName: "exclamationmark.triangle")
                    .foregroundStyle(Palette.starting)
            case .info:
                Image(systemName: "info.circle")
                    .foregroundStyle(Palette.textDim)
            case .incomplete:
                Image(systemName: "minus.circle")
                    .foregroundStyle(Palette.textDim)
            }
        }
        .frame(width: 16, height: 16)
        .accessibilityHidden(true)
    }

    private func pair(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 6) {
            Text(label)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 62, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func badge(_ severity: Severity) -> some View {
        Text(severity.label.uppercased())
            .font(Typo.monoSmall)
            .tracking(0.6)
            .foregroundStyle(tint(for: severity))
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(tint(for: severity).opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
    }

    private func tint(for severity: Severity) -> Color {
        switch severity {
        case .fatal: Palette.failed
        case .warning: Palette.starting
        case .info: Palette.textDim
        }
    }
}

/// A small Fix button for one auto-fixable Checks finding. It repairs only
/// that finding; "Fix N" next to the score still fixes them all.
struct FindingFixButton: View {
    let finding: CoherenceAuditFinding
    let isFixingThis: Bool
    let busy: Bool
    /// Why fixing is unavailable right now; nil when it can run.
    let disabledReason: String?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Label(isFixingThis ? "Fixing…" : "Fix", systemImage: "wand.and.stars")
        }
        .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
        .disabled(busy || disabledReason != nil)
        .help(disabledReason ?? finding.fixAction ?? "Fix just this finding")
        .accessibilityLabel("Fix \(finding.title)")
        .accessibilityHint(disabledReason ?? finding.fixAction ?? "Repairs only this finding.")
    }
}
