import SwiftUI

struct ProfileDetailView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profileId: String

    enum Pane: String, CaseIterable, Identifiable {
        case browser = "Browser", checks = "Checks", agent = "Agent"
        var id: String { rawValue }
    }

    @State private var pane: Pane = .browser
    @State private var draft: Profile?
    @State private var error: String?
    @State private var errorIsConflict = false
    @State private var saving = false
    @State private var confirmDiscard = false
    @State private var confirmDelete = false
    @State private var showViewport = false
    @State private var exportResult: ArchiveExport?
    @State private var phoneProfile: Profile?

    private var profile: Profile? { store.profile(profileId) }
    private var dirty: Bool {
        guard let draft, let profile else { return false }
        return draft != profile
    }

    var body: some View {
        Group {
            if let profile {
                content(profile)
            } else {
                EmptyStateView(icon: "questionmark.square.dashed", title: "Profile not found", message: "It may have been deleted on the server.")
            }
        }
        .background(HollowBackdrop())
        .navigationTitle(profile?.name ?? "Profile")
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(dirty)
        .toolbar {
            if dirty {
                ToolbarItem(placement: .topBarLeading) {
                    Button { confirmDiscard = true } label: { Label("Back", systemImage: "chevron.left") }
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { phoneProfile = profile } label: { Label("Open on this iPhone", systemImage: "iphone") }
                    Button { export() } label: { Label("Export archive", systemImage: "archivebox") }
                    Button { UIPasteboard.general.string = profileId } label: { Label("Copy ID", systemImage: "doc.on.doc") }
                    Divider()
                    Button(role: .destructive) { confirmDelete = true } label: {
                        if let reason = store.refusalReason(.deleteProfile) {
                            Label("Delete profile", systemImage: "trash")
                            Text(reason)
                        } else {
                            Label("Delete profile", systemImage: "trash")
                        }
                    }
                    .disabled(!store.can(.deleteProfile))
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                }
            }
        }
        .fullScreenCover(item: $phoneProfile) { PhoneBrowserGate(profile: $0) }
        .onAppear { if draft == nil { draft = profile } }
        .onChange(of: profile) { old, new in
            // Pick up server changes only when the user has not edited.
            if draft == old { draft = new }
        }
        .confirmationDialog("Discard unsaved changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {
            Button("Discard changes", role: .destructive) { draft = profile; dismiss() }
            Button("Keep editing", role: .cancel) {}
        }
        .confirmationDialog("Delete \(profile?.name ?? "profile")?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete profile", role: .destructive) {
                Task {
                    do {
                        try await store.deleteProfile(id: profileId)
                        dismiss()
                    } catch let err as HollowAPIError where err.isUnauthorized {
                        show(HollowAPIError.transport("Profile deletion is restricted to Hollow Desktop for safety when paired via companion token."))
                    } catch {
                        show(error)
                    }
                }
            }
        } message: {
            Text("Its cookies and storage are removed from the server. This cannot be undone.")
        }
        .alert("Archive exported", isPresented: Binding(get: { exportResult != nil }, set: { if !$0 { exportResult = nil } })) {
            Button("Copy path") { UIPasteboard.general.string = exportResult?.path }
            Button("OK", role: .cancel) {}
        } message: {
            if let r = exportResult {
                Text("\(ByteCountFormatter.string(fromByteCount: Int64(r.bytes), countStyle: .file)) saved on the server at\n\(r.path)")
            }
        }
    }

    @ViewBuilder
    private func content(_ profile: Profile) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SampleBanner()
                hero(profile)
                if let error {
                    ErrorBanner(message: error, conflict: errorIsConflict) { withAnimation { self.error = nil } }
                        .transition(.opacity.combined(with: .move(edge: .top)))
                }
                Picker("Section", selection: $pane.animation(.snappy)) {
                    ForEach(Pane.allCases) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)

                switch pane {
                case .browser:
                    if draft != nil {
                        BrowserSettingsPane(draft: Binding(get: { draft ?? profile }, set: { draft = $0 }))
                    }
                case .checks:
                    ChecksPane(profileId: profileId) { updatedProfile in
                        draft = updatedProfile
                    }
                case .agent:
                    ProfileAgentPane(profileId: profileId)
                }

                VStack(alignment: .leading, spacing: 8) {
                    Button(role: .destructive) {
                        confirmDelete = true
                    } label: {
                        Label("Delete Profile", systemImage: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, fullWidth: true))
                    .disabled(!store.can(.deleteProfile) || store.isBusy(profileId))
                    .opacity(store.can(.deleteProfile) ? 1 : 0.45)

                    ScopeLockNote(kind: .deleteProfile)
                }
                .padding(.top, 6)
            }
            .padding(.horizontal, 18)
            .padding(.bottom, dirty ? 96 : 28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            if dirty { saveBar.transition(.move(edge: .bottom).combined(with: .opacity)) }
        }
        .animation(.snappy, value: dirty)
    }

    private func hero(_ profile: Profile) -> some View {
        let live = store.isLive(profile.id)
        let busy = store.isBusy(profile.id)
        let launched = store.lastLaunch[profile.id]
        return VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .center, spacing: 14) {
                ProfileLamp(name: draft?.name ?? profile.name, color: draft?.color ?? profile.color, live: live, size: 56)
                VStack(alignment: .leading, spacing: 5) {
                    Text(profile.name)
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                    Text(profile.id)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textTertiary)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 10) {
                StatusDot(color: busy ? Palette.starting : (live ? Palette.live : Palette.textTertiary), pulsing: live || busy)
                    .id("\(live)-\(busy)")
                VStack(alignment: .leading, spacing: 2) {
                    Text(busy ? (live ? "Stopping…" : "Starting browser…") : (live ? "Running" : "Stopped"))
                        .font(Typo.body.weight(.semibold))
                        .foregroundStyle(Palette.text)
                    Group {
                        if live, let port = store.running[profile.id] {
                            Text("CDP :\(port)" + (launched.map { " · \($0.engine)" } ?? "") + ((launched?.egressIp ?? profile.observedEgressIp).map { " · egress \($0)" } ?? ""))
                        } else if profile.proxyRequired && profile.proxyId == nil {
                            Text("Proxy required. Attach one to launch.")
                        } else {
                            Text(store.proxy(profile.proxyId).map { "Via \($0.name)" } ?? "Direct connection")
                        }
                    }
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textTertiary)
                    .lineLimit(2)
                }
                Spacer()
                if live {
                    Button {
                        showViewport = true
                    } label: {
                        Label("Mac Screen", systemImage: "macwindow")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
                launchButton(live: live, busy: busy)
            }
            .padding(12)
            .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(Palette.stroke))
            .sheet(isPresented: $showViewport) {
                ViewportPreviewSheet(profileId: profile.id, profileName: profile.name)
            }
            ScopeLockNote(kind: live ? .stop : .launch)

            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                phoneProfile = profile
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "iphone")
                    Text("Open on this iPhone")
                    Spacer(minLength: 0)
                    Text("own cookies · \(store.proxy(profile.proxyId) == nil ? "direct" : "via proxy")")
                        .font(Typo.monoSmall)
                        .opacity(0.7)
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, fullWidth: true))
        }
        .card()
        .overlay(alignment: .topTrailing) {
            if live {
                PillBadge(text: "LIVE", tint: Palette.live, filled: true).padding(14)
            } else if profile.proxyId != nil {
                PillBadge(text: "Proxy set", tint: Palette.accent).padding(14)
            }
        }
    }

    private func launchButton(live: Bool, busy: Bool) -> some View {
        Button {
            Task {
                do {
                    if live { try await store.stop(id: profileId) } else { try await store.launch(id: profileId) }
                    UINotificationFeedbackGenerator().notificationOccurred(.success)
                } catch { show(error) }
            }
        } label: {
            HStack(spacing: 6) {
                if busy { ProgressView().controlSize(.small) } else { Image(systemName: live ? "stop.fill" : "play.fill") }
                Text(live ? "Stop" : "Launch")
            }
        }
        .buttonStyle(SlabButtonStyle(tint: live ? Palette.failed : Palette.live, filled: !live, compact: true))
        .disabled(busy || !store.can(live ? .stop : .launch))
        .opacity(store.can(live ? .stop : .launch) ? 1 : 0.45)
        .accessibilityHint(store.refusalReason(live ? .stop : .launch) ?? "")
    }

    private var saveBar: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Unsaved changes").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                Text(!store.can(.updateProfile) ? "This machine's token can't edit profiles"
                     : (store.isLive(profileId) ? "Applies on next launch" : "Saved to the server"))
                    .font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
            Spacer()
            Button("Revert") { withAnimation { draft = profile } }
                .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
            Button {
                save()
            } label: {
                if saving { ProgressView().controlSize(.small) } else { Text("Save") }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            .disabled(saving || !store.can(.updateProfile) || (draft?.name.trimmingCharacters(in: .whitespaces).isEmpty ?? true))
            .accessibilityHint(store.refusalReason(.updateProfile) ?? "")
        }
        .padding(14)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Palette.strokeStrong))
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
    }

    private func save() {
        guard let draft else { return }
        saving = true
        Task {
            do {
                try await store.updateProfile(id: profileId, spec: ProfileSpec(profile: draft))
                self.draft = store.profile(profileId)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            } catch { show(error) }
            saving = false
        }
    }

    private func export() {
        Task {
            do { exportResult = try await store.exportArchive(profileId: profileId) } catch { show(error) }
        }
    }

    private func show(_ error: Error) {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
        withAnimation {
            errorIsConflict = (error as? HollowAPIError)?.isConflict ?? false
            self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
        }
    }
}

