//
//  ProfileDetailView.swift
//  Hollow
//
//  Hollow Calm active profile workspace + progressive-disclosure Slide-Over Settings Drawer:
//  - Main spacious centered workspace (`ProfileAgentPane`) — zero bottom telemetry bar!
//  - Slide-Over `Profile Settings` drawer (380pt, CLOSED by default, toggled via Settings or ⌘I):
//    Clean 4-tab switcher (`Route` · `Device` · `Health` · `Agent`) with direct 1-click controls
//    upfront and rare low-level details tucked inside crisp expandable disclosures.
//

import AppKit
import SwiftUI

enum ProfileDetailTab: String, Hashable, CaseIterable {
    case overview, agent, browser, cookies, fingerprint

    var title: String {
        switch self {
        case .overview: "Overview"
        case .agent: "Agent"
        case .browser: "Browser"
        case .cookies: "Cookies"
        case .fingerprint: "Fingerprint"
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

private enum SettingsDrawerTab: String, CaseIterable, Identifiable {
    case route = "Route"
    case device = "Device"
    case health = "Health"

    var id: String { rawValue }

    var primaryLens: InspectorLens {
        switch self {
        case .route: .route
        case .device: .hardware
        case .health: .coherence
        }
    }

    init(lens: InspectorLens) {
        switch lens {
        case .route, .agentMemory: self = .route
        case .hardware: self = .device
        case .coherence, .cookies: self = .health
        }
    }
}

struct ProfileDetailView: View {
    @Bindable var model: AppModel
    let profileId: String
    private let initialTab: ProfileDetailTab
    private let followModelInspector: Bool

    @State private var draft: ProfileDraft?
    @State private var missionOptions = AgentMissionOptions()
    @State private var showingDeleteConfirm = false
    @State private var showingDiscardConfirm = false
    @State private var showMoreRouteOptions = false
    @State private var showAdvancedDevice = false
    @State private var showTechnicalHealth = false
    @State private var showLiveCookies = false
    @State private var showQuickConnectModelSheet = false
    @State private var copiedUA = false

    // Standalone drawer state used when ProfileDetailView is instantiated directly
    // outside ContentView (e.g. unit/UI snapshot tests with an explicit `initialTab`).
    @State private var standaloneInspectorOpen: Bool
    @State private var standaloneLens: InspectorLens

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @Environment(\.colorScheme) private var colorScheme

    init(
        model: AppModel,
        profileId: String,
        initialTab: ProfileDetailTab = .agent,
        followModelInspector: Bool = false,
        initialShowAdvancedDevice: Bool = false
    ) {
        self.model = model
        self.profileId = profileId
        self.initialTab = initialTab
        self.followModelInspector = followModelInspector
        let initialLens = InspectorLens(tab: initialTab)
        _standaloneLens = State(initialValue: initialLens)
        _standaloneInspectorOpen = State(initialValue: initialTab != .agent)
        _showAdvancedDevice = State(initialValue: initialShowAdvancedDevice)
        _showTechnicalHealth = State(initialValue: initialTab == .fingerprint)
        _showLiveCookies = State(initialValue: initialTab == .cookies)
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

    private var isInspectorOpen: Bool {
        followModelInspector ? model.inspectorOpen : standaloneInspectorOpen
    }

    private var activeLens: InspectorLens {
        followModelInspector ? model.activeInspectorLens : standaloneLens
    }

    private var activeDrawerTab: SettingsDrawerTab {
        SettingsDrawerTab(lens: activeLens)
    }

    private func setInspectorOpen(_ open: Bool) {
        if followModelInspector {
            model.inspectorOpen = open
            if !open { model.inspectorExpandedCanvas = false }
        } else {
            standaloneInspectorOpen = open
        }
    }

    private func selectLens(_ lens: InspectorLens, openDrawer: Bool = true) {
        if lens == .agentMemory {
            model.pendingPresentProfileRules = true
            return
        }
        if followModelInspector {
            model.activeInspectorLens = lens
            if openDrawer { model.inspectorOpen = true }
            model.inspectorExpandedCanvas = false
        } else {
            standaloneLens = lens
            if openDrawer { standaloneInspectorOpen = true }
        }
        if lens == .cookies {
            showLiveCookies = true
            if CookiesBackend.ready {
                Task { await model.loadCookies(profileId: profileId, silent: true) }
            }
        }
    }

    var body: some View {
        Group {
            if let draft, let profile, draft.id == profile.id {
                workspaceBody(
                    draft: Binding(get: { self.draft ?? draft }, set: { self.draft = $0 }),
                    profile: profile
                )
            } else if profile != nil {
                VStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Loading profile…")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.textDim)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                missing
            }
        }
        .task(id: profileId) {
            reload()
            if let pending = model.pendingProfileDetailTab, pending.profileId == profileId {
                applyRequestedTab(pending.tab)
                model.pendingProfileDetailTab = nil
            } else if model.pendingOpenProfileAgent == profileId {
                model.pendingOpenProfileAgent = nil
            }
            if activeLens == .cookies {
                showLiveCookies = true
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
        .onChange(of: model.profiles) { _, _ in
            if !isDirty { reload() }
        }
        .onChange(of: model.lastCoherenceFixes[profileId]?.profile) { _, fixedProfile in
            if let fixedProfile {
                draft = ProfileDraft(profile: fixedProfile)
            }
        }
        .onChange(of: model.activeInspectorLens) { _, lens in
            if lens == .cookies {
                showLiveCookies = true
            }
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
            model.pendingOpenProfileAgent = nil
        }
        .onChange(of: model.pendingProfileDetailTab?.tab) { _, _ in
            guard let pending = model.pendingProfileDetailTab, pending.profileId == profileId else { return }
            applyRequestedTab(pending.tab)
            model.pendingProfileDetailTab = nil
        }
        .onChange(of: model.saveDraftSequence) { _, _ in
            guard isDirty, let currentDraft = draft, currentDraft.isValid, model.serverState.isRunning else { return }
            Task { await model.save(profileId: profileId, spec: currentDraft.spec) }
        }
        .sheet(isPresented: $showQuickConnectModelSheet) {
            QuickConnectModelSheet(model: model) {
                showQuickConnectModelSheet = false
            }
        }
    }

    private func applyRequestedTab(_ tab: ProfileDetailTab) {
        if tab == .agent {
            setInspectorOpen(false)
        } else {
            if tab == .fingerprint { showTechnicalHealth = true }
            if tab == .cookies { showLiveCookies = true }
            selectLens(InspectorLens(tab: tab), openDrawer: true)
        }
    }

    private var missing: some View {
        EmptyState(
            icon: "person.slash",
            title: "Profile not found",
            message: "Pick another profile in the sidebar or create a new one.",
            primaryTitle: model.serverState.isRunning ? "New Profile" : nil,
            primaryAction: model.serverState.isRunning ? { model.requestCreateProfile() } : nil
        )
    }

    private func reload() {
        if let profile {
            draft = ProfileDraft(profile: profile)
        }
    }

    // MARK: - Calm Main Canvas + Optional Slide-Over Settings Drawer

    private func workspaceBody(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        HStack(spacing: 0) {
            ProfileAgentPane(
                model: model,
                profileId: profileId,
                options: missionOptions,
                isSettingsOpen: isInspectorOpen,
                onToggleSettings: {
                    withAnimation(.easeOut(duration: 0.18)) {
                        setInspectorOpen(!isInspectorOpen)
                    }
                },
                onOpenInspectorLens: { lens in
                    withAnimation(.easeOut(duration: 0.18)) {
                        selectLens(lens, openDrawer: true)
                    }
                },
                onLaunchProfile: {
                    let currentDraft = draft.wrappedValue
                    let dirty = isDirty
                    Task {
                        if dirty {
                            guard currentDraft.isValid, await model.save(profileId: profileId, spec: currentDraft.spec) else {
                                return
                            }
                        }
                        await model.launch(profileId: profileId, themed: defaultLaunchThemed)
                        await model.refreshProfileAgentMirror(profileId: profileId)
                    }
                },
                onDeleteProfile: {
                    showingDeleteConfirm = true
                }
            )
            .id(profileId)
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            if isInspectorOpen {
                HairlineDivider(axis: .vertical)
                profileSettingsDrawer(draft: draft, profile: profile)
                    .frame(width: 380)
                    .frame(maxHeight: .infinity)
                    .background(Palette.surface)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.base)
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
            Text("Stops the browser first and permanently removes this profile.")
        }
        .confirmationDialog(
            "Discard unsaved changes?",
            isPresented: $showingDiscardConfirm,
            titleVisibility: .visible
        ) {
            Button("Discard changes", role: .destructive) { reload() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Reverts to the last saved settings.")
        }
    }

    // MARK: - Slide-Over Profile Settings Drawer (380pt, CLOSED by default)

    private func profileSettingsDrawer(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        let hasVeto = model.coherenceReports[profileId]?.band == .veto

        return VStack(spacing: 0) {
            // Drawer Header
            HStack(spacing: 10) {
                Text("Profile Settings")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(Palette.text)

                Spacer()

                let drawerDeleteDisabled = !model.serverState.isRunning || isBusy
                Button {
                    showingDeleteConfirm = true
                } label: {
                    Image(systemName: "trash")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(Palette.readableInk(for: Palette.failed, scheme: colorScheme))
                        .frame(width: 26, height: 26)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(Palette.failed.opacity(0.12))
                        )
                        .opacity(drawerDeleteDisabled ? 0.45 : 1.0)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(drawerDeleteDisabled)
                .help("Delete profile")
                .accessibilityLabel("Delete Profile")

                Button {
                    withAnimation(.easeOut(duration: 0.16)) {
                        setInspectorOpen(false)
                    }
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 26, height: 26)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(Palette.inset.opacity(0.7))
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Close Settings (⌘I)")
                .accessibilityLabel("Close Profile Settings")
            }
            .padding(.horizontal, 18)
            .frame(height: 52)

            // Clean 4-item segmented switcher: Route · Device · Health · Agent
            HStack(spacing: 2) {
                ForEach(SettingsDrawerTab.allCases) { tab in
                    let selected = activeDrawerTab == tab
                    Button {
                        selectLens(tab.primaryLens, openDrawer: true)
                    } label: {
                        HStack(spacing: 5) {
                            Text(tab.rawValue)
                                .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? Palette.text : Palette.textDim)
                                .lineLimit(1)
                            if tab == .health && hasVeto {
                                Circle()
                                    .fill(Palette.failed)
                                    .frame(width: 5.5, height: 5.5)
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .frame(height: 28)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(selected ? Palette.raised : Color.clear)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(tab.rawValue) settings")
                    .accessibilityAddTraits(selected ? [.isSelected] : [])
                }
            }
            .padding(3)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(Palette.inset)
            )
            .padding(.horizontal, 18)
            .padding(.bottom, 14)

            HairlineDivider()

            // Calm Scrollable Content
            ScrollViewReader { scrollProxy in
                ScrollView(.vertical, showsIndicators: true) {
                    VStack(alignment: .leading, spacing: 18) {
                        switch activeDrawerTab {
                        case .route:
                            routeSettingsTab(draft: draft, profile: profile)
                        case .device:
                            deviceSettingsTab(draft: draft, profile: profile)
                        case .health:
                            healthSettingsTab(draft: draft)
                        }
                    }
                    .padding(18)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .onChange(of: showAdvancedDevice) { _, expanded in
                    guard expanded else { return }
                    withAnimation(.easeOut(duration: 0.2)) {
                        scrollProxy.scrollTo("advanced-hardware-section", anchor: .top)
                    }
                }
                .onChange(of: showMoreRouteOptions) { _, expanded in
                    guard expanded else { return }
                    withAnimation(.easeOut(duration: 0.2)) {
                        scrollProxy.scrollTo("more-route-options-section", anchor: .top)
                    }
                }
                .onChange(of: showTechnicalHealth) { _, expanded in
                    guard expanded else { return }
                    withAnimation(.easeOut(duration: 0.2)) {
                        scrollProxy.scrollTo("technical-health-section", anchor: .top)
                    }
                }
                .onChange(of: showLiveCookies) { _, expanded in
                    guard expanded else { return }
                    withAnimation(.easeOut(duration: 0.2)) {
                        scrollProxy.scrollTo("live-cookies-section", anchor: .top)
                    }
                }
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    // Sticky Quiet Save Strip (ONLY shown when dirty).
                    // Using safeAreaInset keeps ScrollView's identity stable when `isDirty`
                    // flips on the first keystroke so active text fields keep focus.
                    if isDirty {
                        VStack(spacing: 0) {
                            HairlineDivider()
                            HStack(spacing: 10) {
                                Text(draft.wrappedValue.isValid ? "Unsaved changes" : "Check required fields")
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(Palette.readableInk(for: Palette.starting, scheme: colorScheme))
                                    .lineLimit(1)

                                Spacer(minLength: 6)

                                Button("Discard") {
                                    showingDiscardConfirm = true
                                }
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(Palette.textDim)
                                .buttonStyle(.plain)

                                Button {
                                    Task { await model.save(profileId: profileId, spec: draft.wrappedValue.spec) }
                                } label: {
                                    Text("Save")
                                        .font(.system(size: 12.5, weight: .semibold))
                                        .foregroundStyle(Palette.contrastingInk(on: Palette.accent, scheme: colorScheme))
                                        .padding(.horizontal, 14)
                                        .frame(height: 28)
                                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.accent))
                                }
                                .buttonStyle(.plain)
                                .disabled(!draft.wrappedValue.isValid || !model.serverState.isRunning || isBusy)
                            }
                            .padding(.horizontal, 18)
                            .frame(height: 46)
                            .background(Palette.inset)
                        }
                    }
                }
            }
        }
    }

    // MARK: - Tab 1: Route

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa", "#f472b6",
    ]

    private func routeSettingsTab(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        let hasIdentity = draft.wrappedValue.identityId != nil
        let proxySelection = Binding<String?>(
            get: { draft.wrappedValue.proxyId },
            set: { next in
                var updated = draft.wrappedValue
                updated.selectProxy(next)
                draft.wrappedValue = updated
            }
        )
        let attachedProxy = draft.wrappedValue.proxyId.flatMap { pid in
            model.proxies.first(where: { $0.id == pid })
        }
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)

        return VStack(alignment: .leading, spacing: 16) {
            // Profile Name
            calmField("Profile name") {
                TextField("Profile name", text: draft.name)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
            }

            // Folder & Tags
            calmField("Folder") {
                TextField("Unfiled", text: draft.folderText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                    .accessibilityLabel("Profile folder")
                    .help("One level of folders to group profiles in the sidebar and All Profiles. Leave blank for Unfiled.")
            }

            calmField("Tags") {
                TextField("client-a, warm-up", text: draft.tagsText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                    .accessibilityLabel("Profile tags, comma separated")
                    .help("Comma-separated labels for filtering. Up to 20, 32 characters each.")
            }

            // Proxy Selector
            calmField("Proxy", detail: isRunning ? "Locked while running" : nil) {
                if isRunning {
                    HStack(spacing: 8) {
                        Image(systemName: "lock.fill")
                            .font(.system(size: 10.5))
                            .foregroundStyle(Palette.textFaint)
                        Text(attachedProxy?.name ?? "Direct connection")
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        Spacer()
                        if let ip = profile.observedEgressIp ?? attachedProxy?.expectedIp {
                            Text(ip)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                } else {
                    Picker("Proxy", selection: proxySelection) {
                        Text("None — direct connection").tag(String?.none)
                        if let selectedId = draft.wrappedValue.proxyId,
                           !model.proxies.contains(where: { $0.id == selectedId }) {
                            Text("Unavailable (\(selectedId))").tag(String?.some(selectedId))
                        }
                        ForEach(model.proxies) { proxy in
                            let proto = (proxy.kind == .socks5 && proxy.socksRemoteDns) ? "SOCKS5h" : proxy.kind.label
                            Text("\(proxy.name) · \(proto)").tag(String?.some(proxy.id))
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                if let proxy = attachedProxy, !isRunning {
                    let ip = profile.observedEgressIp ?? proxy.expectedIp ?? "\(proxy.host):\(proxy.port)"
                    let cc = proxy.expectedCountry.map { "\($0.uppercased()) · " } ?? ""
                    Text("\(cc)\(ip) · \(proxy.socksRemoteDns ? "SOCKS5h" : proxy.kind.label)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .padding(.top, 2)
                }
            }

            if draft.wrappedValue.proxyRequired && draft.wrappedValue.proxyId == nil {
                HStack(spacing: 8) {
                    Text("Attach a proxy to launch")
                        .font(.system(size: 12.5))
                        .foregroundStyle(warnInk)
                    Spacer()
                    Button("Allow direct") {
                        draft.wrappedValue.proxyRequired = false
                    }
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(accentInk)
                    .buttonStyle(.plain)
                }
            }

            VStack(alignment: .leading, spacing: 11) {
                calmToggleRow("Require proxy", isOn: draft.proxyRequired)
                    .disabled(isRunning && draft.wrappedValue.proxyId == nil)

                calmToggleRow("Sync timezone & language to proxy", isOn: draft.settings.autoAdjustFromProxyGeo)

                calmToggleRow("Purge stale WAF cookies on IP change", isOn: draft.settings.autoPurgeWafOnEgressChange)
            }

            HairlineDivider()

            // Geo Identity & Locale
            calmField("Geo identity") {
                HStack(spacing: 8) {
                    Picker("Geo identity", selection: draft.identityId) {
                        Text("None").tag(String?.none)
                        if let selectedId = draft.wrappedValue.identityId,
                           !model.identities.contains(where: { $0.id == selectedId }) {
                            Text("Unavailable").tag(String?.some(selectedId))
                        }
                        ForEach(model.identities) { identity in
                            Text("\(identity.timezone) · \(identity.language)")
                                .tag(String?.some(identity.id))
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity, alignment: .leading)

                    if let identityId = draft.wrappedValue.identityId,
                       let identity = model.identities.first(where: { $0.id == identityId }) {
                        Button("Match OS") {
                            let preset = HardwareFootprintPreset.defaultFor(claimedOs: identity.claimedOs)
                            var updated = draft.wrappedValue
                            preset.apply(to: &updated.settings, geometry: &updated.geometry)
                            draft.wrappedValue = updated
                        }
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(accentInk)
                        .buttonStyle(.plain)
                    }
                }
            }

            calmField("Timezone") {
                MonoField(placeholder: "Europe/Berlin", text: optionalBinding(draft, \.timezone))
                    .opacity(hasIdentity ? 0.65 : 1.0)
            }

            calmField("Language") {
                MonoField(placeholder: "de-DE,de;q=0.9,en-US;q=0.8", text: optionalBinding(draft, \.acceptLanguages))
                    .opacity(hasIdentity ? 0.65 : 1.0)
            }

            calmField("Homepage") {
                MonoField(placeholder: "about:blank", text: optionalBinding(draft, \.homepage))
            }

            HairlineDivider()

            // Collapsed More Options (color, lifecycle, technical IDs)
            CalmDisclosure(
                title: "More options & IDs",
                detail: showMoreRouteOptions ? "Hide" : "Show",
                titleSize: 12.5,
                titleColor: Palette.textDim,
                isExpanded: $showMoreRouteOptions
            ) {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        Text("Status")
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.textDim)
                        Spacer()
                        Menu {
                            Button("Ready") { Task { await model.setProfileLifecycle(profileId: profile.id, state: .ready) } }
                            Button("Warming") { Task { await model.setProfileLifecycle(profileId: profile.id, state: .warming) } }
                            Button("Quarantined") { Task { await model.setProfileLifecycle(profileId: profile.id, state: .quarantined) } }
                            Button("Cooldown (30m)") { Task { await model.setProfileLifecycle(profileId: profile.id, state: .cooldown, cooldownMinutes: 30) } }
                            Divider()
                            Button("Burned", role: .destructive) { Task { await model.setProfileLifecycle(profileId: profile.id, state: .burned) } }
                        } label: {
                            HStack(spacing: 4) {
                                Text(profile.lifecycleState.label)
                                    .font(.system(size: 12.5, weight: .medium))
                                Image(systemName: "chevron.up.chevron.down")
                                    .font(.system(size: 9))
                            }
                            .foregroundStyle(Palette.text)
                        }
                        .menuStyle(.borderlessButton)
                        .disabled(!model.serverState.isRunning || isBusy)
                    }

                    HStack(spacing: 8) {
                        Text("Color")
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.textDim)
                        Spacer()
                        ForEach(Self.colorPresets, id: \.self) { swatch in
                            let selected = draft.wrappedValue.color.lowercased() == swatch.lowercased()
                            Button {
                                draft.wrappedValue.color = swatch
                            } label: {
                                Circle()
                                    .fill(Color(hex: swatch) ?? Palette.accent)
                                    .frame(width: 15, height: 15)
                                    .padding(2)
                                    .overlay(
                                        Circle().strokeBorder(selected ? Palette.text : Color.clear, lineWidth: 1.5)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    VStack(alignment: .leading, spacing: 5) {
                        idRow("ID", profile.id)
                        if let ip = profile.observedEgressIp { idRow("Egress", ip) }
                        idRow("Created", profile.createdAt)
                    }
                    .padding(.top, 2)
                }
                .padding(.top, 10)
            }
            .id("more-route-options-section")

            HairlineDivider()

            // Quiet bottom actions: Clone · Export · Delete
            HStack(spacing: 8) {
                Button("Clone") {
                    Task { await model.duplicateProfile(id: profile.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .disabled(!model.serverState.isRunning || isBusy)

                Button("Export") {
                    Task { _ = await model.exportArchive(profileId: profile.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .disabled(!model.serverState.isRunning || isBusy || isRunning)

                Spacer()

                Button {
                    showingDeleteConfirm = true
                } label: {
                    Label("Delete Profile", systemImage: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .disabled(!model.serverState.isRunning || isBusy)
            }
        }
    }

    // MARK: - Tab 2: Device

    /// Non-optional Picker tags (`0` represents Host / unset `nil`) so macOS SwiftUI
    /// menu Pickers always match and select every option reliably.
    private static let cpuCoreOptions: [Int] = [0, 4, 6, 8, 10, 12, 14, 16, 24, 32]
    private static let deviceMemoryOptions: [Int] = [0, 2, 4, 8]

    private func deviceSettingsTab(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        let s = draft.wrappedValue.settings
        let gpuWarning = webglOsMismatch(draft.wrappedValue)
        let osMismatch = claimedOsMismatch(draft.wrappedValue)
        let activePlatform = detectedDevicePlatform(s)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)

        let quickDevices: [(title: String, subtitle: String, icon: String, platform: String, preset: HardwareFootprintPreset)] = [
            ("MacBook Pro", "Apple Silicon · Retina", "laptopcomputer", "macOS", HardwareFootprintPreset.macosPresets.first ?? UserAgentPreset.all[2].footprint),
            ("Windows 11", "Desktop · Direct3D11", "desktopcomputer", "Windows", HardwareFootprintPreset.windowsPresets.first ?? UserAgentPreset.all[0].footprint),
            ("Pixel 9", "Android · Mobile", "iphone", "Android", HardwareFootprintPreset.mobilePresets.first ?? UserAgentPreset.all[6].footprint),
            ("Linux", "Desktop · Mesa OpenGL", "terminal", "Linux", HardwareFootprintPreset.linuxPresets.first ?? UserAgentPreset.all[5].footprint),
        ]

        return VStack(alignment: .leading, spacing: 16) {
            // 1-Click Device Preset Cards (2×2 clean grid)
            VStack(alignment: .leading, spacing: 8) {
                Text("Device preset")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(Palette.textDim)

                let cols = [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]
                LazyVGrid(columns: cols, spacing: 8) {
                    ForEach(quickDevices, id: \.title) { item in
                        let selected = activePlatform == item.platform
                        Button {
                            var updated = draft.wrappedValue
                            updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                            item.preset.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: item.platform == "Android")
                            draft.wrappedValue = updated
                        } label: {
                            VStack(alignment: .leading, spacing: 4) {
                                Image(systemName: item.icon)
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(selected ? accentInk : Palette.textDim)
                                Text(item.title)
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text(item.subtitle)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(Palette.textFaint)
                                    .lineLimit(1)
                            }
                            .padding(11)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .fill(selected ? Palette.accent.opacity(colorScheme == .light ? 0.10 : 0.14) : Palette.inset)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .strokeBorder(selected ? Palette.accent.opacity(0.55) : Palette.stroke, lineWidth: 1)
                            )
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            // Full 48-Blueprint Picker + Randomize
            calmField("Specific model (48 presets)") {
                Picker(
                    "Model",
                    selection: Binding(
                        get: {
                            let st = draft.wrappedValue.settings
                            return HardwareFootprintPreset.all.first { preset in
                                st.userAgent == preset.userAgent
                                    && st.webglRenderer == preset.webglRenderer
                                    && st.hardwareConcurrency == preset.hardwareConcurrency
                            }?.id ?? "__custom"
                        },
                        set: { next in
                            guard let preset = HardwareFootprintPreset.all.first(where: { $0.id == next }) else { return }
                            var updated = draft.wrappedValue
                            preset.apply(to: &updated.settings, geometry: &updated.geometry)
                            draft.wrappedValue = updated
                        }
                    )
                ) {
                    Section("macOS (15)") {
                        ForEach(HardwareFootprintPreset.macosPresets) { preset in
                            Text("macOS · \(preset.name)").tag(preset.id)
                        }
                    }
                    Section("Windows (15)") {
                        ForEach(HardwareFootprintPreset.windowsPresets) { preset in
                            Text("Windows · \(preset.name)").tag(preset.id)
                        }
                    }
                    Section("Android (15)") {
                        ForEach(HardwareFootprintPreset.mobilePresets) { preset in
                            Text("Android · \(preset.name)").tag(preset.id)
                        }
                    }
                    Section("Linux (3)") {
                        ForEach(HardwareFootprintPreset.linuxPresets) { preset in
                            Text("Linux · \(preset.name)").tag(preset.id)
                        }
                    }
                    Text("Custom hardware").tag("__custom")
                }
                .labelsHidden()
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            HStack(spacing: 8) {
                Button {
                    randomizeHardwareFootprint(draft: draft)
                } label: {
                    Label("Randomize", systemImage: "dice")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, filled: false, compact: true))

                Button {
                    randomizeMobileFootprint(draft: draft)
                } label: {
                    Label("Mobile", systemImage: "iphone")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                if s.hasHardwareFootprint {
                    Button("Reset") {
                        var updated = draft.wrappedValue
                        updated.settings.userAgent = nil
                        updated.settings.clearHardwareFootprint()
                        updated.geometry.maxWidth = 1512
                        updated.geometry.maxHeight = 982
                        draft.wrappedValue = updated
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .help("Use this Mac's hardware")
                }
            }

            // Browser Engine Preference (`vendored` auto, `hollow` strict native, `stock` CDP fallback)
            calmField("Browser engine") {
                let engineStatus = ThemedEngineInstaller.inspectEngineStatus(in: model.server.dataRoot)
                let caption: String = switch draft.wrappedValue.engine {
                case .vendored:
                    if let hollow = engineStatus.installedHollowVersions.first {
                        "Auto · uses installed Hollow Engine (\(hollow.version)) natively"
                    } else {
                        "Auto · Chrome for Testing CDP overrides (Hollow Engine not yet installed)"
                    }
                case .hollow:
                    if let hollow = engineStatus.installedHollowVersions.first {
                        "Locked · Native C++ startup fingerprint (\(hollow.version))"
                    } else {
                        "Locked · Requires Hollow Engine installed under Settings › Appearance"
                    }
                case .stock:
                    "Fallback · Forces stock Chrome with CDP/JS overrides"
                }
                VStack(alignment: .leading, spacing: 5) {
                    Picker("Engine", selection: draft.engine) {
                        ForEach(ProfileEngine.allCases, id: \.self) { kind in
                            Text(kind.label).tag(kind)
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .disabled(isRunning)

                    Text(caption)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Palette.textFaint)
                }
            }

            // Concise mismatch warning ONLY when triggered
            if let gpuWarning {
                HStack(spacing: 8) {
                    Text(gpuWarning.message)
                        .font(.system(size: 12))
                        .foregroundStyle(warnInk)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button("Fix") {
                        var updated = draft.wrappedValue
                        gpuWarning.preset.apply(to: &updated.settings, geometry: &updated.geometry)
                        draft.wrappedValue = updated
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true, compact: true))
                }
                .padding(10)
                .background(Palette.starting.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            } else if let osMismatch {
                HStack(spacing: 8) {
                    Text("Identity is \(osMismatch.claimed.label), device is \(osMismatch.uaPlatform).")
                        .font(.system(size: 12))
                        .foregroundStyle(warnInk)
                    Spacer()
                    Button("Match") {
                        let common = HardwareFootprintPreset.randomCommon(for: osMismatch.claimed)
                        var updated = draft.wrappedValue
                        common.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: false)
                        draft.wrappedValue = updated
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true, compact: true))
                }
                .padding(10)
                .background(Palette.starting.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            // Quiet current device summary — clicking anywhere expands Advanced hardware & WebGL
            let noiseCount = [s.canvasNoise, s.audioNoise, s.clientRectsNoise, s.mediaDevicesSpoof].filter { $0 }.count
            Button {
                withAnimation(.easeOut(duration: 0.16)) {
                    showAdvancedDevice.toggle()
                }
            } label: {
                VStack(alignment: .leading, spacing: 6) {
                    summaryRow("GPU", shortGpuName(s.webglRenderer))
                    summaryRow(
                        "Compute",
                        "\(s.hardwareConcurrency.map { "\($0) cores" } ?? "Host") · \(s.deviceMemory.map { "\($0) GB" } ?? "Host")"
                    )
                    summaryRow(
                        "Screen",
                        (s.screenWidth != nil && s.screenHeight != nil) ? "\(s.screenWidth!) × \(s.screenHeight!)" : "Auto"
                    )
                    summaryRow(
                        "Privacy noise",
                        noiseCount > 0 ? "Active (\(noiseCount)/4)" : "Off"
                    )
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(showAdvancedDevice ? "Hide advanced hardware & WebGL" : "Edit advanced hardware & WebGL")

            HairlineDivider()

            // Full-width clickable Advanced Hardware & WebGL Disclosure (all low-level controls preserved!)
            CalmDisclosure(
                title: "Advanced hardware & WebGL",
                detail: showAdvancedDevice ? "Hide" : "Edit",
                isExpanded: $showAdvancedDevice
            ) {
                VStack(alignment: .leading, spacing: 14) {
                    calmField("WebGL vendor") {
                        MonoField(placeholder: "Google Inc. (NVIDIA)", text: optionalBinding(draft, \.webglVendor))
                    }

                    calmField("WebGL renderer") {
                        MonoMultilineField(
                            placeholder: "ANGLE (NVIDIA…)",
                            text: optionalBinding(draft, \.webglRenderer),
                            minHeight: 58,
                            maxHeight: 88
                        )
                    }

                    calmField("User-Agent", detail: s.userAgent != nil ? (copiedUA ? "Copied" : nil) : "Default") {
                        VStack(alignment: .leading, spacing: 6) {
                            MonoMultilineField(
                                placeholder: "Default Chrome user agent",
                                text: optionalBinding(draft, \.userAgent),
                                minHeight: 58,
                                maxHeight: 88
                            )

                            if let ua = s.userAgent, !ua.isEmpty {
                                Button(copiedUA ? "Copied User-Agent" : "Copy User-Agent") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(ua, forType: .string)
                                    copiedUA = true
                                    Task {
                                        try? await Task.sleep(for: .seconds(1.5))
                                        copiedUA = false
                                    }
                                }
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(accentInk)
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    HStack(spacing: 10) {
                        let coreChoices: [Int] = {
                            if let cur = s.hardwareConcurrency, cur > 0, !Self.cpuCoreOptions.contains(cur) {
                                return (Self.cpuCoreOptions + [cur]).sorted()
                            }
                            return Self.cpuCoreOptions
                        }()
                        let cpuSelection = Binding<Int>(
                            get: { draft.wrappedValue.settings.hardwareConcurrency ?? 0 },
                            set: { draft.wrappedValue.settings.hardwareConcurrency = ($0 == 0 ? nil : $0) }
                        )
                        calmField("CPU cores") {
                            Picker("CPU", selection: cpuSelection) {
                                ForEach(coreChoices, id: \.self) { cores in
                                    Text(cores == 0 ? "Host" : "\(cores) cores").tag(cores)
                                }
                            }
                            .pickerStyle(.menu)
                            .labelsHidden()
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        let ramChoices: [Int] = {
                            if let cur = s.deviceMemory, cur > 0, !Self.deviceMemoryOptions.contains(cur) {
                                return (Self.deviceMemoryOptions + [cur]).sorted()
                            }
                            return Self.deviceMemoryOptions
                        }()
                        let ramSelection = Binding<Int>(
                            get: { draft.wrappedValue.settings.deviceMemory ?? 0 },
                            set: { draft.wrappedValue.settings.deviceMemory = ($0 == 0 ? nil : $0) }
                        )
                        calmField("Memory") {
                            Picker("RAM", selection: ramSelection) {
                                ForEach(ramChoices, id: \.self) { mem in
                                    Text(mem == 0 ? "Host" : "\(mem) GB").tag(mem)
                                }
                            }
                            .pickerStyle(.menu)
                            .labelsHidden()
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }

                    HStack(spacing: 10) {
                        calmField("Screen width") { IntField(value: draft.settings.screenWidth) }
                        calmField("Screen height") { IntField(value: draft.settings.screenHeight) }
                    }

                    let setNoise: (WritableKeyPath<BrowserSettings, Bool>, Bool) -> Void = { keyPath, on in
                        var updated = draft.wrappedValue
                        updated.settings[keyPath: keyPath] = on
                        let st = updated.settings
                        if st.canvasNoise || st.audioNoise || st.clientRectsNoise || st.mediaDevicesSpoof {
                            if updated.settings.noiseSeed == nil {
                                updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                            }
                        } else {
                            updated.settings.noiseSeed = profile.settings.noiseSeed
                        }
                        draft.wrappedValue = updated
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("Fingerprint noise & flags")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(Palette.textDim)
                            Spacer()
                            if s.canvasNoise || s.audioNoise || s.clientRectsNoise || s.mediaDevicesSpoof {
                                Button("Roll seed") {
                                    draft.wrappedValue.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                                }
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(accentInk)
                                .buttonStyle(.plain)
                            }
                        }

                        calmToggleRow("Canvas noise", isOn: Binding(get: { s.canvasNoise }, set: { setNoise(\.canvasNoise, $0) }), mini: true)
                        calmToggleRow("Audio noise", isOn: Binding(get: { s.audioNoise }, set: { setNoise(\.audioNoise, $0) }), mini: true)
                        calmToggleRow("ClientRects noise", isOn: Binding(get: { s.clientRectsNoise }, set: { setNoise(\.clientRectsNoise, $0) }), mini: true)
                        calmToggleRow("Spoof media devices", isOn: Binding(get: { s.mediaDevicesSpoof }, set: { setNoise(\.mediaDevicesSpoof, $0) }), mini: true)
                        calmToggleRow("Hide automation flags", isOn: draft.settings.hideAutomation, mini: true)
                        calmToggleRow("Humanize typing & clicks", isOn: draft.settings.humanizeInput, mini: true)
                        calmToggleRow("Headless mode", isOn: draft.settings.headless, mini: true)

                        FieldRow(label: "Default AI step limit") {
                            Picker(
                                "Default AI step limit",
                                selection: Binding<Int>(
                                    get: { draft.wrappedValue.settings.defaultMaxSteps ?? 24 },
                                    set: { next in
                                        draft.wrappedValue.settings.defaultMaxSteps = (next == 24) ? nil : next
                                    }
                                )
                            ) {
                                Text("12 steps").tag(12)
                                Text("24 steps (Default)").tag(24)
                                Text("40 steps").tag(40)
                                Text("75 steps").tag(75)
                                Text("120 steps").tag(120)
                                Text("200 steps").tag(200)
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 200, alignment: .leading)
                        }
                    }
                }
                .padding(.top, 12)
            }
            .id("advanced-hardware-section")
        }
    }

    private func cleanIpCard(_ assessment: CleanIpAssessment) -> some View {
        let tint: Color = switch assessment.status {
        case "pass": Palette.live
        case "warn": Palette.starting
        case "fail": Palette.failed
        default: Palette.textDim
        }
        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("cleanip.io")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text(assessment.statusLabel)
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(Palette.readableInk(for: tint, scheme: colorScheme))
                Spacer(minLength: 4)
                if let score = assessment.score {
                    Text("\(score)/100")
                        .font(.system(size: 13, weight: .semibold, design: .monospaced))
                        .foregroundStyle(Palette.text)
                }
                if let grade = assessment.grade {
                    Text(grade)
                        .font(.system(size: 13, weight: .semibold, design: .monospaced))
                        .foregroundStyle(Palette.readableInk(for: tint, scheme: colorScheme))
                }
            }
            Text(assessment.summary)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            if let flags = assessment.flagsSummary, !flags.isEmpty {
                Text(flags)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            if let url = assessment.safeReportURL {
                Link(destination: url) {
                    Text(assessment.linkTitle)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.accent)
                }
            }
        }
        .padding(11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(tint.opacity(0.08))
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    // MARK: - Tab 3: Health (Score + 1-Click Auto-fix + Findings + Technical Gates & Cookies)

    private func healthSettingsTab(draft: Binding<ProfileDraft>) -> some View {
        let coherence = model.coherenceReports[profileId]
        let isChecking = model.checkingCoherence.contains(profileId)
        let isFixing = model.fixingCoherence.contains(profileId)
        let lastFix = model.lastCoherenceFixes[profileId]
        let cookieCount = model.cookies[profileId]?.count ?? coherence?.storage.totalCookies ?? 0
        let bandColor: Color = switch coherence?.band {
        case .ready: Palette.live
        case .caution: Palette.starting
        case .veto: Palette.failed
        case nil: Palette.accent
        }
        let bandInk = Palette.readableInk(for: bandColor, scheme: colorScheme)
        let statusWord: String = switch coherence?.band {
        case .ready: "Ready"
        case .caution: "Needs review"
        case .veto: "Needs fix"
        case nil: "Not checked"
        }

        return VStack(alignment: .leading, spacing: 16) {
            // Calm Score Readout
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if let c = coherence {
                        Text("\(Int(c.score.rounded()))")
                            .font(.system(size: 32, weight: .semibold))
                            .monospacedDigit()
                            .foregroundStyle(bandInk)
                        Text("/ 100")
                            .font(.system(size: 14))
                            .foregroundStyle(Palette.textFaint)
                        Text("·")
                            .foregroundStyle(Palette.textFaint)
                        Text(statusWord)
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(bandInk)
                    } else {
                        Text("Not checked yet")
                            .font(.system(size: 18, weight: .semibold))
                            .foregroundStyle(Palette.text)
                    }
                }

                Text(healthShortCaption(coherence))
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.textDim)
            }

            if let cleanip = coherence?.cleanip {
                cleanIpCard(cleanip)
            }

            // Direct 1-click Auto-fix + Check actions
            HStack(spacing: 8) {
                if let c = coherence, c.autoFixableCount > 0 {
                    Button {
                        Task {
                            if let fixed = await model.fixCoherence(profileId: profileId) {
                                draft.wrappedValue = ProfileDraft(profile: fixed.profile)
                            }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "wand.and.stars")
                                .font(.system(size: 11.5, weight: .semibold))
                            Text(isFixing ? "Fixing…" : "Auto-fix \(c.autoFixableCount) issues")
                                .font(.system(size: 13, weight: .semibold))
                        }
                        .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.live))
                    }
                    .buttonStyle(.plain)
                    .disabled(isFixing || isChecking || !model.serverState.isRunning)
                }

                Button {
                    Task { await model.copyCoherenceReceipt(profileId: profileId) }
                } label: {
                    Text("Copy receipt")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 14)
                        .frame(height: 36)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(Palette.inset)
                        )
                }
                .buttonStyle(.plain)
                .disabled(isChecking || isFixing || !model.serverState.isRunning)
                .help("Copy a coherence receipt with cookies and full IP addresses removed.")

                Button {
                    Task { await model.auditCoherence(profileId: profileId) }
                } label: {
                    Text(isChecking ? "Checking…" : (coherence == nil ? "Run health check" : "Re-check"))
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(
                            (coherence?.autoFixableCount ?? 0) == 0
                                ? Palette.contrastingInk(on: Palette.accent, scheme: colorScheme)
                                : Palette.text
                        )
                        .frame(maxWidth: (coherence?.autoFixableCount ?? 0) == 0 ? .infinity : nil)
                        .padding(.horizontal, 14)
                        .frame(height: 36)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill((coherence?.autoFixableCount ?? 0) == 0 ? Palette.accent : Palette.inset)
                        )
                }
                .buttonStyle(.plain)
                .disabled(isChecking || isFixing || !model.serverState.isRunning)
            }

            // Applied fix summary (when just fixed)
            if let fix = lastFix, !fix.appliedFixes.isEmpty {
                VStack(alignment: .leading, spacing: 5) {
                    Text(String(format: "Fixed: %.0f → %.0f / 100", fix.beforeScore, fix.afterScore))
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                    ForEach(fix.appliedFixes.prefix(3), id: \.self) { item in
                        Text("• \(item)")
                            .font(.system(size: 12))
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(11)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.live.opacity(0.09))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            // Plain-English flagged issues (concise, scannable)
            if let c = coherence {
                let flaggedGates = c.gates.filter { $0.status != .pass }
                if !flaggedGates.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(flaggedGates) { gate in
                            let dotTint: Color = gate.status == .veto ? Palette.failed : Palette.starting
                            HStack(alignment: .top, spacing: 9) {
                                StatusDot(color: dotTint, size: 7)
                                    .padding(.top, 5)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(gate.name)
                                        .font(.system(size: 13, weight: .medium))
                                        .foregroundStyle(Palette.text)
                                    Text(gate.summary)
                                        .font(.system(size: 12))
                                        .foregroundStyle(Palette.textDim)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                    }
                }
                if !c.auditFindings.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(c.auditFindings.prefix(6)) { finding in
                            HStack(alignment: .top, spacing: 9) {
                                StatusDot(color: finding.severity == "fatal" ? Palette.failed : Palette.starting, size: 7)
                                    .padding(.top, 5)
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        Text(finding.title)
                                            .font(.system(size: 13, weight: .medium))
                                            .foregroundStyle(Palette.text)
                                        if finding.autoFixable {
                                            Text("Auto-fix")
                                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                                .padding(.horizontal, 5)
                                                .padding(.vertical, 1)
                                                .background(Palette.live.opacity(0.15), in: Capsule())
                                                .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                                        }
                                    }
                                    Text(finding.detail)
                                        .font(.system(size: 12))
                                        .foregroundStyle(Palette.textDim)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                    }
                }

                if !c.storage.wafTokens.isEmpty {
                    HStack(spacing: 8) {
                        Text("\(c.storage.wafTokens.count) stale WAF cookie\(c.storage.wafTokens.count == 1 ? "" : "s")")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(Palette.readableInk(for: Palette.starting, scheme: colorScheme))
                        Spacer()
                        Button(model.purgingWafTokens.contains(profileId) ? "Purging…" : "Purge") {
                            Task { await model.purgeWafTokens(profileId: profileId) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                        .disabled(model.purgingWafTokens.contains(profileId))
                    }
                }
            }

            calmToggleRow(
                "Allow country mismatch",
                isOn: Binding(
                    get: { draft.wrappedValue.settings.allowGeoMismatch },
                    set: { enabled in
                        draft.wrappedValue.settings.allowGeoMismatch = enabled
                        let spec = draft.wrappedValue.spec
                        Task { _ = await model.save(profileId: profileId, spec: spec) }
                    }
                )
            )

            calmToggleRow(
                "Block launch if health is low",
                isOn: Binding(
                    get: { draft.wrappedValue.settings.requireCoherenceReady },
                    set: { enabled in
                        draft.wrappedValue.settings.requireCoherenceReady = enabled
                        let spec = draft.wrappedValue.spec
                        Task { _ = await model.save(profileId: profileId, spec: spec) }
                    }
                )
            )

            HairlineDivider()

            // Collapsed Technical Gates & Live Fingerprint Disclosure
            CalmDisclosure(
                title: "Technical gates & fingerprint",
                detail: showTechnicalHealth ? "Hide" : "Inspect",
                isExpanded: $showTechnicalHealth
            ) {
                fingerprintInspectorContent(draft: draft)
                    .padding(.top, 8)
            }
            .id("technical-health-section")

            HairlineDivider()

            // Collapsed Live Cookies & WAF Tokens Disclosure
            CalmDisclosure(
                title: "Live cookies & WAF tokens",
                detail: cookieCount > 0 ? "\(cookieCount)" : (showLiveCookies ? "Hide" : "Show"),
                isExpanded: $showLiveCookies
            ) {
                cookiesInspectorContent()
                    .padding(.top, 8)
            }
            .id("live-cookies-section")
        }
    }

    // MARK: - Embedded Technical Wrappers (Zero Removed Features)

    private func fingerprintInspectorContent(draft: Binding<ProfileDraft>) -> some View {
        FingerprintView(
            profileId: profileId,
            isRunning: isRunning,
            isChecking: model.checkingFingerprint.contains(profileId),
            report: model.fingerprints[profileId],
            onCheck: { Task { await model.inspectFingerprint(profileId: profileId) } },
            onOpenBrowserSettings: { selectLens(.hardware, openDrawer: true) },
            coherence: model.coherenceReports[profileId],
            isCheckingCoherence: model.checkingCoherence.contains(profileId),
            isFixingCoherence: model.fixingCoherence.contains(profileId),
            lastCoherenceFix: model.lastCoherenceFixes[profileId],
            isPurgingWaf: model.purgingWafTokens.contains(profileId),
            history: model.coherenceHistory[profileId] ?? [],
            onAuditCoherence: { Task { await model.auditCoherence(profileId: profileId) } },
            onFixCoherence: {
                Task {
                    if let fixed = await model.fixCoherence(profileId: profileId) {
                        draft.wrappedValue = ProfileDraft(profile: fixed.profile)
                    }
                }
            },
            onPurgeWafTokens: { Task { await model.purgeWafTokens(profileId: profileId) } },
            onLoadHistory: { Task { await model.loadCoherenceHistory(profileId: profileId) } },
            requireCoherenceReady: draft.wrappedValue.settings.requireCoherenceReady,
            onToggleRequireCoherenceReady: { enabled in
                draft.wrappedValue.settings.requireCoherenceReady = enabled
                let spec = draft.wrappedValue.spec
                Task { _ = await model.save(profileId: profileId, spec: spec) }
            },
            compact: true,
            onToggleExpand: nil,
            embeddedInHealthSettings: true,
            loadLab: { await model.fingerprintLab(profileId: profileId) }
        )
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func cookiesInspectorContent() -> some View {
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
                    await model.launch(profileId: profileId, themed: defaultLaunchThemed)
                    if model.running[profileId] != nil {
                        await model.loadCookies(profileId: profileId)
                    }
                }
            },
            inspection: CookiesBackend.ready ? model.cookieInspections[profileId] : nil,
            isGrading: CookiesBackend.ready && model.gradingCookies.contains(profileId),
            onInspect: { data in
                guard CookiesBackend.ready else { return }
                Task { await model.inspectCookieJar(profileId: profileId, fileData: data) }
            },
            compact: true,
            onToggleExpand: nil
        )
        .id(profileId)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    // MARK: - Calm Form & Formatting Helpers

    private func calmToggleRow(_ label: String, isOn: Binding<Bool>, mini: Bool = false) -> some View {
        HStack(spacing: 10) {
            Text(label)
                .font(.system(size: mini ? 12.5 : 13))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Spacer(minLength: 8)
            Toggle("", isOn: isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(mini ? .mini : .small)
        }
    }

    private func calmField<Content: View>(
        _ label: String,
        detail: String? = nil,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(label)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(Palette.textDim)
                Spacer()
                if let detail {
                    Text(detail)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Palette.textFaint)
                }
            }
            content()
        }
    }

    private func summaryRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textFaint)
                .frame(width: 82, alignment: .leading)
            Text(value)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 0)
        }
    }

    private func healthShortCaption(_ report: CoherenceReport?) -> String {
        guard let c = report else { return "Checks proxy, timezone, device, and cookies." }
        switch c.band {
        case .ready:
            return "All checks passing. Ready to browse."
        case .caution:
            return "Minor mismatches found before launch."
        case .veto:
            return c.autoFixableCount > 0
                ? "\(c.autoFixableCount) mismatch\(c.autoFixableCount == 1 ? "" : "es") ready to auto-fix."
                : "Mismatches detected before launch."
        }
    }

    private func detectedDevicePlatform(_ s: BrowserSettings) -> String {
        guard let ua = s.userAgent?.lowercased(), !ua.isEmpty else { return "" }
        if ua.contains("android") { return "Android" }
        if ua.contains("windows") { return "Windows" }
        if ua.contains("x11") || ua.contains("linux") { return "Linux" }
        if ua.contains("macintosh") || ua.contains("mac os x") { return "macOS" }
        return ""
    }

    private func shortGpuName(_ renderer: String?) -> String {
        guard let r = renderer, !r.isEmpty else { return "Default GPU" }
        if let m = r.range(of: "Apple M[^,)]+", options: .regularExpression) { return String(r[m]) }
        if let g = r.range(of: "(GeForce (RTX|GTX) [0-9]{4}( Ti)?|Iris\\(R\\) Xe|UHD Graphics|Adreno[^,)]+|Mali-[^,)]+|Radeon [^,(]+)", options: .regularExpression) {
            return String(r[g]).replacingOccurrences(of: "(R)", with: "")
        }
        return String(r.prefix(28))
    }

    private func idRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label)
                .font(.system(size: 11.5))
                .foregroundStyle(Palette.textFaint)
                .frame(width: 58, alignment: .leading)
            Text(value)
                .font(Typo.monoMicro)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    private func optionalBinding(
        _ draft: Binding<ProfileDraft>,
        _ keyPath: WritableKeyPath<BrowserSettings, String?>
    ) -> Binding<String> {
        Binding(
            get: { draft.wrappedValue.settings[keyPath: keyPath] ?? "" },
            set: { draft.wrappedValue.settings[keyPath: keyPath] = $0.isEmpty ? nil : $0 }
        )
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
        chosen.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: false)
        draft.wrappedValue = updated
    }

    private func randomizeMobileFootprint(draft: Binding<ProfileDraft>) {
        let chosen = HardwareFootprintPreset.randomMobile(
            avoidingUserAgent: draft.wrappedValue.settings.userAgent,
            avoidingRenderer: draft.wrappedValue.settings.webglRenderer
        )
        var updated = draft.wrappedValue
        updated.identityId = nil
        updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
        chosen.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: true)
        draft.wrappedValue = updated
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
            uaOs = .windows; uaLabel = "Windows"
        } else if lower.contains("iphone") || lower.contains("ipad") {
            uaOs = nil; uaLabel = "iOS"
        } else if lower.contains("android") {
            uaOs = nil; uaLabel = "Android"
        } else if lower.contains("macintosh") || lower.contains("mac os x") {
            uaOs = .macos; uaLabel = "macOS"
        } else if lower.contains("linux") || lower.contains("x11") {
            uaOs = .linux; uaLabel = "Linux"
        } else {
            return nil
        }
        return uaOs != identity.claimedOs ? (identity.claimedOs, uaLabel) : nil
    }

    private func gpuFamily(_ text: String) -> String? {
        if text.contains("nvidia") || text.contains("geforce") || text.contains("quadro") { return "nvidia" }
        if text.contains("amd") || text.contains("radeon") { return "amd" }
        if text.contains("intel") || text.contains("iris(r)") || text.contains("uhd graphics") { return "intel" }
        if text.contains("apple") || text.contains("metal") { return "apple" }
        if text.contains("qualcomm") || text.contains("adreno") { return "qualcomm" }
        if text.contains("samsung") || text.contains("xclipse") { return "samsung" }
        if text.contains("(arm") || text.contains("mali-") || text.contains("immortalis") { return "arm" }
        return nil
    }

    private func webglOsMismatch(_ draft: ProfileDraft) -> (message: String, preset: HardwareFootprintPreset)? {
        guard let ua = draft.settings.userAgent?.lowercased(), !ua.isEmpty else { return nil }
        let vendor = (draft.settings.webglVendor ?? "").lowercased()
        let renderer = (draft.settings.webglRenderer ?? "").lowercased()
        let catalog = HardwareFootprintPreset.all + HardwareFootprintPreset.commonPool

        let targetPlatform: String? = {
            if ua.contains("android") { return "Android" }
            if ua.contains("windows") { return "Windows" }
            if ua.contains("x11") || ua.contains("linux") { return "Linux" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "macOS" }
            return nil
        }()
        guard let platform = targetPlatform,
              let fallbackPreset = catalog.first(where: { $0.platform == platform }) else {
            return nil
        }

        let isSoftware = renderer.contains("swiftshader")
            || renderer.contains("llvmpipe")
            || renderer.contains("software rasterizer")
            || renderer.contains("softwarerasterizer")
            || renderer.contains("basic render")
            || renderer.contains("mesa offscreen")
        if isSoftware {
            return ("Software WebGL renderer exposes automation.", fallbackPreset)
        }
        if let vf = gpuFamily(vendor), let rf = gpuFamily(renderer), vf != rf {
            return ("WebGL vendor contradicts WebGL renderer.", fallbackPreset)
        }

        let isMobileGpu = renderer.contains("adreno")
            || renderer.contains("mali-")
            || renderer.contains("immortalis")
            || renderer.contains("powervr")
            || renderer.contains("xclipse")
            || renderer.contains("apple gpu")

        switch platform {
        case "Android":
            if renderer.isEmpty
                || renderer.contains("apple")
                || renderer.contains("direct3d")
                || renderer.contains("d3d11")
                || renderer.contains("mesa ")
                || renderer.contains("geforce")
                || renderer.contains("rtx ")
                || renderer.contains("gtx ")
                || renderer.contains("radeon rx")
                || renderer.contains("iris(r)")
                || renderer.contains("uhd graphics") {
                return ("GPU doesn't match Android.", fallbackPreset)
            }
        case "Windows":
            if renderer.isEmpty
                || renderer.contains("apple")
                || renderer.contains("metal")
                || renderer.contains("mesa ")
                || isMobileGpu {
                return ("GPU doesn't match Windows.", fallbackPreset)
            }
        case "Linux":
            if renderer.isEmpty
                || renderer.contains("apple")
                || renderer.contains("metal")
                || renderer.contains("direct3d")
                || renderer.contains("d3d11")
                || isMobileGpu {
                return ("GPU doesn't match Linux.", fallbackPreset)
            }
        case "macOS":
            if renderer.isEmpty
                || renderer.contains("direct3d")
                || renderer.contains("d3d11")
                || renderer.contains("mesa ")
                || vendor.contains("nvidia")
                || renderer.contains("nvidia")
                || renderer.contains("geforce")
                || renderer.contains("rtx ")
                || renderer.contains("gtx ")
                || isMobileGpu {
                return ("GPU doesn't match macOS.", fallbackPreset)
            }
        default:
            break
        }
        return nil
    }
}

// MARK: - Optional integer field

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
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(focused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
            )
            .contentShape(Rectangle())
            .onTapGesture { focused = true }
            .focused($focused)
            .onAppear(perform: syncFromValue)
            .onChange(of: value) { syncFromValue() }
            .onChange(of: text) { _, _ in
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
    }

    private func commit() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed), parsed > 0 {
            value = parsed
        } else {
            syncFromValue()
        }
    }
}

// MARK: - User Agent Switcher (Preserved for contract & studio reuse)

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
            name: "Chrome 146 (Windows 11)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome",
                name: "Chrome 146 · Intel UHD Graphics",
                platform: "Windows",
                icon: "desktopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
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
            name: "Chrome 146 · Iris Xe (Windows 11)",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome-158",
                name: "Chrome 146 · Intel Iris Xe",
                platform: "Windows",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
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
            name: "Chrome 146 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome",
                name: "Chrome 146 · Apple M1",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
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
            name: "Chrome 146 · M2 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome-158",
                name: "Chrome 146 · Apple M2",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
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
            name: "Edge 146 (Windows 11)",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36 Edg/146.0.0.0",
            footprint: HardwareFootprintPreset(
                id: "win-edge",
                name: "Edge 146 · Intel UHD Graphics",
                platform: "Windows",
                icon: "window.shade.closed",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36 Edg/146.0.0.0",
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
            name: "Chrome 146 (Linux)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "linux-chrome",
                name: "Chrome 146 · Mesa Intel UHD 620",
                platform: "Linux",
                icon: "terminal",
                userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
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
            name: "Chrome 146 (Pixel 9)",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "android-chrome",
                name: "Pixel 9 Mobile",
                platform: "Android",
                icon: "phone",
                userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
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

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            MonoMultilineField(
                placeholder: "User agent string",
                text: Binding(
                    get: { userAgent ?? "" },
                    set: { userAgent = $0.isEmpty ? nil : $0 }
                ),
                minHeight: 54,
                maxHeight: 84
            )
        }
    }
}
