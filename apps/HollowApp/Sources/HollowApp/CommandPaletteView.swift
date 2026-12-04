//
//  CommandPaletteView.swift
//  Hollow
//
//  Calm ⌘K Quick Jump modal (560pt wide, spacious rows, plain-English labels, zero clutter).
//

import SwiftUI
import AppKit

enum CommandPaletteScope: String, CaseIterable, Identifiable {
    case all = "All"
    case profiles = "Profiles"
    case stages = "Settings"
    case workspace = "Actions"

    var id: String { rawValue }
}

struct CommandPaletteEntry: Identifiable {
    let id: String
    let scope: CommandPaletteScope
    let groupTitle: String
    let title: String
    let subtitle: String?
    let keywords: String
    let icon: String
    let iconTint: Color
    var dotColor: Color? = nil
    var dotGlow: Bool = false
    var statusText: String? = nil
    var statusTint: Color = Palette.textDim
    var shortcut: String? = nil
    var isEnabled: Bool = true
    let action: () -> Void
}

struct CommandPaletteView: View {
    @Bindable var model: AppModel
    let currentNav: NavItem?
    let onSelectNav: (NavItem) -> Void
    let onSelectProfileTab: (String, ProfileDetailTab) -> Void
    let onRequestStopAll: () -> Void
    let onDismiss: () -> Void

    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @Environment(\.colorScheme) private var colorScheme

    @State private var query = ""
    @State private var selectedIndex = 0
    @FocusState private var searchFocused: Bool

    private var activeProfileContext: Profile? {
        if case let .profile(id) = currentNav,
           let match = model.profiles.first(where: { $0.id == id }) {
            return match
        }
        return model.selectedProfile ?? model.profiles.first
    }