// MARK: - Browser pane

struct BrowserSettingsPane: View {
    @Environment(WorkspaceStore.self) private var store
    @Binding var draft: Profile

    static let swatches = ["#7496FF", "#33DD9D", "#FDC437", "#FC6F6F", "#B48CFF", "#4FD1E8", "#FF8FC8", "#C3CFE1"]

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            group("Profile") {
                TextRow(label: "Name", text: $draft.name, placeholder: "Profile name", mono: false)
                rowDivider
                VStack(alignment: .leading, spacing: 10) {
                    Text("Lamp color").font(Typo.small).foregroundStyle(Palette.textSecondary)
                    ColorSwatchPicker(selection: $draft.color, swatches: Self.swatches)
                }
                .padding(.horizontal, 14).padding(.vertical, 12)
            }

            group("Network") {
                MenuRow(label: "Proxy", value: store.proxy(draft.proxyId)?.name ?? "None (direct)") {
                    Button("None (direct)") { draft.proxyId = nil }
                    ForEach(store.proxies) { p in
                        Button { draft.proxyId = p.id } label: { Label(p.name, systemImage: draft.proxyId == p.id ? "checkmark" : "network") }
                    }
                }
                rowDivider
                ToggleRow(label: "Require proxy", detail: "Block direct launches when no proxy is attached.", isOn: $draft.proxyRequired)
                rowDivider
                MenuRow(label: "Identity", value: store.identity(draft.identityId).map { "\($0.cityLabel) · \($0.language)" } ?? "None") {
                    Button("None") { draft.identityId = nil }
                    ForEach(store.identities) { i in
                        Button { draft.identityId = i.id } label: { Label("\(i.cityLabel) · \(i.language)", systemImage: draft.identityId == i.id ? "checkmark" : "globe") }
                    }
                }
                rowDivider
                ToggleRow(label: "Match proxy location", detail: "Fill timezone and language from the proxy's country.", isOn: $draft.settings.autoAdjustFromProxyGeo)
            }

