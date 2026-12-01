//
//  ProfileDetailView.swift
//  Hollow
//
//  The settings form, plus Launch and Stop.
//
//  The form edits a local draft and only writes on Save. Two reasons: the
//  server applies a spec as a whole replacement rather than a merge, so a
//  half-finished edit would otherwise be flushed field by field; and a text
//  field mid-sentence should not be able to rename a profile out from under
//  the sidebar.
//

import SwiftUI

enum ProfileDetailTab: String, Hashable, CaseIterable {
    case overview, agent, browser, cookies, fingerprint

    var title: String {
        switch self {
        case .overview: "Overview"
        case .agent: "Agent"
        case .browser: "Browser"
        case .cookies: "Cookies"
        // Case name kept for stored state and tests; the tab holds the
        // coherence audit and the live fingerprint check.
        case .fingerprint: "Checks"
        }
    }

    var icon: String {
        switch self {
        case .overview: "square.grid.2x2"
        case .agent: "brain.head.profile"
        case .browser: "slider.horizontal.3"
        case .cookies: "birthday.cake"
        case .fingerprint: "checkmark.shield"
        }
    }
}

struct ProfileDetailView: View {
    @Bindable var model: AppModel
    let profileId: String
    private let initialTab: ProfileDetailTab

    @State private var draft: ProfileDraft?
    @State private var showingDeleteConfirm = false
    @State private var showingDiscardConfirm = false
    @State private var showingFixAllPreview = false
    @State private var showIdentifiers = false
    @State private var tab: ProfileDetailTab
    /// Route / Device / Health drawer; nil is closed.
    @State private var sidePanel: ProfileSidePanel?
    @SceneStorage("hollow.profileTab") private var savedTab = ProfileDetailTab.overview.rawValue

    init(model: AppModel, profileId: String, initialTab: ProfileDetailTab = .overview, initialPanel: ProfileSidePanel? = nil) {
        self.model = model
        self.profileId = profileId
        self.initialTab = initialTab
        _tab = State(initialValue: initialTab)
        _sidePanel = State(initialValue: initialPanel)
        if let existing = model.profiles.first(where: { $0.id == profileId }) {
            _draft = State(initialValue: ProfileDraft(profile: existing))
        } else {
            _draft = State(initialValue: nil)
        }
    }

    private var profile: Profile? { model.profiles.first { $0.id == profileId } }
    private var isRunning: Bool { model.running[profileId] != nil }
    private var isBusy: Bool { model.busy.contains(profileId) }
    private var isDirty: Bool {
        guard let draft, let profile else { return false }
        return draft != ProfileDraft(profile: profile)
    }

    var body: some View {
        Group {
            if let draft, let profile, draft.id == profile.id {
                content(draft: Binding(get: { self.draft ?? draft }, set: { self.draft = $0 }), profile: profile)
            } else if profile != nil {
                VStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Loading profile settings…")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                missing
            }
        }
        .task(id: profileId) {
            reload()
            if model.pendingOpenProfileAgent == profileId {
                tab = .agent
                model.pendingOpenProfileAgent = nil
            } else if initialTab == .overview, let restored = ProfileDetailTab(rawValue: savedTab) {
                // Reopen on the tab you were last using.
                tab = restored
            } else {
                tab = initialTab
            }
            await model.syncRunningFromServer()
            if isRunning && CookiesBackend.ready && model.cookies[profileId] == nil {
                await model.loadCookies(profileId: profileId, silent: true)
            }
        }
        .task(id: "\(profileId)-\(isRunning)") {
            if isRunning && CookiesBackend.ready && model.cookies[profileId] == nil {
                await model.loadCookies(profileId: profileId, silent: true)
            }
        }
        .onChange(of: tab) { _, newTab in
            savedTab = newTab.rawValue
            if newTab == .cookies && CookiesBackend.ready {
                Task { await model.loadCookies(profileId: profileId, silent: true) }
            }
        }
        // A refresh that changed this profile must be reflected, but not while
        // the user is mid-edit — that would wipe what they were typing.
        .onChange(of: model.profileTabRequest) { _, request in
            guard let request else { return }
            model.profileTabRequest = nil
            tab = request
        }
        .onChange(of: model.deleteRequestProfileId) { _, request in
            guard request == profileId else { return }
            model.deleteRequestProfileId = nil
            showingDeleteConfirm = true
        }
        .onChange(of: model.profiles) { _, _ in
            if !isDirty { reload() }
        }
        .onChange(of: isDirty) { _, dirty in
            model.noteProfileDraftDirty(
                profileId: profileId,
                dirty: dirty,
                spec: (dirty && draft?.isValid == true) ? draft?.spec : nil
            )
        }
        .onChange(of: draft) { _, nextDraft in
            let dirty = nextDraft != nil && profile != nil && nextDraft != ProfileDraft(profile: profile!)
            model.noteProfileDraftDirty(
                profileId: profileId,
                dirty: dirty,
                spec: (dirty && nextDraft?.isValid == true) ? nextDraft?.spec : nil
            )
        }
        .onChange(of: profileId) { oldId, _ in
            model.noteProfileDraftDirty(profileId: oldId, dirty: false)
        }
        .onChange(of: model.pendingOpenProfileAgent) { _, pendingId in
            guard pendingId == profileId else { return }
            tab = .agent
            model.pendingOpenProfileAgent = nil
        }
    }

    private var missing: some View {
        EmptyState(
            icon: "person.slash",
            title: "Profile not found",
            message: "It may have been deleted. Pick another profile from the sidebar, or create a new one.",
            primaryTitle: model.serverState.isRunning ? "Create profile" : nil,
            primaryAction: model.serverState.isRunning ? { model.requestCreateProfile() } : nil
        )
    }

    private func reload() {
        if let profile {
            draft = ProfileDraft(profile: profile)
        }
    }

    // MARK: - Layout

