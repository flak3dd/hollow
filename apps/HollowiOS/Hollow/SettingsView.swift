import SwiftUI

struct SettingsView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(AppLock.self) private var lock
    @Binding var showTour: Bool
    @State private var showConnect = false
    @State private var confirmForget = false
    @State private var alertsDenied = false
    @AppStorage(AgentAlerts.enabledKey) private var alertsEnabled = true
    @AppStorage(LiveActivities.enabledKey) private var liveActivityEnabled = true

    private var version: String {
        let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "1.0"
        let b = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
        return "\(v) (\(b))"
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    serverHeader
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                }

                Section("Server") {
                    if store.isSample {
                        Button { showConnect = true } label: {
                            Label("Connect to your server", systemImage: "server.rack")
                        }
                    } else {
                        NavigationLink { MachinesView() } label: {
                            HStack {
                                Label("Machines", systemImage: "desktopcomputer")
                                Spacer()
                                Text(store.activeMachine?.name ?? store.serverHost)
                                    .font(Typo.caption).foregroundStyle(Palette.textSecondary).lineLimit(1)
                                if store.machines.machines.count > 1 {
                                    Text("\(store.machines.machines.count)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                                }
                            }
                        }
                        LabeledContent("Host") { Text(store.serverHost).font(Typo.body.weight(.medium)) }
                        LabeledContent("Transport") {
                            Text(store.transportKind.label)
                                .font(Typo.caption.weight(.semibold))
                                .foregroundStyle(store.transportKind.isEncrypted ? Palette.live : Palette.starting)
                        }
                        LabeledContent("Address") { Text(store.serverURL).font(Typo.mono).lineLimit(1) }
                        LabeledContent("Token") {
                            Text(store.hasToken ? "Saved in Keychain" : "Missing")
                                .foregroundStyle(store.hasToken ? Palette.textSecondary : Palette.failed)
                        }
                        LabeledContent("Live stream") {
                            Text(store.liveSSEConnected ? "SSE Connected" : "Polling standby")
                                .foregroundStyle(store.liveSSEConnected ? Palette.live : Palette.textSecondary)
                        }
                        if let last = store.lastRefresh {
                            LabeledContent("Last refresh") {
                                Text(last, style: .relative).foregroundStyle(Palette.textSecondary)
                            }
                        }
                        NavigationLink { PendingActionsView() } label: {
                            HStack {
                                Label("Pending actions", systemImage: "tray.and.arrow.up")
                                Spacer()
                                if store.attentionCount > 0 {
                                    PillBadge(text: "\(store.attentionCount) need you", tint: Palette.failed)
                                } else {
                                    Text("\(store.pendingCount)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                                }
                            }
                        }
                        Button { Task { await store.refresh() } } label: {
                            Label("Refresh now", systemImage: "arrow.clockwise")
                        }
                        Button { showConnect = true } label: {
                            Label("Add machine", systemImage: "plus.circle")
                        }
                    }
                }

                Section("Workspace") {
                    if !store.isSample {
                        Button { store.useSample() } label: {
                            Label("Explore the sample workspace", systemImage: "flask")
                        }
                    }
                    Button(role: .destructive) { store.disconnect() } label: {
                        Label(store.isSample ? "Close sample workspace" : "Disconnect", systemImage: "power")
                    }
                    if store.hasToken {
                        Button(role: .destructive) { confirmForget = true } label: {
                            Label("Disconnect and forget token", systemImage: "key.slash")
                        }
                    }
                }

                Section {
                    Toggle(isOn: Binding(
                        get: { lock.isEnabled },
                        set: { lock.setEnabled($0) }
                    )) {
                        Label("Lock with Face ID", systemImage: "faceid")
                    }
                } header: { Text("Privacy") } footer: {
                    Text(lock.isEnabled
                         ? "Hollow locks as soon as you switch away from it and asks for Face ID (or your passcode) when you come back."
                         : "Ask for Face ID or your passcode whenever Hollow reopens.")
                }

                Section {
                    Toggle(isOn: Binding(
                        get: { alertsEnabled },
                        set: { on in
                            alertsEnabled = on
                            if on { Task { alertsDenied = !(await AgentAlerts.shared.requestPermissionIfNeeded()) } }
                        }
                    )) {
                        Label("Agent alerts", systemImage: "bell.badge.fill")
                    }
                    Toggle(isOn: Binding(
                        get: { liveActivityEnabled },
                        set: { on in
                            liveActivityEnabled = on
                            if !on { LiveActivities.shared.endAll() }
                        }
                    )) {
                        Label("Progress on Lock Screen", systemImage: "platter.filled.bottom.iphone")
                    }
                    NavigationLink { UsageDashboardView() } label: {
                        Label("Usage & cost", systemImage: "chart.bar.fill")
                    }
                    if alertsDenied {
                        Button {
                            if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
                                UIApplication.shared.open(url)
                            }
                        } label: {
                            Label("Turn on notifications in Settings", systemImage: "gear")
                        }
                    }
                } header: { Text("Agents") } footer: {
                    Text("Alerts when an agent needs your OK, nears its step limit or finishes, with Approve, Skip and +15 steps right on the alert. They come while Hollow is open or for about 30 seconds after you leave it. Running agents also show on the Lock Screen and Dynamic Island.")
                }

                Section("Activity") {
                    NavigationLink { LogView() } label: {
                        HStack {
                            Label("Request log", systemImage: "list.bullet.rectangle")
                            Spacer()
                            Text("\(store.log.count)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        }
                    }
                }

                Section("Learn") {
                    NavigationLink { HelpView() } label: { Label("Help", systemImage: "questionmark.circle") }
                    Button { showTour = true } label: { Label("Show the tour again", systemImage: "sparkles") }
                }

                Section {
                    LabeledContent("Version") { Text(version).font(Typo.mono) }
                    LabeledContent("Server") { Text("hollow-api").font(Typo.mono) }
                } header: { Text("About") } footer: {
                    Text("Hollow for iPhone controls your own Hollow server. Profiles, browsers and agents run there, not on this phone.")
                }
            }
            .scrollContentBackground(.hidden)
            .background(HollowBackdrop())
            .navigationTitle("Settings")
            .sheet(isPresented: $showConnect) {
                NavigationStack {
                    ScrollView {
                        ConnectForm().padding(18)
                    }
                    .background(Palette.base)
                    .navigationTitle("Add machine")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button("Close") { showConnect = false } }
                    }
                }
                .presentationDetents([.medium, .large])
            }
            .onChange(of: store.isSample) { _, sample in if !sample { showConnect = false } }
            .onChange(of: store.serverURL) { showConnect = false }
            .confirmationDialog("Forget the saved token?", isPresented: $confirmForget, titleVisibility: .visible) {
                Button("Disconnect and forget", role: .destructive) { store.disconnect(forgetToken: true) }
            } message: {
                Text("This removes \(store.activeMachine?.name ?? "this machine") from the iPhone. You'll need to pair it or paste the API token again to reconnect.")
            }
        }
    }

    private var serverHeader: some View {
        let (tint, title): (Color, String) = {
            if store.isSample { return (Palette.starting, "Sample workspace") }
            switch store.connection {
            case .online: return (Palette.live, "Connected")
            case .checking: return (Palette.starting, "Checking…")
            case .failed: return (Palette.failed, "Can't sign in")
            case .offline: return (Palette.failed, "Offline · saved copy")
            case .degraded: return (Palette.starting, "Server having trouble")
            case .idle: return (Palette.textTertiary, "Not connected")
            }
        }()
        return HStack(spacing: 14) {
            Image("HollowMark")
                .resizable()
                .scaledToFit()
                .frame(width: 52, height: 52)
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 2) {
                    StatusDot(color: tint, pulsing: store.connection == .online, size: 7)
                        .id(title)
                    Text(title.uppercased()).font(Typo.label).tracking(1.2).foregroundStyle(tint)
                }
                .padding(.leading, -6)
                Text(store.isSample ? "In memory only" : "\(store.serverHost):\(store.serverPort)")
                    .font(Typo.headline.monospaced())
                    .foregroundStyle(Palette.text)
                Text("\(store.profiles.count) profiles · \(store.proxies.count) proxies · \(store.identities.count) identities")
                    .font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
            Spacer()
        }
        .card()
    }
}