            group("Browser") {
                ToggleRow(label: "Headless", detail: "Run without a visible window.", isOn: $draft.settings.headless)
                rowDivider
                TextRow(label: "Homepage", text: optional(\.settings.homepage), placeholder: "Chrome new tab")
                rowDivider
                TextRow(label: "Timezone", text: optional(\.settings.timezone), placeholder: "From identity")
                rowDivider
                TextRow(label: "Languages", text: optional(\.settings.acceptLanguages), placeholder: "en-US,en;q=0.9")
                rowDivider
                TextRow(label: "User agent", text: optional(\.settings.userAgent), placeholder: "Engine default")
                rowDivider
                StepperRow(label: "Default AI step limit", value: $draft.settings.defaultMaxSteps, options: [12, 24, 40, 75, 120, 200])
            }

            group("Fingerprint") {
                ToggleRow(label: "Hide automation", detail: "Remove webdriver flags and automation banners.", isOn: $draft.settings.hideAutomation)
                rowDivider
                ToggleRow(label: "Canvas noise", isOn: $draft.settings.canvasNoise)
                rowDivider
                ToggleRow(label: "Audio noise", isOn: $draft.settings.audioNoise)
                rowDivider
                ToggleRow(label: "Client rects noise", isOn: $draft.settings.clientRectsNoise)
                rowDivider
                ToggleRow(label: "Spoof media devices", isOn: $draft.settings.mediaDevicesSpoof)
                rowDivider
                StepperRow(label: "CPU cores", value: $draft.settings.hardwareConcurrency, options: [2, 4, 6, 8, 12, 16])
                rowDivider
                StepperRow(label: "Device memory (GB)", value: $draft.settings.deviceMemory, options: [1, 2, 4, 8])
                rowDivider
                TextRow(label: "WebGL vendor", text: optional(\.settings.webglVendor), placeholder: "Engine default")
                rowDivider
                TextRow(label: "WebGL renderer", text: optional(\.settings.webglRenderer), placeholder: "Engine default")
            }

