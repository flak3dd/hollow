//
//  ContentView.swift
//  Hollow
//
//  The window shell: a status band, a hand-built sidebar, and a detail pane.
//
//  The sidebar is drawn rather than being a `List` because a control room wants
//  hover states, a running-lamp glow and a tighter row than AppKit's list gives
//  up without a fight. The trade is that selection and keyboard navigation are
//  re-implemented by hand below, so they are kept minimal and obvious.
//

import SwiftUI
import AppKit

enum NavItem: Hashable {
    case overview
    case server
    case profile(String)
    case proxies
    case identities
    case archives
    case cloudVault
    case agents
    case appearance
    case preferences
    case log
    case help
}

struct ContentView: View {
    @Bindable var model: AppModel
    @State private var nav: NavItem? = .overview
    @State private var showBanner = true
    @State private var pendingNav: NavItem?
    @State private var showDiscardConfirm = false
    @State private var showBatchDeleteConfirm = false
    @State private var showStopAllConfirm = false
    @State private var createProfileAfterTourDismiss = false
    @AppStorage(HollowPrefs.hasSeenFirstRunTour) private var hasSeenFirstRunTour = false
    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false

    var body: some View {
        VStack(spacing: 0) {
            StatusBand(
                model: model,
                showBanner: $showBanner,
                banner: model.banner,
                onBannerAction: { action in
                    if let dest = model.handleBannerAction(action) {
                        switch dest {
                        case .proxies: requestNav(.proxies)
                        case .preferences: requestNav(.preferences)
                        case .help: requestNav(.help)
                        }
                    }
                },
                onNavigate: { item in
                    requestNav(item)
                }
            )
            HStack(spacing: 0) {
                Sidebar(model: model, nav: navBinding, onRequestBatchDelete: {
                    showBatchDeleteConfirm = true
                }, onRequestStopAll: {
                    showStopAllConfirm = true
                })
                    .frame(width: 244)
                Rectangle()
                    .fill(Palette.stroke)
                    .frame(width: 1)
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background {
                        ZStack {
                            Palette.void
                            if !lightColorScheme {
                                MatrixRainBackground()
                                    .opacity(0.35)
                            }
                        }
                        // Decorative only — must not steal clicks from detail controls
                        // (ProfileHeader Launch/Save/Stop, SubnavTabBar, Export, …).
                        .allowsHitTesting(false)
                    }
            }
        }
        .background(Palette.void.allowsHitTesting(false))
        .environment(\.colorScheme, lightColorScheme ? .light : .dark)
        .preferredColorScheme(lightColorScheme ? .light : .dark)
        .onChange(of: model.profiles) { _, profiles in
            // A profile deleted elsewhere must not stay selected, leaving the
            // detail pane editing something that is gone.
            if case let .profile(id) = nav, !profiles.contains(where: { $0.id == id }) {
                applyNav(profiles.first.map { .profile($0.id) } ?? .overview)
            }
        }
        .onChange(of: model.selectedProfileId) { oldId, id in
            // Create / import / select from model should open the profile pane.
            // The model also picks the first profile during its initial refresh;
            // that implicit choice should not hide the new workspace overview.
            if oldId == nil, nav == .overview, !model.presentCreateProfile { return }
            if let id, model.profiles.contains(where: { $0.id == id }) {
                requestNav(.profile(id))
            }
        }
        .onChange(of: model.pendingOpenAgentsHub) { _, pending in
            guard pending else { return }
            model.pendingOpenAgentsHub = false
            requestNav(.agents)
        }
        .confirmationDialog(
            "Unsaved changes",
            isPresented: $showDiscardConfirm,
            titleVisibility: .visible
        ) {
            if let dirtyId = model.dirtyProfileDraftId,
               let pendingSpec = model.dirtyProfileDraftSpec {
                Button("Save & continue") {
                    let next = pendingNav
                    pendingNav = nil
                    Task {
                        if await model.save(profileId: dirtyId, spec: pendingSpec) {
                            if let next { applyNav(next) }
                        }
                    }
                }
            }
            Button("Discard changes", role: .destructive) {
                if let id = model.dirtyProfileDraftId {
                    model.noteProfileDraftDirty(profileId: id, dirty: false)
                }
                model.noteProxyDraftDirty(false)
                model.noteIdentityDraftDirty(false)
                if let pendingNav {
                    applyNav(pendingNav)
                }
                pendingNav = nil
            }
            Button("Cancel", role: .cancel) {
                if let id = model.dirtyProfileDraftId {
                    model.selectedProfileId = id
                }
                pendingNav = nil
            }
        } message: {
            Text(
                model.dirtyProfileDraftSpec != nil
                    ? "You have unsaved edits on this profile. Save them before leaving or discard them."
                    : "You have unsaved edits on this screen. Leaving now drops them."
            )
        }
        .confirmationDialog(
            "Delete \(model.batchSelectedIds.count) profiles?",
            isPresented: $showBatchDeleteConfirm,
            titleVisibility: .visible
        ) {
            Button("Delete \(model.batchSelectedIds.count) profiles", role: .destructive) {
                let ids = model.batchSelectedIds
                Task { await model.deleteProfiles(ids: ids) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Running browsers among the selection will be stopped first. This cannot be undone.")
        }
        .confirmationDialog(
            "Stop all tracked browsers?",
            isPresented: $showStopAllConfirm,
            titleVisibility: .visible
        ) {
            Button("Stop all browsers", role: .destructive) {
                Task { await model.stopAllLiveBrowsers() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This requests a stop for \(model.running.count) tracked browser\(model.running.count == 1 ? "" : "s"). Unsaved changes may be lost, and stop failures may not be reported.")
        }
        .sheet(isPresented: Binding(
            get: { model.presentCreateProfile },
            set: { model.presentCreateProfile = $0 }
        )) {
            CreateProfileSheet(model: model) {
                model.presentCreateProfile = false
            }
        }
        .sheet(
            isPresented: Binding(
                get: { model.presentFirstRunTour },
                set: { newValue in
                    if !newValue { hasSeenFirstRunTour = true }
                    model.presentFirstRunTour = newValue
                }
            ),
            onDismiss: {
                if createProfileAfterTourDismiss {
                    createProfileAfterTourDismiss = false
                    model.requestCreateProfile()
                }
            }
        ) {
            FirstRunTourView(
                serverRunning: model.serverState.isRunning,
                onCreateProfile: { createProfileAfterTourDismiss = true }
            ) {
                hasSeenFirstRunTour = true
                model.presentFirstRunTour = false
            }
        }
        .onAppear {
            if !hasSeenFirstRunTour {
                model.presentFirstRunTour = true
            }
        }
        .onChange(of: model.banner?.id) { _, _ in
            showBanner = true
        }
    }

    private var navBinding: Binding<NavItem?> {
        Binding(
            get: { nav },
            set: { requestNav($0) }
        )
    }

    private func requestNav(_ new: NavItem?) {
        guard let new else {
            nav = nil
            return
        }
        if shouldConfirmLeaving(for: new) {
            pendingNav = new
            showDiscardConfirm = true
            return
        }
        applyNav(new)
    }

    private func shouldConfirmLeaving(for new: NavItem) -> Bool {
        if let dirtyId = model.dirtyProfileDraftId,
           case let .profile(current) = nav, current == dirtyId {
            if case let .profile(target) = new, target == dirtyId { return false }
            return true
        }
        if model.hasDirtyProxyDraft, nav == .proxies, new != .proxies {
            return true
        }
        if model.hasDirtyIdentityDraft, nav == .identities, new != .identities {
            return true
        }
        return false
    }

    private func applyNav(_ new: NavItem) {
        nav = new
        if case let .profile(id) = new,
           let profile = model.profiles.first(where: { $0.id == id }) {
            model.select(profile)
        }
    }

    @ViewBuilder
    private var detail: some View {
        switch nav ?? .overview {
        case .overview:
            WorkspaceOverview(model: model, onNavigate: { requestNav($0) })
        case .server:
            ServerView(model: model)
        case let .profile(id):
            ProfileDetailView(model: model, profileId: id)
        case .proxies:
            ProxiesView(model: model)
        case .identities:
            IdentitiesView(model: model)
        case .archives:
            ArchivesView(model: model)
        case .cloudVault:
            CloudVaultView(model: model)
        case .agents:
            AgentsView(model: model)
        case .appearance:
            AppearanceView(model: model)
        case .preferences:
            PreferencesView(model: model)
        case .log:
            LogView(model: model)
        case .help:
            HelpView()
        }
    }
}

// MARK: - Status band

/// The top strip: window title on the left, live server facts on the right.
///
/// Leading padding clears the traffic lights, which a hidden title bar leaves
/// floating over the content.
private struct StatusBand: View {
    @Bindable var model: AppModel
    @Binding var showBanner: Bool
    let banner: Banner?
    var onBannerAction: ((Banner.Action) -> Void)? = nil
    var onNavigate: ((NavItem) -> Void)? = nil

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                HStack(spacing: 9) {
                    Image(systemName: "circle.hexagongrid.fill")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(Palette.accent)
                        .frame(width: 30, height: 30)
                        .background(Palette.accent.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Hollow")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("BROWSER WORKSPACE")
                            .font(.system(size: 9, weight: .medium))
                            .tracking(0.8)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
                .modifier(TitlebarDragModifier())

                // The drag surface is deliberately separate from controls.
                // On macOS 14 the fallback modifier disables hit testing on
                // its content; applying it to the entire bar disables buttons.
                Spacer(minLength: 12)
                    .frame(height: 34)
                    .contentShape(Rectangle())
                    .modifier(TitlebarDragModifier())
                ViewThatFits(in: .horizontal) {
                    facts
                    compactFacts
                }
            }
            .padding(.leading, 82)
            .padding(.trailing, 18)
            .padding(.vertical, 10)

            if let banner, showBanner {
                BannerStrip(banner: banner, dismiss: { showBanner = false }, onAction: onBannerAction)
            }
        }
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.stroke).frame(height: 1) }
    }

    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false

    private var facts: some View {
        HStack(spacing: 12) {
            serverStatusButton

            if case let .running(port) = model.serverState {
                Button {
                    onNavigate?(.server)
                } label: {
                    fact("PORT", "\(port)")
                }
                .buttonStyle(.plain)
                .help("Open Server status")
            }

            fact("PROFILES", model.hasCurrentWorkspaceData ? "\(model.profiles.count)" : "—")
            fact("LIVE", model.hasCurrentWorkspaceData ? "\(model.running.count)" : "—")
                .foregroundStyle(model.running.isEmpty ? Palette.textFaint : Palette.live)
            let awaiting = model.awaitingHumanTasks
            if let firstGated = awaiting.first {
                Button {
                    model.openProfileAgent(profileId: firstGated.profileId)
                    onNavigate?(.profile(firstGated.profileId))
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "hand.raised.fill")
                            .font(.system(size: 10, weight: .semibold))
                        Text("\(awaiting.count) Awaiting Review")
                            .font(Typo.monoSmall.weight(.semibold))
                    }
                    .foregroundStyle(Palette.starting)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(Palette.starting.opacity(0.14))
                    .clipShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("A browser task is paused awaiting your approval or input — click to open")
            }

            let agentLive = model.agentTasks.filter { $0.isLive }.count
            if agentLive > 0 {
                Button {
                    onNavigate?(.agents)
                } label: {
                    fact("AGENT", "\(agentLive) running")
                        .foregroundStyle(Palette.starting)
                }
                .buttonStyle(.plain)
                .help("Open Agents hub")
            }

            Rectangle().fill(Palette.stroke).frame(width: 1, height: 18)
            appearanceButton
            newProfileButton
        }
    }

