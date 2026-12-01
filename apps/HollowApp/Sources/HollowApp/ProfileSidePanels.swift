//
//  ProfileSidePanels.swift
//  Hollow
//
//  The Route, Device and Health side panels on a profile. Every value shown
//  comes from data Hollow already has: the saved profile (or the unsaved
//  draft), the attached proxy and identity, the last proxy test, the running
//  browser's observed exit IP, the setup check (coherence audit) and the live
//  fingerprint check. Where there is no data yet the panel says so and offers
//  the action that would produce it; nothing is estimated or filled in.
//

import SwiftUI

enum ProfileSidePanel: String, CaseIterable, Identifiable, Hashable {
    case route, device, health
    var id: String { rawValue }
    var title: String {
        switch self {
        case .route: "Route"
        case .device: "Device"
        case .health: "Health"
        }
    }
    var icon: String {
        switch self {
        case .route: "point.topleft.down.to.point.bottomright.curvepath"
        case .device: "desktopcomputer"
        case .health: "heart.text.square"
        }
    }
}

/// One labelled fact in a panel. `tone` only colours it; it never adds a claim.
struct PanelFact: Equatable, Identifiable {
    enum Tone: Equatable { case normal, good, caution, bad, missing }
    let label: String
    let value: String
    var tone: Tone = .normal
    var id: String { label }
}

/// Pure summaries, so the panels can be tested without drawing anything.
enum ProfilePanelFacts {
    static func route(
        draft: ProfileDraft,
        proxy: ProxyView?,
        identity: GeoIdentity?,
        isRunning: Bool,
        exitRoute: ExitRoute?,
        lastProxyTest: ProxyTestReport?
    ) -> [PanelFact] {
        var facts: [PanelFact] = []
        if let proxy {
            facts.append(PanelFact(label: "Proxy", value: "\(proxy.name) · \(proxy.kind.rawValue)://\(proxy.host):\(proxy.port)"))
        } else {
            facts.append(PanelFact(label: "Proxy", value: "Direct (no proxy)", tone: .caution))
        }
        if isRunning {
            if let exitRoute {
                facts.append(PanelFact(label: "Exit IP", value: exitRoute.label, tone: .good))
            } else {
                facts.append(PanelFact(label: "Exit IP", value: "Not observed yet", tone: .missing))
            }
        }
        if let proxy {
            if let t = lastProxyTest {
                let where_ = t.egress.map { e in [e.ip, e.city, e.country].compactMap { $0 }.joined(separator: " · ") }
                facts.append(PanelFact(
                    label: "Last proxy test",
                    value: t.ok ? "Passed\(where_.map { " · \($0)" } ?? "") · \(t.totalMs) ms" : "Failed · \(t.message)",
                    tone: t.ok ? .good : .bad
                ))
            } else {
                facts.append(PanelFact(label: "Last proxy test", value: "Not tested in this session", tone: .missing))
            }
            if let expected = proxy.expectedCountry, !expected.isEmpty {
                facts.append(PanelFact(label: "Expected country", value: expected))
            }
        }
        let required = draft.proxyId != nil ? true : draft.proxyRequired
        facts.append(PanelFact(
            label: "Direct launch",
            value: required ? "Blocked (proxy required)" : "Allowed",
            tone: required ? .good : .normal
        ))
        if let identity {
            facts.append(PanelFact(label: "Identity", value: "\(identity.timezone) · \(identity.language) · \(identity.claimedOs.label)"))
        } else {
            facts.append(PanelFact(label: "Identity", value: "None attached"))
        }
        // An attached identity wins at launch, so show what will actually apply.
        let tz = identity?.timezone ?? draft.settings.timezone
        let lang = identity?.languages.joined(separator: ",") ?? draft.settings.acceptLanguages
        facts.append(PanelFact(label: "Timezone", value: tz ?? "This Mac's", tone: tz == nil ? .missing : .normal))
        facts.append(PanelFact(label: "Languages", value: lang ?? "This Mac's", tone: lang == nil ? .missing : .normal))
        if draft.settings.autoAdjustFromProxyGeo {
            facts.append(PanelFact(label: "Sync to proxy", value: "Timezone and language follow the proxy's country"))
        }
        return facts
    }

