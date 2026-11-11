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

    @State private var showAllChecks = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            SectionLabel(
                text: "Fingerprint Inspector",
                trailing: report.map { "\($0.fatalCount) fatal · \($0.warningCount) warning" }
            )

            if let snapshot = report?.snapshot {
                snapshotCard(snapshot)
            }

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    header
                    blurb
                    if let report, !report.findings.isEmpty {
                        Divider().opacity(0.4)
                        findingsDetail(report)
                    }
                    Divider().opacity(0.4)
                    checklist
                }
            }
        }
    }

    private func snapshotCard(_ snapshot: FingerprintSnapshot) -> some View {
        let columns = [
            GridItem(.flexible(minimum: 180), spacing: 10),
            GridItem(.flexible(minimum: 180), spacing: 10),
        ]
        let cpuRam: String = {
            let cores = snapshot.hardwareConcurrency.map { "\($0) cores" } ?? "—"
            let ram = snapshot.deviceMemory.map { "\(Int($0)) GB RAM" } ?? "—"
            return "\(cores) · \(ram)"
        }()
        let screenStr: String = {
            if let w = snapshot.screenWidth, let h = snapshot.screenHeight {
                return "\(w)×\(h)"
            }
            return "—"
        }()
        let langsStr = (snapshot.languages ?? []).joined(separator: ", ")

        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("LIVE BROWSER SNAPSHOT")
                    .font(Typo.monoSmall)
                    .tracking(0.8)
                    .foregroundStyle(Palette.textFaint)
                Spacer()
                if let onOpenBrowserSettings {
                    Button(action: onOpenBrowserSettings) {
                        Label("Adjust in Browser →", systemImage: "slider.horizontal.3")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                }
            }
            LazyVGrid(columns: columns, spacing: 10) {
                MetricTile(
                    icon: "desktopcomputer",
                    label: "Platform & User-Agent",
                    value: snapshot.platform ?? "—",
                    detail: snapshot.userAgent,
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "cpu",
                    label: "CPU & Memory",
                    value: cpuRam,
                    detail: "Plugins: \(snapshot.pluginsLength ?? 0)",
                    tint: Palette.live
                )
                MetricTile(
                    icon: "cube.transparent",
                    label: "WebGL Renderer",
                    value: snapshot.webglVendor ?? "WebGL",
                    detail: snapshot.webglRenderer,
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "display",
                    label: "Screen & Languages",
                    value: screenStr,
                    detail: langsStr.isEmpty ? nil : langsStr,
                    tint: Palette.live
                )
            }
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text("Consistency check")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Spacer(minLength: 4)
            Button(action: onCheck) {
                Label(isChecking ? "Checking" : "Check", systemImage: "checkmark.shield")
            }
            .buttonStyle(SlabButtonStyle(tint: isRunning ? Palette.accent : Palette.textDim, filled: isRunning))
            .disabled(isChecking || !isRunning)
        }
    }

    private var blurb: some View {
        Group {
            if isChecking {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Probing this profile’s browser — evaluating each check below in-page. Read-only; nothing is sent or changed.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else if let report {
                if !report.verified {
                    Label("Probe did not finish — results below are incomplete.", systemImage: "exclamationmark.triangle.fill")
                        .font(Typo.small)
                        .foregroundStyle(Palette.starting)
                } else if report.isCoherent {
                    Label("All listed checks ran with no inconsistencies.", systemImage: "checkmark.seal.fill")
                        .font(Typo.small)
                        .foregroundStyle(Palette.live)
                } else {
                    Text("Each row is one check. Failures expand with observed vs expected values.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else {
                Text(
                    "Press Check to run these consistency probes in this profile’s own browser. "
                        + "Nothing is sent anywhere, and nothing is patched — Hollow only reports contradictions."
                )
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var checklist: some View {
        let total = FingerprintCheckCatalog.all.count
        let passCount = report.map { max(0, total - $0.findings.count) }
        return DisclosureGroup(isExpanded: $showAllChecks) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(FingerprintCheckCatalog.all) { info in
                    checkRow(info)
                }
                // Surface unexpected checks from the server that aren’t in the local catalog.
                if let report {
                    let known = Set(FingerprintCheckCatalog.all.map(\.check))
                    ForEach(report.findings.filter { !known.contains($0.check) }) { finding in
                        checkRow(
                            FingerprintCheckInfo(
                                check: finding.check,
                                title: finding.check,
                                detail: finding.summary
                            ),
                            finding: finding
                        )
                    }
                }
            }
            .padding(.top, 8)
        } label: {
            HStack(spacing: 8) {
                Text("All \(total) Consistency Checks")
                    .font(Typo.body.weight(.medium))
                    .foregroundStyle(Palette.text)
                if let passCount, report?.verified == true {
                    PillBadge(
                        text: "\(passCount)/\(total) PASS",
                        tint: passCount == total ? Palette.live : Palette.starting
                    )
                }
                Spacer()
                Text(showAllChecks ? "Hide catalog" : "Show catalog")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
    }

    private func checkRow(_ info: FingerprintCheckInfo, finding: Finding? = nil) -> some View {
        let matched = finding ?? report?.findings.first(where: { $0.check == info.check })
        let status = rowStatus(for: matched)

        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 8) {
                statusIcon(status)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(info.title)
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.text)
                        if let matched {
                            badge(matched.severity)
                        }
                        Spacer(minLength: 0)
                        Text(status.label)
                            .font(Typo.monoSmall)
                            .foregroundStyle(status.color)
                    }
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
                            pair("Says", observed)
                            pair("Should", expected)
                        } else if let observed = matched.observed {
                            pair("Says", observed)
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
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 8) {
                SectionLabel(text: "Failed checks (\(report.findings.count))")
                Spacer()
                if let onOpenBrowserSettings {
                    Button(action: onOpenBrowserSettings) {
                        Label("Configure in Browser tab", systemImage: "slider.horizontal.3")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                }
            }
            Text("Same findings as above, listed for quick scan.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
            ForEach(report.findings) { finding in
                HStack(alignment: .top, spacing: 7) {
                    badge(finding.severity)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(finding.summary)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(finding.check)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private enum RowStatus {
        case idle, probing, passed, failed, incomplete

        var label: String {
            switch self {
            case .idle: "Pending"
            case .probing: "Running"
            case .passed: "Pass"
            case .failed: "Fail"
            case .incomplete: "—"
            }
        }

        var color: Color {
            switch self {
            case .idle: Palette.textFaint
            case .probing: Palette.starting
            case .passed: Palette.live
            case .failed: Palette.failed
            case .incomplete: Palette.textDim
            }
        }
    }

    private func rowStatus(for finding: Finding?) -> RowStatus {
        if isChecking { return .probing }
        guard let report else { return .idle }
        if !report.verified { return .incomplete }
        if finding != nil { return .failed }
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
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(Palette.live)
            case .failed:
                Image(systemName: "xmark.circle.fill")
                    .foregroundStyle(Palette.failed)
            case .incomplete:
                Image(systemName: "minus.circle")
                    .foregroundStyle(Palette.textDim)
            }
        }
        .frame(width: 16, height: 16)
    }

    private func pair(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 6) {
            Text(label)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 46, alignment: .leading)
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
