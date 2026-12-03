import SwiftUI

struct ProfilesView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var search = ""
    @State private var filter: Filter = .all
    @State private var showCreate = false
    @State private var confirmStopAll = false
    @State private var pendingDelete: Profile?
    @State private var error: String?
    @State private var phoneProfile: Profile?
    @State private var pinned: Set<String> = []

    enum Filter: String, CaseIterable, Identifiable {
        case all = "All", live = "Live", proxied = "Proxy set", direct = "Direct"
        var id: String { rawValue }
    }

    private var filtered: [Profile] {
        let list = store.profiles.filter { p in
            let matches = search.isEmpty || p.name.localizedCaseInsensitiveContains(search) || p.id.localizedCaseInsensitiveContains(search)
            let passes: Bool = switch filter {
            case .all: true
            case .live: store.isLive(p.id)
            case .proxied: p.proxyId != nil
            case .direct: p.proxyId == nil
            }
            return matches && passes
        }
        return list.sorted { lhs, rhs in
            let lp = pinned.contains(lhs.id), rp = pinned.contains(rhs.id)
            if lp != rp { return lp }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    SampleBanner()
                    filterChips
                }
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
                .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))

                if let error {
                    ErrorBanner(message: error) { withAnimation { self.error = nil } }
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                }

                Section {
                    if filtered.isEmpty {
                        EmptyStateView(
                            icon: store.profiles.isEmpty ? "macwindow.badge.plus" : "line.3.horizontal.decrease.circle",
                            title: store.profiles.isEmpty ? "No profiles yet" : "Nothing matches",
                            message: store.profiles.isEmpty ? "Create your first profile with the + button." : "Try another filter or search."
                        )
                        .listRowBackground(Color.clear)
                    }
                    ForEach(filtered) { p in
                        NavigationLink(value: ProfileRoute(id: p.id)) {
                            ProfileRow(profile: p)
                                .overlay(alignment: .topTrailing) {
                                    if pinned.contains(p.id) {
                                        Image(systemName: "pin.fill")
                                            .font(.system(size: 8, weight: .bold))
                                            .foregroundStyle(Palette.accent)
                                            .padding(4)
                                            .background(Circle().fill(Palette.elevated))
                                            .overlay(Circle().strokeBorder(Palette.stroke))
                                            .padding(6)
                                            .accessibilityLabel("Pinned")
                                    }
                                }
                        }
                        .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 12))
                        .listRowBackground(Palette.raised)
                        .listRowSeparatorTint(Palette.stroke)
                        .swipeActions(edge: .leading) {
                            if store.isLive(p.id), store.can(.stop) {
                                Button { act { try await store.stop(id: p.id) } } label: { Label("Stop", systemImage: "stop.fill") }
                                    .tint(Palette.failed)
                            } else if !store.isLive(p.id), store.can(.launch) {
                                Button { act { try await store.launch(id: p.id) } } label: { Label("Launch", systemImage: "play.fill") }
                                    .tint(Palette.live)
                            }
                            Button { phoneProfile = p } label: { Label("iPhone", systemImage: "iphone") }
                                .tint(Palette.accent)
                            Button { togglePin(p) } label: {
                                Label(pinned.contains(p.id) ? "Unpin" : "Pin to top", systemImage: pinned.contains(p.id) ? "pin.slash" : "pin")
                            }
                            .tint(Palette.starting)
                        }
                        .swipeActions(edge: .trailing) {
                            if store.can(.deleteProfile) {
                                Button(role: .destructive) { pendingDelete = p } label: { Label("Delete", systemImage: "trash") }
                            }
                        }
                        .contextMenu {
                            if store.isLive(p.id) {
                                Button { act { try await store.stop(id: p.id) } } label: { Label("Stop", systemImage: "stop.fill") }
                                    .disabled(!store.can(.stop))
                            } else {
                                Button { act { try await store.launch(id: p.id) } } label: { Label("Launch", systemImage: "play.fill") }
                                    .disabled(!store.can(.launch))
                            }
                            Button { phoneProfile = p } label: { Label("Open on this iPhone", systemImage: "iphone") }
                            Button { togglePin(p) } label: {
                                Label(pinned.contains(p.id) ? "Unpin" : "Pin to top", systemImage: pinned.contains(p.id) ? "pin.slash" : "pin")
                            }
                            Button { UIPasteboard.general.string = p.id } label: { Label("Copy ID", systemImage: "doc.on.doc") }
                            Button(role: .destructive) { pendingDelete = p } label: {
                                Label(store.can(.deleteProfile) ? "Delete" : "Delete (token can't)", systemImage: "trash")
                            }
                            .disabled(!store.can(.deleteProfile))
                        }
                    }
                } header: {
                    SectionLabel(text: "\(filtered.count) profile\(filtered.count == 1 ? "" : "s")", trailing: store.liveCount > 0 ? "\(store.liveCount) live" : nil)
                        .textCase(nil)
                } footer: {
                    if !filtered.isEmpty {
                        Text("Swipe right to launch or stop, left to delete.")
                            .font(Typo.caption)
                            .foregroundStyle(Palette.textTertiary)
                    }
                }
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(HollowBackdrop())
            .navigationTitle("Profiles")
            .searchable(text: $search, prompt: "Search profiles")
            .refreshable { await store.refresh() }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if store.liveCount > 0 {
                        Button(role: .destructive) { confirmStopAll = true } label: {
                            Label("Stop all", systemImage: "stop.circle")
                        }
                        .tint(Palette.failed)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showCreate = true } label: { Label("New profile", systemImage: "plus") }
                }
            }
            .navigationDestination(for: ProfileRoute.self) { ProfileDetailView(profileId: $0.id) }
            .navigationDestination(for: TaskRoute.self) { TaskDetailView(taskId: $0.id) }
            .sheet(isPresented: $showCreate) { CreateProfileSheet() }
            .fullScreenCover(item: $phoneProfile) { PhoneBrowserGate(profile: $0) }
            .confirmationDialog("Stop all \(store.liveCount) running browsers?", isPresented: $confirmStopAll, titleVisibility: .visible) {
                Button("Stop all", role: .destructive) { Task { await store.stopAll() } }
            }
            .confirmationDialog("Delete \(pendingDelete?.name ?? "profile")?", isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }), titleVisibility: .visible) {
                Button("Delete profile", role: .destructive) {
                    if let p = pendingDelete { act { try await store.deleteProfile(id: p.id) } }
                }
            } message: {
                Text("Its cookies and storage are removed from the server. This cannot be undone.")
            }
        }
    }

    private var filterChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Filter.allCases) { f in
                    let selected = filter == f
                    Button {
                        withAnimation(.snappy) { filter = f }
                    } label: {
                        Text(f.rawValue)
                            .font(Typo.small.weight(.medium))
                            .padding(.horizontal, 14)
                            .padding(.vertical, 7)
                            .foregroundStyle(selected ? Palette.ink(on: .dark) : Palette.textSecondary)
                            .background(Capsule().fill(selected ? Palette.accent : Palette.raised))
                            .overlay(Capsule().strokeBorder(selected ? .clear : Palette.stroke))
                    }
                    .buttonStyle(.plain)
                }
            }
            .sensoryFeedback(.selection, trigger: filter)
        }
    }

    private func act(_ op: @escaping () async throws -> Void) {
        Task {
            do {
                try await op()
                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            } catch {
                UINotificationFeedbackGenerator().notificationOccurred(.error)
                withAnimation { self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription }
            }
        }
    }

    private func togglePin(_ p: Profile) {
        withAnimation(.snappy) { pinned = PinnedProfiles.toggle(p.id, scope: store.phoneScope) }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
    }
}