    private var allEntries: [CommandPaletteEntry] {
        var entries: [CommandPaletteEntry] = []

        // 1. Profiles (Direct 1-click jump)
        for profile in model.profiles {
            let isRunning = model.running[profile.id] != nil
            let isVeto = model.coherenceReports[profile.id]?.band == .veto
            let proxyName = profile.proxyId.flatMap { pid in
                model.proxies.first(where: { $0.id == pid })?.name
            } ?? (profile.proxyRequired ? "Proxy required" : "Direct")
            let osTag = Self.osShortLabel(for: profile, identities: model.identities)
            let dotTint: Color = isRunning ? Palette.live : (isVeto ? Palette.failed : Palette.textFaint.opacity(0.5))

            entries.append(
                CommandPaletteEntry(
                    id: "profile-jump-\(profile.id)",
                    scope: .profiles,
                    groupTitle: "Profiles",
                    title: profile.name,
                    subtitle: "\(proxyName) · \(osTag)",
                    keywords: "open profile \(profile.name) \(proxyName) \(osTag) \(profile.observedEgressIp ?? "")",
                    icon: "macwindow",
                    iconTint: Palette.accent,
                    dotColor: dotTint,
                    dotGlow: isRunning,
                    statusText: isRunning ? "Live" : (isVeto ? "Fix" : nil),
                    statusTint: isRunning ? Palette.live : Palette.failed,
                    action: { onSelectNav(.profile(profile.id)) }
                )
            )
        }

        // 2. Active Profile Actions & Settings
        if let profile = activeProfileContext {
            let isRunning = model.running[profile.id] != nil
            let isBusy = model.busy.contains(profile.id)

            if model.serverState.isRunning && !isBusy {
                entries.append(
                    CommandPaletteEntry(
                        id: "active-launch-stop-\(profile.id)",
                        scope: .profiles,
                        groupTitle: "Current Profile",
                        title: isRunning ? "Stop \(profile.name)" : "Launch \(profile.name)",
                        subtitle: isRunning ? "Close running browser" : "Open isolated browser",
                        keywords: "launch stop start close browser \(profile.name)",
                        icon: isRunning ? "stop.fill" : "play.fill",
                        iconTint: isRunning ? Palette.failed : Palette.live,
                        action: {
                            if isRunning {
                                Task { await model.stop(profileId: profile.id) }
                            } else {
                                let themed = defaultLaunchThemed
                                Task { await model.launch(profileId: profile.id, themed: themed) }
                            }
                        }
                    )
                )

                entries.append(
                    CommandPaletteEntry(
                        id: "active-delete-\(profile.id)",
                        scope: .profiles,
                        groupTitle: "Current Profile",
                        title: "Delete \(profile.name)…",
                        subtitle: "Stop browser and permanently remove profile",
                        keywords: "delete remove trash destroy profile \(profile.name)",
                        icon: "trash",
                        iconTint: Palette.failed,
                        shortcut: "⌘⌫",
                        action: { model.requestDeleteProfile(id: profile.id) }
                    )
                )
            }

            entries.append(
                CommandPaletteEntry(
                    id: "settings-toggle-\(profile.id)",
                    scope: .stages,
                    groupTitle: "Current Profile",
                    title: model.inspectorOpen ? "Hide Profile Settings" : "Open Profile Settings",
                    subtitle: "Route, device, and profile health",
                    keywords: "settings drawer sidebar inspector \(profile.name)",
                    icon: "slider.horizontal.3",
                    iconTint: Palette.accent,
                    shortcut: "⌘I",
                    action: { model.toggleInspector() }
                )
            )
            entries.append(
                CommandPaletteEntry(
                    id: "settings-route-\(profile.id)",
                    scope: .stages,
                    groupTitle: "Current Profile",
                    title: "Route & Proxy Settings",
                    subtitle: "Proxy, timezone, language, and homepage",
                    keywords: "route proxy geo identity timezone language \(profile.name)",
                    icon: "network",
                    iconTint: Palette.accent,
                    shortcut: "⌘1",
                    action: { onSelectProfileTab(profile.id, .overview) }
                )
            )
            entries.append(
                CommandPaletteEntry(
                    id: "settings-device-\(profile.id)",
                    scope: .stages,
                    groupTitle: "Current Profile",
                    title: "Device & Hardware Settings",
                    subtitle: "Device presets, GPU, screen, and noise",
                    keywords: "device hardware webgl user agent preset mac windows android \(profile.name)",
                    icon: "laptopcomputer",
                    iconTint: Palette.accent,
                    shortcut: "⌘2",
                    action: { onSelectProfileTab(profile.id, .browser) }
                )
            )
            entries.append(
                CommandPaletteEntry(
                    id: "settings-health-\(profile.id)",
                    scope: .stages,
                    groupTitle: "Current Profile",
                    title: "Profile Health & Auto-fix",
                    subtitle: "Check mismatches, fix issues, inspect cookies",
                    keywords: "health coherence audit autofix fingerprint cookies waf \(profile.name)",
                    icon: "checkmark.shield",
                    iconTint: Palette.live,
                    shortcut: "⌘3",
                    action: { onSelectProfileTab(profile.id, .fingerprint) }
                )
            )
            entries.append(
                CommandPaletteEntry(
                    id: "settings-agent-\(profile.id)",
                    scope: .stages,
                    groupTitle: "Current Profile",
                    title: "Custom AI Rules for \(profile.name)",
                    subtitle: "Standing instructions and safety checks for this profile",
                    keywords: "agent rules instructions memory \(profile.name)",
                    icon: "sparkles",
                    iconTint: Palette.accent,
                    shortcut: "⌘5",
                    action: {
                        onSelectNav(.profile(profile.id))
                        model.pendingPresentProfileRules = true
                    }
                )
            )
        }

        // 3. Global Actions
        entries.append(
            CommandPaletteEntry(
                id: "ws-new-profile",
                scope: .workspace,
                groupTitle: "Actions",
                title: "New Profile",
                subtitle: "Create a new isolated browser profile",
                keywords: "new create add profile",
                icon: "plus",
                iconTint: Palette.accent,
                shortcut: "⌘N",
                isEnabled: model.serverState.isRunning,
                action: { model.requestCreateProfile() }
            )
        )

        if !model.serverState.isRunning && !model.serverState.isStarting {
            entries.append(
                CommandPaletteEntry(
                    id: "ws-start-server",
                    scope: .workspace,
                    groupTitle: "Actions",
                    title: "Start Local Server",
                    subtitle: "Boot Hollow background engine",
                    keywords: "start boot server daemon engine",
                    icon: "bolt.fill",
                    iconTint: Palette.live,
                    action: { Task { await model.startServer() } }
                )
            )
        }

        if !model.running.isEmpty {
            entries.append(
                CommandPaletteEntry(
                    id: "ws-stop-all",
                    scope: .workspace,
                    groupTitle: "Actions",
                    title: "Stop All Browsers",
                    subtitle: "Close \(model.running.count) running browser\(model.running.count == 1 ? "" : "s")",
                    keywords: "stop all close browsers",
                    icon: "stop.circle",
                    iconTint: Palette.failed,
                    action: { onRequestStopAll() }
                )
            )
        }

        entries.append(
            CommandPaletteEntry(
                id: "ws-toggle-theme",
                scope: .workspace,
                groupTitle: "Actions",
                title: colorScheme == .light ? "Switch to Dark Mode" : "Switch to Light Mode",
                subtitle: "Toggle window appearance",
                keywords: "theme light dark appearance mode",
                icon: colorScheme == .light ? "moon" : "sun.max",
                iconTint: Palette.accent,
                action: {
                    let nextMode: AppearanceMode = colorScheme == .light ? .dark : .light
                    AppearanceMode.applySelection(nextMode)
                }
            )
        )

        entries.append(
            CommandPaletteEntry(
                id: "ws-refresh",
                scope: .workspace,
                groupTitle: "Actions",
                title: "Refresh Profiles",
                subtitle: "Reload profiles, proxies, and status",
                keywords: "refresh reload sync",
                icon: "arrow.clockwise",
                iconTint: Palette.textDim,
                shortcut: "⌘R",
                isEnabled: model.serverState.isRunning,
                action: { Task { await model.refresh() } }
            )
        )

        entries.append(
            CommandPaletteEntry(
                id: "ws-web-panel",
                scope: .workspace,
                groupTitle: "Actions",
                title: "Open Web Control Panel",
                subtitle: "Launch local browser dashboard",
                keywords: "web control panel dashboard",
                icon: "safari",
                iconTint: Palette.textDim,
                isEnabled: model.serverState.isRunning,
                action: { model.server.openPanel() }
            )
        )

        // 4. Go To Navigation
        let navItems: [(String, String, String, NavItem, String?)] = [
            ("go-overview", "All Profiles", "View and manage all profiles", .overview, "⌘0"),
            ("go-proxies", "Proxies", "Manage proxy servers and tests", .proxies, nil),
            ("go-identities", "Geo Identities", "Timezones, languages, and locations", .identities, nil),
            ("go-agents", "Agents", "Live activity, saved routines, and AI setup", .agents, nil),
            ("go-vault", "Vault", "Saved logins, payment cards, and encrypted backup", .vaultLogins, nil),
            ("go-archives", "Archives", "Import and export profile backups", .archives, nil),
            ("go-preferences", "Preferences", "App behavior and shortcuts", .preferences, nil),
            ("go-appearance", "Appearance & Engine", "Browser engine and visual style", .appearance, nil),
            ("go-server", "Server", "Local server status and API token", .server, nil),
            ("go-logs", "Server Logs", "Live diagnostic output", .log, nil),
            ("go-help", "Help", "Guides and keyboard shortcuts", .help, nil),
        ]

        for (id, title, subtitle, dest, shortcut) in navItems {
            entries.append(
                CommandPaletteEntry(
                    id: id,
                    scope: .workspace,
                    groupTitle: "Go to",
                    title: title,
                    subtitle: subtitle,
                    keywords: "go navigate open \(title) \(subtitle)",
                    icon: Self.navIcon(for: dest),
                    iconTint: Palette.textDim,
                    shortcut: shortcut,
                    action: { onSelectNav(dest) }
                )
            )
        }

        return entries
    }