    private var compactFacts: some View {
        HStack(spacing: 9) {
            if let firstGated = model.awaitingHumanTasks.first {
                Button {
                    model.openProfileAgent(profileId: firstGated.profileId)
                    onNavigate?(.profile(firstGated.profileId))
                } label: {
                    Image(systemName: "hand.raised.fill")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Palette.starting)
                        .frame(width: 28, height: 28)
                        .background(Palette.starting.opacity(0.14))
                        .clipShape(Circle())
                }
                .buttonStyle(.plain)
                .help("Task awaiting human review")
            }
            serverStatusButton
            appearanceButton
            newProfileButton
        }
    }

    private var serverStatusButton: some View {
        Button {
            onNavigate?(.server)
        } label: {
            HStack(spacing: 6) {
                StatusDot(color: model.serverState.tint, size: 7, glow: model.serverState.isRunning)
                Text("Server \(stateLabel)")
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.text)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 6)
            .background(model.serverState.tint.opacity(0.10))
            .clipShape(Capsule())
        }
        .buttonStyle(.plain)
        .help("Open server status")
        .accessibilityLabel("Server \(stateLabel). Open server status")
    }

    private var appearanceButton: some View {
        Button {
            lightColorScheme.toggle()
        } label: {
            Image(systemName: lightColorScheme ? "sun.max" : "moon.stars")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Palette.textDim)
                .frame(width: 30, height: 30)
                .background(Palette.elevated.opacity(0.65))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
        .help(lightColorScheme ? "Switch to dark appearance" : "Switch to light appearance")
        .accessibilityLabel(lightColorScheme ? "Switch to dark appearance" : "Switch to light appearance")
    }

    private var newProfileButton: some View {
        Button {
            model.requestCreateProfile()
        } label: {
            Label("New profile", systemImage: "plus")
        }
        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
        .disabled(!model.serverState.isRunning)
        .help("Create a new browser profile (⌘N)")
    }

    private func fact(_ label: String, _ value: String) -> some View {
        HStack(spacing: 4) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
        }
    }

    private var stateLabel: String {
        switch model.serverState {
        case .running: "online"
        case .starting: "starting"
        case .stopped: "offline"
        case .failed: "needs attention"
        }
    }
}

