//
//  ContentView.swift
//  Hollow
//
//  Hollow Calm shell — ONLY TWO REGIONS:
//  - Left Calm Profile Sidebar (220pt, bg.deep, 1pt right hairline):
//    Quiet brand mark + "+" new profile button, clean single-line profile list,
//    and quiet 1-click footer hubs (All Profiles, Proxies, Agents, Vault, Settings)
//    with ⌘K search and Light/Dark toggle.
//  - Spacious Main Canvas (bg.base):
//    Active profile workspace, All Profiles overview, or calm consolidated hubs.
//

import SwiftUI
import AppKit
import UniformTypeIdentifiers

enum NavItem: Hashable {
    case overview
    case server
    case profile(String)
    case proxies
    case identities
    case archives
    case vaultLogins
    case vaultCards
    case cloudVault
    case agents
    case appearance
    case preferences
    case log
    case help

    var isSystemItem: Bool {
        switch self {
        case .server, .appearance, .preferences, .log, .help:
            true
        default:
            false
        }
    }

    var isInfrastructureItem: Bool {
        switch self {
        case .proxies, .identities, .archives, .vaultLogins, .vaultCards, .cloudVault:
            true
        default:
            false
        }
    }

    var isNetworkHubItem: Bool {
        switch self {
        case .proxies, .identities, .archives:
            true
        default:
            false
        }
    }

    var isVaultHubItem: Bool {
        switch self {
        case .vaultLogins, .vaultCards, .cloudVault:
            true
        default:
            false
        }
    }
}

struct ContentView: View {
    @Bindable var model: AppModel
    @State private var nav: NavItem?
    @State private var userChoseNonProfileNav: Bool
    @State private var showBanner = true
    @State private var pendingNav: NavItem?
    @State private var showDiscardConfirm = false
    @State private var showBatchDeleteConfirm = false
    @State private var showStopAllConfirm = false
    @State private var showActivateSheet = false
    @State private var showSheetImporter = false
    @State private var createProfileAfterTourDismiss = false
    @Environment(\.colorScheme) private var systemColorScheme
    @AppStorage(HollowPrefs.hasSeenFirstRunTour) private var hasSeenFirstRunTour = false
    @AppStorage(HollowPrefs.appearanceMode) private var appearanceModeRaw = AppearanceMode.storedDefault
    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false

    private var explicitPreferredScheme: ColorScheme? {
        AppearanceMode.explicitColorScheme(
            appearanceModeRaw: appearanceModeRaw,
            lightSchemePref: lightColorScheme
        )
    }

    private var resolvedColorScheme: ColorScheme {
        explicitPreferredScheme ?? systemColorScheme
    }

    init(model: AppModel, initialNav: NavItem? = nil) {
        self.model = model
        if let initialNav {
            _nav = State(initialValue: initialNav)
            if case .profile = initialNav {
                _userChoseNonProfileNav = State(initialValue: false)
            } else {
                _userChoseNonProfileNav = State(initialValue: true)
            }
        } else if let defaultProfile = Self.preferredOpeningProfile(in: model) {
            _nav = State(initialValue: .profile(defaultProfile.id))
            _userChoseNonProfileNav = State(initialValue: false)
        } else {
            _nav = State(initialValue: .overview)
            _userChoseNonProfileNav = State(initialValue: false)
        }
    }

    private static func preferredOpeningProfile(in model: AppModel) -> Profile? {
        if let selected = model.selectedProfile {
            return selected
        }
        if let runningFirst = model.profiles.first(where: { model.running[$0.id] != nil }) {
            return runningFirst
        }
        return model.profiles.first
    }

    private var activeProfileId: String? {
        if case let .profile(id) = nav {
            return id
        }
        return nil
    }