    private var filteredEntries: [CommandPaletteEntry] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return allEntries }

        let tokens = trimmed.lowercased().split(separator: " ").map(String.init)
        var scored: [(entry: CommandPaletteEntry, score: Int)] = []

        for entry in allEntries {
            let haystack = "\(entry.title) \(entry.subtitle ?? "") \(entry.keywords) \(entry.groupTitle)".lowercased()
            let titleLower = entry.title.lowercased()
            var total = 0
            var matchedAll = true
            for token in tokens {
                if let tokenScore = Self.fuzzyScore(query: token, title: titleLower, haystack: haystack) {
                    total += tokenScore
                } else {
                    matchedAll = false
                    break
                }
            }
            if matchedAll {
                if entry.isEnabled { total += 5 }
                scored.append((entry, total))
            }
        }

        var results = scored
            .sorted { lhs, rhs in
                if lhs.score != rhs.score { return lhs.score > rhs.score }
                return lhs.entry.title < rhs.entry.title
            }
            .map(\.entry)

        if trimmed.count >= 3, model.serverState.isRunning, let target = activeProfileContext {
            let cleanTask = trimmed
            let maxSteps = target.settings.defaultMaxSteps
            let bgEntry = CommandPaletteEntry(
                id: "cmdk-ask-bg-\(target.id)",
                scope: .workspace,
                groupTitle: "Ask Agent",
                title: "Ask Agent in Background on \(target.name): “\(cleanTask)”",
                subtitle: "Headless · auto-approves routine steps without leaving this screen",
                keywords: cleanTask,
                icon: "bolt.fill",
                iconTint: Palette.live,
                action: {
                    Task {
                        await model.startAgentTask(
                            profileId: target.id,
                            task: cleanTask,
                            url: nil,
                            maxSteps: maxSteps,
                            credentials: [],
                            requireActionApproval: false,
                            autoApprove: true,
                            headless: true
                        )
                    }
                }
            )
            let copilotEntry = CommandPaletteEntry(
                id: "cmdk-ask-copilot-\(target.id)",
                scope: .workspace,
                groupTitle: "Ask Agent",
                title: "Co-Pilot on \(target.name): “\(cleanTask)”",
                subtitle: "Visible browser · asks before sensitive submits",
                keywords: cleanTask,
                icon: "eyes",
                iconTint: Palette.accent,
                action: {
                    onSelectNav(.profile(target.id))
                    Task {
                        await model.startAgentTask(
                            profileId: target.id,
                            task: cleanTask,
                            url: nil,
                            maxSteps: maxSteps,
                            credentials: [],
                            requireActionApproval: true,
                            autoApprove: false,
                            headless: false
                        )
                    }
                }
            )

            let hasHighConfidenceMatch = scored.first.map { $0.score >= 120 } ?? false
            if hasHighConfidenceMatch {
                results.append(contentsOf: [bgEntry, copilotEntry])
            } else {
                results.insert(contentsOf: [bgEntry, copilotEntry], at: 0)
            }
        }

        return results
    }

    var body: some View {
        ZStack(alignment: .top) {
            Color.black
                .opacity(colorScheme == .dark ? 0.46 : 0.20)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture { onDismiss() }

            VStack(spacing: 0) {
                // Clean Search Header
                HStack(spacing: 12) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(Palette.textFaint)

                    TextField("Search profiles or actions…", text: $query)
                        .textFieldStyle(.plain)
                        .font(.system(size: 15))
                        .foregroundStyle(Palette.text)
                        .focused($searchFocused)
                        .onSubmit { executeSelected() }
                        .accessibilityLabel("Search profiles or actions")

                    if !query.isEmpty {
                        Button { query = "" } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 13))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                    }

                    Button(action: onDismiss) {
                        Text("Esc")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 3)
                            .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(Palette.inset))
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 15)

                HairlineDivider()

                resultsList
            }
            .frame(width: 560)
            .frame(maxHeight: 480)
            .glassContainer(cornerRadius: 14, strokeColor: Palette.strokeStrong)
            .padding(.top, 96)
            .padding(.horizontal, 24)
        }
        .onAppear {
            selectedIndex = 0
            searchFocused = true
        }
        .onChange(of: query) { _, _ in selectedIndex = 0 }
        .onKeyPress(.upArrow) { moveSelection(-1); return .handled }
        .onKeyPress(.downArrow) { moveSelection(1); return .handled }
        .onKeyPress(.return) { executeSelected(); return .handled }
        .onKeyPress(.escape) { onDismiss(); return .handled }
        .onExitCommand { onDismiss() }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Quick Jump")
    }

    private var resultsList: some View {
        let items = filteredEntries
        return Group {
            if items.isEmpty {
                VStack(spacing: 6) {
                    Text("No results")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Try a profile name, proxy, or action.")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.textDim)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 44)
            } else {
                ScrollViewReader { proxy in
                    ScrollView(.vertical, showsIndicators: false) {
                        LazyVStack(alignment: .leading, spacing: 2) {
                            ForEach(Array(items.enumerated()), id: \.element.id) { index, entry in
                                let showHeader = query.trimmingCharacters(in: .whitespaces).isEmpty
                                    && (index == 0 || items[index - 1].groupTitle != entry.groupTitle)

                                if showHeader {
                                    Text(entry.groupTitle)
                                        .font(.system(size: 11.5, weight: .medium))
                                        .foregroundStyle(Palette.textFaint)
                                        .padding(.horizontal, 12)
                                        .padding(.top, index == 0 ? 6 : 14)
                                        .padding(.bottom, 4)
                                }

                                CalmPaletteRow(
                                    entry: entry,
                                    isHighlighted: index == clampedSelection(count: items.count),
                                    onHoverSelect: { selectedIndex = index },
                                    onTrigger: { execute(entry) }
                                )
                                .id(entry.id)
                            }
                        }
                        .padding(8)
                    }
                    .onChange(of: selectedIndex) { _, newIdx in
                        let valid = min(max(0, newIdx), max(0, items.count - 1))
                        if items.indices.contains(valid) {
                            withAnimation(.easeOut(duration: 0.10)) {
                                proxy.scrollTo(items[valid].id, anchor: .center)
                            }
                        }
                    }
                }
            }
        }
    }

    private func clampedSelection(count: Int) -> Int {
        guard count > 0 else { return 0 }
        return min(max(0, selectedIndex), count - 1)
    }

    private func moveSelection(_ delta: Int) {
        let count = filteredEntries.count
        guard count > 0 else { return }
        selectedIndex = (clampedSelection(count: count) + delta + count) % count
    }

    private func executeSelected() {
        let items = filteredEntries
        guard !items.isEmpty else { return }
        execute(items[clampedSelection(count: items.count)])
    }

    private func execute(_ entry: CommandPaletteEntry) {
        guard entry.isEnabled else { return }
        onDismiss()
        entry.action()
    }

    private static func fuzzyScore(query: String, title: String, haystack: String) -> Int? {
        if title == query { return 160 }
        if title.hasPrefix(query) { return 120 }
        if title.contains(query) { return 90 }
        if haystack.contains(query) { return 60 }

        var qIndex = query.startIndex
        var streak = 0
        var bonus = 0
        for ch in title {
            if qIndex < query.endIndex && ch == query[qIndex] {
                qIndex = query.index(after: qIndex)
                streak += 1
                bonus += streak * 3
            } else {
                streak = 0
            }
        }
        return qIndex == query.endIndex ? 25 + bonus : nil
    }

    private static func osShortLabel(for profile: Profile, identities: [GeoIdentity]) -> String {
        if let ua = profile.settings.userAgent?.lowercased(), !ua.isEmpty {
            if ua.contains("windows") { return "Windows 11" }
            if ua.contains("android") { return "Android" }
            if ua.contains("x11") || ua.contains("linux") { return "Linux" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "macOS" }
        }
        if let identityId = profile.identityId,
           let identity = identities.first(where: { $0.id == identityId }) {
            switch identity.claimedOs {
            case .macos: return "macOS"
            case .windows: return "Windows 11"
            case .linux: return "Linux"
            }
        }
        return "This Mac"
    }

    private static func navIcon(for item: NavItem) -> String {
        switch item {
        case .overview: "square.grid.2x2"
        case .agents: "sparkles"
        case .proxies: "network"
        case .identities: "globe"
        case .archives: "archivebox"
        case .vaultLogins: "lock.shield"
        case .vaultCards: "creditcard"
        case .cloudVault: "icloud"
        case .server: "server.rack"
        case .appearance: "paintpalette"
        case .preferences: "gearshape"
        case .log: "terminal"
        case .help: "questionmark.circle"
        case .profile: "macwindow"
        }
    }
}