// MARK: - Banner

private struct BannerStrip: View {
    let banner: Banner
    let dismiss: () -> Void
    var onAction: ((Banner.Action) -> Void)? = nil

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: icon)
                .font(.system(size: 11))
                .foregroundStyle(tint)
            Text(banner.text)
                .font(Typo.small)
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
            Spacer(minLength: 8)
            if let action = banner.action {
                Button(action.title) {
                    onAction?(action)
                }
                .buttonStyle(SlabButtonStyle(tint: tint, filled: true))
            }
            Button(action: dismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .bold))
                    .foregroundStyle(Palette.textFaint)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss banner")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .background(tint.opacity(0.10))
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.stroke).frame(height: 1) }
    }

    private var tint: Color {
        switch banner.level {
        case .info: Palette.accent
        case .success: Palette.live
        case .failure: Palette.failed
        }
    }

    private var icon: String {
        switch banner.level {
        case .info: "info.circle"
        case .success: "checkmark.circle"
        case .failure: "exclamationmark.triangle"
        }
    }
}

// MARK: - Sidebar

private struct Sidebar: View {
    @Bindable var model: AppModel
    @Binding var nav: NavItem?
    var onRequestBatchDelete: () -> Void = {}
    var onRequestStopAll: () -> Void = {}
    @State private var profileQuery = ""
    @FocusState private var sidebarFocused: Bool