            VStack(alignment: .leading, spacing: 6) {
                FactRow(label: "Created", value: WorkspaceStore.relative(draft.createdAt))
                FactRow(label: "Updated", value: WorkspaceStore.relative(draft.updatedAt))
                if let ip = draft.observedEgressIp { FactRow(label: "Last egress IP", value: ip) }
            }
            .padding(.horizontal, 4)
        }
    }

    private var rowDivider: some View { Divider().overlay(Palette.stroke).padding(.leading, 14) }

    private func group<C: View>(_ title: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: title)
            VStack(spacing: 0) { content() }.card(padding: 0)
        }
    }

    private func optional(_ keyPath: WritableKeyPath<Profile, String?>) -> Binding<String> {
        Binding(
            get: { draft[keyPath: keyPath] ?? "" },
            set: { draft[keyPath: keyPath] = $0.isEmpty ? nil : $0 }
        )
    }
}

// MARK: - Rows

struct ToggleRow: View {
    let label: String
    var detail: String? = nil
    @Binding var isOn: Bool
    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label).font(Typo.body).foregroundStyle(Palette.text)
                if let detail { Text(detail).font(Typo.caption).foregroundStyle(Palette.textTertiary) }
            }
        }
        .tint(Palette.accent)
        .padding(.horizontal, 14).padding(.vertical, 11)
        .sensoryFeedback(.selection, trigger: isOn)
    }
}

struct TextRow: View {
    let label: String
    @Binding var text: String
    var placeholder: String = ""
    var mono = true
    var keyboard: UIKeyboardType = .default
    var body: some View {
        HStack(spacing: 12) {
            Text(label).font(Typo.body).foregroundStyle(Palette.text)
            Spacer(minLength: 8)
            TextField(placeholder, text: $text)
                .font(mono ? Typo.mono : Typo.body)
                .multilineTextAlignment(.trailing)
                .foregroundStyle(Palette.textSecondary)
                .keyboardType(keyboard)
                .textInputAutocapitalization(mono ? .never : .words)
                .autocorrectionDisabled(mono)
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
    }
}

struct MenuRow<Items: View>: View {
    let label: String
    let value: String
    @ViewBuilder var items: () -> Items
    var body: some View {
        Menu {
            items()
        } label: {
            HStack {
                Text(label).font(Typo.body).foregroundStyle(Palette.text)
                Spacer(minLength: 8)
                Text(value).font(Typo.small).foregroundStyle(Palette.textSecondary).lineLimit(1)
                Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.textTertiary)
            }
            .padding(.horizontal, 14).padding(.vertical, 12)
            .contentShape(Rectangle())
        }
    }
}

struct StepperRow: View {
    let label: String
    @Binding var value: Int?
    let options: [Int]
    var body: some View {
        HStack {
            Text(label).font(Typo.body).foregroundStyle(Palette.text)
            Spacer()
            Menu {
                Button("Engine default") { value = nil }
                ForEach(options, id: \.self) { o in Button("\(o)") { value = o } }
            } label: {
                HStack(spacing: 4) {
                    Text(value.map(String.init) ?? "Default").font(Typo.mono)
                    Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.semibold))
                }
                .foregroundStyle(Palette.textSecondary)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
    }
}

struct ColorSwatchPicker: View {
    @Binding var selection: String
    let swatches: [String]
    var body: some View {
        HStack(spacing: 10) {
            ForEach(swatches, id: \.self) { hex in
                let selected = selection.uppercased() == hex.uppercased()
                Button {
                    withAnimation(.snappy) { selection = hex }
                } label: {
                    Circle()
                        .fill(Color(hexString: hex))
                        .frame(width: 28, height: 28)
                        .overlay(Circle().strokeBorder(Palette.text.opacity(selected ? 0.9 : 0), lineWidth: 2).padding(-4))
                        .scaleEffect(selected ? 1.05 : 1)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Color \(hex)")
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(.vertical, 4)
        .sensoryFeedback(.selection, trigger: selection)
    }
}