    private func subnavItems(draft: ProfileDraft) -> [SubnavTabItem<ProfileDetailTab>] {
        let cookieCount = model.cookies[profileId]?.count
        let fpReport = model.fingerprints[profileId]
        let hasLiveAgent = model.agentTasks.contains { $0.profileId == profileId && $0.isLive }
        return ProfileDetailTab.allCases.map { item in
            switch item {
            case .overview:
                return SubnavTabItem(tab: item, title: item.title, icon: item.icon)
            case .agent:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: hasLiveAgent ? "LIVE" : nil,
                    badgeTint: Palette.live
                )
            case .browser:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: draft.settings.hasHardwareFootprint ? "CUSTOM" : nil,
                    badgeTint: Palette.accent
                )
            case .cookies:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: cookieCount.flatMap { $0 > 0 ? "\($0)" : nil },
                    badgeTint: Palette.textDim
                )
            case .fingerprint:
                let summary = ChecksSummary(coherence: model.coherenceReports[profileId], fingerprint: fpReport)
                let badge = summary.badge
                let fpTint: Color = switch badge?.tone {
                case .good: Palette.live
                case .warning: Palette.starting
                case .bad: Palette.failed
                case .neutral, nil: Palette.textDim
                }
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: badge?.text,
                    badgeTint: fpTint
                )
            }
        }
    }

    private func tabAccessibilityLabel(_ item: SubnavTabItem<ProfileDetailTab>) -> String {
        switch item.tab {
        case .overview:
            return item.title
        case .agent:
            return item.badge == nil ? item.title : "Agent, live task"
        case .browser:
            return item.badge == nil ? item.title : "Browser, custom footprint"
        case .cookies:
            guard let count = item.badge else { return item.title }
            return "Cookies, \(count)"
        case .fingerprint:
            return ChecksSummary(
                coherence: model.coherenceReports[profileId],
                fingerprint: model.fingerprints[profileId]
            ).accessibilityLabel
        }
    }

    /// Opens (or switches, or closes) the Route / Device / Health drawer.
    private var sidePanelSwitcher: some View {
        HStack(spacing: 2) {
            ForEach(ProfileSidePanel.allCases) { p in
                let isOn = sidePanel == p
                Button {
                    sidePanel = isOn ? nil : p
                } label: {
                    Label(p.title, systemImage: p.icon)
                        .font(Typo.small.weight(isOn ? .semibold : .medium))
                        .foregroundStyle(isOn ? Palette.text : Palette.textDim)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(RoundedRectangle(cornerRadius: 6).fill(isOn ? Palette.elevated : Color.clear))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(isOn ? "Close \(p.title)" : "Show \(p.title)")
                .accessibilityLabel("\(p.title) panel")
                .accessibilityAddTraits(isOn ? [.isSelected] : [])
            }
        }
        .padding(.trailing, 12)
    }

    /// Every profile tab stays visible, so Cookies (and Agent, Browser, Checks)
    /// can be found without opening a menu. A dropdown here hid them.
    private func profileTabs(draft: ProfileDraft) -> some View {
        SubnavTabBar(
            items: subnavItems(draft: draft),
            selection: $tab,
            accessibilityLabel: tabAccessibilityLabel
        )
    }

    private func content(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        let proxyName: String? = draft.wrappedValue.proxyId.flatMap { pid in
            model.proxies.first(where: { $0.id == pid })?.name
        }
        return VStack(spacing: 0) {
            ProfileHeader(
                profile: profile,
                draft: draft.wrappedValue,
                proxyName: proxyName,
                proxyId: draft.wrappedValue.proxyId,
                isRunning: isRunning,
                debugPort: model.running[profileId],
                isBusy: isBusy,
                isDirty: isDirty,
                serverUp: model.serverState.isRunning,
                onLaunch: { themed in
                    Task {
                        if isDirty {
                            guard await model.save(profileId: profileId, spec: draft.wrappedValue.spec) else { return }
                        }
                        await model.launch(profileId: profileId, themed: themed)
                    }
                },
                onStop: { Task { await model.stop(profileId: profileId) } },
                onSave: { Task { await model.save(profileId: profileId, spec: draft.wrappedValue.spec) } },
                onRevert: { showingDiscardConfirm = true },
                onVerify: {
                    tab = .fingerprint
                    Task { await model.inspectFingerprint(profileId: profileId) }
                },
                onDuplicate: { Task { await model.duplicateProfile(id: profileId) } },
                onDelete: { showingDeleteConfirm = true },
                launchProgress: model.launchProgress[profileId],
                exitRoute: isRunning ? model.exitRoute(profileId: profileId) : nil
            )

            HStack(spacing: 0) {
                profileTabs(draft: draft.wrappedValue)
                sidePanelSwitcher
            }
            .background(Palette.panel)

            HStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    switch tab {
                    case .overview:
                        checksSummaryCard
                        footprintSummaryCard(draft: draft)
                        TwoColumnRow {
                            identityCard(draft: draft)
                        } trailing: {
                            attachmentsAndNetworkCard(draft: draft)
                        }
                        TwoColumnRow {
                            advancedCard(profile: profile)
                        } trailing: {
                            identifiersCard(profile: profile)
                        }
                    case .agent:
                        ProfileAgentPane(model: model, profileId: profileId)
                    case .browser:
                        hardwareFootprintCard(draft: draft)
                        TwoColumnRow {
                            userAgentCard(draft: draft)
                        } trailing: {
                            windowCard(draft: draft)
                        }
                        TwoColumnRow {
                            browserCard(draft: draft)
                        } trailing: {
                            extensionsCard(draft: draft)
                        }
                    case .cookies:
                        // Closures remain gated on CookiesBackend.ready so a
                        // temporary flip to false cannot fire network calls.
                        CookiesView(
                            profileId: profileId,
                            isRunning: isRunning,
                            isLoading: CookiesBackend.ready && model.loadingCookies.contains(profileId),
                            isImporting: CookiesBackend.ready && model.importingCookies.contains(profileId),
                            cookies: CookiesBackend.ready ? (model.cookies[profileId] ?? []) : [],
                            importResult: CookiesBackend.ready ? model.lastImportResult[profileId] : nil,
                            onLoad: {
                                guard CookiesBackend.ready else { return }
                                Task { await model.loadCookies(profileId: profileId) }
                            },
                            onImport: { data in
                                guard CookiesBackend.ready else { return }
                                Task { await model.importCookies(profileId: profileId, fileData: data) }
                            },
                            onDelete: { name, domain in
                                guard CookiesBackend.ready else { return }
                                Task { await model.deleteCookie(profileId: profileId, name: name, domain: domain) }
                            },
                            onClear: {
                                guard CookiesBackend.ready else { return }
                                Task { await model.clearCookies(profileId: profileId) }
                            },
                            onExport: { format in
                                guard CookiesBackend.ready else { return nil }
                                return await model.exportCookies(profileId: profileId, format: format)
                            },
                            onLaunchAndLoad: {
                                Task {
                                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                                    await model.launch(profileId: profileId, themed: themed)
                                    if model.running[profileId] != nil {
                                        await model.loadCookies(profileId: profileId)
                                    }
                                }
                            }
                        )
                        .id(profileId)
                    case .fingerprint:
                        FingerprintView(
                            profileId: profileId,
                            isRunning: isRunning,
                            isChecking: model.checkingFingerprint.contains(profileId),
                            report: model.fingerprints[profileId],
                            onCheck: { Task { await model.inspectFingerprint(profileId: profileId) } },
                            onOpenBrowserSettings: { tab = .browser },
                            coherence: model.coherenceReports[profileId],
                            isCheckingCoherence: model.checkingCoherence.contains(profileId),
                            isFixingCoherence: model.fixingCoherence.contains(profileId),
                            lastCoherenceFix: model.lastCoherenceFixes[profileId],
                            isPurgingWaf: model.purgingWafTokens.contains(profileId),
                            onAuditCoherence: { Task { await model.auditCoherence(profileId: profileId) } },
                            onFixCoherence: { showingFixAllPreview = true },
                            onFixFinding: { finding in
                                Task {
                                    if let fixed = await model.fixCoherence(profileId: profileId, finding: finding) {
                                        draft.wrappedValue = ProfileDraft(profile: fixed.profile)
                                    }
                                }
                            },
                            fixingFindingId: model.fixingCoherenceFinding[profileId],
                            fixDisabledReason: coherenceFixBlocker,
                            onPurgeWafTokens: { Task { await model.purgeWafTokens(profileId: profileId) } }
                        )
                    }
                }
                .padding(18)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            if sidePanel != nil {
                ProfileSidePanelView(
                    model: model,
                    profileId: profileId,
                    panel: $sidePanel,
                    draft: draft,
                    isRunning: isRunning,
                    onOpenTab: { tab = $0 },
                    onFixAll: { showingFixAllPreview = true }
                )
                .transition(.move(edge: .trailing))
            }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Intentionally no full-pane .contentShape: with a custom titlebar it
        // competed with header/subnav controls for mouseDown delivery.
        .confirmationDialog(
            "Delete \(profile.name)?",
            isPresented: $showingDeleteConfirm,
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                Task { await model.deleteProfile(id: profileId) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This removes the profile and its settings. Its browser and proxy endpoint are stopped first — a delete that could not stop them is refused rather than leaving them running.")
        }
        .confirmationDialog(
            "Apply \(fixAllFindings.count) fix\(fixAllFindings.count == 1 ? "" : "es")?",
            isPresented: $showingFixAllPreview,
            titleVisibility: .visible
        ) {
            Button("Apply fixes") {
                Task {
                    if let fixed = await model.fixCoherence(profileId: profileId) {
                        self.draft = ProfileDraft(profile: fixed.profile)
                    }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(fixAllPreviewText)
        }
        .confirmationDialog(
            "Discard unsaved changes?",
            isPresented: $showingDiscardConfirm,
            titleVisibility: .visible
        ) {
            Button("Discard changes", role: .destructive) { reload() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The profile will return to its last saved settings.")
        }
    }

    // MARK: - Cards

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa", "#f472b6",
    ]

    /// The latest check results on the Overview, so a user meets them without
    /// opening the last tab. Running the audit doesn't need a live browser.
    private var checksSummaryCard: some View {
        let coherence = model.coherenceReports[profileId]
        let fingerprint = model.fingerprints[profileId]
        let isChecking = model.checkingCoherence.contains(profileId)
        let isFixing = model.fixingCoherence.contains(profileId)
        let serverUp = model.serverState.isRunning
        let fixBlocker = coherenceFixBlocker
        let fixingFindingId = model.fixingCoherenceFinding[profileId]
        let tint: Color = switch coherence?.band {
        case .ready: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        case nil: Palette.textDim
        }
        let summary = ChecksSummary(coherence: coherence, fingerprint: fingerprint)
        let title = summary.setupTitle
        var details: [String] = [summary.setupDetail]
        if let coherence, coherence.autoFixableCount > 0 {
            details.append("\(coherence.autoFixableCount) can be fixed automatically")
        }
        let liveTint: Color = switch summary.live {
        case .notRun: Palette.textDim
        case .coherent: Palette.live
        case let .findings(_, fatal): fatal ? Palette.failed : Palette.starting
        }
        let findings = (coherence?.auditFindings ?? []).sorted {
            Self.severityRank($0.severity) < Self.severityRank($1.severity)
        }
        let top = Array(findings.prefix(2))
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Checks")
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .center, spacing: 14) {
                    ZStack {
                        Circle().stroke(Palette.stroke, lineWidth: 5)
                        if let coherence {
                            Circle()
                                .trim(from: 0, to: max(0.02, min(1, coherence.score / 100)))
                                .stroke(tint, style: StrokeStyle(lineWidth: 5, lineCap: .round))
                                .rotationEffect(.degrees(-90))
                            Text(String(format: "%.0f", coherence.score))
                                .font(Typo.value.monospacedDigit())
                                .foregroundStyle(Palette.text)
                        } else {
                            Image(systemName: "checkmark.shield")
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    .frame(width: 52, height: 52)
                    .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(title)
                            .font(Typo.title)
                            .foregroundStyle(coherence == nil ? Palette.text : tint)
                        Text(details.joined(separator: " · "))
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                    Spacer(minLength: 12)
                    if let coherence, coherence.autoFixableCount > 0 {
                        Button {
                            showingFixAllPreview = true
                        } label: {
                            Label(isFixing && fixingFindingId == nil ? "Fixing…" : "Fix \(coherence.autoFixableCount)", systemImage: "wand.and.stars")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                        .disabled(isFixing || isChecking || fixBlocker != nil)
                        .help(fixBlocker ?? "Apply all the automatic fixes to this profile's settings")
                        .accessibilityLabel("Fix all \(coherence.autoFixableCount) fixable findings")
                    }
                    Button(isChecking ? "Checking…" : (coherence == nil ? "Run checks" : "Check again")) {
                        Task { await model.auditCoherence(profileId: profileId) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: coherence == nil ? Palette.accent : Palette.text, filled: coherence == nil, compact: true))
                    .disabled(isChecking || isFixing || !serverUp)
                    .help(serverUp ? "Run the checks for this profile" : "Start the server to run checks")
                    Button("Open Checks") { tab = .fingerprint }
                        .buttonStyle(SlabButtonStyle(compact: true))
                        .help("Open the Checks tab for every finding")
                }
                Rectangle().fill(Palette.stroke).frame(height: 1)
                HStack(spacing: 8) {
                    StatusDot(color: liveTint, size: 7)
                        .accessibilityHidden(true)
                    Text(summary.liveTitle)
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                    Text(summary.liveDetail)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(2)
                }
                .accessibilityElement(children: .combine)
                if !top.isEmpty {
                    Rectangle().fill(Palette.stroke).frame(height: 1)
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(top) { finding in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                HStack(alignment: .firstTextBaseline, spacing: 10) {
                                    StatusDot(color: Self.severityColor(finding.severity), size: 7)
                                        .accessibilityHidden(true)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(finding.title)
                                            .font(Typo.body.weight(.medium))
                                            .foregroundStyle(Palette.text)
                                        Text(finding.detail)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(2)
                                        if !finding.autoFixable {
                                            Text("How to fix: \(CheckWording.manualFix(id: finding.id, category: finding.category))")
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(2)
                                        }
                                    }
                                }
                                .accessibilityElement(children: .combine)
                                Spacer(minLength: 8)
                                if finding.autoFixable {
                                    FindingFixButton(
                                        finding: finding,
                                        isFixingThis: fixingFindingId == finding.id,
                                        busy: isFixing || isChecking,
                                        disabledReason: fixBlocker,
                                        action: {
                                            Task {
                                                if let fixed = await model.fixCoherence(profileId: profileId, finding: finding) {
                                                    draft = ProfileDraft(profile: fixed.profile)
                                                }
                                            }
                                        }
                                    )
                                }
                            }
                        }
                        if findings.count > top.count {
                            Text("\(findings.count - top.count) more in Checks")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }
                }
            }
            .padding(16)
            .background(Palette.raised)
            .background(tint.opacity(coherence == nil ? 0 : 0.08))
            .overlay(shape.strokeBorder(coherence == nil ? Palette.stroke : tint.opacity(0.4), lineWidth: 1))
            .clipShape(shape)
        }
    }

    private var fixAllFindings: [CoherenceAuditFinding] {
        (model.coherenceReports[profileId]?.auditFindings ?? []).filter(\.autoFixable)
    }

    /// What "Fix all" is about to change, shown before it runs.
    private var fixAllPreviewText: String {
        let lines = fixAllFindings.map { finding in
            "• \(finding.title)" + (finding.fixAction.map { ": \($0)" } ?? "")
        }
        return (lines + ["", "This changes the profile's saved settings. You can undo it from the message that follows."])
            .joined(separator: "\n")
    }

    /// Why fixes can't run right now, or nil when they can. Fixing replaces the
    /// profile's saved settings and the draft, so unsaved edits block it.
    private var coherenceFixBlocker: String? {
        if !model.serverState.isRunning { return "Start the server to apply fixes" }
        if let draft, let profile, draft != ProfileDraft(profile: profile) {
            return "Save or discard your changes first; fixing replaces the profile's settings"
        }
        return nil
    }

    /// Fatal first, then warnings, then anything else.
    private static func severityRank(_ severity: String) -> Int {
        switch severity {
        case "fatal": 0
        case "warning": 1
        default: 2
        }
    }

    private static func severityColor(_ severity: String) -> Color {
        switch severity {
        case "fatal": Palette.failed
        case "warning": Palette.starting
        default: Palette.accent
        }
    }

    private func footprintSummaryCard(draft: Binding<ProfileDraft>) -> some View {
        let s = draft.wrappedValue.settings
        let columns = [GridItem(.adaptive(minimum: 210), spacing: 10)]
        let osPlatform: String = {
            if let ua = s.userAgent?.lowercased(), !ua.isEmpty {
                if ua.contains("android") { return "Android · UA override" }
                if ua.contains("iphone") || ua.contains("ipad") { return "iOS · UA override" }
                if ua.contains("windows") { return "Windows · UA override" }
                if ua.contains("macintosh") || ua.contains("mac os x") {
                    return "macOS · UA override"
                }
                if ua.contains("linux") { return "Linux · UA override" }
                return "Custom user agent"
            }
            return "Browser default"
        }()
        let gpuSummary: String = {
            if let r = s.webglRenderer, !r.isEmpty {
                return r
            }
            return "Renderer not overridden"
        }()
        let cpuRamSummary: String = {
            let cores = s.hardwareConcurrency.map { "\($0) cores" } ?? "Default cores"
            let mem = s.deviceMemory.map { "\($0) GB RAM" } ?? "Default memory"
            return "\(cores) · \(mem)"
        }()
        let screenSummary: String = {
            if s.screenWidth != nil || s.screenHeight != nil {
                let width = s.screenWidth.map { String($0) } ?? "Default"
                let height = s.screenHeight.map { String($0) } ?? "Default"
                return "\(width) × \(height)"
            }
            return "Browser default"
        }()
        let noiseSummary: String = {
            var enabled: [String] = []
            if s.canvasNoise { enabled.append("Canvas") }
            if s.audioNoise { enabled.append("Audio") }
            if s.clientRectsNoise { enabled.append("Rects") }
            if s.mediaDevicesSpoof { enabled.append("Media") }
            return enabled.isEmpty ? "Noise overrides off" : "Noise: \(enabled.joined(separator: " + "))"
        }()

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                SectionLabel(text: "Configured footprint")
                if s.hasHardwareFootprint {
                    PillBadge(text: "CUSTOM OVERRIDES", tint: Palette.accent)
                } else {
                    PillBadge(text: "NO HARDWARE OVERRIDES", tint: Palette.textDim)
                }
            }
            Text("These are draft settings, not a measurement of the running browser. Use the Checks tab to inspect a live browser.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button {
                    randomizeHardwareFootprint(draft: draft)
                } label: {
                    Label("Randomize Common", systemImage: "dice")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .help("Pick a coherent common crowd fingerprint (UA, WebGL GPU, CPU/RAM, screen & noise seed)")

                Button {
                    tab = .browser
                } label: {
                    Label("Browser settings", systemImage: "slider.horizontal.3")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
            }

            LazyVGrid(columns: columns, spacing: 10) {
                MetricTile(
                    icon: "desktopcomputer",
                    label: "User agent",
                    value: osPlatform,
                    detail: s.userAgent?.isEmpty == false ? s.userAgent : "No user-agent override",
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "cpu",
                    label: "CPU & Memory",
                    value: cpuRamSummary,
                    detail: "Configured overrides",
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "cube.transparent",
                    label: "WebGL GPU",
                    value: (s.webglVendor?.isEmpty == false ? s.webglVendor : nil) ?? "Vendor not overridden",
                    detail: gpuSummary,
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "display",
                    label: "Display & noise",
                    value: screenSummary,
                    detail: noiseSummary,
                    tint: s.canvasNoise ? Palette.live : Palette.textDim
                )
            }
        }
    }

    private func identityCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Profile")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Name") {
                        MonoField(placeholder: "Profile name", text: draft.name, mono: false)
                            .frame(maxWidth: 280)
                            .accessibilityLabel("Profile name")
                    }
                    FieldRow(label: "Folder") {
                        MonoField(placeholder: "Unfiled (no folder)", text: draft.folderText, mono: false)
                            .frame(maxWidth: 280)
                            .accessibilityLabel("Profile folder")
                            .help("One level of folders to group profiles in the sidebar and All profiles. Leave blank for Unfiled.")
                    }
                    FieldRow(label: "Tags") {
                        MonoField(placeholder: "No tags (comma-separated)", text: draft.tagsText, mono: false)
                            .frame(maxWidth: 280)
                            .accessibilityLabel("Profile tags, comma separated")
                            .help("Comma-separated labels for filtering. Up to 20, 32 characters each.")
                    }
                    FieldRow(label: "Colour") {
                        HStack(spacing: 8) {
                            ColorPicker(
                                "Profile colour",
                                selection: Binding(
                                    get: { Color(hex: draft.wrappedValue.color) ?? .accentColor },
                                    set: { draft.wrappedValue.color = $0.hexString }
                                ),
                                supportsOpacity: false
                            )
                            .labelsHidden()
                            .frame(width: 44)

                            ForEach(Self.colorPresets, id: \.self) { swatch in
                                let isSelected = draft.wrappedValue.color.lowercased() == swatch.lowercased()
                                Button {
                                    draft.wrappedValue.color = swatch
                                } label: {
                                    Circle()
                                        .fill(Color(hex: swatch) ?? Palette.accent)
                                        .frame(width: 18, height: 18)
                                        .overlay(
                                            Circle()
                                                .strokeBorder(isSelected ? Palette.text : Palette.strokeStrong, lineWidth: isSelected ? 2 : 1)
                                        )
                                        .frame(width: 22, height: 26)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .help("Select colour \(swatch)")
                                .accessibilityLabel("Colour \(swatch)")
                                .accessibilityAddTraits(isSelected ? [.isSelected] : [])
                            }

                            Text(draft.wrappedValue.color.uppercased())
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    FieldRow(label: "Homepage") {
                        MonoField(placeholder: "about:blank", text: optionalBinding(draft, \.homepage), mono: false)
                            .frame(maxWidth: 320)
                            .accessibilityLabel("Homepage")
                    }
                }
            }
        }
    }

    private func attachmentsAndNetworkCard(draft: Binding<ProfileDraft>) -> some View {
        let hasIdentity = draft.wrappedValue.identityId != nil
        let proxySelection = Binding<String?>(
            get: { draft.wrappedValue.proxyId },
            set: { next in
                var updated = draft.wrappedValue
                updated.selectProxy(next)
                draft.wrappedValue = updated
            }
        )
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                SectionLabel(text: "Attachments, Network & Locale")
                Spacer()
                if isRunning {
                    PillBadge(text: "ROUTE LOCKED WHILE RUNNING", tint: Palette.starting)
                } else if draft.wrappedValue.proxyRequired && draft.wrappedValue.proxyId == nil {
                    PillBadge(text: "PROXY REQUIRED (BLOCKED)", tint: Palette.starting)
                }
            }
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Proxy") {
                        Picker("Proxy", selection: proxySelection) {
                            Text("None — connect directly").tag(String?.none)
                            if let selectedId = draft.wrappedValue.proxyId,
                               !model.proxies.contains(where: { $0.id == selectedId }) {
                                Text("Unavailable proxy (\(selectedId))").tag(String?.some(selectedId))
                            }
                            ForEach(model.proxies) { proxy in
                                let authTag = proxy.hasCredentials
                                    ? " · key"
                                    : (proxy.kind == .wireGuard ? "" : " · no auth")
                                Text("\(proxy.name) · \(proxy.kind.label) (\(proxy.host):\(String(proxy.port))\(authTag))")
                                    .tag(String?.some(proxy.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                        .disabled(isRunning)
                    }
                    FieldRow(label: "Identity") {
                        Picker("Identity", selection: draft.identityId) {
                            Text("None").tag(String?.none)
                            if let selectedId = draft.wrappedValue.identityId,
                               !model.identities.contains(where: { $0.id == selectedId }) {
                                Text("Unavailable identity (\(selectedId))").tag(String?.some(selectedId))
                            }
                            ForEach(model.identities) { identity in
                                Text("\(identity.timezone) · \(identity.language)").tag(String?.some(identity.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                    }
                    if isRunning {
                        InfoHint(
                            summary: "Stop the profile to change its proxy.",
                            detail: "Proxy routing is bound at browser launch. Stop the profile before switching, detaching, or requiring a proxy so live traffic never continues on a stale route.",
                            tint: Palette.starting
                        )
                    } else {
                        InfoHint(
                            summary: "The proxy is applied when the browser launches.",
                            detail: "Proxy routing is bound at launch and verified before Chrome starts when an expected country or IP is configured."
                        )
                    }

                    Toggle("Require proxy (block direct launch when detached)", isOn: draft.proxyRequired)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .disabled(isRunning && draft.wrappedValue.proxyId == nil)
                        .help("Prevents accidental direct IP exposure if a proxy is detached or an archive is imported without its proxy.")

                    if draft.wrappedValue.proxyRequired && draft.wrappedValue.proxyId == nil {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "exclamationmark.shield.fill")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.starting)
                            Text("Direct launch is blocked because this profile requires a proxy. Attach a proxy above or explicitly allow direct access.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Allow Direct") {
                                draft.wrappedValue.proxyRequired = false
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                        }
                        .padding(8)
                        .background(Palette.starting.opacity(0.10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.4), lineWidth: 1)
                        )
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    Toggle("Match language & timezone to proxy country", isOn: draft.settings.autoAdjustFromProxyGeo)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .help("Uses the attached proxy's expected country. Off by default. An attached Identity still wins at launch.")
                    Text(proxyGeoHelp(draft.wrappedValue))
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)

                    if let identityId = draft.wrappedValue.identityId,
                       let identity = model.identities.first(where: { $0.id == identityId }) {
                        VStack(alignment: .leading, spacing: 8) {
                            InfoHint(
                                summary: "Identity \(identity.timezone) · \(identity.language) · \(identity.claimedOs.label) sets language, time zone and OS at launch.",
                                detail: "Configured identity (\(identity.timezone) · \(identity.language) · \(identity.claimedOs.label) · \(String(format: "%.4f", identity.latitude)), \(String(format: "%.4f", identity.longitude))). Overrides free-form language, time zone, and unset hardware OS defaults at launch."
                            )
                            Button("Sync \(identity.claimedOs.label) Blueprint") {
                                let preset = HardwareFootprintPreset.defaultFor(claimedOs: identity.claimedOs)
                                var updated = draft.wrappedValue
                                preset.apply(to: &updated.settings, geometry: &updated.geometry)
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        }
                    }

                    FieldRow(label: "Languages") {
                        MonoField(placeholder: "en-GB,en", text: optionalBinding(draft, \.acceptLanguages))
                            .frame(maxWidth: 320)
                            .opacity(hasIdentity ? 0.55 : 1.0)
                            .accessibilityLabel("Languages")
                    }
                    FieldRow(label: "Time zone") {
                        MonoField(placeholder: "Europe/London", text: optionalBinding(draft, \.timezone))
                            .frame(maxWidth: 320)
                            .opacity(hasIdentity ? 0.55 : 1.0)
                            .accessibilityLabel("Time zone")
                    }

                    InfoHint(
                        summary: "Proxied launches turn off connections that would skip the proxy.",
                        detail: "A proxied launch disables non-proxied WebRTC UDP and QUIC at launch, and refuses loopback/link-local destinations.",
                        tint: Palette.textFaint
                    )
                }
            }
        }
    }

    private func advancedCard(profile: Profile) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Archive")
            Card {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Export a portable archive of this profile’s data directory. Archives are unsigned.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                        if isRunning {
                            Text("Stop the browser before exporting.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.starting)
                        }
                    }
                    Spacer()
                    Button {
                        Task { _ = await model.exportArchive(profileId: profile.id) }
                    } label: {
                        Label("Export archive", systemImage: "square.and.arrow.up")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(!model.serverState.isRunning || model.busy.contains(profile.id) || isRunning)
                }
            }
        }
    }

    private func userAgentCard(draft: Binding<ProfileDraft>) -> some View {
        let mismatch = claimedOsMismatch(draft.wrappedValue)
        let claimedOs: ClaimedOs? = draft.wrappedValue.identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                SectionLabel(text: "User Agent")
                Spacer()
                if let ua = draft.wrappedValue.settings.userAgent, !ua.isEmpty {
                    PillBadge(text: "OVERRIDDEN (\(ua.count) CHARS)", tint: Palette.accent)
                } else {
                    PillBadge(text: "ENGINE DEFAULT", tint: Palette.textDim)
                }
            }
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    if let mismatch {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.starting)
                            Text("Attached identity claims \(mismatch.claimed.label), but this user agent reports \(mismatch.uaPlatform). Sites may flag the platform mismatch.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Match \(mismatch.claimed.label)") {
                                let common = HardwareFootprintPreset.randomCommon(
                                    for: mismatch.claimed,
                                    avoidingUserAgent: draft.wrappedValue.settings.userAgent,
                                    avoidingRenderer: draft.wrappedValue.settings.webglRenderer
                                )
                                var updated = draft.wrappedValue
                                common.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: false)
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                        }
                        .padding(8)
                        .background(Palette.starting.opacity(0.10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.4), lineWidth: 1)
                        )
                    }
                    UserAgentStudio(
                        userAgent: draft.settings.userAgent,
                        claimedOs: claimedOs,
                        currentRenderer: draft.wrappedValue.settings.webglRenderer,
                        onApplyFootprint: { footprint in
                            var updated = draft.wrappedValue
                            updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                            footprint.apply(
                                to: &updated.settings,
                                geometry: &updated.geometry,
                                enableNoise: false
                            )
                            draft.wrappedValue = updated
                        },
                        onResetFootprint: {
                            var updated = draft.wrappedValue
                            updated.settings.userAgent = nil
                            updated.settings.clearHardwareFootprint()
                            updated.geometry.maxWidth = 1512
                            updated.geometry.maxHeight = 982
                            draft.wrappedValue = updated
                        }
                    )
                }
            }
        }
    }

    private func claimedOsMismatch(_ draft: ProfileDraft) -> (claimed: ClaimedOs, uaPlatform: String)? {
        guard let identityId = draft.identityId,
              let identity = model.identities.first(where: { $0.id == identityId }),
              let ua = draft.settings.userAgent, !ua.isEmpty else {
            return nil
        }
        let lower = ua.lowercased()
        let uaOs: ClaimedOs?
        let uaLabel: String
        if lower.contains("windows") {
            uaOs = .windows
            uaLabel = "Windows"
        } else if lower.contains("iphone") || lower.contains("ipad") {
            uaOs = nil
            uaLabel = "iOS"
        } else if lower.contains("android") {
            uaOs = nil
            uaLabel = "Android"
        } else if lower.contains("macintosh") || lower.contains("mac os x") {
            uaOs = .macos
            uaLabel = "macOS"
        } else if lower.contains("linux") || lower.contains("x11") {
            uaOs = .linux
            uaLabel = "Linux"
        } else {
            return nil
        }
        if uaOs != identity.claimedOs {
            return (identity.claimedOs, uaLabel)
        }
        return nil
    }

    private static let cpuCoreOptions: [Int?] = [nil, 4, 6, 8, 10, 12, 16, 24, 32]
    private static let deviceMemoryOptions: [Int?] = [nil, 4, 8, 16, 32, 64]

    private func hardwareFootprintCard(draft: Binding<ProfileDraft>) -> some View {
        let s = draft.wrappedValue.settings
        let gpuWarning = webglOsMismatch(draft.wrappedValue)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                SectionLabel(text: "Hardware & WebGL Footprint")
                Spacer()
                if s.hasHardwareFootprint {
                    PillBadge(text: "CUSTOM FOOTPRINT", tint: Palette.accent)
                } else {
                    PillBadge(text: "HOST HARDWARE", tint: Palette.textDim)
                }
            }
            Card {
                VStack(alignment: .leading, spacing: 13) {
                    HStack(alignment: .center, spacing: 8) {
                        Text("Apply a coherent device blueprint (User-Agent, CPU cores, RAM, WebGL GPU, window size & deterministic noise seed) or tune individual signals.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 8)
                        Button {
                            randomizeHardwareFootprint(draft: draft)
                        } label: {
                            Label("Randomize Blueprint", systemImage: "dice")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                        if s.hasHardwareFootprint {
                            Button {
                                draft.wrappedValue.settings.clearHardwareFootprint()
                            } label: {
                                Label("Reset to Host", systemImage: "arrow.counterclockwise")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        }
                    }

                    if let gpuWarning {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.starting)
                            Text(gpuWarning.message)
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Apply \(gpuWarning.preset.name)") {
                                var updated = draft.wrappedValue
                                gpuWarning.preset.apply(
                                    to: &updated.settings,
                                    geometry: &updated.geometry
                                )
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                        }
                        .padding(8)
                        .background(Palette.starting.opacity(0.10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.4), lineWidth: 1)
                        )
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Text("DEVICE BLUEPRINT")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)

                        Picker(
                            "Device blueprint",
                            selection: Binding(
                                get: {
                                    let s = draft.wrappedValue.settings
                                    return HardwareFootprintPreset.all.first { preset in
                                        s.userAgent == preset.userAgent
                                            && s.webglRenderer == preset.webglRenderer
                                            && s.hardwareConcurrency == preset.hardwareConcurrency
                                    }?.id ?? "__custom"
                                },
                                set: { next in
                                    guard let preset = HardwareFootprintPreset.all.first(where: { $0.id == next }) else { return }
                                    var updated = draft.wrappedValue
                                    preset.apply(
                                        to: &updated.settings,
                                        geometry: &updated.geometry
                                    )
                                    draft.wrappedValue = updated
                                }
                            )
                        ) {
                            ForEach(HardwareFootprintPreset.all) { preset in
                                Text("\(preset.platform) · \(preset.name)").tag(preset.id)
                            }
                            Text("Custom").tag("__custom")
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 340)
                        .accessibilityLabel("Device blueprint")
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    TwoColumnRow(spacing: 18) {
                        let coreChoices: [Int?] = {
                            if let cur = draft.wrappedValue.settings.hardwareConcurrency,
                               !Self.cpuCoreOptions.contains(where: { $0 == cur }) {
                                return Self.cpuCoreOptions + [cur]
                            }
                            return Self.cpuCoreOptions
                        }()
                        FieldRow(label: "CPU cores") {
                            Picker("CPU cores", selection: draft.settings.hardwareConcurrency) {
                                ForEach(coreChoices, id: \.self) { cores in
                                    if let cores {
                                        Text("\(cores) cores").tag(Int?.some(cores))
                                    } else {
                                        Text("Host default").tag(Int?.none)
                                    }
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(width: 150)
                        }
                    } trailing: {
                        let ramChoices: [Int?] = {
                            if let cur = draft.wrappedValue.settings.deviceMemory,
                               !Self.deviceMemoryOptions.contains(where: { $0 == cur }) {
                                return Self.deviceMemoryOptions + [cur]
                            }
                            return Self.deviceMemoryOptions
                        }()
                        FieldRow(label: "Device RAM") {
                            Picker("Device RAM", selection: draft.settings.deviceMemory) {
                                ForEach(ramChoices, id: \.self) { mem in
                                    if let mem {
                                        Text("\(mem) GB").tag(Int?.some(mem))
                                    } else {
                                        Text("Host default").tag(Int?.none)
                                    }
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(width: 150)
                        }
                    }

                    TwoColumnRow(spacing: 18) {
                        FieldRow(label: "Screen width") {
                            IntField(value: draft.settings.screenWidth)
                                .frame(width: 96)
                                .accessibilityLabel("Screen width")
                        }
                    } trailing: {
                        FieldRow(label: "Screen height") {
                            IntField(value: draft.settings.screenHeight)
                                .frame(width: 96)
                                .accessibilityLabel("Screen height")
                        }
                    }

                    FieldRow(label: "WebGL vendor") {
                        MonoField(
                            placeholder: "Host GPU vendor (e.g. Google Inc. (Apple))",
                            text: optionalBinding(draft, \.webglVendor)
                        )
                        .frame(maxWidth: 420)
                    }
                    FieldRow(label: "WebGL renderer") {
                        MonoField(
                            placeholder: "Host GPU renderer (e.g. ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, ...))",
                            text: optionalBinding(draft, \.webglRenderer)
                        )
                        .frame(maxWidth: 480)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 9) {
                        let setNoise: (WritableKeyPath<BrowserSettings, Bool>, Bool) -> Void = { keyPath, on in
                            var updated = draft.wrappedValue
                            updated.settings[keyPath: keyPath] = on
                            let st = updated.settings
                            let anyNoise = st.canvasNoise || st.audioNoise || st.clientRectsNoise || st.mediaDevicesSpoof
                            if anyNoise {
                                if updated.settings.noiseSeed == nil {
                                    updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                                }
                            } else {
                                updated.settings.noiseSeed = profile?.settings.noiseSeed
                            }
                            draft.wrappedValue = updated
                        }
                        HStack(spacing: 18) {
                            Toggle("Canvas 2D noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.canvasNoise },
                                set: { setNoise(\.canvasNoise, $0) }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Toggle("AudioContext noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.audioNoise },
                                set: { setNoise(\.audioNoise, $0) }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Spacer()
                        }

                        HStack(spacing: 18) {
                            Toggle("ClientRects sub-pixel noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.clientRectsNoise },
                                set: { setNoise(\.clientRectsNoise, $0) }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Toggle("MediaDevices ID spoofing", isOn: Binding(
                                get: { draft.wrappedValue.settings.mediaDevicesSpoof },
                                set: { setNoise(\.mediaDevicesSpoof, $0) }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Spacer()

                            if s.canvasNoise || s.audioNoise || s.clientRectsNoise || s.mediaDevicesSpoof {
                                let seedHex = String(format: "0x%08X", UInt32(truncatingIfNeeded: s.noiseSeed ?? 0x9E37_79B9))
                                Text("SEED \(seedHex)")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                Button("New Seed") {
                                    draft.wrappedValue.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            }
                        }
                    }

                    Text("All overrides are cloaked with native Function.prototype.toString descriptors and applied before page scripts run across all tabs and iframes.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func randomizeHardwareFootprint(draft: Binding<ProfileDraft>) {
        let claimed: ClaimedOs? = draft.wrappedValue.identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
        let chosen = HardwareFootprintPreset.randomCommon(
            for: claimed,
            avoidingUserAgent: draft.wrappedValue.settings.userAgent,
            avoidingRenderer: draft.wrappedValue.settings.webglRenderer
        )
        var updated = draft.wrappedValue
        updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
        chosen.apply(
            to: &updated.settings,
            geometry: &updated.geometry,
            enableNoise: false
        )
        draft.wrappedValue = updated
    }

    private func webglOsMismatch(_ draft: ProfileDraft) -> (message: String, preset: HardwareFootprintPreset)? {
        guard let ua = draft.settings.userAgent?.lowercased(), !ua.isEmpty else { return nil }
        let renderer = (draft.settings.webglRenderer ?? "").lowercased()
        let catalog = HardwareFootprintPreset.all + HardwareFootprintPreset.commonPool
        if ua.contains("android") {
            if renderer.isEmpty || renderer.contains("apple") || renderer.contains("direct3d") || renderer.contains("d3d11") {
                if let androidPreset = catalog.first(where: { $0.platform == "Android" }) {
                    return (
                        "User agent claims Android, but WebGL renderer does not match a mobile Adreno/Mali GPU.",
                        androidPreset
                    )
                }
            }
        } else if ua.contains("iphone") || ua.contains("ipad") {
            if renderer.contains("direct3d") || renderer.contains("d3d11") || renderer.contains("mesa") {
                if let macPreset = catalog.first(where: { $0.platform == "macOS" }) {
                    return (
                        "User agent claims iOS, but WebGL renderer names a non-Apple GPU.",
                        macPreset
                    )
                }
            }
        } else if ua.contains("windows") {
            if renderer.isEmpty || renderer.contains("apple") || renderer.contains("metal") || renderer.contains("mesa") {
                if let winPreset = catalog.first(where: { $0.platform == "Windows" }) {
                    return (
                        "User agent claims Windows, but WebGL renderer is \(renderer.isEmpty ? "still exposing the host GPU" : "set to a non-Windows GPU"). Fingerprinting sites will flag this OS/GPU contradiction.",
                        winPreset
                    )
                }
            }
        } else if ua.contains("x11") || ua.contains("linux") {
            if renderer.isEmpty || renderer.contains("apple") || renderer.contains("metal") || renderer.contains("direct3d") || renderer.contains("d3d11") {
                if let linuxPreset = catalog.first(where: { $0.platform == "Linux" }) {
                    return (
                        "User agent claims Linux, but WebGL renderer does not match a Linux OpenGL/Mesa GPU.",
                        linuxPreset
                    )
                }
            }
        } else if ua.contains("macintosh") || ua.contains("mac os x") {
            if renderer.contains("direct3d") || renderer.contains("d3d11") || renderer.contains("mesa") {
                if let macPreset = catalog.first(where: { $0.platform == "macOS" }) {
                    return (
                        "User agent claims macOS, but WebGL renderer names a non-macOS GPU.",
                        macPreset
                    )
                }
            }
        }
        return nil
    }

    private static let resolutionPresets: [(label: String, width: Int?, height: Int?)] = [
        ("Auto", nil, nil),
        ("1280×800", 1280, 800),
        ("1440×900", 1440, 900),
        ("Default 1512×982", 1512, 982),
        ("1920×1080", 1920, 1080),
    ]

    private func windowCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Window")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Preset") {
                        Picker(
                            "Resolution preset",
                            selection: Binding(
                                get: {
                                    Self.resolutionPresets.first { preset in
                                        draft.wrappedValue.geometry.maxWidth == preset.width
                                            && draft.wrappedValue.geometry.maxHeight == preset.height
                                    }?.label ?? "Custom"
                                },
                                set: { next in
                                    guard let preset = Self.resolutionPresets.first(where: { $0.label == next }) else { return }
                                    var updated = draft.wrappedValue
                                    updated.geometry.maxWidth = preset.width
                                    updated.geometry.maxHeight = preset.height
                                    if preset.width == nil {
                                        updated.geometry.minWidth = nil
                                        updated.geometry.minHeight = nil
                                    }
                                    draft.wrappedValue = updated
                                }
                            )
                        ) {
                            ForEach(Self.resolutionPresets, id: \.label) { preset in
                                Text(preset.label).tag(preset.label)
                            }
                            Text("Custom").tag("Custom")
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(width: 190)
                        .accessibilityLabel("Resolution preset")
                    }
                    TwoColumnRow(spacing: 18) {
                        FieldRow(label: "Max width") {
                            IntField(value: draft.geometry.maxWidth)
                                .frame(width: 96)
                                .accessibilityLabel("Maximum window width")
                        }
                    } trailing: {
                        FieldRow(label: "Max height") {
                            IntField(value: draft.geometry.maxHeight)
                                .frame(width: 96)
                                .accessibilityLabel("Maximum window height")
                        }
                    }
                    TwoColumnRow(spacing: 18) {
                        FieldRow(label: "Min width") {
                            IntField(value: draft.geometry.minWidth)
                                .frame(width: 96)
                                .accessibilityLabel("Minimum window width")
                        }
                    } trailing: {
                        FieldRow(label: "Min height") {
                            IntField(value: draft.geometry.minHeight)
                                .frame(width: 96)
                                .accessibilityLabel("Minimum window height")
                        }
                    }
                    Text("Leave blank and the browser picks its own size.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func browserCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Engine & Flags")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    Toggle("Run headless", isOn: draft.settings.headless)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                    Toggle("Hide automation signals", isOn: draft.settings.hideAutomation)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    FieldRow(label: "Extra arguments") {
                        TextField(
                            "One per line",
                            text: Binding(
                                get: { draft.wrappedValue.settings.extraArgs.joined(separator: "\n") },
                                set: {
                                    draft.wrappedValue.settings.extraArgs = $0
                                        .split(separator: "\n", omittingEmptySubsequences: true)
                                        .map { $0.trimmingCharacters(in: .whitespaces) }
                                        .filter { !$0.isEmpty }
                                }
                            ),
                            axis: .vertical
                        )
                        .textFieldStyle(.plain)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2...5)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                        )
                        .frame(maxWidth: 300)
                    }

                    Text("To re-enable non-proxied WebRTC or QUIC on a proxied profile, add --force-webrtc-ip-handling-policy=default or --enable-quic under Extra arguments.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func extensionsCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Extensions")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Extension paths") {
                        VStack(alignment: .leading, spacing: 6) {
                            TextField(
                                "One directory path per line",
                                text: Binding(
                                    get: { draft.wrappedValue.settings.extensions.joined(separator: "\n") },
                                    set: {
                                        draft.wrappedValue.settings.extensions = $0
                                            .split(separator: "\n", omittingEmptySubsequences: true)
                                            .map { $0.trimmingCharacters(in: .whitespaces) }
                                            .filter { !$0.isEmpty }
                                    }
                                ),
                                axis: .vertical
                            )
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...6)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                            .frame(maxWidth: 360)

                            Button {
                                let panel = NSOpenPanel()
                                panel.canChooseFiles = false
                                panel.canChooseDirectories = true
                                panel.allowsMultipleSelection = true
                                panel.message = "Choose unpacked extension directories"
                                panel.prompt = "Add"
                                if panel.runModal() == .OK {
                                    var current = draft.wrappedValue.settings.extensions
                                    for url in panel.urls {
                                        let path = url.path(percentEncoded: false)
                                        if !current.contains(path) {
                                            current.append(path)
                                        }
                                    }
                                    draft.wrappedValue.settings.extensions = current
                                }
                            } label: {
                                Label("Browse…", systemImage: "folder")
                            }
                            .buttonStyle(SlabButtonStyle())
                        }
                    }

                    Text("Each path is a directory containing a Chrome extension manifest.json. Chrome loads these as code — only add extensions you trust.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    /// The identifiers a user needs when reporting something, kept monospaced
    /// so they can be copied without a transcription slip.
    private func identifiersCard(profile: Profile) -> some View {
        Card {
            DisclosureGroup(isExpanded: $showIdentifiers) {
                VStack(alignment: .leading, spacing: 8) {
                    idRow("ID", profile.id)
                    if let identityId = profile.identityId {
                        idRow("IDENTITY", identityId)
                    }
                    if let ip = profile.observedEgressIp {
                        idRow("EGRESS", ip)
                    }
                    idRow("CREATED", profile.createdAt)
                }
                .padding(.top, 8)
            } label: {
                HStack(spacing: 8) {
                    Text("Technical Identifiers")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.textDim)
                    Text(String(profile.id.prefix(8)))
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                    Spacer()
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(profile.id, forType: .string)
                    } label: {
                        Label("Copy ID", systemImage: "doc.on.doc")
                            .font(Typo.monoSmall)
                    }
                    .buttonStyle(SlabButtonStyle())
                }
            }
        }
    }

    private func idRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 64, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    /// Explains what Match language & timezone will do for the current draft.
    ///
    /// Documents the "geo unknown" cases in the UI: no proxy, no expected
    /// country on the proxy, or (after save) values left unchanged.
    private func proxyGeoHelp(_ draft: ProfileDraft) -> String {
        guard draft.settings.autoAdjustFromProxyGeo else {
            return "When on, Save and Launch set language and timezone from the proxy's expected country. Off by default."
        }
        if let identityId = draft.identityId {
            guard model.identities.contains(where: { $0.id == identityId }) else {
                return "The configured identity is unavailable. Check the Identity selection before launching."
            }
            return "Identity is attached — its timezone and languages win at launch. Proxy-geo values still fill the free-form fields on Save for when you detach the identity."
        }
        guard let proxyId = draft.proxyId else {
            return "No proxy attached. Attach one with an Expected country, or turn this off and set language/timezone yourself."
        }
        guard let proxy = model.proxies.first(where: { $0.id == proxyId }) else {
            return "The configured proxy is unavailable. Check the Proxy selection before relying on its country."
        }
        if let country = proxy.expectedCountry?.trimmingCharacters(in: .whitespacesAndNewlines),
           !country.isEmpty {
            return "On Save/Launch, language and timezone follow proxy country \(country.uppercased()). Unlisted countries leave your free-form values unchanged."
        }
        return "Proxy “\(proxy.name)” has no Expected country — geo unknown. Free-form language/timezone stay as set; add a country on the proxy to auto-fill."
    }

    /// Wraps an optional string field so the view deals in `String` and the
    /// nil-ness stays in the model.
    private func optionalBinding(
        _ draft: Binding<ProfileDraft>,
        _ keyPath: WritableKeyPath<BrowserSettings, String?>
    ) -> Binding<String> {
        Binding(
            get: { draft.wrappedValue.settings[keyPath: keyPath] ?? "" },
            set: { draft.wrappedValue.settings[keyPath: keyPath] = $0.isEmpty ? nil : $0 }
        )
    }
}

// MARK: - Header

private struct ProfileHeader: View {
    let profile: Profile
    let draft: ProfileDraft
    let proxyName: String?
    let proxyId: String?
    let isRunning: Bool
    let debugPort: Int?
    let isBusy: Bool
    let isDirty: Bool
    let serverUp: Bool
    let onLaunch: (Bool) -> Void
    let onStop: () -> Void
    let onSave: () -> Void
    let onRevert: () -> Void
    let onVerify: () -> Void
    let onDuplicate: () -> Void
    let onDelete: () -> Void
    var launchProgress: LaunchProgress? = nil
    var exitRoute: ExitRoute? = nil

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false

    private var osLabel: String {
        if let ua = draft.settings.userAgent?.lowercased(), !ua.isEmpty {
            if ua.contains("android") { return "UA: Android" }
            if ua.contains("iphone") || ua.contains("ipad") { return "UA: iOS" }
            if ua.contains("windows") { return "UA: Windows" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "UA: macOS" }
            if ua.contains("linux") { return "UA: Linux" }
            return "UA: custom"
        }
        return "UA: browser default"
    }

    private var networkLabel: String {
        guard proxyId != nil else { return "Network: direct" }
        guard let proxyName else { return "Configured proxy unavailable" }
        if isRunning, let exitRoute {
            return "Proxy: \(proxyName) · exit IP \(exitRoute.label)"
        }
        return "Proxy: \(proxyName)"
    }

    private var browserStatus: String {
        guard serverUp else { return isRunning ? "Reconnecting…" : "Stopped · Hollow is starting" }
        guard isRunning else { return "Stopped" }
        if let debugPort { return "Running · port \(debugPort)" }
        return "Running"
    }

    private var validationMessage: String? {
        guard isDirty, !draft.isValid else { return nil }
        if draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "Save changes is disabled: enter a profile name."
        }
        return "Save changes is disabled: dimensions must be positive, and minimums cannot exceed maximums."
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                profileLamp(draft.color, running: isRunning, size: 12)
                    .padding(.top, 3)
                    .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 5) {
                    HStack(spacing: 8) {
                        Text(draft.name.isEmpty ? profile.name : draft.name)
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if isDirty {
                            PillBadge(text: "UNSAVED CHANGES", tint: Palette.starting)
                        }
                    }
                    HStack(spacing: 6) {
                        StatusDot(color: !serverUp ? Palette.textFaint : (isRunning ? Palette.live : Palette.textFaint), size: 6)
                            .accessibilityHidden(true)
                        Text(browserStatus)
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.textDim)
                        if let launchProgress {
                            TimelineView(.periodic(from: launchProgress.startedAt, by: 1)) { context in
                                HStack(spacing: 6) {
                                    ProgressView().controlSize(.mini)
                                    Text(launchProgress.label(now: context.date))
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.starting)
                                        .monospacedDigit()
                                }
                            }
                            .accessibilityElement(children: .combine)
                        } else if isBusy {
                            Text("· Working…")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    Text("\(networkLabel) · \(osLabel)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }

                Spacer(minLength: 8)
                // Duplicate and Delete live in an overflow menu so the
                // destructive action is never one stray click away from
                // Launch.
                Menu {
                    Button {
                        onDuplicate()
                    } label: {
                        Label("Duplicate Profile", systemImage: "plus.square.on.square")
                    }
                    .disabled(isBusy || !serverUp)
                    Divider()
                    Button(role: .destructive) {
                        onDelete()
                    } label: {
                        Label("Delete Profile…", systemImage: "trash")
                    }
                    .disabled(isBusy)
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.system(.body, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 30, height: 28)
                        .background(Palette.raised, in: RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                        )
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("More actions")
                .accessibilityLabel("More profile actions")
            }

            if isDirty {
                Text("Changes are not saved. Save or discard them before leaving.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                if let validationMessage {
                    Label(validationMessage, systemImage: "exclamationmark.circle")
                        .font(Typo.small)
                        .foregroundStyle(Palette.starting)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !serverUp {
                    Text("Start the server to save changes.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }

            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    browserActions
                    Spacer(minLength: 12)
                    draftActions
                }
                VStack(alignment: .leading, spacing: 8) {
                    browserActions
                    draftActions
                }
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.stroke).frame(height: 1) }
        .zIndex(1)
    }

    private var browserActions: some View {
        HStack(spacing: 8) {
            if isRunning {
                Button(action: onVerify) {
                    Label("Verify fingerprint", systemImage: "checkmark.shield")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .help("Probe the live browser's fingerprint consistency")

                Button(action: onStop) {
                    Label("Stop browser", systemImage: "stop.fill")
                }
                .help("Stop browser (⌘.)")
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .disabled(isBusy)
            } else {
                // Menu must not use SlabButtonStyle — custom ButtonStyle swallows
                // the menu trigger. Style the label only.
                let primaryTitle = defaultLaunchThemed
                    ? (isDirty ? "Save & Launch themed" : "Launch themed")
                    : (isDirty ? "Save & Launch" : "Launch")
                let altTitle = defaultLaunchThemed
                    ? (isDirty ? "Save & Launch plain" : "Launch plain")
                    : (isDirty ? "Save & Launch themed" : "Launch themed")
                // Split button: the primary launch is a real filled button, so
                // it reads as the main action; the alternative lives behind the
                // chevron. (A Menu label cannot carry SlabButtonStyle.)
                HStack(spacing: 2) {
                    Button {
                        onLaunch(defaultLaunchThemed)
                    } label: {
                        Label(
                            primaryTitle,
                            systemImage: defaultLaunchThemed ? "paintpalette.fill" : "play.fill"
                        )
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .help("\(primaryTitle) (⌘↩)")
                    .accessibilityLabel(primaryTitle)
                    Menu {
                        Button {
                            onLaunch(!defaultLaunchThemed)
                        } label: {
                            Label(
                                altTitle,
                                systemImage: defaultLaunchThemed ? "play.fill" : "paintpalette.fill"
                            )
                        }
                    } label: {
                        Image(systemName: "chevron.down")
                            .slabMenuLabel(tint: Palette.accent, filled: true)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .accessibilityLabel("More launch options")
                }
                .disabled(isBusy || !serverUp || (isDirty && !draft.isValid))
                .help(isDirty && !draft.isValid
                    ? "Correct the profile name or dimensions before saving and launching."
                    : "Default launch follows Preferences → Launch themed by default")
                .accessibilityLabel(primaryTitle)
            }
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    private var draftActions: some View {
        HStack(spacing: 8) {
            if isDirty {
                Button(action: onRevert) {
                    Text("Discard changes…")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                .help("Discard unsaved changes after confirmation")
            }

            Button(action: onSave) {
                Text("Save changes")
            }
            .buttonStyle(SlabButtonStyle(tint: isDirty ? Palette.accent : Palette.textDim, filled: isDirty))
            .keyboardShortcut("s")
            .disabled(!isDirty || !draft.isValid || !serverUp)
        }
        .fixedSize(horizontal: true, vertical: false)
    }
}

// MARK: - Optional integer field

/// An integer field where empty means "unset".
///
/// The value is held as text while focused so a half-typed number is not
/// pushed through `Int(_:)` and turned into nil behind the user's back; the
/// parse happens on blur.
private struct IntField: View {
    @Binding var value: Int?
    @State private var text: String = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField("—", text: $text)
            .textFieldStyle(.plain)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .multilineTextAlignment(.trailing)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
            .focused($focused)
            .onAppear(perform: syncFromValue)
            .onChange(of: value) { syncFromValue() }
            .onChange(of: text) { _, _ in
                // Commit valid numbers while typing so ⌘S / Save with focus
                // still in the field persists the new geometry, not the prior value.
                guard focused else { return }
                commitLive()
            }
            .onChange(of: focused) { _, isFocused in
                if !isFocused { commit() } else { text = value.map(String.init) ?? "" }
            }
    }

    private func syncFromValue() {
        guard !focused else { return }
        text = value.map(String.init) ?? ""
    }

    private func commitLive() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed), parsed > 0 {
            value = parsed
        }
        // Partial / non-numeric text keeps the last good value until blur.
    }

    private func commit() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed), parsed > 0 {
            value = parsed
        } else {
            // Not a positive number: restore the last good value rather than
            // silently clearing the field.
            syncFromValue()
        }
    }
}

// MARK: - User Agent Switcher

struct UserAgentPreset: Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let platform: String
    let icon: String
    let userAgent: String
    let footprint: HardwareFootprintPreset

    static let all: [UserAgentPreset] = [
        UserAgentPreset(
            id: "win-chrome",
            name: "Chrome 157 (Windows 11)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome",
                name: "Chrome 157 · Intel UHD Graphics",
                platform: "Windows",
                icon: "desktopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "win-chrome-158",
            name: "Chrome 158 (Windows 11)",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome-158",
                name: "Chrome 158 · Intel Iris Xe",
                platform: "Windows",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "macos-chrome",
            name: "Chrome 157 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome",
                name: "Chrome 157 · Apple M1",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
                windowWidth: 1440,
                windowHeight: 900
            )
        ),
        UserAgentPreset(
            id: "macos-chrome-158",
            name: "Chrome 158 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome-158",
                name: "Chrome 158 · Apple M2",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
                windowWidth: 1440,
                windowHeight: 900
            )
        ),
        UserAgentPreset(
            id: "win-edge",
            name: "Edge 157 (Windows 11)",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36 Edg/157.0.0.0",
            footprint: HardwareFootprintPreset(
                id: "win-edge",
                name: "Edge 157 · Intel UHD Graphics",
                platform: "Windows",
                icon: "window.shade.closed",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36 Edg/157.0.0.0",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "linux-chrome",
            name: "Chrome 157 (Linux)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "linux-chrome",
                name: "Chrome 157 · Mesa Intel UHD 620",
                platform: "Linux",
                icon: "terminal",
                userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Mesa Intel(R) UHD Graphics 620 (KBL GT2), OpenGL 4.6)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "android-chrome",
            name: "Chrome 157 (Pixel 9)",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "android-chrome",
                name: "Pixel 9 Mobile",
                platform: "Android",
                icon: "phone",
                userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (ARM)",
                webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
                windowWidth: 412,
                windowHeight: 915
            )
        ),
    ]
}

struct UserAgentStudio: View {
    @Binding var userAgent: String?
    var claimedOs: ClaimedOs? = nil
    var currentRenderer: String? = nil
    var onApplyFootprint: ((HardwareFootprintPreset) -> Void)? = nil
    var onResetFootprint: (() -> Void)? = nil
    @State private var copied: Bool = false

    private var isOverridden: Binding<Bool> {
        Binding(
            get: { userAgent != nil && !(userAgent?.isEmpty ?? true) },
            set: { enabled in
                withAnimation(Harmonica.spring()) {
                    if enabled {
                        if userAgent == nil || (userAgent?.isEmpty ?? true) {
                            let common = HardwareFootprintPreset.randomCommon(
                                for: claimedOs,
                                avoidingUserAgent: userAgent,
                                avoidingRenderer: currentRenderer
                            )
                            if let onApplyFootprint {
                                onApplyFootprint(common)
                            } else {
                                userAgent = common.userAgent
                            }
                        }
                    } else if let onResetFootprint {
                        onResetFootprint()
                    } else {
                        userAgent = nil
                    }
                }
            }
        )
    }

    private var matchingPreset: UserAgentPreset? {
        guard let ua = userAgent, !ua.isEmpty else { return nil }
        return UserAgentPreset.all.first { $0.userAgent == ua }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Mode Header Row
            HStack(spacing: 8) {
                Toggle("Override user agent string", isOn: isOverridden)
                    .toggleStyle(.switch)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)

                Spacer()

                Button {
                    withAnimation(Harmonica.spring()) {
                        let common = HardwareFootprintPreset.randomCommon(
                            for: claimedOs,
                            avoidingUserAgent: userAgent,
                            avoidingRenderer: currentRenderer
                        )
                        if let onApplyFootprint {
                            onApplyFootprint(common)
                        } else {
                            userAgent = common.userAgent
                        }
                    }
                } label: {
                    Label("Randomize Common", systemImage: "dice")
                        .font(Typo.monoSmall)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                if isOverridden.wrappedValue {
                    Button {
                        withAnimation(Harmonica.spring()) {
                            if let onResetFootprint {
                                onResetFootprint()
                            } else {
                                userAgent = nil
                            }
                        }
                    } label: {
                        Label("Reset to Default", systemImage: "arrow.counterclockwise")
                            .font(Typo.monoSmall)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                }
            }

            // Presets Bar (always visible for quick one-click switching)
            VStack(alignment: .leading, spacing: 7) {
                Text("PRESETS")
                    .font(Typo.heading)
                    .foregroundStyle(Palette.textFaint)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        let isDefault = userAgent == nil || (userAgent?.isEmpty ?? true)
                        Button {
                            withAnimation(Harmonica.spring()) {
                                if let onResetFootprint {
                                    onResetFootprint()
                                } else {
                                    userAgent = nil
                                }
                            }
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "sparkles")
                                    .font(.system(.subheadline))
                                Text("Default Engine")
                                    .font(Typo.small)
                                if isDefault {
                                    Image(systemName: "checkmark")
                                        .font(.system(.caption2, weight: .bold))
                                }
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                        }
                        .buttonStyle(SlabButtonStyle(
                            tint: isDefault ? Palette.accent : Palette.textDim
                        ))

                        ForEach(UserAgentPreset.all) { preset in
                            let isSelected = userAgent == preset.userAgent
                            Button {
                                withAnimation(Harmonica.spring()) {
                                    if let onApplyFootprint {
                                        onApplyFootprint(preset.footprint)
                                    } else {
                                        userAgent = preset.userAgent
                                    }
                                }
                            } label: {
                                HStack(spacing: 6) {
                                    Image(systemName: preset.icon)
                                        .font(.system(.subheadline))
                                    Text("\(preset.platform) · \(preset.name)")
                                        .font(Typo.small)
                                    if isSelected {
                                        Image(systemName: "checkmark")
                                            .font(.system(.caption2, weight: .bold))
                                    }
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                            }
                            .buttonStyle(SlabButtonStyle(
                                tint: isSelected ? Palette.accent : Palette.textDim
                            ))
                        }
                    }
                    .padding(.vertical, 2)
                }
            }

            // String Inspector / Text Editor
            if isOverridden.wrappedValue {
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        if let preset = matchingPreset {
                            Text(preset.platform.uppercased() + " · " + preset.name.uppercased())
                                .font(Typo.monoSmall)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Palette.accent.opacity(0.18))
                                .foregroundStyle(Palette.accent)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        } else {
                            Text("CUSTOM UA")
                                .font(Typo.monoSmall)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Palette.textDim.opacity(0.18))
                                .foregroundStyle(Palette.textDim)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }

                        if let count = userAgent?.count {
                            Text("\(count) characters")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                        }

                        Spacer()

                        Button {
                            if let text = userAgent {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(text, forType: .string)
                                copied = true
                                Task {
                                    try? await Task.sleep(for: .seconds(2))
                                    copied = false
                                }
                            }
                        } label: {
                            Label(copied ? "Copied" : "Copy UA", systemImage: copied ? "checkmark" : "doc.on.doc")
                                .font(Typo.monoSmall)
                        }
                        .buttonStyle(SlabButtonStyle(tint: copied ? Palette.live : Palette.textDim))
                    }

                    TextField(
                        "User agent string",
                        text: Binding(
                            get: { userAgent ?? "" },
                            set: { userAgent = $0.isEmpty ? nil : $0 }
                        ),
                        axis: .vertical
                    )
                    .textFieldStyle(.plain)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2...5)
                    .padding(8)
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
                }
                .padding(10)
                .background(Palette.inset.opacity(0.6))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            } else {
                HStack(spacing: 8) {
                    Image(systemName: "info.circle")
                        .foregroundStyle(Palette.textDim)
                    Text("Chrome default user agent is active. Client hints and architecture signals are matched automatically.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                .padding(.vertical, 2)
            }

            Text("Overrides navigator.userAgent and CDP Network/Emulation domains with matching Sec-CH-UA client hints.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
        }
    }
}
