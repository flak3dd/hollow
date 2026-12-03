import SwiftUI

enum AppTab: Hashable {
    case workspace, profiles, agents, library, settings
}

struct ContentView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("hollow.tour.seen") private var tourSeen = false
    @State private var tab: AppTab = .workspace
    @State private var showTour = false

    var body: some View {
        Group {
            if store.hasWorkspace {
                workspaceTabs
                    .transition(.opacity.combined(with: .scale(scale: 1.02)))
            } else {
                WelcomeView()
                    .transition(.opacity)
            }
        }
        .animation(.smooth(duration: 0.45), value: store.hasWorkspace)
        .task(id: store.mode) {
            await store.refresh()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(store.isSample ? 2.5 : 5))
                if scenePhase == .active { await store.poll() }
            }
        }
        .onAppear { if !tourSeen { showTour = true } }
        .onChange(of: store.openTaskRequest) { _, request in
            if request != nil, store.hasWorkspace { tab = .agents }
        }
        .fullScreenCover(isPresented: $showTour) {
            FirstRunTourView { tourSeen = true; showTour = false }
        }
    }

    private var workspaceTabs: some View {
        TabView(selection: $tab) {
            Tab("Workspace", systemImage: "square.grid.2x2.fill", value: AppTab.workspace) {
                WorkspaceView(tab: $tab)
            }
            Tab("Profiles", systemImage: "macwindow.on.rectangle", value: AppTab.profiles) {
                ProfilesView()
            }
            .badge(store.liveCount)
            Tab("Agents", systemImage: "sparkles", value: AppTab.agents) {
                AgentsView()
            }
            .badge(store.liveTaskCount)
            Tab("Library", systemImage: "books.vertical.fill", value: AppTab.library) {
                LibraryView()
            }
            Tab("Settings", systemImage: "gearshape.fill", value: AppTab.settings) {
                SettingsView(showTour: $showTour)
            }
            .badge(store.attentionCount)
        }
        .overlay(alignment: .bottom) { ToastView() }
    }
}

/// Bottom confirmation for queued and sent actions; clears itself.
struct ToastView: View {
    @Environment(WorkspaceStore.self) private var store
    var body: some View {
        ZStack {
            if let text = store.toast {
                HStack(spacing: 10) {
                    Image(systemName: text.hasPrefix("Sent") ? "checkmark.circle.fill" : "tray.and.arrow.up.fill")
                        .foregroundStyle(text.hasPrefix("Sent") ? Palette.live : Palette.starting)
                    Text(text)
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(Palette.elevated, in: Capsule())
                .overlay(Capsule().strokeBorder(Palette.stroke))
                .shadow(color: .black.opacity(0.35), radius: 18, y: 8)
                .padding(.horizontal, 20)
                .padding(.bottom, 64)
                .transition(.move(edge: .bottom).combined(with: .opacity))
                .onTapGesture { withAnimation(.snappy) { store.toast = nil } }
                .accessibilityAddTraits(.isStaticText)
                .task(id: text) {
                    UIAccessibility.post(notification: .announcement, argument: text)
                    try? await Task.sleep(for: .seconds(3.5))
                    if store.toast == text { withAnimation(.snappy) { store.toast = nil } }
                }
            }
        }
        .animation(.snappy, value: store.toast)
    }
}

/// Shown at the top of every tab while the sample workspace is open.
struct SampleBanner: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var showPending = false

    var body: some View {
        if store.mode == .live, store.connection.needsRetry || store.pendingCount > 0 {
            offlineBanner
                .sheet(isPresented: $showPending) {
                    NavigationStack {
                        PendingActionsView()
                            .toolbar {
                                ToolbarItem(placement: .cancellationAction) { Button("Close") { showPending = false } }
                            }
                    }
                }
        }
        if store.isSample {
            HStack(spacing: 8) {
                Image(systemName: "flask.fill")
                Text("Sample data. Changes are not saved.")
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("SAMPLE")
                    .font(Typo.label)
                    .tracking(1)
            }
            .font(Typo.caption.weight(.medium))
            .foregroundStyle(Palette.starting)
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(Palette.starting.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(Palette.starting.opacity(0.3)))
        }
    }

    private var offlineBanner: some View {
        let down = store.connection.needsRetry
        let tint = down ? Palette.starting : Palette.accent
        let title: String = {
            switch store.connection {
            case .offline: return "Offline"
            case .degraded: return "Server having trouble"
            case .failed: return "Can't sign in to server"
            default: return "Sending queued actions"
            }
        }()
        var detail: [String] = []
        if let last = store.lastRefresh { detail.append("last synced \(last.formatted(.relative(presentation: .named)))") }
        else if down { detail.append("no saved copy yet") }
        if store.pendingCount > 0 { detail.append("\(store.pendingCount) queued") }
        return HStack(spacing: 10) {
            Image(systemName: down ? "wifi.slash" : "arrow.up.circle")
                .font(.system(size: 15, weight: .semibold))
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(Typo.caption.weight(.semibold))
                if !detail.isEmpty {
                    Text(detail.joined(separator: " · ").capitalizedFirst)
                        .font(Typo.caption)
                        .foregroundStyle(Palette.textSecondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                Task { await store.refresh() }
            } label: {
                Text(store.isRefreshing ? "…" : "Retry")
                    .font(Typo.label)
                    .tracking(1)
                    .frame(minWidth: 44, minHeight: 32)
            }
            .buttonStyle(PressableStyle())
            .accessibilityLabel("Retry connection")
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(tint.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(tint.opacity(0.3)))
        .contentShape(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .onTapGesture { showPending = true }
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens pending actions")
        .accessibilityAddTraits(.isButton)
    }
}

private extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}

/// Small server status pill used in navigation bars.
struct ConnectionPill: View {
    @Environment(WorkspaceStore.self) private var store
    var body: some View {
        let (color, text, pulse): (Color, String, Bool) = {
            switch store.connection {
            case .online:
                if store.isSample { return (Palette.live, "Sample", true) }
                return (Palette.live, store.liveSSEConnected ? "SSE Live" : "Online", true)
            case .checking: return (Palette.starting, "Checking", true)
            case .failed: return (Palette.failed, "Error", false)
            case .offline: return (Palette.failed, store.pendingCount > 0 ? "Offline · \(store.pendingCount)" : "Offline", false)
            case .degraded: return (Palette.starting, "Degraded", true)
            case .idle: return (Palette.textTertiary, "Idle", false)
            }
        }()
        HStack(spacing: 2) {
            StatusDot(color: color, pulsing: pulse, size: 6)
            Text(text.uppercased())
                .font(Typo.label)
                .tracking(1)
                .foregroundStyle(Palette.textSecondary)
        }
        .padding(.trailing, 10)
        .padding(.leading, 2)
        .padding(.vertical, 2)
        .background(Capsule().fill(Palette.raised.opacity(0.8)))
        .overlay(Capsule().strokeBorder(Palette.stroke))
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Server \(text)")
    }
}
