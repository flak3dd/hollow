import SwiftUI

struct ProfileRoute: Hashable { let id: String }
struct TaskRoute: Hashable { let id: String }

struct WorkspaceView: View {
    @Environment(WorkspaceStore.self) private var store
    @Binding var tab: AppTab
    @State private var showCreate = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    SampleBanner()
                    header
                    if store.mode == .live { MachineSwitcher() }
                    statusBand
                    metrics
                    if !liveProfiles.isEmpty { liveSection }
                    recentSection
                    getStarted
                    Text("Counts reflect loaded data and may be incomplete or out of date.")
                        .font(Typo.caption)
                        .foregroundStyle(Palette.textTertiary)
                }
                .padding(.horizontal, 18)
                .padding(.bottom, 28)
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
            }
            .background(HollowBackdrop())
            .refreshable { await store.refresh() }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { ConnectionPill() }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showCreate = true } label: { Label("New profile", systemImage: "plus") }
                }
            }
            .navigationDestination(for: ProfileRoute.self) { ProfileDetailView(profileId: $0.id) }
            .navigationDestination(for: TaskRoute.self) { TaskDetailView(taskId: $0.id) }
            .sheet(isPresented: $showCreate) { CreateProfileSheet() }
        }
    }

    private var liveProfiles: [Profile] { store.profiles.filter { store.isLive($0.id) } }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("YOUR WORKSPACE")
                .font(Typo.label)
                .tracking(2)
                .foregroundStyle(Palette.accent)
            Text("Browser profiles,\nin focus.")
                .font(.system(size: 34, weight: .bold))
                .foregroundStyle(Palette.text)
                .lineSpacing(-2)
        }
        .padding(.top, 6)
    }

    private var statusBand: some View {
        HStack(spacing: 0) {
            fact("MAC HOST", store.isSample ? "sample" : store.serverHost)
            divider
            fact("LINK", store.isSample ? "sample" : (store.transportKind.isEncrypted ? "TLS" : "HTTP"), tint: store.transportKind.isEncrypted ? Palette.live : Palette.starting)
            divider
            fact("LIVE", "\(store.liveCount)", tint: store.liveCount > 0 ? Palette.live : nil)
            divider
            fact("AGENT", store.liveTaskCount > 0 ? "\(store.liveTaskCount) act" : "idle", tint: store.liveTaskCount > 0 ? Palette.accent : nil)
        }
        .padding(.vertical, 12)
        .background(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .fill(Palette.deep.opacity(0.75))
        )
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.stroke))
    }

    private var divider: some View {
        Rectangle().fill(Palette.stroke).frame(width: 1, height: 26)
    }

    private func fact(_ label: String, _ value: String, tint: Color? = nil) -> some View {
        VStack(spacing: 4) {
            Text(label)
                .font(.system(size: 9, weight: .bold, design: .monospaced))
                .tracking(1.2)
                .foregroundStyle(Palette.textTertiary)
            Text(value)
                .font(Typo.mono.weight(.semibold))
                .foregroundStyle(tint ?? Palette.text)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
                .contentTransition(.numericText())
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 4)
    }

    private var metrics: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 12)], spacing: 12) {
            Button { tab = .profiles } label: {
                MetricTile(label: "Profiles", value: "\(store.profiles.count)", icon: "macwindow")
            }
            Button { tab = .profiles } label: {
                MetricTile(label: "Running", value: "\(store.liveCount)", icon: "bolt.fill", tint: Palette.live)
            }
            Button { tab = .library } label: {
                MetricTile(label: "Proxies", value: "\(store.proxies.count)", icon: "network", tint: Palette.starting)
            }
            Button { tab = .library } label: {
                MetricTile(label: "Identities", value: "\(store.identities.count)", icon: "globe.europe.africa.fill", tint: Color(hexString: "#B48CFF"))
            }
        }
        .buttonStyle(PressableStyle())
    }

    private var liveSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Live now", trailing: "\(liveProfiles.count)")
            VStack(spacing: 0) {
                ForEach(liveProfiles) { p in
                    NavigationLink(value: ProfileRoute(id: p.id)) {
                        ProfileRow(profile: p)
                    }
                    .buttonStyle(.plain)
                    if p.id != liveProfiles.last?.id { Divider().overlay(Palette.stroke).padding(.leading, 66) }
                }
            }
            .card(padding: 0)
        }
    }

    private var recentSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Profiles", trailing: store.profiles.isEmpty ? nil : "Recently changed")
            if store.profiles.isEmpty {
                EmptyStateView(icon: "macwindow.badge.plus", title: "No profiles yet", message: "A profile is its own browser: cookies, proxy and identity stay inside it.")
                    .card(padding: 0)
            } else {
                let recent = store.profiles.sorted { $0.updatedAt > $1.updatedAt }.prefix(4)
                VStack(spacing: 0) {
                    ForEach(Array(recent)) { p in
                        NavigationLink(value: ProfileRoute(id: p.id)) { ProfileRow(profile: p) }
                            .buttonStyle(.plain)
                        if p.id != recent.last?.id { Divider().overlay(Palette.stroke).padding(.leading, 66) }
                    }
                }
                .card(padding: 0)
            }
        }
    }

    private var getStarted: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Get started")
            VStack(spacing: 0) {
                step(1, "Create a profile", "Each profile keeps its own cookies, storage and fingerprint.", done: !store.profiles.isEmpty) { showCreate = true }
                Divider().overlay(Palette.stroke).padding(.leading, 56)
                step(2, "Configure the network", "Add a proxy and an identity so location and language agree.", done: !store.proxies.isEmpty) { tab = .library }
                Divider().overlay(Palette.stroke).padding(.leading, 56)
                step(3, "Launch and check", "Start the browser on your server, then run the checks.", done: store.liveCount > 0) { tab = .profiles }
            }
            .card(padding: 0)
        }
    }

    private func step(_ n: Int, _ title: String, _ detail: String, done: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                ZStack {
                    Circle()
                        .fill(done ? Palette.live.opacity(0.16) : Palette.elevated)
                        .frame(width: 28, height: 28)
                    if done {
                        Image(systemName: "checkmark").font(.caption.weight(.bold)).foregroundStyle(Palette.live)
                    } else {
                        Text("\(n)").font(Typo.monoSmall.weight(.bold)).foregroundStyle(Palette.textSecondary)
                    }
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(Typo.body.weight(.semibold)).foregroundStyle(done ? Palette.textSecondary : Palette.text)
                        .strikethrough(done, color: Palette.textTertiary)
                    Text(detail).font(Typo.caption).foregroundStyle(Palette.textTertiary)
                }
                Spacer()
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.textTertiary)
            }
            .padding(14)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

