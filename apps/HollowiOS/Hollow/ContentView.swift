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
        }
    }
}

/// Shown at the top of every tab while the sample workspace is open.
struct SampleBanner: View {
    @Environment(WorkspaceStore.self) private var store
    var body: some View {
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
            case .failed: return (Palette.failed, "Offline", false)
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