    private var filteredProfiles: [Profile] {
        let q = profileQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return model.profiles }
        return model.profiles.filter { profile in
            let state = model.running[profile.id] != nil ? "running live" : "stopped"
            let proxy = profile.proxyId != nil ? "proxy configured" : "no proxy configured"
            return [profile.name, profileOsBadge(profile), state, proxy]
                .contains { $0.localizedCaseInsensitiveContains(q) }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    group("Workspace") {
                        row(.overview, "Overview", "square.grid.2x2")
                        agentRow
                    }

                    group(
                        model.hasCurrentWorkspaceData || model.profiles.isEmpty ? "Profiles" : "Profiles (cached)",
                        trailing: model.hasCurrentWorkspaceData
                            ? "\(filteredProfiles.count)\(profileQuery.isEmpty ? "" : "/\(model.profiles.count)")"
                            : "—",
                        headerActionTitle: "+ New",
                        headerAction: model.serverState.isRunning ? { model.requestCreateProfile() } : nil
                    ) {
                        SearchField(placeholder: "Search profiles", text: $profileQuery)
                            .padding(.bottom, 4)
                            .accessibilityLabel("Filter profiles")

                        LazyVStack(alignment: .leading, spacing: 3) {
                            ForEach(filteredProfiles) { profile in
                                profileRow(profile)
                            }
                        }
                        if model.profiles.isEmpty {
                            VStack(alignment: .leading, spacing: 6) {
                                Text(profileEmptyMessage)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textFaint)
                                if model.hasCurrentWorkspaceData {
                                    Button("Create profile") {
                                        model.requestCreateProfile()
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                                    .accessibilityLabel("Create profile")
                                }
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                        } else if filteredProfiles.isEmpty {
                            Text("No profiles match your search")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                        }
                    }

                    group("Library") {
                        row(.proxies, "Proxies", "network", badge: model.proxies.isEmpty ? nil : "\(model.proxies.count)")
                        row(.identities, "Identities", "globe", badge: model.identities.isEmpty ? nil : "\(model.identities.count)")
                        row(.archives, "Archives", "archivebox")
                        row(.cloudVault, "Cloud Vault", "lock.icloud", badge: model.cloudSyncStatus?.enabled == true ? "E2EE" : nil)
                    }

                    group("System") {
                        row(.server, "Server", "server.rack")
                        row(.appearance, "Appearance", "paintpalette")
                        row(.preferences, "Preferences", "gearshape")
                        row(.log, "Server log", "text.alignleft")
                        row(.help, "Help", "questionmark.circle")
                    }
                }
                .padding(.horizontal, 10)
                .padding(.top, 14)
                .padding(.bottom, 12)
            }

