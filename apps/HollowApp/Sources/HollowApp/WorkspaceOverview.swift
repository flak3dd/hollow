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

                if model.hasCurrentWorkspaceData {
                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Workspace at a glance")
                    LazyVGrid(columns: columns, spacing: 12) {
                        MetricTile(
                            icon: "square.stack.3d.up",
                            label: "Profiles",
                            value: availableCount(model.profiles.count),
                            detail: "Browser profiles"
                        )
                        MetricTile(
                            icon: "play.circle",
                            label: "Running",
                            value: availableCount(model.running.count),
                            detail: "Browsers open now",
                            tint: Palette.live
                        )
                        MetricTile(
                            icon: "network",
                            label: "Proxies",
                            value: availableCount(model.proxies.count),
                            detail: "Saved proxies"
                        )
                        MetricTile(
                            icon: "globe",
                            label: "Identities",
                            value: availableCount(model.identities.count),
                            detail: "Saved identities"
                        )
                    }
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
                        .font(.system(.largeTitle, weight: .semibold))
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
                Group {
                    if model.serverState.isStarting {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "server.rack")
                            .font(.system(.title3, weight: .medium))
                            .foregroundStyle(model.serverState.tint)
                    }
                }
                    .frame(width: 34, height: 34)
                    .background(model.serverState.tint.opacity(DesignTokens.Opacity.tint))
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
                    Button(serverNoticeAction) {
                        Task { await model.startServer() }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                }
                if case .failed = model.serverState {
                    Button("Details") { onNavigate(.server) }
                        .buttonStyle(SlabButtonStyle())
                }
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
                        title: "Your profiles load once Hollow is running",
                        detail: "They're saved on this Mac; nothing is lost while the local service is off."
                    )
                } else if model.workspaceDataState == .failed {
                    overviewMessage(
                        icon: "exclamationmark.circle",
                        title: "Could not load workspace data",
                        detail: "Try Refresh. If it keeps failing, open System › Server for the error."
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
                            Button {
                                onNavigate(.allProfiles)
                            } label: {
                                Text("Showing 6 of \(model.profiles.count). See all profiles in a sortable table →")
                                    .font(Typo.small.weight(.medium))
                                    .foregroundStyle(Palette.accent)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 12)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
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
                PillBadge(text: running ? "Running" : "Stopped", tint: running ? Palette.live : Palette.textDim)
                Image(systemName: "chevron.right")
                    .font(.system(.footnote, weight: .semibold))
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
                .font(.system(.title2))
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
                    step("1", title: "Create a profile", detail: "Give each profile a clear name and review its browser settings.")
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
                .background(Palette.accent.opacity(DesignTokens.Opacity.tint))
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

    private var serverNoticeAction: String {
        if case .failed = model.serverState { return "Retry" }
        return "Start"
    }

    private var serverNoticeTitle: String {
        switch model.serverState {
        case .starting: "Starting Hollow…"
        case .failed: "Hollow couldn't start its local service"
        case .stopped: "Hollow's local service is off"
        case .running: "Hollow is running"
        }
    }

    private var serverNoticeDetail: String {
        switch model.serverState {
        case .starting: "Your profiles appear in a moment."
        case .failed: "Retry, or open Details to see what went wrong."
        case .stopped: "Start it to load your profiles and run browsers."
        case .running: "Your workspace is available."
        }
    }
}
