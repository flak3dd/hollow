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
        .init(
            check: "automation.tostring_tamper",
            title: "Function.prototype.toString cloaking",
            detail: "Verifies zero own symbols on toString and native-code agreement across fresh same-origin iframes."
        ),
        .init(
            check: "browser.kernel_lag",
            title: "Engine vs UA milestone parity",
            detail: "Checks that the claimed Chrome milestone does not drift >4 (warn) or >8 (fatal) milestones from the binary."
        ),
        .init(
            check: "browser.missing_google_chrome_brand",
            title: "Google Chrome UA-CH brand",
            detail: "Verifies desktop Chrome includes 'Google Chrome' in navigator.userAgentData.brands."
        ),
        .init(
            check: "entropy.font_os_mismatch",
            title: "OS stock font coherence",
            detail: "Checks that detected OS-sentinel fonts agree with the claimed operating system."
        ),
        .init(
            check: "entropy.webgpu_leak",
            title: "WebGPU vs WebGL hardware parity",
            detail: "Verifies navigator.gpu adapter vendor and architecture agree with WebGL and the claimed OS."
        ),
        .init(
            check: "gpu.param_model_mismatch",
            title: "WebGL parameter depth",
            detail: "Checks WebGL MAX_TEXTURE_SIZE plausibility against the claimed GPU tier."
        ),
        .init(
            check: "entropy.connection_contradiction",
            title: "Network Information RTT",
            detail: "Checks navigator.connection RTT bounds against proxy wire latency."
        ),
        .init(
            check: "os.dpr_mismatch",
            title: "DPR & CSS device-width",
            detail: "Verifies devicePixelRatio and CSS matchMedia('(device-width)') match screen.width."
        ),
        .init(
            check: "os.pdf_viewer_disabled",
            title: "PDF viewer parity",
            detail: "Checks navigator.pdfViewerEnabled consistency with desktop PDF plugins."
        ),
        .init(
            check: "media.h264_missing",
            title: "H.264 proprietary codec",
            detail: "Verifies H.264 playback support expected on consumer Chrome builds."
        ),
        .init(
            check: "network.webrtc_host_leak",
            title: "WebRTC ICE leak guard",
            detail: "Ensures RTCPeerConnection exposes no raw host IP candidates on proxied profiles."
        ),
        .init(
            check: "locale.quality_weight_leak",
            title: "Clean BCP-47 languages",
            detail: "Ensures HTTP ';q=' weights never leak into navigator.languages."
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
    var isFixingCoherence: Bool = false
    var lastCoherenceFix: CoherenceFixResult? = nil
    var isPurgingWaf: Bool = false
    var history: [MatrixRunRow] = []
    var onAuditCoherence: (() -> Void)? = nil
    var onFixCoherence: (() -> Void)? = nil
    var onPurgeWafTokens: (() -> Void)? = nil
    var onLoadHistory: (() -> Void)? = nil
    var requireCoherenceReady: Bool = false
    var onToggleRequireCoherenceReady: ((Bool) -> Void)? = nil
    var compact: Bool = false
    var onToggleExpand: (() -> Void)? = nil
    var embeddedInHealthSettings: Bool = false
    /// Reads the stored profile. Nil in snapshot tests, which then show no lab.
    var loadLab: (() async -> FingerprintLab?)? = nil

    @Environment(\.colorScheme) private var colorScheme
    @State private var showAllChecks = false
    @State private var showAllGates = true
    @State private var copiedShortReport = false
    @State private var expandedLayers: Set<String> = ["identity", "hardware", "entropy"]
    @State private var lab: FingerprintLab?

    private func ink(_ tint: Color) -> Color {
        Palette.readableInk(for: tint, scheme: colorScheme)
    }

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
        Group {
            if compact {
                compactBody
            } else {
                fullBody
            }
        }
        .task(id: profileId) {
            onLoadHistory?()
            lab = await loadLab?()
        }
        .onChange(of: profileId) { _, _ in
            showAllChecks = false
            lab = nil
        }
    }

    private var fullBody: some View {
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

            if let lab {
                Card {
                    labCard(lab)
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
    }

    private func labCard(_ lab: FingerprintLab) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("What a page can read")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Palette.textDim)
            Text("From the saved profile. Launch the browser to inspect the live page.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(lab.signals) { signal in
                VStack(alignment: .leading, spacing: 2) {
                    Text(signal.label)
                        .font(Typo.monoMicro.weight(.semibold))
                        .foregroundStyle(Palette.textDim)
                    Text(signal.plain)
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Compact layout tailored for the Profile Settings drawer.
    private var compactBody: some View {
        let bandColor: Color = switch coherence?.band {
        case .ready: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        case nil: Palette.accent
        }

        return VStack(alignment: .leading, spacing: 0) {
            // 1. Score Hero & Autofix / Audit Controls (omitted when embedded under Health tab to avoid duplicating controls)
            if !embeddedInHealthSettings {
                VStack(alignment: .leading, spacing: 10) {
                    WorkbenchSectionHeader("Coherence check", icon: "checkmark.shield") {
                        if let onToggleExpand {
                            Button(action: onToggleExpand) {
                                HStack(spacing: 3) {
                                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                                        .font(.system(size: 8.5, weight: .bold))
                                    Text("Expand")
                                        .font(Typo.monoMicro)
                                }
                                .foregroundStyle(ink(Palette.accent))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2.5)
                                .background(Palette.accent.opacity(0.12))
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                            }
                            .buttonStyle(.plain)
                            .help("Expand to full canvas")
                        }
                    }

                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        if let c = coherence {
                            Text(String(format: "%.1f", c.score))
                                .font(.system(size: 28, weight: .bold, design: .monospaced))
                                .monospacedDigit()
                                .foregroundStyle(ink(bandColor))
                            Text("/ 100")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                            PillBadge(text: c.band.label, tint: bandColor)
                            Spacer(minLength: 4)
                        } else {
                            Text("Not checked")
                                .font(.system(size: 16, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Spacer(minLength: 4)
                        }
                    }

                    Text(coherence?.disclaimer ?? "Checks proxy, TLS, device, and cookies.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 7) {
                        if let c = coherence, c.autoFixableCount > 0, let onFixCoherence {
                            Button(action: onFixCoherence) {
                                Label(
                                    isFixingCoherence ? "Fixing…" : "Auto-fix (\(c.autoFixableCount))",
                                    systemImage: "wand.and.stars"
                                )
                                .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                            .disabled(isFixingCoherence || isCheckingCoherence)
                        }

                        if let onAuditCoherence {
                            Button(action: onAuditCoherence) {
                                Label(
                                    isCheckingCoherence ? "Checking…" : "Run check",
                                    systemImage: "shield.lefthalf.filled"
                                )
                                .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: (coherence?.autoFixableCount ?? 0) == 0, compact: true))
                            .disabled(isCheckingCoherence || isFixingCoherence)
                        }
                    }

                    if let fix = lastCoherenceFix, !fix.appliedFixes.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                Image(systemName: "checkmark.seal.fill")
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(ink(Palette.live))
                                Text(String(format: "Auto-fix %.1f → %.1f / 100", fix.beforeScore, fix.afterScore))
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(ink(Palette.live))
                            }
                            ForEach(fix.appliedFixes.prefix(3), id: \.self) { item in
                                Text("• \(item)")
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.live.opacity(0.09))
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .strokeBorder(Palette.live.opacity(0.28), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
                .padding(14)

                HairlineDivider()
            }

            // 2. 4-Pillar Trust Matrix (Clean 2×2 Grid)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text("Layer scores")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                    Spacer()
                    if let c = coherence {
                        Text("Gate ×\(String(format: "%.2f", c.gateProduct))")
                            .font(Typo.monoMicro.weight(.semibold))
                            .foregroundStyle(ink(bandColor))
                    }
                }

                let pillarCols = [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]
                if let c = coherence {
                    LazyVGrid(columns: pillarCols, spacing: 8) {
                        compactPillarCell("IP & Network", score: c.pillars.ipNetwork)
                        compactPillarCell("Transport", score: c.pillars.transportWire)
                        compactPillarCell("Browser & GPU", score: c.pillars.browserHardware)
                        compactPillarCell("Storage", score: c.pillars.storageMaturity)
                    }
                } else {
                    LazyVGrid(columns: pillarCols, spacing: 8) {
                        standbyPillarTile("IP & Network", detail: "Proxy · Billing Geo", gates: "G1·G3·G6·G8")
                        standbyPillarTile("Transport", detail: "TLS · JA4", gates: "G2·G7")
                        standbyPillarTile("Browser & GPU", detail: "WebGL · 3DS Cadence", gates: "G4·G10")
                        standbyPillarTile("Storage & Card", detail: "Age · WAF · Velocity", gates: "G5·G9")
                    }
                }

                if !embeddedInHealthSettings, let onToggleRequireCoherenceReady {
                    HStack(spacing: 8) {
                        Image(systemName: requireCoherenceReady ? "lock.shield.fill" : "lock.open")
                            .font(.system(size: 11))
                            .foregroundStyle(requireCoherenceReady ? ink(Palette.live) : Palette.textFaint)
                        Text("Block launch if health is low")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                        Spacer(minLength: 4)
                        Toggle(
                            "",
                            isOn: Binding(
                                get: { requireCoherenceReady },
                                set: { onToggleRequireCoherenceReady($0) }
                            )
                        )
                        .toggleStyle(.switch)
                        .controlSize(.small)
                        .labelsHidden()
                    }
                    .padding(.top, 2)
                }
            }
            .padding(14)

            if let lab {
                HairlineDivider()
                labCard(lab)
            }

            // 3. 10-Gate Pass/Fail Breakdown
            if let c = coherence {
                if !c.gates.isEmpty {
                    HairlineDivider()
                    VStack(alignment: .leading, spacing: 0) {
                        let visibleGates = showAllGates ? c.gates : c.gates.filter { $0.status != .pass }
                        let passCount = c.gates.filter { $0.status == .pass }.count

                        HStack(spacing: 8) {
                            Text("Gates")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Palette.textDim)
                            Text("\(passCount)/\(c.gates.count) passing")
                                .font(Typo.monoMicro.weight(.semibold))
                                .monospacedDigit()
                                .foregroundStyle(ink(passCount == c.gates.count ? Palette.live : Palette.starting))
                            Spacer()
                            Button(showAllGates ? "Issues only" : "Show all") {
                                showAllGates.toggle()
                            }
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(ink(Palette.accent))
                            .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 14)
                        .padding(.top, 12)
                        .padding(.bottom, 8)

                        ForEach(Array(visibleGates.enumerated()), id: \.element.id) { idx, gate in
                            compactGateRow(gate)
                            if idx < visibleGates.count - 1 {
                                HairlineDivider()
                                    .padding(.leading, 14)
                            }
                        }
                    }
                    .padding(.bottom, 6)
                }

                if !embeddedInHealthSettings, !c.storage.wafTokens.isEmpty, let onPurgeWafTokens {
                    HairlineDivider()
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 6) {
                            Image(systemName: "exclamationmark.shield.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(ink(Palette.starting))
                            Text("\(c.storage.wafTokens.count) stale WAF token\(c.storage.wafTokens.count == 1 ? "" : "s")")
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(ink(Palette.starting))
                            Spacer()
                        }
                        Button(action: onPurgeWafTokens) {
                            Label(isPurgingWaf ? "Purging…" : "Purge stale tokens", systemImage: "sparkles")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                        .disabled(isPurgingWaf)
                    }
                    .padding(14)
                }

                if !embeddedInHealthSettings, let cleanip = c.cleanip {
                    HairlineDivider()
                    cleanIpAssessmentBox(cleanip)
                        .padding(14)
                }

                if !embeddedInHealthSettings && !c.shortReport.isEmpty {
                    HairlineDivider()
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("Audit summary")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Palette.textDim)
                            Spacer()
                            Button(copiedShortReport ? "Copied" : "Copy") {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(c.shortReport, forType: .string)
                                copiedShortReport = true
                                Task {
                                    try? await Task.sleep(for: .seconds(1.5))
                                    copiedShortReport = false
                                }
                            }
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(ink(Palette.accent))
                            .buttonStyle(.plain)
                        }
                        Text(c.shortReport)
                            .font(Typo.monoMicro)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    .padding(14)
                }
            }

            // 4. Live Browser Fingerprint Probe
            HairlineDivider()
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Text("Live browser probe")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                    Spacer()
                    Text(stateLabel)
                        .font(.system(size: 11.5))
                        .foregroundStyle(isRunning ? ink(Palette.live) : Palette.textFaint)
                }

                HStack(spacing: 8) {
                    Button(action: onCheck) {
                        Label(
                            isChecking ? "Probing…" : (displayReport == nil ? "Probe live browser" : "Re-probe"),
                            systemImage: "checkmark.shield"
                        )
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(SlabButtonStyle(tint: isRunning ? Palette.accent : Palette.textDim, filled: false, compact: true))
                    .disabled(isChecking || !isRunning)

                    if let onOpenBrowserSettings {
                        Button("Device", action: onOpenBrowserSettings)
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                }

                if let snap = displayReport?.snapshot {
                    VStack(alignment: .leading, spacing: 5) {
                        compactKVRow("Platform", snap.platform ?? "—")
                        compactKVRow("Compute", "\(snap.hardwareConcurrency.map { "\($0) cores" } ?? "—") · \(snap.deviceMemory.map { "\($0.formatted()) GB" } ?? "—")")
                        compactKVRow("Screen", (snap.screenWidth != nil && snap.screenHeight != nil) ? "\(snap.screenWidth!)×\(snap.screenHeight!)" : "—")
                        compactKVRow("WebGL", snap.webglRenderer ?? snap.webglVendor ?? "—")
                        if let langs = snap.languages, !langs.isEmpty {
                            compactKVRow("Locale", langs.joined(separator: ", "))
                        }
                    }
                    .padding(9)
                    .background(Palette.surface)
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
            }
            .padding(14)
        }
        .task(id: profileId) {
            onLoadHistory?()
        }
        .onChange(of: profileId) { _, _ in
            showAllChecks = false
        }
    }

    private func compactPillarCell(_ title: String, score: Double) -> some View {
        let clamped = max(0, min(100, score))
        let tint: Color = clamped >= 75 ? Palette.live : (clamped >= 50 ? Palette.starting : Palette.failed)
        return VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 4) {
                Text(title)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
                Spacer(minLength: 2)
                Text(String(format: "%.0f", score))
                    .font(Typo.monoSmall.weight(.bold))
                    .monospacedDigit()
                    .foregroundStyle(ink(tint))
            }
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(Palette.inset)
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(tint)
                        .frame(width: max(3, g.size.width * CGFloat(clamped / 100.0)))
                }
            }
            .frame(height: 4)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 8)
        .background(Palette.surface)
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private func compactGateRow(_ gate: CoherenceGate) -> some View {
        let gc: Color = switch gate.status {
        case .pass: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        }
        let statusTag: String = switch gate.status {
        case .pass: "Pass"
        case .caution: "Warn"
        case .veto: "Fix"
        }
        return HStack(alignment: .top, spacing: 8) {
            Text(gate.id)
                .font(Typo.monoMicro.weight(.bold))
                .foregroundStyle(ink(gc))
                .frame(width: 24, alignment: .leading)
                .padding(.top, 1)

            VStack(alignment: .leading, spacing: 2.5) {
                HStack(spacing: 6) {
                    Text(gate.name)
                        .font(Typo.small.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Text("\(statusTag) · \(String(format: "%.2f×", gate.multiplier))")
                        .font(Typo.monoMicro.weight(.semibold))
                        .monospacedDigit()
                        .foregroundStyle(ink(gc))
                }
                Text(gate.summary)
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                if let remedy = gate.remedy, gate.status != .pass {
                    Text("→ \(remedy)")
                        .font(Typo.monoMicro.weight(.medium))
                        .foregroundStyle(ink(gc))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .overlay(alignment: .leading) {
            if gate.status != .pass {
                Rectangle().fill(gc).frame(width: 2)
            }
        }
    }

    private func compactKVRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label)
                .font(Typo.monoMicro)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 68, alignment: .leading)
            Text(value)
                .font(Typo.monoMicro)
                .foregroundStyle(Palette.text)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            Spacer(minLength: 0)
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
                                if let c = coherence {
                                    Text(String(format: "%.1f", c.score))
                                        .font(.system(size: 26, weight: .bold, design: .rounded))
                                        .foregroundStyle(ink(bandColor))
                                    Text(c.band.label.uppercased())
                                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 3)
                                        .background(bandColor.opacity(0.16), in: Capsule())
                                        .foregroundStyle(ink(bandColor))
                                    let crowd = c.crowdSimilarityPct
                                    let crowdTint = crowd >= 50 ? Palette.accent : Palette.starting
                                    Text(String(format: "CROWD BLEND %.0f%%", crowd))
                                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 3)
                                        .background(crowdTint.opacity(0.14), in: Capsule())
                                        .foregroundStyle(ink(crowdTint))
                                } else {
                                    Text("STANDBY · 10 GATES")
                                        .font(.system(size: 17, weight: .bold, design: .monospaced))
                                        .foregroundStyle(ink(Palette.accent))
                                    PillBadge(text: "4 PILLARS · G1–G10", tint: Palette.accent)
                                }
                            }
                            Text(
                                coherence?.disclaimer
                                    ?? "Checks amiunique.org HTTP/JS parity, workspace IP collisions (G6), cookie/WAF forensics (G5), geo/locale alignment (G3), and hardware parity (G4)."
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
                                        isFixingCoherence
                                            ? "Adjusting…"
                                            : "Autofix (\(c.autoFixableCount))",
                                        systemImage: "wand.and.stars"
                                    )
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                                .disabled(isFixingCoherence || isCheckingCoherence)
                            }
                            if let onAuditCoherence {
                                Button {
                                    onAuditCoherence()
                                } label: {
                                    Label(
                                        isCheckingCoherence ? "Auditing…" : "Run coherence + AmIUnique",
                                        systemImage: "shield.lefthalf.filled"
                                    )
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
                                    .foregroundStyle(ink(Palette.live))
                                Text(
                                    String(
                                        format: "Autofix applied %d adjustment(s) · %.1f → %.1f / 100",
                                        fix.appliedFixes.count,
                                        fix.beforeScore,
                                        fix.afterScore
                                    )
                                )
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(ink(Palette.live))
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

                    if let onToggleRequireCoherenceReady {
                        HStack(spacing: 10) {
                            Image(systemName: requireCoherenceReady ? "lock.shield.fill" : "lock.open")
                                .foregroundStyle(requireCoherenceReady ? ink(Palette.live) : Palette.textDim)
                            VStack(alignment: .leading, spacing: 1) {
                                Text("Pre-launch Coherence Gate (require Ready ≥ 75.0)")
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text("Fail-closed launch guard: blocks browser startup with a remediation list if coherence drops below 75.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer()
                            Toggle(
                                "",
                                isOn: Binding(
                                    get: { requireCoherenceReady },
                                    set: { onToggleRequireCoherenceReady($0) }
                                )
                            )
                            .labelsHidden()
                        }
                        .padding(9)
                        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8))
                    }

                    if let c = coherence {
                        footprintStudioLayers(c)

                        if let am = c.amiunique {
                            amiuniqueSnapshotBox(am, autoFixableCount: c.autoFixableCount)
                        }

                        if let cleanip = c.cleanip {
                            cleanIpAssessmentBox(cleanip)
                        }

                        if !c.shortReport.isEmpty || !c.auditFindings.isEmpty {
                            shortAuditReportBox(c)
                        }

                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 4), alignment: .leading, spacing: 8) {
                            pillarTile("L1 · IP & Network", score: c.pillars.ipNetwork)
                            pillarTile("L2 · Transport", score: c.pillars.transportWire)
                            pillarTile("L3 · Browser & GPU", score: c.pillars.browserHardware)
                            pillarTile("L4 · Storage", score: c.pillars.storageMaturity)
                        }

                        let visibleGates = showAllGates
                            ? c.gates
                            : c.gates.filter { $0.status != .pass }
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(showAllGates ? "All coherence gates (\(c.gates.count))" : "Flagged gates (\(visibleGates.count) of \(c.gates.count))")
                                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(Palette.textDim)
                                Spacer()
                                Button(showAllGates ? "Hide passing gates" : "Show all \(c.gates.count) gates") {
                                    showAllGates.toggle()
                                }
                                .buttonStyle(.plain)
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(ink(Palette.accent))
                            }
                            ForEach(visibleGates) { gate in
                                let gc: Color = switch gate.status {
                                case .pass: Palette.live
                                case .caution: Palette.starting
                                case .veto: Palette.failed
                                }
                                HStack(alignment: .top, spacing: 8) {
                                    Text(gate.id)
                                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                                        .frame(width: 26, alignment: .leading)
                                        .foregroundStyle(ink(gc))
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(gate.name)
                                                .font(.system(size: 12, weight: .semibold))
                                                .foregroundStyle(Palette.text)
                                            Text(String(format: "%.2f×", gate.multiplier))
                                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                                .foregroundStyle(ink(gc))
                                        }
                                        Text(gate.summary)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                        if let remedy = gate.remedy {
                                            Text("Fix: \(remedy)")
                                                .font(Typo.small)
                                                .foregroundStyle(ink(gc))
                                        }
                                    }
                                    Spacer(minLength: 4)
                                }
                                .padding(.vertical, 4)
                            }
                        }

                        if !c.storage.wafTokens.isEmpty, let onPurgeWafTokens {
                            HStack {
                                Text("\(c.storage.wafTokens.count) WAF clearance token(s) detected on profile")
                                    .font(Typo.small)
                                    .foregroundStyle(ink(Palette.starting))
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
                    } else {
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 4), alignment: .leading, spacing: 8) {
                            standbyPillarTile("L1 · IP & Network", detail: "Proxy · Billing Geo", gates: "G1·G3·G6·G8")
                            standbyPillarTile("L2 · Transport", detail: "TLS/JA4 · HTTP/2", gates: "G2·G7")
                            standbyPillarTile("L3 · Browser & GPU", detail: "UA-CH · WebGL · 3DS", gates: "G4·G10")
                            standbyPillarTile("L4 · Storage & Card", detail: "Cookie Age · Velocity", gates: "G5·G9")
                        }
                    }

                    if !history.isEmpty {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("Recent persisted audits (\(min(history.count, 5)))")
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .foregroundStyle(Palette.textDim)
                            ForEach(Array(history.prefix(5))) { row in
                                let rowTint: Color = switch row.band {
                                case "ready": Palette.live
                                case "caution": Palette.starting
                                default: Palette.failed
                                }
                                HStack(spacing: 8) {
                                    Text(String(format: "%.1f", row.score))
                                        .font(Typo.monoSmall.weight(.bold))
                                        .foregroundStyle(ink(rowTint))
                                        .frame(width: 40, alignment: .leading)
                                    Text(row.mode.uppercased())
                                        .font(.system(size: 9, weight: .bold, design: .monospaced))
                                        .padding(.horizontal, 5)
                                        .padding(.vertical, 1)
                                        .background(Palette.inset, in: Capsule())
                                        .foregroundStyle(Palette.textDim)
                                    Text("G×\(String(format: "%.2f", row.gateMultiplier))")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                    Spacer()
                                    Text(String(row.createdAt.prefix(19)).replacingOccurrences(of: "T", with: " "))
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                }
                            }
                        }
                        .padding(.top, 4)
                    }
                }
            }
        }
    }

    private func footprintStudioLayers(_ c: CoherenceReport) -> some View {
        let layers: [(id: String, title: String, icon: String, cats: Set<String>)] = [
            ("identity", "Identity & UA-CH", "person.text.rectangle", ["amiunique"]),
            ("hardware", "Hardware, WebGL & WebGPU", "cpu", ["browser", "hardware"]),
            ("entropy", "Entropy, Fonts & Cloaking", "waveform.path.ecg", ["entropy"]),
            ("network", "Network, TLS/JA4 & WebRTC", "network", ["network"]),
            ("geo", "Geo, Locale & Storage", "globe.americas", ["geo", "storage"]),
        ]

        return VStack(alignment: .leading, spacing: 6) {
            Text("Footprint Studio · 5-Layer Breakdown")
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(Palette.textDim)
            ForEach(layers, id: \.id) { layer in
                let items = c.auditFindings.filter { layer.cats.contains($0.category) }
                let isOpen = expandedLayers.contains(layer.id)
                let statusTint: Color = items.contains(where: { $0.severity == "fatal" })
                    ? Palette.failed
                    : (items.isEmpty ? Palette.live : Palette.starting)

                VStack(alignment: .leading, spacing: 6) {
                    Button {
                        if isOpen { expandedLayers.remove(layer.id) } else { expandedLayers.insert(layer.id) }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: layer.icon)
                                .foregroundStyle(ink(statusTint))
                                .frame(width: 16)
                            Text(layer.title)
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Spacer()
                            Text(items.isEmpty ? "CLEAN" : "\(items.count) FINDING\(items.count == 1 ? "" : "S")")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(statusTint.opacity(0.15), in: Capsule())
                                .foregroundStyle(ink(statusTint))
                            Image(systemName: isOpen ? "chevron.up" : "chevron.down")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    .buttonStyle(.plain)

                    if isOpen {
                        if items.isEmpty {
                            Text("All checks in this layer are coherent.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        } else {
                            ForEach(items) { f in
                                HStack(alignment: .top, spacing: 8) {
                                    Circle()
                                        .fill(f.severity == "fatal" ? Palette.failed : (f.severity == "warning" ? Palette.starting : Palette.accent))
                                        .frame(width: 6, height: 6)
                                        .padding(.top, 5)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(f.title)
                                            .font(Typo.small.weight(.semibold))
                                            .foregroundStyle(Palette.text)
                                        Text(f.detail)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                    }
                                    Spacer()
                                    if f.autoFixable, let onFixCoherence {
                                        Button("Fix") { onFixCoherence() }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: false))
                                            .disabled(isFixingCoherence)
                                    }
                                }
                            }
                        }
                    }
                }
                .padding(8)
                .background(Palette.void.opacity(0.55), in: RoundedRectangle(cornerRadius: 7))
            }
        }
    }

    private func cleanIpAssessmentBox(_ assessment: CleanIpAssessment) -> some View {
        let tint: Color = switch assessment.status {
        case "pass": Palette.live
        case "warn": Palette.starting
        case "fail": Palette.failed
        default: Palette.textDim
        }
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text("cleanip.io")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text(assessment.statusLabel)
                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                    .foregroundStyle(ink(tint))
                if let score = assessment.score, let grade = assessment.grade {
                    Text("\(score)/100 · \(grade)")
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .foregroundStyle(Palette.text)
                }
            }
            Text(assessment.summary)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            if let flags = assessment.flagsSummary, !flags.isEmpty {
                Text(flags)
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            if let url = assessment.safeReportURL {
                Link(destination: url) {
                    Text(assessment.linkTitle)
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(ink(Palette.accent))
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }

    private func amiuniqueSnapshotBox(_ am: AmiUniqueSnapshot, autoFixableCount: Int) -> some View {
        let statusTint: Color = am.reachable
            ? (am.anomalies.isEmpty ? Palette.live : Palette.starting)
            : (am.checked ? Palette.starting : Palette.accent)
        let statusLabel: String = am.reachable
            ? "LIVE · AMIUNIQUE.ORG"
            : (am.checked ? "UNREACHABLE" : "OFFLINE PARITY")

        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Label("AmIUnique.org Fingerprint Check", systemImage: "globe.badge.chevron.backward")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(Palette.text)
                Text(statusLabel)
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(statusTint.opacity(0.16), in: Capsule())
                    .foregroundStyle(ink(statusTint))
                Spacer()
                if autoFixableCount > 0, let onFixCoherence {
                    Button {
                        onFixCoherence()
                    } label: {
                        Label("Adjust with Autofix", systemImage: "wand.and.stars")
                            .font(Typo.small.weight(.semibold))
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(ink(Palette.live))
                    .disabled(isFixingCoherence || isCheckingCoherence)
                }
            }

            if let verdict = am.verdict, !verdict.isEmpty {
                Text("Verdict: \(verdict)")
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.text)
            }

            if am.reachable {
                let uaAligned = am.httpUserAgent == nil
                    || am.jsUserAgent == nil
                    || am.httpUserAgent == am.jsUserAgent
                Text(
                    uaAligned
                        ? "UA parity: HTTP == JS (\(am.jsUserAgent ?? am.httpUserAgent ?? "—"))"
                        : "UA mismatch: HTTP=\(am.httpUserAgent ?? "—") · JS=\(am.jsUserAgent ?? "—")"
                )
                .font(Typo.monoSmall)
                .foregroundStyle(uaAligned ? Palette.textDim : ink(Palette.failed))
                .lineLimit(2)

                HStack(spacing: 12) {
                    if let plat = am.jsPlatform {
                        Text("Platform: \(plat)\(am.secChUaPlatform.map { " (\($0))" } ?? "")")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                    if let tz = am.timezone {
                        Text("TZ: \(tz)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                    if let lang = am.httpAcceptLanguage ?? am.jsLanguages.first {
                        Text("Lang: \(lang)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                    }
                }
                if let gpu = am.webglRenderer {
                    Text("WebGL: \(gpu)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                }
                ForEach(am.anomalies, id: \.self) { note in
                    Text("• \(note)")
                        .font(Typo.small)
                        .foregroundStyle(ink(Palette.starting))
                }
            } else if let err = am.error, !err.isEmpty {
                Text(err)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
        .padding(10)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(statusTint.opacity(0.28), lineWidth: 1)
        )
    }

    private func shortAuditReportBox(_ c: CoherenceReport) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 8) {
                Label("Short Audit Report", systemImage: "doc.text.magnifyingglass")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(Palette.text)
                Spacer()
                Button {
                    let lines = [c.shortReport] + c.auditFindings.map { f in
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
                .foregroundStyle(ink(Palette.accent))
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
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .padding(.horizontal, 5)
                                .padding(.vertical, 2)
                                .background(sc.opacity(0.16), in: RoundedRectangle(cornerRadius: 4))
                                .foregroundStyle(ink(sc))
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(finding.title)
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    if finding.autoFixable {
                                        Text("AUTO-FIX")
                                            .font(.system(size: 9, weight: .bold, design: .monospaced))
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 1)
                                            .background(Palette.live.opacity(0.16), in: Capsule())
                                            .foregroundStyle(ink(Palette.live))
                                    }
                                }
                                Text(finding.detail)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer(minLength: 4)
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

    private func pillarTile(_ title: String, score: Double) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                .foregroundStyle(Palette.textDim)
            Text(String(format: "%.0f / 100", score))
                .font(.system(size: 13, weight: .bold, design: .monospaced))
                .foregroundStyle(Palette.text)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.void.opacity(0.65), in: RoundedRectangle(cornerRadius: 6))
    }

    private func standbyPillarTile(_ title: String, detail: String, gates: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            HStack(spacing: 5) {
                Text(gates)
                    .font(.system(size: 8.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(ink(Palette.accent))
                    .padding(.horizontal, 4.5)
                    .padding(.vertical, 1)
                    .background(Palette.accent.opacity(0.13), in: RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                Text(detail)
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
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
                    if snapshot.webgpuVendor != nil || snapshot.webglMaxTextureSize != nil {
                        snapshotTile(
                            "WebGPU & limits",
                            value: [snapshot.webgpuVendor, snapshot.webgpuArchitecture].compactMap { $0 }.joined(separator: " · ").isEmpty
                                ? "WebGPU default"
                                : [snapshot.webgpuVendor, snapshot.webgpuArchitecture].compactMap { $0 }.joined(separator: " · "),
                            detail: snapshot.webglMaxTextureSize.map { "Max texture: \($0) px · DPR \(snapshot.devicePixelRatio.map { String(format: "%.1f", $0) } ?? "—")" }
                                ?? "Extended GPU telemetry"
                        )
                    }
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
                        .foregroundStyle(ink(Palette.starting))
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
        return CalmDisclosure(
            title: "Check catalog",
            detail: "\(total) checks · \(showAllChecks ? "Hide" : "Show")",
            isExpanded: $showAllChecks
        ) {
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
                        .foregroundStyle(ink(status.color))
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
                    .foregroundStyle(ink(Palette.failed))
            case .warning:
                Image(systemName: "exclamationmark.triangle")
                    .foregroundStyle(ink(Palette.starting))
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
        let baseTint = tint(for: severity)
        return Text(severity.label.uppercased())
            .font(Typo.monoSmall)
            .tracking(0.6)
            .foregroundStyle(ink(baseTint))
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(baseTint.opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
    }

    private func tint(for severity: Severity) -> Color {
        switch severity {
        case .fatal: Palette.failed
        case .warning: Palette.starting
        case .info: Palette.textDim
        }
    }
}