            Spacer(minLength: 0)
            footer
        }
        .background(Palette.panel)
        .focusable()
        .focused($sidebarFocused)
        .onAppear { sidebarFocused = true }
        .onMoveCommand(perform: moveSelection)
        .onExitCommand {
            // Escape clears the filter when the sidebar owns focus.
            if !profileQuery.isEmpty { profileQuery = "" }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Sidebar")
    }

    private var profileEmptyMessage: String {
        guard model.serverState.isRunning else { return "Start server to load profiles" }
        switch model.workspaceDataState {
        case .notLoaded, .loading: return "Loading profiles…"
        case .failed: return "Could not load profiles"
        case .loaded: return "No profiles yet"
        }
    }

    // MARK: Keyboard

    private func moveSelection(_ direction: MoveCommandDirection) {
        let list = filteredProfiles
        guard !list.isEmpty else { return }
        let currentId: String? = {
            if case let .profile(id) = nav { return id }
            return model.selectedProfileId
        }()
        let idx = currentId.flatMap { id in list.firstIndex(where: { $0.id == id }) } ?? -1
        let next: Int
        switch direction {
        case .up, .left:
            next = max(0, idx <= 0 ? 0 : idx - 1)
        case .down, .right:
            next = min(list.count - 1, idx < 0 ? 0 : idx + 1)
        default:
            return
        }
        let profile = list[next]
        nav = .profile(profile.id)
    }

    // MARK: Groups and rows

    private func group<Content: View>(
        _ title: String,
        trailing: String? = nil,
        headerActionTitle: String? = nil,
        headerAction: (() -> Void)? = nil,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                SectionLabel(text: title, trailing: trailing)
                if let headerActionTitle, let headerAction {
                    Button(action: headerAction) {
                        Text(headerActionTitle)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.accent)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Palette.accent.opacity(0.14))
                            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.bottom, 2)
            content()
        }
    }

    private func row(_ item: NavItem, _ title: String, _ icon: String, badge: String? = nil) -> some View {
        SidebarRow(
            title: title,
            subtitle: badge,
            icon: icon,
            lamp: nil,
            isSelected: nav == item,
            accessibilityHint: title
        ) {
            nav = item
        }
    }

    private var agentRow: some View {
        let agentLive = model.agentTasks.filter { $0.isLive }.count
        return SidebarRow(
            title: "Agents",
            subtitle: agentLive > 0 ? "\(agentLive) live" : nil,
            icon: "brain.head.profile",
            lamp: nil,
            isSelected: nav == .agents,
            accessibilityHint: "Agents"
        ) {
            nav = .agents
        }
    }

    private func profileOsBadge(_ profile: Profile) -> String {
        if let ua = profile.settings.userAgent?.lowercased(), !ua.isEmpty {
            if ua.contains("windows") { return "Win" }
            if ua.contains("android") { return "Android" }
            if ua.contains("x11") || ua.contains("linux") { return "Linux" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "Mac" }
        }
        if let identityId = profile.identityId,
           let identity = model.identities.first(where: { $0.id == identityId }) {
            switch identity.claimedOs {
            case .macos: return "Mac"
            case .windows: return "Win"
            case .linux: return "Linux"
            }
        }
        return "Host"
    }

    private func profileRow(_ profile: Profile) -> some View {
        let isRunning = model.running[profile.id] != nil
        let isBusy = model.busy.contains(profile.id)
        let inBatch = model.batchSelectedIds.contains(profile.id)
        let osTag = profileOsBadge(profile)
        let hasProxy = profile.proxyId != nil
        let a11y = "\(profile.name), \(isBusy ? "busy" : (isRunning ? "running" : "stopped")), \(hasProxy ? "proxy configured" : "no proxy configured")"
        let badgeText = isBusy ? "BUSY" : (isRunning ? "LIVE" : (hasProxy ? "Proxy set" : osTag))
        return SidebarRow(
            title: profile.name,
            subtitle: badgeText,
            subtitleTint: isRunning ? Palette.live : Palette.textFaint,
            icon: nil,
            lamp: profileLamp(profile.color, running: isRunning),
            isSelected: nav == .profile(profile.id),
            isBatchSelected: inBatch,
            quickActionIcon: model.serverState.isRunning && !isBusy ? (isRunning ? "stop.fill" : "play.fill") : nil,
            quickActionTint: isRunning ? Palette.failed : Palette.live,
            quickActionHelp: isRunning ? "Stop browser" : "Launch browser",
            onQuickAction: {
                if isRunning {
                    Task { await model.stop(profileId: profile.id) }
                } else {
                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                    Task { await model.launch(profileId: profile.id, themed: themed) }
                }
            },
            accessibilityHint: a11y
        ) {
            handleProfileClick(profile)
        }
        .contextMenu {
            Button(isRunning ? "Stop" : "Launch") {
                if isRunning {
                    Task { await model.stop(profileId: profile.id) }
                } else {
                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                    Task { await model.launch(profileId: profile.id, themed: themed) }
                }
            }
            Button("Duplicate") {
                Task { await model.duplicateProfile(id: profile.id) }
            }
            Button("Export archive") {
                Task { _ = await model.exportArchive(profileId: profile.id) }
            }
            .disabled(isRunning)
            Divider()
            Button(inBatch ? "Deselect" : "Add to selection") {
                model.toggleBatchSelection(id: profile.id)
            }
        }
    }

    private func handleProfileClick(_ profile: Profile) {
        let flags = NSEvent.modifierFlags
        let list = filteredProfiles
        if flags.contains(.shift), let anchor = model.batchAnchorId ?? {
            if case let .profile(id) = nav { return id }
            return model.selectedProfileId
        }() {
            guard let a = list.firstIndex(where: { $0.id == anchor }),
                  let b = list.firstIndex(where: { $0.id == profile.id }) else {
                model.setBatchSelection([profile.id], anchor: profile.id)
                nav = .profile(profile.id)
                return
            }
            let lo = min(a, b), hi = max(a, b)
            let ids = Set(list[lo...hi].map(\.id))
            model.setBatchSelection(ids, anchor: anchor)
            nav = .profile(profile.id)
        } else if flags.contains(.command) {
            model.toggleBatchSelection(id: profile.id)
            nav = .profile(profile.id)
        } else {
            model.clearBatchSelection()
            nav = .profile(profile.id)
        }
    }

    // MARK: Footer

    private var batchBar: some View {
        let ids = model.batchSelectedIds
        let live = ids.filter { model.running[$0] != nil }.count
        return VStack(spacing: 6) {
            Text("\(ids.count) selected")
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 6) {
                Button {
                    Task { await model.stopProfiles(ids: ids) }
                } label: {
                    Label("Stop", systemImage: "stop.fill")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.starting))
                .disabled(live == 0)
                .accessibilityLabel("Stop selected browsers")

                Button {
                    onRequestBatchDelete()
                } label: {
                    Label("Delete", systemImage: "trash")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .accessibilityLabel("Delete selected profiles")
            }
            Button("Clear selection") {
                model.clearBatchSelection()
            }
            .buttonStyle(SlabButtonStyle())
            .frame(maxWidth: .infinity)
            .accessibilityLabel("Clear profile selection")
        }
    }

    private var footer: some View {
        VStack(spacing: 7) {
            Rectangle().fill(Palette.stroke).frame(height: 1)

            if !model.batchSelectedIds.isEmpty {
                batchBar
            }

            if !model.serverState.isRunning {
                Button {
                    Task { await model.startServer() }
                } label: {
                    Label(
                        model.serverState.isStarting ? "Starting…" : "Start server",
                        systemImage: "play.fill"
                    )
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                .disabled(model.serverState.isStarting)
                .accessibilityLabel(model.serverState.isStarting ? "Starting server" : "Start server")
            } else if !model.running.isEmpty {
                Button(action: onRequestStopAll) {
                    Label("Stop all browsers", systemImage: "stop.circle")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.starting))
                .accessibilityLabel("Stop all browsers")
            }

            HStack(spacing: 6) {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle())
                .help("Refresh (⌘R)")
                .disabled(!model.serverState.isRunning)
                .accessibilityLabel("Refresh")

                Button {
                    model.server.openPanel()
                } label: {
                    Image(systemName: "safari")
                }
                .buttonStyle(SlabButtonStyle())
                .help("Open the web panel")
                .disabled(!model.serverState.isRunning)
                .accessibilityLabel("Open web panel")

                Button {
                    model.requestCreateProfile()
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(SlabButtonStyle())
                .help("New profile (⌘N)")
                .disabled(!model.serverState.isRunning)
                .accessibilityLabel("New profile")
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 9)
        .padding(.bottom, 10)
    }
}