    static func device(settings s: BrowserSettings, identity: GeoIdentity?, fingerprint: FingerprintReport?) -> [PanelFact] {
        var facts: [PanelFact] = []
        if let os = identity?.claimedOs {
            facts.append(PanelFact(label: "Claimed OS", value: os.label))
        }
        facts.append(PanelFact(
            label: "User agent",
            value: s.userAgent?.isEmpty == false ? s.userAgent! : "Browser default",
            tone: s.userAgent?.isEmpty == false ? .normal : .missing
        ))
        let gpu = [s.webglVendor, s.webglRenderer].compactMap { $0?.isEmpty == false ? $0 : nil }.joined(separator: " · ")
        facts.append(PanelFact(label: "GPU (WebGL)", value: gpu.isEmpty ? "Not overridden" : gpu, tone: gpu.isEmpty ? .missing : .normal))
        let compute = [s.hardwareConcurrency.map { "\($0) cores" }, s.deviceMemory.map { "\($0) GB" }].compactMap { $0 }
        facts.append(PanelFact(label: "Compute", value: compute.isEmpty ? "Not overridden" : compute.joined(separator: " · "),
                               tone: compute.isEmpty ? .missing : .normal))
        if let w = s.screenWidth, let h = s.screenHeight {
            facts.append(PanelFact(label: "Screen", value: "\(w) × \(h)"))
        } else {
            facts.append(PanelFact(label: "Screen", value: "This Mac's", tone: .missing))
        }
        let noise = [s.canvasNoise, s.audioNoise, s.clientRectsNoise, s.mediaDevicesSpoof].filter { $0 }.count
        facts.append(PanelFact(label: "Privacy noise", value: noise == 0 ? "Off" : "On (\(noise) of 4)", tone: noise == 0 ? .caution : .normal))
        facts.append(PanelFact(label: "Automation", value: s.hideAutomation ? "Hidden" : "Visible to pages", tone: s.hideAutomation ? .good : .caution))
        if let fp = fingerprint {
            if !fp.verified {
                facts.append(PanelFact(label: "Live check", value: "Could not reach the browser", tone: .missing))
            } else if fp.fatalCount + fp.warningCount == 0 {
                facts.append(PanelFact(label: "Live check", value: "Matches these settings", tone: .good))
            } else {
                facts.append(PanelFact(label: "Live check", value: "\(fp.fatalCount) serious · \(fp.warningCount) warnings",
                                       tone: fp.fatalCount > 0 ? .bad : .caution))
            }
        } else {
            facts.append(PanelFact(label: "Live check", value: "Not run (needs a running browser)", tone: .missing))
        }
        return facts
    }

    struct Health: Equatable {
        /// nil until a setup check has run.
        let score: Int?
        let band: CoherenceBand?
        let summary: String
        let findings: [CoherenceAuditFinding]
        let autoFixable: Int
    }

    static func health(_ report: CoherenceReport?) -> Health {
        guard let r = report else {
            return Health(score: nil, band: nil,
                          summary: "No setup check yet. Run one to score this profile.",
                          findings: [], autoFixable: 0)
        }
        let n = r.auditFindings.count
        let summary = n == 0
            ? "No findings."
            : "\(n) finding\(n == 1 ? "" : "s")\(r.autoFixableCount > 0 ? ", \(r.autoFixableCount) fixable in one click" : "")."
        return Health(score: Int(r.score.rounded()), band: r.band, summary: summary,
                      findings: r.auditFindings, autoFixable: r.autoFixableCount)
    }
}

/// The trailing drawer on a profile: Route, Device and Health.
struct ProfileSidePanelView: View {
    @Bindable var model: AppModel
    let profileId: String
    @Binding var panel: ProfileSidePanel?
    @Binding var draft: ProfileDraft
    let isRunning: Bool
    let onOpenTab: (ProfileDetailTab) -> Void
    let onFixAll: () -> Void