    var body: some View {
        Group {
            if model.canUseApp {
                workspaceShell
            } else {
                LicenseLoginView(model: model)
            }
        }
        .background(Palette.base.allowsHitTesting(false))
        .environment(\.colorScheme, resolvedColorScheme)
        .preferredColorScheme(explicitPreferredScheme)
        .confirmationDialog(
            "Delete \(pendingDeleteProfile?.name ?? "profile")?",
            isPresented: Binding(
                get: { model.pendingDeleteProfileId != nil },
                set: { if !$0 { model.pendingDeleteProfileId = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Delete Profile", role: .destructive) {
                if let id = model.pendingDeleteProfileId {
                    model.pendingDeleteProfileId = nil
                    Task { await model.deleteProfile(id: id) }
                }
            }
            Button("Cancel", role: .cancel) {
                model.pendingDeleteProfileId = nil
            }
        } message: {
            if let id = model.pendingDeleteProfileId, model.running[id] != nil {
                Text("Stops the running browser first and permanently removes this profile and its local browser data.")
            } else {
                Text("Permanently removes this profile and its local browser data. This cannot be undone.")
            }
        }
        .onChange(of: model.pendingImportSheet) { _, pending in
            guard pending else { return }
            model.pendingImportSheet = false
            showSheetImporter = true
        }
        .fileImporter(
            isPresented: $showSheetImporter,
            allowedContentTypes: [.commaSeparatedText, .plainText],
            allowsMultipleSelection: false
        ) { result in
            guard case let .success(urls) = result, let url = urls.first else { return }
            let started = url.startAccessingSecurityScopedResource()
            defer { if started { url.stopAccessingSecurityScopedResource() } }
            guard let csv = try? String(contentsOf: url, encoding: .utf8) else {
                model.banner = Banner(level: .failure, text: "That file was not readable text.")
                return
            }
            Task { await model.importProfileSheet(csv: csv) }
        }
    }

    private var pendingDeleteProfile: Profile? {
        guard let id = model.pendingDeleteProfileId else { return nil }
        return model.profiles.first(where: { $0.id == id })
    }

    private var mainWorkspaceColumns: some View {
        HStack(spacing: 0) {
            CalmProfileSidebar(
                model: model,
                nav: nav,
                onSelectProfile: { id in
                    userChoseNonProfileNav = false
                    requestNav(.profile(id))
                },
                onSelectNav: { item in
                    if case .profile = item {
                        userChoseNonProfileNav = false
                    } else {
                        userChoseNonProfileNav = true
                    }
                    requestNav(item)
                },
                onOpenCommandPalette: {
                    model.presentCommandPalette = true
                }
            )
            .frame(width: 220)

            HairlineDivider(axis: .vertical)

            VStack(spacing: 0) {
                if !model.isLicensed, case let .active(expiresAt) = model.trialState {
                    TrialStrip(expiresAt: expiresAt, now: model.now) {
                        showActivateSheet = true
                    }
                }

                if let banner = model.banner, showBanner {
                    InlineBannerStrip(
                        banner: banner,
                        dismiss: { showBanner = false },
                        onAction: { action in
                            if let dest = model.handleBannerAction(action) {
                                switch dest {
                                case .proxies:
                                    userChoseNonProfileNav = true
                                    requestNav(.proxies)
                                case .preferences:
                                    userChoseNonProfileNav = true
                                    requestNav(.preferences)
                                case .help:
                                    userChoseNonProfileNav = true
                                    requestNav(.help)
                                }
                            }
                        }
                    )
                }

                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Palette.base.allowsHitTesting(false))
                    .overlay(alignment: .top) {
                        LinearGradient(
                            colors: [
                                Palette.accent.opacity(resolvedColorScheme == .dark ? 0.06 : 0.055),
                                Palette.accent.opacity(resolvedColorScheme == .dark ? 0.015 : 0.012),
                                Color.clear,
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .frame(height: 200)
                        .allowsHitTesting(false)
                    }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private var commandPaletteOverlay: some View {
        if model.presentCommandPalette {
            CommandPaletteView(
                model: model,
                currentNav: nav,
                onSelectNav: { dest in
                    if case .profile = dest {
                        userChoseNonProfileNav = false
                    } else {
                        userChoseNonProfileNav = true
                    }
                    requestNav(dest)
                },
                onSelectProfileTab: { profileId, targetTab in
                    userChoseNonProfileNav = false
                    model.openProfileStage(profileId: profileId, tab: targetTab)
                    requestNav(.profile(profileId))
                },
                onRequestStopAll: {
                    showStopAllConfirm = true
                },
                onDismiss: {
                    model.presentCommandPalette = false
                }
            )
            .zIndex(20)
        }
    }

    private var workspaceStage: some View {
        ZStack {
            mainWorkspaceColumns
            commandPaletteOverlay
            AgentLiveCapsuleOverlay(
                model: model,
                currentNav: nav,
                onOpenAgents: {
                    userChoseNonProfileNav = true
                    requestNav(.agents)
                },
                onOpenProfile: { pid in
                    userChoseNonProfileNav = false
                    requestNav(.profile(pid))
                }
            )
            .zIndex(15)
        }
    }

    private var workspaceObservedNav: some View {
        workspaceStage
            .onChange(of: model.profiles) { _, profiles in
                if case let .profile(id) = nav, !profiles.contains(where: { $0.id == id }) {
                    applyNav(Self.preferredOpeningProfile(in: model).map { .profile($0.id) } ?? .overview)
                } else if nav == .overview, !userChoseNonProfileNav, let first = Self.preferredOpeningProfile(in: model) {
                    applyNav(.profile(first.id))
                }
            }
            .onChange(of: model.selectedProfileId) { oldId, id in
                if oldId == nil, nav == .overview, userChoseNonProfileNav,
                   !model.presentCreateProfile, model.pendingProfileDetailTab == nil, model.pendingOpenProfileAgent == nil {
                    return
                }
                if let id, model.profiles.contains(where: { $0.id == id }) {
                    if !userChoseNonProfileNav || model.pendingProfileDetailTab != nil || model.pendingOpenProfileAgent != nil {
                        requestNav(.profile(id))
                    }
                }
            }
            .onChange(of: model.pendingOpenAgentsHub) { _, pending in
                guard pending else { return }
                model.pendingOpenAgentsHub = false
                userChoseNonProfileNav = true
                requestNav(.agents)
            }
            .onChange(of: model.pendingOpenPreferences) { _, pending in
                guard pending else { return }
                model.pendingOpenPreferences = false
                userChoseNonProfileNav = true
                requestNav(.preferences)
            }
            .onChange(of: model.pendingOpenVaultTab) { _, pending in
                guard let pending else { return }
                model.pendingOpenVaultTab = nil
                userChoseNonProfileNav = true
                requestNav(pending)
            }
    }

    private var workspaceObservedCommands: some View {
        workspaceObservedNav
            .onChange(of: model.pendingOpenFleetGrid) { _, pending in
                guard pending else { return }
                model.pendingOpenFleetGrid = false
                userChoseNonProfileNav = true
                requestNav(.overview)
            }
            .onChange(of: model.pendingOpenHelp) { _, pending in
                guard pending else { return }
                model.pendingOpenHelp = false
                userChoseNonProfileNav = true
                requestNav(.help)
            }
            .onChange(of: model.pendingToggleInspectorSequence) { _, _ in
                if activeProfileId == nil, let target = Self.preferredOpeningProfile(in: model) {
                    userChoseNonProfileNav = false
                    model.inspectorOpen = true
                    requestNav(.profile(target.id))
                } else {
                    model.toggleInspector()
                }
            }
            .onChange(of: model.pendingInspectorLensJump) { _, lens in
                guard let lens else { return }
                model.pendingInspectorLensJump = nil
                jumpToInspectorLens(lens)
            }
            .onChange(of: model.banner?.id) { _, _ in
                showBanner = true
            }
            .onAppear {
                if !hasSeenFirstRunTour {
                    model.presentFirstRunTour = true
                }
            }
            .task {
                while !Task.isCancelled {
                    await model.enforceTrial()
                    try? await Task.sleep(for: .seconds(60))
                }
            }
            .onChange(of: model.isLicensed) { _, licensed in
                if licensed { showActivateSheet = false }
            }
    }

    private var workspaceShell: some View {
        workspaceObservedCommands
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
                    ? "Save or discard edits before leaving."
                    : "Leaving now discards your unsaved edits."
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
            Text("Running browsers stop first. This cannot be undone.")
        }
        .confirmationDialog(
            "Stop all running browsers?",
            isPresented: $showStopAllConfirm,
            titleVisibility: .visible
        ) {
            Button("Stop all browsers", role: .destructive) {
                Task { await model.stopAllLiveBrowsers() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Stops \(model.running.count) running browser\(model.running.count == 1 ? "" : "s").")
        }
        .sheet(isPresented: Binding(
            get: { model.presentCreateProfile },
            set: { model.presentCreateProfile = $0 }
        )) {
            let maxSheetH = max(500, (NSScreen.main?.visibleFrame.height ?? 860) - 80)
            CreateProfileSheet(model: model) {
                model.presentCreateProfile = false
            }
            .frame(
                minWidth: 500,
                idealWidth: 600,
                minHeight: min(560, maxSheetH),
                idealHeight: min(650, maxSheetH),
                maxHeight: maxSheetH
            )
        }
        .sheet(isPresented: Binding(
            get: { model.presentPairiOSSheet },
            set: { model.presentPairiOSSheet = $0 }
        )) {
            CompanionPairingSheet(model: model)
        }
        .sheet(isPresented: $showActivateSheet) {
            let maxSheetH = max(520, (NSScreen.main?.visibleFrame.height ?? 860) - 80)
            LicenseLoginView(model: model, presentedAsSheet: true)
                .frame(width: 560, height: min(700, maxSheetH))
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
    }

    private func jumpToInspectorLens(_ lens: InspectorLens) {
        if activeProfileId != nil {
            model.openInspector(lens: lens, expanded: false)
        } else if let target = Self.preferredOpeningProfile(in: model) {
            userChoseNonProfileNav = false
            model.openInspector(lens: lens, expanded: false)
            requestNav(.profile(target.id))
        }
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
            WorkspaceOverview(
                model: model,
                onNavigate: { dest in
                    if case .profile = dest {
                        userChoseNonProfileNav = false
                    } else {
                        userChoseNonProfileNav = true
                    }
                    requestNav(dest)
                },
                onRequestBatchDelete: { showBatchDeleteConfirm = true },
                onRequestStopAll: { showStopAllConfirm = true }
            )
        case let .profile(id):
            ProfileDetailView(
                model: model,
                profileId: id,
                initialTab: .agent,
                followModelInspector: true
            )
        case .proxies, .identities, .archives:
            CalmHubContainer(
                title: "Network & Profiles",
                tabs: [
                    (.proxies, "Proxies"),
                    (.identities, "Identities"),
                    (.archives, "Archives"),
                ],
                selection: nav ?? .proxies,
                onSelect: { dest in
                    userChoseNonProfileNav = true
                    requestNav(dest)
                }
            ) {
                switch nav {
                case .identities:
                    IdentitiesView(model: model)
                case .archives:
                    ArchivesView(model: model)
                default:
                    ProxiesView(model: model)
                }
            }
        case .vaultLogins, .vaultCards, .cloudVault:
            CalmHubContainer(
                title: "Vault",
                tabs: [
                    (.vaultLogins, "Logins"),
                    (.vaultCards, "Cards & Autofill"),
                    (.cloudVault, "Cloud Backup"),
                ],
                selection: nav ?? .vaultLogins,
                onSelect: { dest in
                    userChoseNonProfileNav = true
                    requestNav(dest)
                }
            ) {
                switch nav {
                case .vaultCards:
                    ScrollView {
                        VStack(alignment: .leading, spacing: 18) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text("Cards & Autofill")
                                    .font(.system(.title2, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text("Save payment cards with spend caps, personal address details, and document presets. Hollow always asks before filling checkout forms and never submits orders automatically.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            AutofillVaultSection(model: model)
                        }
                        .frame(maxWidth: 920, alignment: .leading)
                        .padding(24)
                        .frame(maxWidth: .infinity, alignment: .center)
                    }
                case .cloudVault:
                    CloudVaultView(model: model)
                default:
                    VaultLoginsView(model: model)
                }
            }
        case .agents:
            AgentsView(model: model)
        case .preferences, .appearance, .server, .log, .help:
            CalmHubContainer(
                title: "Settings",
                tabs: [
                    (.preferences, "Preferences"),
                    (.appearance, "Appearance"),
                    (.server, "Server"),
                    (.log, "Logs"),
                    (.help, "Help"),
                ],
                selection: nav ?? .preferences,
                onSelect: { dest in
                    userChoseNonProfileNav = true
                    requestNav(dest)
                }
            ) {
                switch nav {
                case .appearance:
                    AppearanceView(model: model)
                case .server:
                    ServerView(model: model)
                case .log:
                    LogView(model: model)
                case .help:
                    HelpView()
                default:
                    PreferencesView(model: model)
                }
            }
        }
    }
}

// MARK: - Left Calm Profile Sidebar (220pt)

struct CalmProfileSidebar: View {
    @Bindable var model: AppModel
    var nav: NavItem? = .overview
    var onSelectProfile: (String) -> Void = { _ in }
    var onSelectNav: (NavItem) -> Void = { _ in }
    var onOpenCommandPalette: () -> Void = {}

    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    /// Collapsed sidebar folders, newline-separated (folder names may hold commas).
    @AppStorage("hollow.sidebar.collapsedFolders") private var collapsedFoldersRaw = ""
    @State private var sidebarSearch = ""
    @State private var newFolderFor: Set<String>?
    @State private var newFolderName = ""
    @State private var newTagFor: Set<String>?
    @State private var newTagName = ""
    @FocusState private var focusedSidebarProfileId: String?
    @Environment(\.colorScheme) private var colorScheme

    private var activeProfileId: String? {
        if case let .profile(id) = nav { return id }
        return nil
    }

    private var collapsedFolders: Set<String> {
        Set(collapsedFoldersRaw.split(separator: "\n").map(String.init))
    }

    private func toggleFolder(_ folder: String) {
        var set = collapsedFolders
        if set.contains(folder) { set.remove(folder) } else { set.insert(folder) }
        collapsedFoldersRaw = set.sorted().joined(separator: "\n")
    }

    private var filteredProfiles: [Profile] {
        let q = sidebarSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return model.profiles }
        return model.profiles.filter { profile in
            profile.name.localizedCaseInsensitiveContains(q)
                || (profile.folder?.localizedCaseInsensitiveContains(q) == true)
                || profile.tags.contains { $0.localizedCaseInsensitiveContains(q) }
        }
    }

    private var profileGroups: [ProfileOrganisation.Group] {
        ProfileOrganisation.grouped(filteredProfiles)
    }

    private var visibleOrderedProfileIds: [String] {
        profileGroups.flatMap { group -> [String] in
            if sidebarSearch.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && isCollapsed(group) {
                return []
            }
            return group.profiles.map(\.id)
        }
    }

    private func moveProfileSelection(_ direction: MoveCommandDirection) {
        let ids = visibleOrderedProfileIds
        guard !ids.isEmpty else { return }
        let delta: Int
        switch direction {
        case .down: delta = 1
        case .up: delta = -1
        default: return
        }
        let targetId: String
        if let cur = activeProfileId, let idx = ids.firstIndex(of: cur) {
            let nextIdx = max(0, min(ids.count - 1, idx + delta))
            targetId = ids[nextIdx]
        } else {
            targetId = delta > 0 ? ids[0] : ids[ids.count - 1]
        }
        focusedSidebarProfileId = targetId
        onSelectProfile(targetId)
    }

    private func isCollapsed(_ group: ProfileOrganisation.Group) -> Bool {
        guard let f = group.folder else { return false }
        return collapsedFolders.contains(f)
    }

    @ViewBuilder
    private func folderHeader(_ group: ProfileOrganisation.Group) -> some View {
        let collapsed = isCollapsed(group)
        Button {
            if let f = group.folder { toggleFolder(f) }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: group.folder == nil ? "tray" : (collapsed ? "chevron.right" : "chevron.down"))
                    .font(.system(size: 10, weight: .semibold))
                    .frame(width: 10)
                Text(group.title)
                    .font(Typo.small.weight(.semibold))
                    .lineLimit(1)
                Spacer()
                Text("\(group.profiles.count)")
                    .font(Typo.small)
            }
            .foregroundStyle(Palette.textFaint)
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 2)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(group.folder == nil)
        .accessibilityLabel("\(group.title) folder, \(group.profiles.count) profiles\(collapsed ? ", collapsed" : "")")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // macOS .hiddenTitleBar traffic-light clearance strip (close/minimize/zoom sit at ~x:14..70, y:12..26)
            Color.clear
                .frame(height: 34)
                .frame(maxWidth: .infinity)
                .contentShape(Rectangle())
                .modifier(TitlebarDragModifier())

            // Brand Row (40pt height, 16pt horizontal padding — cleanly below traffic lights)
            HStack(spacing: 8) {
                Button {
                    onSelectNav(.server)
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "circle.hexagongrid.fill")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.accentInk)
                        Text("Hollow")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        StatusDot(
                            color: model.serverState.isRunning ? Palette.live : Palette.textFaint,
                            size: 6,
                            glow: model.serverState.isRunning
                        )
                    }
                    .fixedSize(horizontal: true, vertical: false)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .fixedSize(horizontal: true, vertical: false)
                .help(model.serverState.isRunning ? "Server online" : "Server offline")

                // Explicit drag zone between brand and '+'
                Spacer(minLength: 8)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .modifier(TitlebarDragModifier())

                Button {
                    model.requestCreateProfile()
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(model.serverState.isRunning ? Palette.text : Palette.textFaint.opacity(0.5))
                        .frame(width: 26, height: 26)
                        .glassPillButton(cornerRadius: 7)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!model.serverState.isRunning)
                .help("New profile (⌘N)")
                .accessibilityLabel("New profile")
            }
            .padding(.horizontal, 16)
            .frame(height: 40)

            // Sidebar live profile filter (Esc clears)
            if !model.profiles.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(Palette.textFaint)
                    TextField("Filter profiles…", text: $sidebarSearch)
                        .textFieldStyle(.plain)
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                        .onExitCommand { sidebarSearch = "" }
                        .accessibilityLabel("Filter sidebar profiles")
                    if !sidebarSearch.isEmpty {
                        Button {
                            sidebarSearch = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear profile filter")
                    }
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 6)
                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                .padding(.horizontal, 12)
                .padding(.bottom, 6)
            }

            // Calm Single-Line Profile List
            ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 4) {
                    if model.profiles.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(model.serverState.isRunning ? "No profiles yet" : "Server offline")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(Palette.textFaint)
                            if model.serverState.isRunning {
                                Button("Create profile") {
                                    model.requestCreateProfile()
                                }
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(Palette.accentInk)
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 12)
                    } else if filteredProfiles.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("No matching profiles")
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.textFaint)
                            Button("Clear filter") { sidebarSearch = "" }
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.accentInk)
                                .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 12)
                    } else {
                        let groups = profileGroups
                        let showHeaders = groups.contains { $0.folder != nil }
                        let folders = ProfileOrganisation.folders(in: model.profiles)
                        let allTags = ProfileOrganisation.tags(in: model.profiles)
                        let isFiltering = !sidebarSearch.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        ForEach(groups) { group in
                            if showHeaders {
                                folderHeader(group)
                            }
                            if isFiltering || !isCollapsed(group) {
                                ForEach(group.profiles) { profile in
                                    CalmSidebarProfileRow(
                                        profile: profile,
                                        isSelected: activeProfileId == profile.id,
                                        isFocused: focusedSidebarProfileId == profile.id,
                                        isRunning: model.running[profile.id] != nil,
                                        isBusy: model.busy.contains(profile.id),
                                        coherence: model.coherenceReports[profile.id],
                                        serverRunning: model.serverState.isRunning,
                                        allFolders: folders,
                                        allTags: allTags,
                                        onSelect: { onSelectProfile(profile.id) },
                                        onLaunchOrStop: {
                                            if model.running[profile.id] != nil {
                                                Task { await model.stop(profileId: profile.id) }
                                            } else {
                                                Task { await model.launch(profileId: profile.id, themed: defaultLaunchThemed) }
                                            }
                                        },
                                        onOpenLens: { lens in
                                            model.openInspector(lens: lens)
                                            onSelectProfile(profile.id)
                                        },
                                        onMoveToFolder: { target in
                                            Task { await model.moveProfiles([profile.id], toFolder: target) }
                                        },
                                        onNewFolder: {
                                            newFolderName = ""
                                            newFolderFor = [profile.id]
                                        },
                                        onToggleTag: { tag, present in
                                            Task { await model.setTag(tag, on: [profile.id], present: present) }
                                        },
                                        onNewTag: {
                                            newTagName = ""
                                            newTagFor = [profile.id]
                                        },
                                        onDuplicate: {
                                            Task { await model.duplicateProfile(id: profile.id) }
                                        },
                                        onExport: {
                                            Task { _ = await model.exportArchive(profileId: profile.id) }
                                        },
                                        onDelete: {
                                            model.requestDeleteProfile(id: profile.id)
                                        }
                                    )
                                    .focusable()
                                    .focused($focusedSidebarProfileId, equals: profile.id)
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, 12)
                .padding(.top, 4)
                .padding(.bottom, 12)
            }
            .onMoveCommand { direction in
                moveProfileSelection(direction)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            HairlineDivider()

            // Quiet 1-Click Footer Hubs + ⌘K & Appearance Toggle
            VStack(alignment: .leading, spacing: 2) {
                CalmSidebarFooterItem(
                    title: "All Profiles",
                    icon: "square.grid.2x2",
                    isSelected: nav == .overview,
                    action: { onSelectNav(.overview) }
                )

                CalmSidebarFooterItem(
                    title: "Proxies",
                    icon: "network",
                    isSelected: nav?.isNetworkHubItem == true,
                    sublabel: nav == .identities ? "Identities" : (nav == .archives ? "Archives" : nil),
                    action: { onSelectNav(.proxies) }
                )

                let waitingCount = model.awaitingHumanTasks.count + model.pendingFillApprovals.filter { fill in
                    guard let tid = fill.taskId else { return true }
                    return !model.awaitingHumanTasks.contains(where: { $0.id == tid })
                }.count
                let liveCount = model.agentTasks.filter { $0.isLive && !$0.isAwaitingHuman }.count
                    + model.fleetBatches.filter(\.isLive).count

                CalmSidebarFooterItem(
                    title: "Agents",
                    icon: "sparkles",
                    isSelected: nav == .agents,
                    badge: waitingCount > 0 ? "\(waitingCount)" : (liveCount > 0 ? "\(liveCount)" : nil),
                    badgeTint: waitingCount > 0 ? Palette.starting : Palette.live,
                    action: { onSelectNav(.agents) }
                )

                CalmSidebarFooterItem(
                    title: "Vault",
                    icon: "lock.shield",
                    isSelected: nav?.isVaultHubItem == true,
                    sublabel: nav == .vaultCards ? "Cards" : (nav == .cloudVault ? "Backup" : nil),
                    badge: model.pendingFillApprovals.isEmpty ? nil : "\(model.pendingFillApprovals.count)",
                    badgeTint: Palette.starting,
                    action: {
                        onSelectNav(model.pendingFillApprovals.isEmpty ? .vaultLogins : .vaultCards)
                    }
                )

                let settingsSublabel: String? = {
                    switch nav {
                    case .appearance: "Theme"
                    case .server: "Server"
                    case .log: "Logs"
                    case .help: "Help"
                    case .preferences: "Prefs"
                    default: nil
                    }
                }()

                HStack(spacing: 4) {
                    CalmSidebarFooterItem(
                        title: "Settings",
                        icon: "gearshape",
                        isSelected: nav?.isSystemItem == true,
                        sublabel: settingsSublabel,
                        action: { onSelectNav(model.serverState.isRunning ? .preferences : .server) }
                    )

                    Button {
                        model.presentPairiOSSheet = true
                    } label: {
                        ZStack(alignment: .topTrailing) {
                            Image(systemName: "iphone")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(model.server.tunnelStatus?.active == true ? Palette.liveInk : Palette.textFaint)
                                .frame(width: 26, height: 26)
                                .contentShape(Rectangle())
                            if model.server.tunnelStatus?.active == true {
                                Circle()
                                    .fill(Palette.dotFill(for: Palette.live, scheme: colorScheme))
                                    .frame(width: 5, height: 5)
                                    .offset(x: -4, y: 4)
                            }
                        }
                    }
                    .buttonStyle(.plain)
                    .disabled(!model.serverState.isRunning)
                    .help("Pair Hollow for iPhone / iPad (QR & HTTPS Tunnel)")
                    .accessibilityLabel("Pair Hollow for iPhone")

                    Button(action: onOpenCommandPalette) {
                        Image(systemName: "magnifyingglass")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                            .frame(width: 26, height: 26)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Quick jump (⌘K)")
                    .accessibilityLabel("Quick jump")

                    Button {
                        let nextMode: AppearanceMode = colorScheme == .light ? .dark : .light
                        AppearanceMode.applySelection(nextMode)
                    } label: {
                        Image(systemName: colorScheme == .light ? "sun.max" : "moon")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                            .frame(width: 26, height: 26)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(colorScheme == .light ? "Switch to Dark mode" : "Switch to Light mode")
                    .accessibilityLabel(colorScheme == .light ? "Switch to Dark mode" : "Switch to Light mode")
                }
            }
            .padding(12)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.deep)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Profiles Sidebar")
        .alert("New folder", isPresented: Binding(get: { newFolderFor != nil }, set: { if !$0 { newFolderFor = nil } })) {
            TextField("Folder name", text: $newFolderName)
            Button("Move") {
                if let ids = newFolderFor {
                    let name = newFolderName
                    Task { await model.moveProfiles(ids, toFolder: name) }
                }
                newFolderFor = nil
            }
            Button("Cancel", role: .cancel) { newFolderFor = nil }
        }
        .alert("New tag", isPresented: Binding(get: { newTagFor != nil }, set: { if !$0 { newTagFor = nil } })) {
            TextField("Tag", text: $newTagName)
            Button("Add") {
                if let ids = newTagFor {
                    let name = newTagName
                    Task { await model.setTag(name, on: ids, present: true) }
                }
                newTagFor = nil
            }
            Button("Cancel", role: .cancel) { newTagFor = nil }
        }
    }
}

private struct CalmSidebarProfileRow: View {
    let profile: Profile
    let isSelected: Bool
    var isFocused: Bool = false
    let isRunning: Bool
    let isBusy: Bool
    let coherence: CoherenceReport?
    let serverRunning: Bool
    let allFolders: [String]
    let allTags: [(tag: String, count: Int)]
    let onSelect: () -> Void
    let onLaunchOrStop: () -> Void
    let onOpenLens: (InspectorLens) -> Void
    let onMoveToFolder: (String?) -> Void
    let onNewFolder: () -> Void
    let onToggleTag: (String, Bool) -> Void
    let onNewTag: () -> Void
    let onDuplicate: () -> Void
    let onExport: () -> Void
    let onDelete: () -> Void

    @State private var hovering = false
    @State private var hoveringTrash = false
    @Environment(\.colorScheme) private var colorScheme

    private var dotColor: Color {
        if isBusy { return Palette.starting }
        if isRunning { return Palette.live }
        if coherence?.band == .veto { return Palette.failed }
        return Palette.textFaint.opacity(0.48)
    }

    private var statusWord: (text: String, color: Color)? {
        if isBusy {
            return ("Starting", Palette.startingInk)
        }
        if isRunning {
            return ("Live", Palette.liveInk)
        }
        if coherence?.band == .veto {
            return ("Fix", Palette.failedInk)
        }
        return nil
    }

    var body: some View {
        HStack(spacing: 4) {
            Button(action: onSelect) {
                HStack(spacing: 9) {
                    StatusDot(color: dotColor, size: 7, glow: isRunning)

                    Text(profile.name)
                        .font(.system(size: 13.5, weight: isSelected ? .medium : .regular))
                        .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    Spacer(minLength: 4)

                    if let status = statusWord, !(hovering && serverRunning && !isBusy) {
                        Text(status.text)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(status.color)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(profile.name), \(isBusy ? "starting" : (isRunning ? "running" : (coherence?.band == .veto ? "needs fix" : "idle")))")
            .accessibilityAddTraits(isSelected ? [.isSelected] : [])

            if hovering && serverRunning && !isBusy {
                Button(action: onDelete) {
                    Image(systemName: "trash")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(
                            hoveringTrash
                                ? Palette.readableInk(for: Palette.failed, scheme: colorScheme)
                                : Palette.textFaint
                        )
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .onHover { hoveringTrash = $0 }
                .help("Delete \(profile.name)")
                .accessibilityLabel("Delete \(profile.name)")
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 36)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(
                    isSelected
                        ? AnyShapeStyle(
                            LinearGradient(
                                colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                        : AnyShapeStyle(hovering ? Palette.surface.opacity(0.55) : Color.clear)
                )
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(
                    isFocused ? Palette.accent : (isSelected ? Palette.strokeStrong : Color.clear),
                    lineWidth: isFocused ? 1.5 : 1
                )
        )
        .onHover { hovering = $0 }
        .contextMenu {
            Button(isRunning ? "Stop Browser" : "Launch Browser", action: onLaunchOrStop)
                .disabled(!serverRunning || isBusy)
            Divider()
            Button("Route Settings (⌘1)") { onOpenLens(.route) }
            Button("Device Settings (⌘2)") { onOpenLens(.hardware) }
            Button("Health & Cookies (⌘3)") { onOpenLens(.coherence) }
            Button("Custom AI Rules (⌘5)") { onOpenLens(.agentMemory) }
            Divider()
            Menu("Move to Folder") {
                Button("Unfiled") { onMoveToFolder(nil) }
                if !allFolders.isEmpty { Divider() }
                ForEach(allFolders, id: \.self) { folder in
                    Button(folder) { onMoveToFolder(folder) }
                }
                Divider()
                Button("New Folder…", action: onNewFolder)
            }
            .disabled(!serverRunning || isBusy)
            Menu("Tags") {
                ForEach(allTags, id: \.tag) { item in
                    let hasTag = profile.tags.contains { $0.lowercased() == item.tag.lowercased() }
                    Button(hasTag ? "Remove \(item.tag)" : "Add \(item.tag)") {
                        onToggleTag(item.tag, !hasTag)
                    }
                }
                Divider()
                Button("New Tag…", action: onNewTag)
            }
            .disabled(!serverRunning || isBusy)
            Divider()
            Button("Clone Profile", action: onDuplicate)
                .disabled(!serverRunning || isBusy)
            Button("Export Archive", action: onExport)
                .disabled(!serverRunning || isRunning || isBusy)
            Divider()
            Button("Delete Profile…", role: .destructive, action: onDelete)
                .disabled(!serverRunning || isBusy)
        }
    }
}

private struct CalmSidebarFooterItem: View {
    let title: String
    let icon: String
    let isSelected: Bool
    var sublabel: String? = nil
    var badge: String? = nil
    var badgeTint: Color = Palette.starting
    let action: () -> Void

    @State private var hovering = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: icon)
                    .font(.system(size: 12.5, weight: isSelected ? .medium : .regular))
                    .foregroundStyle(isSelected ? Palette.text : Palette.textFaint)
                    .frame(width: 16, alignment: .center)
                Text(title)
                    .font(.system(size: 13, weight: isSelected ? .medium : .regular))
                    .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                    .lineLimit(1)
                if let sublabel, isSelected {
                    Text("· \(sublabel)")
                        .font(Typo.micro)
                        .foregroundStyle(Palette.textFaint)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
                if let badge {
                    Text(badge)
                        .font(Typo.micro.weight(.semibold))
                        .foregroundStyle(Palette.readableInk(for: badgeTint, scheme: colorScheme))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(
                            Capsule(style: .continuous)
                                .fill(badgeTint.opacity(0.18))
                        )
                }
            }
            .padding(.horizontal, 8)
            .frame(height: 30)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(
                        isSelected
                            ? AnyShapeStyle(
                                LinearGradient(
                                    colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                            : AnyShapeStyle(hovering ? Palette.surface.opacity(0.55) : Color.clear)
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(isSelected ? Palette.strokeStrong : Color.clear, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .accessibilityLabel(title)
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
    }
}

// MARK: - Calm Consolidated Hub Shell (Network & Settings)

private struct CalmHubContainer<Content: View>: View {
    let title: String
    let tabs: [(NavItem, String)]
    let selection: NavItem
    let onSelect: (NavItem) -> Void
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 16) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(Typo.pageTitle)
                        .foregroundStyle(Palette.text)
                    if let activeLabel = tabs.first(where: { $0.0 == selection })?.1 {
                        Text("› \(activeLabel)")
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.textFaint)
                    }
                }

                HStack(spacing: 2) {
                    ForEach(tabs, id: \.0) { item, label in
                        let selected = selection == item
                        Button {
                            onSelect(item)
                        } label: {
                            Text(label)
                                .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? Palette.text : Palette.textDim)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(
                                            selected
                                                ? AnyShapeStyle(
                                                    LinearGradient(
                                                        colors: [Palette.glassCardTop, Palette.glassCardBottom],
                                                        startPoint: .top,
                                                        endPoint: .bottom
                                                    )
                                                )
                                                : AnyShapeStyle(Color.clear)
                                        )
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(selected ? Palette.strokeStrong : Color.clear, lineWidth: 1)
                                )
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(title): \(label)")
                        .accessibilityAddTraits(selected ? [.isSelected] : [])
                    }
                }
                .padding(3)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Palette.inset)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )

                Color.clear
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .modifier(TitlebarDragModifier())
            }
            .padding(.horizontal, 28)
            .frame(height: 56)
            .background(Palette.base)

            HairlineDivider()

            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.base)
    }
}

// MARK: - Slim Inline Status Banner Strip (Transient Only)

private struct InlineBannerStrip: View {
    let banner: Banner
    let dismiss: () -> Void
    var onAction: ((Banner.Action) -> Void)? = nil
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let readableTint = Palette.readableInk(for: tint, scheme: colorScheme)
        HStack(spacing: 8) {
            Image(systemName: icon)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(readableTint)
            Text(banner.text)
                .font(.system(size: 12.5))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .textSelection(.enabled)
            Spacer(minLength: 8)
            if let action = banner.action {
                Button(action.title) {
                    onAction?(action)
                }
                .buttonStyle(SlabButtonStyle(tint: tint, filled: true, compact: true))
            }
            Button(action: dismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Palette.textFaint)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss banner")
        }
        .padding(.horizontal, 16)
        .frame(height: 32)
        .background(tint.opacity(0.10))
        .overlay(alignment: .bottom) { HairlineDivider() }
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
        case .info: "info.circle.fill"
        case .success: "checkmark.circle.fill"
        case .failure: "exclamationmark.triangle.fill"
        }
    }
}
