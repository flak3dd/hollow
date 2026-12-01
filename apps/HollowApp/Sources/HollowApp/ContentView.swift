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
    case allProfiles
    case proxies
    case identities
    case archives
    case agents
    case appearance
    case preferences
    case log
    case help
}

extension NavItem {
    /// A stable string for SceneStorage, so the window reopens where it was.
    var storageKey: String {
        switch self {
        case .overview: "overview"
        case .server: "server"
        case let .profile(id): "profile:\(id)"
        case .allProfiles: "allProfiles"
        case .proxies: "proxies"
        case .identities: "identities"
        case .archives: "archives"
        case .agents: "agents"
        case .appearance: "appearance"
        case .preferences: "preferences"
        case .log: "log"
        case .help: "help"
        }
    }

    init?(storageKey: String) {
        if storageKey.hasPrefix("profile:") {
            let id = String(storageKey.dropFirst("profile:".count))
            guard !id.isEmpty else { return nil }
            self = .profile(id)
            return
        }
        let all: [NavItem] = [.overview, .server, .allProfiles, .proxies, .identities, .archives, .agents, .appearance, .preferences, .log, .help]
        guard let match = all.first(where: { $0.storageKey == storageKey }) else { return nil }
        self = match
    }
}

/// Sidebar width limits; the width itself is remembered across launches.
enum SidebarLayout {
    static let defaultWidth: Double = 244
    static let range: ClosedRange<Double> = 200...380
    static func clamp(_ width: Double) -> Double { min(max(width, range.lowerBound), range.upperBound) }
}

struct ContentView: View {
    @Bindable var model: AppModel
    @State private var nav: NavItem? = .overview
    @State private var showBanner = true
    @State private var pendingNav: NavItem?
    @State private var showDiscardConfirm = false
    @State private var showBatchDeleteConfirm = false
    @State private var showStopAllConfirm = false
    @SceneStorage("hollow.nav") private var savedNav = "overview"
    @SceneStorage("hollow.sidebarCollapsed") private var sidebarCollapsed = false
    @AppStorage("hollow.sidebarWidth") private var sidebarWidth = SidebarLayout.defaultWidth
    @State private var dragStartWidth: Double?
    /// True from restoring the saved screen until the model's first implicit
    /// profile pick, which must not override the restored screen.
    @State private var restoredFromScene = false
    @AppStorage(HollowPrefs.hasSeenFirstRunTour) private var hasSeenFirstRunTour = false
    @AppStorage(HollowPrefs.appearanceMode) private var appearanceModeRaw = AppearanceMode.storedDefault
    @Environment(\.colorScheme) private var colorScheme