/// One sidebar row, with hover, quick action, and selection.
private struct SidebarRow: View {
    let title: String
    var subtitle: String? = nil
    var subtitleTint: Color = Palette.textFaint
    let icon: String?
    let lamp: AnyView?
    let isSelected: Bool
    var isBatchSelected: Bool = false
    var quickActionIcon: String? = nil
    var quickActionTint: Color = Palette.live
    var quickActionHelp: String = ""
    var onQuickAction: (() -> Void)? = nil
    let accessibilityHint: String
    let action: () -> Void

    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(
        title: String,
        subtitle: String? = nil,
        subtitleTint: Color = Palette.textFaint,
        icon: String,
        lamp: AnyView? = nil,
        isSelected: Bool,
        isBatchSelected: Bool = false,
        accessibilityHint: String? = nil,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.subtitle = subtitle
        self.subtitleTint = subtitleTint
        self.icon = icon
        self.lamp = lamp.map { AnyView($0) }
        self.isSelected = isSelected
        self.isBatchSelected = isBatchSelected
        self.accessibilityHint = accessibilityHint ?? title
        self.action = action
    }

    init(
        title: String,
        subtitle: String? = nil,
        subtitleTint: Color = Palette.textFaint,
        icon: String? = nil,
        lamp: (some View)? = nil,
        isSelected: Bool,
        isBatchSelected: Bool = false,
        quickActionIcon: String? = nil,
        quickActionTint: Color = Palette.live,
        quickActionHelp: String = "",
        onQuickAction: (() -> Void)? = nil,
        accessibilityHint: String? = nil,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.subtitle = subtitle
        self.subtitleTint = subtitleTint
        self.icon = icon
        self.lamp = lamp.map { AnyView($0) }
        self.isSelected = isSelected
        self.isBatchSelected = isBatchSelected
        self.quickActionIcon = quickActionIcon
        self.quickActionTint = quickActionTint
        self.quickActionHelp = quickActionHelp
        self.onQuickAction = onQuickAction
        self.accessibilityHint = accessibilityHint ?? title
        self.action = action
    }