struct LogView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var filter: LogEntry.Level?

    private var entries: [LogEntry] {
        let all = store.log.reversed()
        guard let filter else { return Array(all) }
        return all.filter { $0.level == filter }
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if entries.isEmpty {
                    EmptyStateView(icon: "list.bullet.rectangle", title: "Nothing logged", message: "Requests to your server show up here.")
                }
                ForEach(entries) { e in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text(e.date, format: .dateTime.hour().minute().second())
                            .foregroundStyle(Palette.textTertiary)
                        Text(e.level.rawValue)
                            .fontWeight(.bold)
                            .foregroundStyle(color(e.level))
                            .frame(width: 34, alignment: .leading)
                        Text(e.message)
                            .foregroundStyle(Palette.text)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled)
                    }
                    .font(Typo.monoSmall)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 7)
                    Divider().overlay(Palette.stroke).padding(.leading, 16)
                }
            }
            .padding(.vertical, 8)
        }
        .background(Palette.deep)
        .navigationTitle("Request log")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Picker("Level", selection: $filter) {
                        Text("All").tag(LogEntry.Level?.none)
                        Text("Info").tag(LogEntry.Level?.some(.info))
                        Text("OK").tag(LogEntry.Level?.some(.ok))
                        Text("Warnings").tag(LogEntry.Level?.some(.warn))
                        Text("Errors").tag(LogEntry.Level?.some(.error))
                    }
                    Divider()
                    Button(role: .destructive) { store.clearLog() } label: { Label("Clear log", systemImage: "trash") }
                } label: {
                    Label("Filter", systemImage: "line.3.horizontal.decrease.circle")
                }
            }
        }
    }

    private func color(_ level: LogEntry.Level) -> Color {
        switch level {
        case .info: Palette.accent
        case .ok: Palette.live
        case .warn: Palette.starting
        case .error: Palette.failed
        }
    }
}