struct PressableStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
            .animation(.easeOut(duration: 0.15), value: configuration.isPressed)
    }
}

/// One profile in a list: lamp, name, network facts, status badge.
struct ProfileRow: View {
    @Environment(WorkspaceStore.self) private var store
    let profile: Profile

    var body: some View {
        let live = store.isLive(profile.id)
        let busy = store.isBusy(profile.id)
        HStack(spacing: 14) {
            ProfileLamp(name: profile.name, color: profile.color, live: live)
            VStack(alignment: .leading, spacing: 4) {
                Text(profile.name)
                    .font(Typo.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    if let proxy = store.proxy(profile.proxyId) {
                        Label(proxy.name, systemImage: "network").lineLimit(1)
                    } else {
                        Label("Direct", systemImage: "arrow.up.right").lineLimit(1)
                    }
                    if let identity = store.identity(profile.identityId) {
                        Text("·")
                        Text(identity.cityLabel).lineLimit(1)
                    }
                }
                .font(Typo.caption)
                .foregroundStyle(Palette.textTertiary)
                .labelStyle(CompactLabelStyle())
            }
            Spacer(minLength: 6)
            if busy {
                PillBadge(text: "BUSY", tint: Palette.starting)
            } else if live {
                VStack(alignment: .trailing, spacing: 4) {
                    PillBadge(text: "LIVE", tint: Palette.live, filled: true)
                    if let port = store.running[profile.id] {
                        Text(":\(port)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                    }
                }
            } else {
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.textTertiary)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}

struct CompactLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 4) {
            configuration.icon.imageScale(.small)
            configuration.title
        }
    }
}