private struct CalmPaletteRow: View {
    @Environment(\.colorScheme) private var colorScheme
    let entry: CommandPaletteEntry
    let isHighlighted: Bool
    let onHoverSelect: () -> Void
    let onTrigger: () -> Void

    var body: some View {
        Button(action: onTrigger) {
            HStack(spacing: 11) {
                Group {
                    if let dotColor = entry.dotColor {
                        StatusDot(color: dotColor, size: 7.5, glow: entry.dotGlow)
                    } else {
                        Image(systemName: entry.icon)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(Palette.readableInk(for: entry.iconTint, scheme: colorScheme))
                    }
                }
                .frame(width: 20, alignment: .center)

                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.title)
                        .font(.system(size: 13.5, weight: isHighlighted ? .medium : .regular))
                        .foregroundStyle(entry.isEnabled ? Palette.text : Palette.textFaint)
                        .lineLimit(1)
                    if let subtitle = entry.subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: 12))
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
                    }
                }

                Spacer(minLength: 8)

                if let status = entry.statusText {
                    Text(status)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.readableInk(for: entry.statusTint, scheme: colorScheme))
                }

                if let shortcut = entry.shortcut {
                    Text(shortcut)
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(Palette.textFaint)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(isHighlighted ? Palette.elevated.opacity(0.85) : Color.clear)
            )
            .opacity(entry.isEnabled ? 1.0 : 0.45)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!entry.isEnabled)
        .onHover { inside in
            if inside { onHoverSelect() }
        }
    }
}