    private var appearanceMode: AppearanceMode { AppearanceMode.from(appearanceModeRaw) }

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
                if !sidebarCollapsed {
                    Sidebar(model: model, nav: navBinding, onRequestBatchDelete: {
                        showBatchDeleteConfirm = true
                    }, onRequestStopAll: {
                        showStopAllConfirm = true
                    })
                        .frame(width: SidebarLayout.clamp(sidebarWidth))
                        .transition(.move(edge: .leading))
                    sidebarDivider
                }
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background {
                        ZStack {
                            Palette.void
                            if colorScheme == .dark {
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
        // nil follows macOS. NSApp.appearance is set too because SwiftUI
        // doesn't reliably drop back to the system scheme when
        // preferredColorScheme goes from a value to nil.
        .preferredColorScheme(appearanceMode.colorScheme)
        .onAppear { NSApp?.appearance = appearanceMode.nsAppearance }
        .onChange(of: appearanceModeRaw) { _, _ in
            NSApp?.appearance = appearanceMode.nsAppearance
        }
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
            if oldId == nil, nav == .overview || restoredFromScene, !model.presentCreateProfile {
                restoredFromScene = false
                return
            }
            restoredFromScene = false
            if let id, model.profiles.contains(where: { $0.id == id }) {
                requestNav(.profile(id))
            }
        }
        .onAppear {
            if let restored = NavItem(storageKey: savedNav), restored != nav {
                nav = restored
                restoredFromScene = true
            }
        }
        .onChange(of: nav) { _, item in
            savedNav = item?.storageKey ?? "overview"
        }
        .onChange(of: model.toggleSidebarRequest) { _, _ in
            withAnimation(.easeInOut(duration: 0.18)) { sidebarCollapsed.toggle() }
        }
        .onChange(of: model.navRequest) { _, request in
            guard let request else { return }
            model.navRequest = nil
            requestNav(request)
        }
        // Drop a profile archive anywhere on the window to import it.
        .dropDestination(for: URL.self) { urls, _ in
            let archives = urls.filter(DropImport.isArchive)
            guard let first = archives.first, model.serverState.isRunning else { return false }
            Task { _ = await model.importArchive(path: first.path) }
            return true
        }
        .sheet(isPresented: $model.showQuickJump) {
            QuickJumpView(model: model) { item in
                handleQuickJump(item)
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
        .sheet(isPresented: Binding(
            get: { model.presentFirstRunTour },
            set: { newValue in
                if !newValue { hasSeenFirstRunTour = true }
                model.presentFirstRunTour = newValue
            }
        )) {
            FirstRunTourView(
                model: model,
                onNavigate: { requestNav($0) },
                onCreateProfile: { model.requestCreateProfile() }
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

    /// A 1pt line with a wider invisible grab area; drag to resize the
    /// sidebar, double-click to reset it.
    private var sidebarDivider: some View {
        Rectangle()
            .fill(Palette.stroke)
            .frame(width: 1)
            .overlay {
                Color.clear
                    .frame(width: 7)
                    .contentShape(Rectangle())
                    .onHover { inside in
                        if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                    }
                    .gesture(
                        DragGesture(minimumDistance: 1)
                            .onChanged { value in
                                let start = dragStartWidth ?? SidebarLayout.clamp(sidebarWidth)
                                if dragStartWidth == nil { dragStartWidth = start }
                                sidebarWidth = SidebarLayout.clamp(start + value.translation.width)
                            }
                            .onEnded { _ in dragStartWidth = nil }
                    )
                    .onTapGesture(count: 2) { sidebarWidth = SidebarLayout.defaultWidth }
                    .help("Drag to resize the sidebar; double-click to reset")
            }
            .accessibilityHidden(true)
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

    private func handleQuickJump(_ item: QuickJumpItem) {
        let parts = item.id.split(separator: ":", maxSplits: 1).map(String.init)
        guard parts.count == 2 else { return }
        switch parts[0] {
        case "profile": requestNav(.profile(parts[1]))
        case "action":
            if parts[1] == "new" { model.requestCreateProfile() }
            if parts[1] == "refresh" { Task { await model.refresh() } }
        case "nav":
            let map: [String: NavItem] = [
                "overview": .overview, "agents": .agents, "proxies": .proxies,
                "identities": .identities, "archives": .archives, "server": .server, "profiles": .allProfiles,
                "log": .log, "help": .help,
            ]
            if let target = map[parts[1]] { requestNav(target) }
        default: break
        }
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
        case .allProfiles:
            AllProfilesView(model: model) { id in requestNav(.profile(id)) }
        case .proxies:
            ProxiesView(model: model)
        case .identities:
            IdentitiesView(model: model)
        case .archives:
            ArchivesView(model: model)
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
                        .font(.system(.body, weight: .semibold))
                        .foregroundStyle(Palette.accent)
                        .frame(width: 30, height: 30)
                        .background(Palette.accent.opacity(DesignTokens.Opacity.tint))
                        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Hollow")
                            .font(.system(.body, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("BROWSER WORKSPACE")
                            .font(.system(.caption2, weight: .medium))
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

    @AppStorage(HollowPrefs.appearanceMode) private var appearanceModeRaw = AppearanceMode.storedDefault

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
        let mode = AppearanceMode.from(appearanceModeRaw)
        return Menu {
            Picker("Appearance", selection: $appearanceModeRaw) {
                ForEach(AppearanceMode.allCases) { option in
                    Label(option.label, systemImage: option.icon).tag(option.rawValue)
                }
            }
            .pickerStyle(.inline)
        } label: {
            Image(systemName: mode.icon)
                .font(.system(.body, weight: .medium))
                .foregroundStyle(Palette.textDim)
                .frame(width: 30, height: 30)
                .background(Palette.elevated.opacity(0.65))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Appearance: \(mode.label)")
        .accessibilityLabel("Appearance, \(mode.label)")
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
                .font(.system(.subheadline))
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
                    .font(.system(.caption2, weight: .bold))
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

struct Sidebar: View {
    @Bindable var model: AppModel
    @Binding var nav: NavItem?
    var onRequestBatchDelete: () -> Void = {}
    var onRequestStopAll: () -> Void = {}
    @State private var profileQuery = ""
    @State private var renameId: String?
    @State private var renameText = ""
    @State private var newFolderFor: Set<String>?
    @State private var newFolderName = ""
    @State private var newTagFor: Set<String>?
    @State private var newTagName = ""
    /// Collapsed sidebar folders, newline-separated (folder names may hold commas).
    @AppStorage("hollow.sidebar.collapsedFolders") private var collapsedFoldersRaw = ""
    @FocusState private var sidebarFocused: Bool

    private var collapsedFolders: Set<String> {
        Set(collapsedFoldersRaw.split(separator: "\n").map(String.init))
    }

    private func toggleFolder(_ folder: String) {
        var set = collapsedFolders
        if set.contains(folder) { set.remove(folder) } else { set.insert(folder) }
        collapsedFoldersRaw = set.sorted().joined(separator: "\n")
    }

    private var matchingProfiles: [Profile] {
        let q = profileQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return model.profiles }
        return model.profiles.filter { profile in
            let state = model.running[profile.id] != nil ? "running live" : "stopped"
            let proxy = profile.proxyId != nil ? "proxy configured" : "no proxy configured"
            return ([profile.name, profileOsBadge(profile), state, proxy, profile.folder ?? ""] + profile.tags)
                .contains { $0.localizedCaseInsensitiveContains(q) }
        }
    }

    /// Folder groups for the sidebar. A search shows every match, expanded.
    private var profileGroups: [ProfileOrganisation.Group] {
        ProfileOrganisation.grouped(matchingProfiles)
    }

    private func isCollapsed(_ group: ProfileOrganisation.Group) -> Bool {
        guard let f = group.folder, profileQuery.isEmpty else { return false }
        return collapsedFolders.contains(f)
    }

    /// Visible rows in on-screen order (keyboard and shift-click walk this).
    private var filteredProfiles: [Profile] {
        profileGroups.flatMap { isCollapsed($0) ? [] : $0.profiles }
    }

    private var matchingCount: Int { matchingProfiles.count }

    @ViewBuilder
    private func folderHeader(_ group: ProfileOrganisation.Group) -> some View {
        let collapsed = isCollapsed(group)
        Button {
            if let f = group.folder { toggleFolder(f) }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: group.folder == nil ? "tray" : (collapsed ? "chevron.right" : "chevron.down"))
                    .font(.system(size: 9, weight: .semibold))
                    .frame(width: 10)
                Text(group.title)
                    .font(Typo.small.weight(.semibold))
                    .lineLimit(1)
                Spacer()
                Text("\(group.profiles.count)")
                    .font(Typo.small)
            }
            .foregroundStyle(Palette.textFaint)
            .padding(.horizontal, 8)
            .padding(.top, 6)
            .padding(.bottom, 2)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(group.folder == nil || !profileQuery.isEmpty)
        .accessibilityLabel("\(group.title) folder, \(group.profiles.count) profiles\(collapsed ? ", collapsed" : "")")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    group("Workspace") {
                        row(.overview, "Overview", "square.grid.2x2")
                        row(.allProfiles, "All profiles", "tablecells", badge: model.profiles.isEmpty ? nil : "\(model.profiles.count)")
                        agentRow
                    }

                    group(
                        model.hasCurrentWorkspaceData || model.profiles.isEmpty ? "Profiles" : "Profiles (cached)",
                        trailing: model.hasCurrentWorkspaceData
                            ? "\(matchingCount)\(profileQuery.isEmpty ? "" : "/\(model.profiles.count)")"
                            : "—",
                        headerActionTitle: "+ New",
                        headerAction: model.serverState.isRunning ? { model.requestCreateProfile() } : nil
                    ) {
                        SearchField(placeholder: "Search profiles", text: $profileQuery, focusTrigger: model.focusProfileSearch)
                            .padding(.bottom, 4)
                            .accessibilityLabel("Filter profiles")

                        LazyVStack(alignment: .leading, spacing: 3) {
                            let groups = profileGroups
                            let showHeaders = groups.contains { $0.folder != nil }
                            ForEach(groups) { group in
                                if showHeaders { folderHeader(group) }
                                if !isCollapsed(group) {
                                    ForEach(group.profiles) { profile in
                                        profileRow(profile)
                                    }
                                }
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
                        } else if matchingProfiles.isEmpty {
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
        .alert("Rename profile", isPresented: Binding(
            get: { renameId != nil },
            set: { if !$0 { renameId = nil } }
        )) {
            TextField("Name", text: $renameText)
            Button("Rename") {
                if let id = renameId {
                    let name = renameText
                    Task { await model.renameProfile(id: id, to: name) }
                }
                renameId = nil
            }
            Button("Cancel", role: .cancel) { renameId = nil }
        }
        .alert("New folder", isPresented: Binding(get: { newFolderFor != nil }, set: { if !$0 { newFolderFor = nil } })) {
            TextField("Folder name", text: $newFolderName)
            Button("Move") {
                if let ids = newFolderFor { let name = newFolderName; Task { await model.moveProfiles(ids, toFolder: name) } }
                newFolderFor = nil
            }
            Button("Cancel", role: .cancel) { newFolderFor = nil }
        }
        .alert("New tag", isPresented: Binding(get: { newTagFor != nil }, set: { if !$0 { newTagFor = nil } })) {
            TextField("Tag", text: $newTagName)
            Button("Add") {
                if let ids = newTagFor { let name = newTagName; Task { await model.setTag(name, on: ids, present: true) } }
                newTagFor = nil
            }
            Button("Cancel", role: .cancel) { newTagFor = nil }
        }
    }

    /// "Move to Folder" and "Tags" menus shared by the row and batch menus.
    @ViewBuilder
    private func organiseMenus(_ ids: Set<String>) -> some View {
        Menu("Move to Folder") {
            Button("Unfiled") { Task { await model.moveProfiles(ids, toFolder: nil) } }
            let folders = ProfileOrganisation.folders(in: model.profiles)
            if !folders.isEmpty { Divider() }
            ForEach(folders, id: \.self) { f in
                Button(f) { Task { await model.moveProfiles(ids, toFolder: f) } }
            }
            Divider()
            Button("New Folder…") { newFolderName = ""; newFolderFor = ids }
        }
        Menu("Tags") {
            ForEach(ProfileOrganisation.tags(in: model.profiles), id: \.tag) { t in
                let allHave = ids.allSatisfy { id in
                    model.profiles.first { $0.id == id }?.tags.contains { $0.lowercased() == t.tag.lowercased() } ?? false
                }
                Button(allHave ? "Remove \(t.tag)" : "Add \(t.tag)") {
                    Task { await model.setTag(t.tag, on: ids, present: !allHave) }
                }
            }
            Divider()
            Button("New Tag…") { newTagName = ""; newTagFor = ids }
        }
    }

    private var profileEmptyMessage: String {
        guard model.serverState.isRunning else { return model.serverState.isStarting ? "Starting Hollow…" : "Profiles load once Hollow is running" }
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
        let route = isRunning ? model.exitRoute(profileId: profile.id) : nil
        let launching = model.launchProgress[profile.id] != nil
        let a11y = "\(profile.name), \(launching ? "launching" : (isBusy ? "busy" : (isRunning ? "running" : "stopped"))), \(hasProxy ? "proxy configured" : "no proxy configured")\(route.map { ", exit IP \($0.label)" } ?? "")"
        let liveText = route?.country.map { "LIVE · \($0)" } ?? "LIVE"
        let checking = model.checkingCoherence.contains(profile.id) || model.fixingCoherence.contains(profile.id)
        let badgeText = launching ? "STARTING" : (checking ? "CHECKING" : (isBusy ? "BUSY" : (isRunning ? liveText : (hasProxy ? "Proxy set" : osTag))))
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
            Button("Rename…") {
                renameText = profile.name
                renameId = profile.id
            }
            Button("Duplicate") {
                Task { await model.duplicateProfile(id: profile.id) }
            }
            Menu("Assign Proxy") {
                Button("None (direct)") { Task { await model.assignProxy(nil, to: [profile.id]) } }
                if !model.proxies.isEmpty { Divider() }
                ForEach(model.proxies) { proxy in
                    Button(proxy.name) { Task { await model.assignProxy(proxy.id, to: [profile.id]) } }
                }
            }
            .disabled(isRunning)
            organiseMenus([profile.id])
            Button("Run Setup Check") {
                nav = .profile(profile.id)
                model.profileTabRequest = .fingerprint
                Task { await model.auditCoherence(profileId: profile.id) }
            }
            Divider()
            if let port = model.running[profile.id] {
                Button("Copy Debug Address (127.0.0.1:\(port))") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString("127.0.0.1:\(port)", forType: .string)
                }
            }
            Button("Copy Profile ID") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(profile.id, forType: .string)
            }
            Button("Export archive") {
                Task { _ = await model.exportArchive(profileId: profile.id) }
            }
            .disabled(isRunning)
            Divider()
            Button(inBatch ? "Deselect" : "Add to selection") {
                model.toggleBatchSelection(id: profile.id)
            }
            Divider()
            Button("Delete…", role: .destructive) {
                model.setBatchSelection([profile.id], anchor: profile.id)
                onRequestBatchDelete()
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
                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                    Task { await model.launchProfiles(ids: ids, themed: themed) }
                } label: {
                    Label("Launch", systemImage: "play.fill")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(live == ids.count || !model.serverState.isRunning)
                .accessibilityLabel("Launch selected profiles")

                Button {
                    Task { await model.stopProfiles(ids: ids) }
                } label: {
                    Label("Stop", systemImage: "stop.fill")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.starting))
                .disabled(live == 0)
                .accessibilityLabel("Stop selected browsers")
            }
            HStack(spacing: 6) {
                Menu {
                    Menu("Assign Proxy") {
                        Button("None (direct)") { Task { await model.assignProxy(nil, to: ids) } }
                        if !model.proxies.isEmpty { Divider() }
                        ForEach(model.proxies) { proxy in
                            Button(proxy.name) { Task { await model.assignProxy(proxy.id, to: ids) } }
                        }
                    }
                    organiseMenus(ids)
                    Button("Run Setup Check") { Task { await model.auditProfiles(ids: ids) } }
                    Button("Apply All Fixes") { Task { await model.fixProfiles(ids: ids) } }
                    Button("Export Archives") { Task { await model.exportArchives(ids: ids) } }
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                        .frame(maxWidth: .infinity)
                        .slabMenuLabel()
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .disabled(!model.serverState.isRunning)
                .accessibilityLabel("More actions for selected profiles")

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

    private func requestNavFromFooter(_ item: NavItem) {
        model.navRequest = item
    }

    private var footer: some View {
        VStack(spacing: 7) {
            Rectangle().fill(Palette.stroke).frame(height: 1)

            if !model.batchSelectedIds.isEmpty {
                batchBar
            }

            // Starting the local service lives in one place (the Overview
            // notice, or System › Server); the footer only stops browsers.
            if model.serverState.isRunning && !model.running.isEmpty {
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

                Spacer(minLength: 0)

                Button {
                    requestNavFromFooter(.help)
                } label: {
                    Image(systemName: "questionmark.circle")
                }
                .buttonStyle(SlabButtonStyle())
                .help("Hollow Help")
                .accessibilityLabel("Help")

                SettingsLink {
                    Image(systemName: "gearshape")
                }
                .buttonStyle(SlabButtonStyle())
                .help("Settings (⌘,)")
                .accessibilityLabel("Settings")
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 9)
        .padding(.bottom, 10)
    }
}

/// Exposes a row's hover-only quick action (Launch/Stop) to VoiceOver as a
/// named action, so it's reachable without a pointer.
private struct QuickAccessibilityAction: ViewModifier {
    let name: String
    let action: (() -> Void)?

    func body(content: Content) -> some View {
        if let action, !name.isEmpty {
            content.accessibilityAction(named: Text(name), action)
        } else {
            content
        }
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

    private var accessibilityStateValue: String {
        var parts: [String] = []
        if accessibilityHint != title {
            let prefix = "\(title), "
            parts.append(accessibilityHint.hasPrefix(prefix) ? String(accessibilityHint.dropFirst(prefix.count)) : accessibilityHint)
        } else if let subtitle {
            parts.append(subtitle)
        }
        if isBatchSelected { parts.append("in selection") }
        return parts.joined(separator: ", ")
    }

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
                            .font(.system(.subheadline))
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
                            .background(subtitleTint.opacity(DesignTokens.Opacity.tint))
                            .clipShape(RoundedRectangle(cornerRadius: 3, style: .continuous))
                    }
                    if isBatchSelected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(.subheadline))
                            .foregroundStyle(Palette.accent)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            // The name is the label; state (running, proxy, exit IP, in
            // selection) is the value, so VoiceOver reads them in that order
            // and rotor navigation by name stays clean.
            .accessibilityLabel(title)
            .accessibilityValue(accessibilityStateValue)
            .accessibilityAddTraits(isSelected ? [.isSelected] : [])
            .modifier(QuickAccessibilityAction(name: quickActionHelp, action: onQuickAction))

            if let quickActionIcon, let onQuickAction, (hovering || isSelected) {
                Button(action: onQuickAction) {
                    Image(systemName: quickActionIcon)
                        .font(.system(.caption2, weight: .bold))
                        .foregroundStyle(quickActionTint)
                        .frame(width: 18, height: 18)
                        .background(quickActionTint.opacity(DesignTokens.Opacity.tintStrong))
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