    var body: some View {
        HStack(spacing: 6) {
            Button(action: action) {
                HStack(spacing: 8) {
                    if let lamp {
                        lamp.frame(width: 12, height: 12)
                    } else if let icon {
                        Image(systemName: icon)
                            .font(.system(size: 11))
                            .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                            .frame(width: 12)
                    }
                    Text(title)
                        .font(Typo.body.weight(isSelected ? .medium : .regular))
                        .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    if let subtitle {
                        Text(subtitle)
                            .font(Typo.monoSmall)
                            .foregroundStyle(subtitleTint)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(subtitleTint.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 3, style: .continuous))
                    }
                    if isBatchSelected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(Palette.accent)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(accessibilityHint)
            .accessibilityAddTraits(isSelected ? [.isSelected] : [])

            if let quickActionIcon, let onQuickAction, (hovering || isSelected) {
                Button(action: onQuickAction) {
                    Image(systemName: quickActionIcon)
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(quickActionTint)
                        .frame(width: 18, height: 18)
                        .background(quickActionTint.opacity(0.16))
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                }
                .buttonStyle(.plain)
                .help(quickActionHelp)
                .accessibilityLabel("\(quickActionHelp): \(title)")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(background)
        )
        .overlay(alignment: .leading) {
            // A selection bar rather than a fill, so the row's own lamp
            // keeps its colour.
            Rectangle()
                .fill(Palette.accent)
                .frame(width: 2.5, height: isSelected ? 18 : 0)
                .opacity(isSelected ? 1 : 0)
                .clipShape(RoundedRectangle(cornerRadius: 1))
                .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: isSelected)
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovering)
    }

    private var background: Color {
        if isSelected { Palette.elevated.opacity(0.85) }
        else if isBatchSelected { Palette.accent.opacity(0.15) }
        else if hovering { Palette.elevated.opacity(0.45) }
        else { .clear }
    }
}