    private var proxy: ProxyView? { draft.proxyId.flatMap { id in model.proxies.first { $0.id == id } } }
    private var identity: GeoIdentity? { draft.identityId.flatMap { id in model.identities.first { $0.id == id } } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Profile settings")
                    .font(Typo.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                Spacer()
                Button { panel = nil } label: { Image(systemName: "xmark") }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.textDim)
                    .accessibilityLabel("Close profile settings")
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 16)
            .padding(.top, 14)
            .padding(.bottom, 10)
            Picker("Panel", selection: Binding(get: { panel ?? .route }, set: { panel = $0 })) {
                ForEach(ProfileSidePanel.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 16)
            .padding(.bottom, 12)
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    switch panel ?? .route {
                    case .route: routePanel
                    case .device: devicePanel
                    case .health: healthPanel
                    }
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .frame(width: 320)
        .frame(maxHeight: .infinity)
        .background(Palette.panel)
        .overlay(alignment: .leading) { Rectangle().fill(Palette.stroke).frame(width: 1) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Profile settings, \((panel ?? .route).title)")
    }

    // MARK: Route

    @ViewBuilder
    private var routePanel: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Proxy").font(Typo.small).foregroundStyle(Palette.textDim)
                Spacer()
                if isRunning {
                    Text("Locked while running").font(Typo.small).foregroundStyle(Palette.textFaint)
                }
            }
            Picker("Proxy", selection: $draft.proxyId) {
                Text("Direct (no proxy)").tag(String?.none)
                ForEach(model.proxies) { Text($0.name).tag(String?.some($0.id)) }
            }
            .labelsHidden()
            .disabled(isRunning)
            .accessibilityLabel("Proxy")
        }
        Toggle("Require proxy (block direct launch)", isOn: Binding(
            get: { draft.proxyId != nil ? true : draft.proxyRequired },
            set: { draft.proxyRequired = $0 }
        ))
        .disabled(draft.proxyId != nil || isRunning)
        .help(draft.proxyId != nil ? "Always on while a proxy is attached." : "Refuse to launch without a proxy.")
        Toggle("Sync timezone & language to proxy", isOn: $draft.settings.autoAdjustFromProxyGeo)
        VStack(alignment: .leading, spacing: 6) {
            Text("Geo identity").font(Typo.small).foregroundStyle(Palette.textDim)
            Picker("Geo identity", selection: $draft.identityId) {
                Text("None").tag(String?.none)
                ForEach(model.identities) { Text("\($0.timezone) · \($0.language)").tag(String?.some($0.id)) }
            }
            .labelsHidden()
            .accessibilityLabel("Geo identity")
        }
        Divider()
        facts(ProfilePanelFacts.route(
            draft: draft, proxy: proxy, identity: identity, isRunning: isRunning,
            exitRoute: isRunning ? model.exitRoute(profileId: profileId) : nil,
            lastProxyTest: draft.proxyId.flatMap { model.proxyTestReports[$0] }
        ))
        if let proxyId = draft.proxyId {
            Button("Test proxy") { Task { _ = await model.testProxy(id: proxyId) } }
                .buttonStyle(SlabButtonStyle())
                .disabled(!model.serverState.isRunning)
        }
    }

    // MARK: Device

    @ViewBuilder
    private var devicePanel: some View {
        facts(ProfilePanelFacts.device(settings: draft.settings, identity: identity, fingerprint: model.fingerprints[profileId]))
        HStack(spacing: 8) {
            Button("Edit device settings") { onOpenTab(.browser) }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            if isRunning {
                Button(model.checkingFingerprint.contains(profileId) ? "Checking…" : "Check live") {
                    Task { await model.inspectFingerprint(profileId: profileId) }
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(model.checkingFingerprint.contains(profileId))
            }
        }
    }

    // MARK: Health

    @ViewBuilder
    private var healthPanel: some View {
        let h = ProfilePanelFacts.health(model.coherenceReports[profileId])
        let checking = model.checkingCoherence.contains(profileId)
        VStack(alignment: .leading, spacing: 4) {
            if let score = h.score, let band = h.band {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text("\(score)")
                        .font(.system(size: 34, weight: .semibold, design: .rounded))
                        .foregroundStyle(bandColor(band))
                    Text("/ 100").font(Typo.body).foregroundStyle(Palette.textDim)
                    Text(band.label).font(Typo.body.weight(.semibold)).foregroundStyle(bandColor(band))
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Setup score \(score) out of 100, \(band.label)")
            } else {
                Text("Not checked").font(.system(size: 22, weight: .semibold)).foregroundStyle(Palette.textDim)
            }
            Text(h.summary).font(Typo.small).foregroundStyle(Palette.textDim)
        }
        HStack(spacing: 8) {
            Button(checking ? "Checking…" : (h.score == nil ? "Run setup check" : "Re-check")) {
                Task { await model.auditCoherence(profileId: profileId) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            .disabled(checking || !model.serverState.isRunning)
            if h.autoFixable > 0 {
                Button("Apply \(h.autoFixable) fix\(h.autoFixable == 1 ? "" : "es")…") { onFixAll() }
                    .buttonStyle(SlabButtonStyle())
                    .disabled(isRunning)
                    .help(isRunning ? "Stop the browser to apply fixes." : "Preview and apply the one-click fixes.")
            }
        }
        if !h.findings.isEmpty {
            Divider()
            ForEach(h.findings.prefix(6)) { f in
                HStack(alignment: .top, spacing: 8) {
                    Circle().fill(severityColor(f.severity)).frame(width: 7, height: 7).padding(.top, 5)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.title).font(Typo.small.weight(.medium)).foregroundStyle(Palette.text)
                        if f.autoFixable {
                            Text("Fixable in one click").font(Typo.small).foregroundStyle(Palette.textFaint)
                        }
                    }
                }
            }
            if h.findings.count > 6 {
                Text("\(h.findings.count - 6) more in Checks").font(Typo.small).foregroundStyle(Palette.textFaint)
            }
        }
        Button("Open Checks") { onOpenTab(.fingerprint) }
            .buttonStyle(.link)
    }

    // MARK: Helpers

    private func facts(_ items: [PanelFact]) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            ForEach(items) { fact in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(fact.label)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 104, alignment: .leading)
                    Text(fact.value)
                        .font(Typo.small.weight(fact.tone == .missing ? .regular : .medium))
                        .foregroundStyle(toneColor(fact.tone))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private func toneColor(_ t: PanelFact.Tone) -> Color {
        switch t {
        case .normal: Palette.text
        case .good: Palette.live
        case .caution: Palette.starting
        case .bad: Palette.failed
        case .missing: Palette.textFaint
        }
    }

    private func bandColor(_ b: CoherenceBand) -> Color {
        switch b {
        case .ready: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        }
    }

    private func severityColor(_ s: String) -> Color {
        switch s.lowercased() {
        case "fatal", "critical", "high", "veto": Palette.failed
        case "warning", "medium", "caution": Palette.starting
        default: Palette.textFaint
        }
    }
}