struct HelpView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                Text("Start with your server, then create and launch a browser profile.")
                    .font(Typo.body).foregroundStyle(Palette.textSecondary)

                topic("server.rack", "Reach your server from this iPhone",
                      "Hollow's server listens strictly on 127.0.0.1:8787 by default. Start the built-in HTTPS tunnel from Hollow Desktop (Server › HTTPS Tunnel, or run hollow-api --tunnel), then mint a companion pairing URI and scan or open the hollow://pair link here.")
                topic("lock.shield", "Away from home",
                      "Use Cloudflare Quick/Named Tunnel or Tailscale HTTPS. Remote hosts only admit least-privilege hlw_tok_ companion tokens — your root api.token stays strictly loopback-only.")
                topic("key.fill", "Find your companion token",
                      "In Hollow Desktop, open iOS Companion Pairing to show a QR code or copy a hollow://pair URI (which carries both the HTTPS tunnel URL and hlw_tok_ token). Scan it, or paste the full URI into the Server address field. This app stores the token in the iPhone Keychain.")
                topic("person.crop.rectangle.stack", "Profiles",
                      "Each profile keeps its own cookies, settings and browser data, and can use its own proxy. A plain launch needs a supported browser installed on the server.")
                topic("checkmark.shield", "Checks",
                      "Checks look for setup problems, such as a time zone that doesn't match the proxy, and can fix many of them for you. They work while the browser is stopped.")
                topic("sparkles", "Agents",
                      "An agent drives a profile's browser to finish a task you describe. Agent requests go to the model provider configured on your server.")
                topic("exclamationmark.triangle", "Good to know",
                      "Stopping or restarting the server attempts to stop tracked browsers and ends in-memory agent tasks. Proxies and identities must be configured for your situation; verify your setup rather than assuming every site behaves as expected.")
                topic("folder.badge.gearshape", "Keep it private",
                      "The data folder contains profile data and the API token. Keep it and any exports private. Archives are unsigned: a checksum verifies integrity, not the source.")
            }
            .padding(18)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .background(HollowBackdrop())
        .navigationTitle("Help")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func topic(_ icon: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: icon)
                .font(.body.weight(.semibold))
                .foregroundStyle(Palette.accent)
                .frame(width: 36, height: 36)
                .background(Palette.accent.opacity(0.13), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
            VStack(alignment: .leading, spacing: 5) {
                Text(title).font(Typo.headline).foregroundStyle(Palette.text)
                Text(text).font(Typo.small).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}
