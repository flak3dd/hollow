//
//  WorkspaceOverview.swift
//  Hollow
//
//  A calm starting point built from the service's actual local state.
//

import SwiftUI

struct WorkspaceOverview: View {
    @Bindable var model: AppModel
    let onNavigate: (NavItem) -> Void

    private let columns = [GridItem(.adaptive(minimum: 160), spacing: 12)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                heading

                if !model.serverState.isRunning {
                    serverNotice
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Workspace at a glance")
                    LazyVGrid(columns: columns, spacing: 12) {
                        MetricTile(
                            icon: "square.stack.3d.up",
                            label: "Profiles",
                            value: availableCount(model.profiles.count),
                            detail: "Saved workspaces"
                        )
                        MetricTile(
                            icon: "play.circle",
                            label: "Running",
                            value: availableCount(model.running.count),
                            detail: "Tracked browsers",
                            tint: Palette.live
                        )
                        MetricTile(
                            icon: "network",
                            label: "Proxies",
                            value: availableCount(model.proxies.count),
                            detail: "Saved configurations"
                        )
                        MetricTile(
                            icon: "globe",
                            label: "Identities",
                            value: availableCount(model.identities.count),
                            detail: "Saved geo settings"
                        )
                        let liveTasks = model.agentTasks.filter(\.isLive).count
                        let gatedTasks = model.agentTasks.filter(\.isAwaitingHuman).count
                        MetricTile(
                            icon: "sparkles",
                            label: "Agent runs",
                            value: model.hasCurrentWorkspaceData ? "\(liveTasks) live" : "—",
                            detail: gatedTasks > 0
                                ? "\(gatedTasks) awaiting review"
                                : "\(model.agentTasks.count) recent run\(model.agentTasks.count == 1 ? "" : "s")",
                            tint: gatedTasks > 0 ? Palette.starting : (liveTasks > 0 ? Palette.live : Palette.accent)
                        )
                    }
                    if model.hasCurrentWorkspaceData {
                        Text("Counts reflect loaded data and may be incomplete or out of date.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }

                profilesSection
                nextSteps
            }
            .frame(maxWidth: 1080, alignment: .leading)
            .padding(.horizontal, 28)
            .padding(.vertical, 26)
            .frame(maxWidth: .infinity, alignment: .center)
        }
        .accessibilityLabel("Workspace overview")
    }

    private var heading: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("YOUR WORKSPACE")
                        .font(Typo.heading)
                        .tracking(1.1)
                        .foregroundStyle(Palette.accent)
                    Text("Browser profiles, in focus.")
                        .font(.system(size: 25, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Manage profiles, review settings and keep track of the browsers running on this Mac.")
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }

            HStack(spacing: 9) {
                Button {
                    model.requestCreateProfile()
                } label: {
                    Label("New profile", systemImage: "plus")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(!model.serverState.isRunning)
                .help(model.serverState.isRunning ? "Create a profile" : "Start the server to create a profile")

                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(!model.serverState.isRunning)
                .help("Reload workspace data from the local server")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var serverNotice: some View {
        Card {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: model.serverState.isStarting ? "hourglass" : "server.rack")
                    .font(.system(size: 15, weight: .medium))
                    .foregroundStyle(model.serverState.tint)
                    .frame(width: 34, height: 34)
                    .background(model.serverState.tint.opacity(0.12))
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                VStack(alignment: .leading, spacing: 4) {
                    Text(serverNoticeTitle)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                    Text(serverNoticeDetail)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 8)
                if !model.serverState.isStarting {
                    Button("Start server") {
                        Task { await model.startServer() }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                }
                Button("Details") { onNavigate(.server) }
                    .buttonStyle(SlabButtonStyle())
            }
        }
    }

    private var profilesSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Profiles", trailing: model.hasCurrentWorkspaceData ? "\(model.profiles.count) total" : nil)
                Spacer(minLength: 0)
            }
            Card(padding: 0) {
                if !model.serverState.isRunning {
                    overviewMessage(
                        icon: "person.crop.rectangle.stack",
                        title: "Profiles are unavailable while the server is offline",
                        detail: "Start the local server to load your saved profiles."
                    )
                } else if model.workspaceDataState == .failed {
                    overviewMessage(
                        icon: "exclamationmark.circle",
                        title: "Could not load workspace data",
                        detail: "Check server status and try Refresh. Previously loaded data may be out of date."
                    )
                } else if model.workspaceDataState != .loaded {
                    overviewMessage(
                        icon: "arrow.clockwise",
                        title: "Loading workspace data",
                        detail: "Profiles will appear when the server responds."
                    )
                } else if model.profiles.isEmpty {
                    overviewMessage(
                        icon: "person.crop.square.badge.plus",
                        title: "Create your first profile",
                        detail: "Each profile has its own browser data and settings."
                    )
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(model.profiles.prefix(6))) { profile in
                            profileLink(profile)
                            if profile.id != model.profiles.prefix(6).last?.id {
                                Rectangle().fill(Palette.stroke).frame(height: 1).padding(.leading, 50)
                            }
                        }
                        if model.profiles.count > 6 {
                            Text("Showing 6 of \(model.profiles.count) profiles. Find the rest in the sidebar.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 16)
                                .padding(.vertical, 12)
                        }
                    }
                }
            }
        }
    }

    private func profileLink(_ profile: Profile) -> some View {
        let running = model.running[profile.id] != nil
        return Button {
            onNavigate(.profile(profile.id))
        } label: {
            HStack(spacing: 12) {
                profileLamp(profile.color, running: running, size: 10)
                    .frame(width: 24, height: 24)
                    .background(Palette.elevated)
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                VStack(alignment: .leading, spacing: 3) {
                    Text(profile.name)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    Text(profile.proxyId != nil
                         ? "Proxy configured · route locked while running"
                         : (profile.proxyRequired ? "Proxy required · direct launch blocked" : "No proxy configured"))
                        .font(Typo.small)
                        .foregroundStyle(profile.proxyId == nil && profile.proxyRequired ? Palette.starting : Palette.textDim)
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                PillBadge(text: profile.settings.agentPresence.label, tint: Palette.accent)
                PillBadge(text: running ? "Running" : "Stopped", tint: running ? Palette.live : Palette.textDim)
                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Palette.textFaint)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(profile.name), \(running ? "running" : "stopped"), \(profile.proxyId == nil ? "no proxy configured" : "proxy configured")")
        .accessibilityHint("Open profile details")
    }

    private func overviewMessage(icon: String, title: String, detail: String) -> some View {
        HStack(alignment: .center, spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 18))
                .foregroundStyle(Palette.accent)
                .frame(width: 36, height: 36)
                .background(Palette.accent.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(Typo.value).foregroundStyle(Palette.text)
                Text(detail).font(Typo.small).foregroundStyle(Palette.textDim)
            }
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var nextSteps: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Get started")
            Card {
                VStack(alignment: .leading, spacing: 13) {
                    step("1", title: "Create a profile", detail: "Give each workspace a clear name and review its browser settings.")
                    step("2", title: "Configure the network", detail: "Attach a proxy if needed, and verify the active route before relying on it.")
                    step("3", title: "Launch and check", detail: "Open the profile, then use its diagnostics to inspect the environment.")
                    HStack(spacing: 9) {
                        Button("Manage proxies") { onNavigate(.proxies) }
                            .buttonStyle(SlabButtonStyle())
                        Button("Read the guide") { onNavigate(.help) }
                            .buttonStyle(SlabButtonStyle())
                    }
                    .padding(.top, 2)
                }
            }
        }
    }

    private func step(_ number: String, title: String, detail: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Text(number)
                .font(Typo.monoSmall.weight(.semibold))
                .foregroundStyle(Palette.accent)
                .frame(width: 22, height: 22)
                .background(Palette.accent.opacity(0.12))
                .clipShape(Circle())
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(Typo.value).foregroundStyle(Palette.text)
                Text(detail).font(Typo.small).foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func availableCount(_ count: Int) -> String {
        model.hasCurrentWorkspaceData ? String(count) : "—"
    }

    private var serverNoticeTitle: String {
        switch model.serverState {
        case .starting: "Starting the local server"
        case .failed: "The local server needs attention"
        case .stopped: "The local server is offline"
        case .running: "The local server is online"
        }
    }

    private var serverNoticeDetail: String {
        switch model.serverState {
        case .starting: "Your workspace will appear when the server is ready."
        case .failed: "Open server details to review the error or try starting it again."
        case .stopped: "Start it to load profiles and manage browser sessions."
        case .running: "Your workspace is available."
        }
    }
}
