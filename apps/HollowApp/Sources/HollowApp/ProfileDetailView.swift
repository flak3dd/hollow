//
//  ProfileDetailView.swift
//  Hollow
//
//  The settings form, plus Launch and Stop.
//
//  The form edits a local draft and only writes on Save. Two reasons: the
//  server applies a spec as a whole replacement rather than a merge, so a
//  half-finished edit would otherwise be flushed field by field; and a text
//  field mid-sentence should not be able to rename a profile out from under
//  the sidebar.
//

import SwiftUI

enum ProfileDetailTab: String, Hashable, CaseIterable {
    case overview, agent, browser, network, cookies, fingerprint, advanced

    var title: String {
        switch self {
        case .overview: "Overview"
        case .agent: "Agent"
        case .browser: "Browser"
        case .network: "Network"
        case .cookies: "Cookies"
        case .fingerprint: "Fingerprint"
        case .advanced: "Advanced"
        }
    }
}

struct ProfileDetailView: View {
    @Bindable var model: AppModel
    let profileId: String

    @State private var draft: ProfileDraft?
    @State private var showingDeleteConfirm = false
    @State private var tab: ProfileDetailTab = .overview

    private var profile: Profile? { model.profiles.first { $0.id == profileId } }
    private var isRunning: Bool { model.running[profileId] != nil }
    private var isBusy: Bool { model.busy.contains(profileId) }
    private var isDirty: Bool {
        guard let draft, let profile else { return false }
        return draft != ProfileDraft(profile: profile)
    }

    var body: some View {
        Group {
            if let draft, let profile {
                content(draft: Binding(get: { draft }, set: { self.draft = $0 }), profile: profile)
            } else {
                missing
            }
        }
        .task(id: profileId) {
            reload()
            if model.pendingOpenProfileAgent == profileId {
                tab = .agent
                model.pendingOpenProfileAgent = nil
            } else {
                tab = .overview
            }
        }
        // A refresh that changed this profile must be reflected, but not while
        // the user is mid-edit — that would wipe what they were typing.
        .onChange(of: model.profiles) { _, _ in
            if !isDirty { reload() }
        }
        .onChange(of: isDirty) { _, dirty in
            model.noteProfileDraftDirty(profileId: profileId, dirty: dirty)
        }
        .onChange(of: profileId) { oldId, _ in
            model.noteProfileDraftDirty(profileId: oldId, dirty: false)
        }
        .onChange(of: model.pendingOpenProfileAgent) { _, pendingId in
            guard pendingId == profileId else { return }
            tab = .agent
            model.pendingOpenProfileAgent = nil
        }
    }

    private var missing: some View {
        EmptyState(
            icon: "person.slash",
            title: "Profile not found",
            message: "It may have been deleted. Pick another profile from the sidebar, or create a new one.",
            primaryTitle: model.serverState.isRunning ? "Create profile" : nil,
            primaryAction: model.serverState.isRunning ? { model.requestCreateProfile() } : nil
        )
    }

    private func reload() {
        if let profile {
            draft = ProfileDraft(profile: profile)
        }
    }

    // MARK: - Layout

    private func content(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        VStack(spacing: 0) {
            ProfileHeader(
                profile: profile,
                isRunning: isRunning,
                debugPort: model.running[profileId],
                isBusy: isBusy,
                isDirty: isDirty,
                serverUp: model.serverState.isRunning,
                onLaunch: { themed in Task { await model.launchSelected(themed: themed) } },
                onStop: { Task { await model.stopSelected() } },
                onSave: { Task { await model.save(profileId: profileId, spec: draft.wrappedValue.spec) } },
                onDuplicate: { Task { await model.duplicateProfile(id: profileId) } },
                onDelete: { showingDeleteConfirm = true }
            )

            SubnavTabBar(
                tabs: ProfileDetailTab.allCases.map { ($0, $0.title) },
                selection: $tab
            )

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    switch tab {
                    case .overview:
                        identityCard(draft: draft)
                        attachmentsCard(draft: draft)
                    case .agent:
                        ProfileAgentPane(model: model, profileId: profileId)
                    case .browser:
                        userAgentCard(draft: draft)
                        windowCard(draft: draft)
                        browserCard(draft: draft)
                        extensionsCard(draft: draft)
                    case .network:
                        networkCard(draft: draft)
                    case .cookies:
                        // Closures remain gated on CookiesBackend.ready so a
                        // temporary flip to false cannot fire network calls.
                        CookiesView(
                            profileId: profileId,
                            isRunning: isRunning,
                            isLoading: CookiesBackend.ready && model.loadingCookies.contains(profileId),
                            isImporting: CookiesBackend.ready && model.importingCookies.contains(profileId),
                            cookies: CookiesBackend.ready ? (model.cookies[profileId] ?? []) : [],
                            importResult: CookiesBackend.ready ? model.lastImportResult[profileId] : nil,
                            onLoad: {
                                guard CookiesBackend.ready else { return }
                                Task { await model.loadCookies(profileId: profileId) }
                            },
                            onImport: { data in
                                guard CookiesBackend.ready else { return }
                                Task { await model.importCookies(profileId: profileId, fileData: data) }
                            },
                            onDelete: { name, domain in
                                guard CookiesBackend.ready else { return }
                                Task { await model.deleteCookie(profileId: profileId, name: name, domain: domain) }
                            },
                            onClear: {
                                guard CookiesBackend.ready else { return }
                                Task { await model.clearCookies(profileId: profileId) }
                            },
                            onExport: { format in
                                guard CookiesBackend.ready else { return nil }
                                return await model.exportCookies(profileId: profileId, format: format)
                            }
                        )
                    case .fingerprint:
                        FingerprintView(
                            profileId: profileId,
                            isRunning: isRunning,
                            isChecking: model.checkingFingerprint.contains(profileId),
                            report: model.fingerprints[profileId],
                            onCheck: { Task { await model.inspectFingerprint(profileId: profileId) } }
                        )
                    case .advanced:
                        identifiersCard(profile: profile)
                        advancedCard(profile: profile)
                    }
                }
                .padding(18)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Intentionally no full-pane .contentShape: with a custom titlebar it
        // competed with header/subnav controls for mouseDown delivery.
        .confirmationDialog(
            "Delete \(profile.name)?",
            isPresented: $showingDeleteConfirm,
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                Task { await model.deleteProfile(id: profileId) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This removes the profile and its settings. A browser already running keeps going until stopped.")
        }
    }

    // MARK: - Cards

    private func identityCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Profile")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Name") {
                        MonoField(placeholder: "Profile name", text: draft.name)
                            .frame(maxWidth: 280)
                    }
                    FieldRow(label: "Colour") {
                        HStack(spacing: 9) {
                            ColorPicker(
                                "",
                                selection: Binding(
                                    get: { Color(hex: draft.wrappedValue.color) ?? .accentColor },
                                    set: { draft.wrappedValue.color = $0.hexString }
                                ),
                                supportsOpacity: false
                            )
                            .labelsHidden()
                            .frame(width: 60)
                            Text(draft.wrappedValue.color.uppercased())
                                .font(Typo.mono)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                }
            }
        }
    }

    private func attachmentsCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Attachments")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Identity") {
                        Picker("Identity", selection: draft.identityId) {
                            Text("None").tag(String?.none)
                            ForEach(model.identities) { identity in
                                Text("\(identity.timezone) · \(identity.language)").tag(String?.some(identity.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                    }
                    FieldRow(label: "Persona") {
                        Picker("Persona", selection: draft.personaId) {
                            Text("None").tag(String?.none)
                            ForEach(model.personas) { persona in
                                Text(PersonaDraft(persona: persona).summary).tag(String?.some(persona.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                    }

                    if let identityId = draft.wrappedValue.identityId,
                       let identity = model.identities.first(where: { $0.id == identityId }) {
                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: "info.circle")
                                .font(.system(size: 10))
                            Text("Inherited geo: \(identity.timezone), \(identity.language), \(String(format: "%.4f", identity.latitude)), \(String(format: "%.4f", identity.longitude)). Overrides free-form timezone / languages at launch.")
                                .font(Typo.small)
                        }
                        .foregroundStyle(Palette.textDim)
                    } else {
                        Text("Create identities and personas under Library, then attach them here.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private func advancedCard(profile: Profile) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Advanced")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Export a portable archive of this profile’s data directory. Archives are unsigned.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                    Button {
                        Task { _ = await model.exportArchive(profileId: profile.id) }
                    } label: {
                        Label("Export archive", systemImage: "square.and.arrow.up")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(!model.serverState.isRunning || model.busy.contains(profile.id) || isRunning)
                    if isRunning {
                        Text("Stop the browser before exporting.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private func userAgentCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                SectionLabel(text: "User Agent")
                Spacer()
                if let ua = draft.wrappedValue.settings.userAgent, !ua.isEmpty {
                    PillBadge(text: "OVERRIDDEN (\(ua.count) CHARS)", tint: Palette.accent)
                } else {
                    PillBadge(text: "ENGINE DEFAULT", tint: Palette.textDim)
                }
            }
            Card {
                UserAgentStudio(userAgent: draft.settings.userAgent)
            }
        }
    }

    private func windowCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Window")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    HStack(spacing: 18) {
                        FieldRow(label: "Max width") {
                            IntField(value: draft.geometry.maxWidth).frame(width: 96)
                        }
                        FieldRow(label: "Max height") {
                            IntField(value: draft.geometry.maxHeight).frame(width: 96)
                        }
                    }
                    HStack(spacing: 18) {
                        FieldRow(label: "Min width") {
                            IntField(value: draft.geometry.minWidth).frame(width: 96)
                        }
                        FieldRow(label: "Min height") {
                            IntField(value: draft.geometry.minHeight).frame(width: 96)
                        }
                    }
                    Text("Leave blank and the browser picks its own size.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func browserCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Browser")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    Toggle("Run headless", isOn: draft.settings.headless)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                    Toggle("Hide automation signals", isOn: draft.settings.hideAutomation)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                    Toggle("Match language & timezone to proxy country", isOn: draft.settings.autoAdjustFromProxyGeo)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .help("Uses the attached proxy's expected country. Off by default. An attached Identity still wins at launch.")
                    Text(proxyGeoHelp(draft.wrappedValue))
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)

                    Rectangle().fill(Palette.stroke).frame(height: 1)
                    FieldRow(label: "Languages") {
                        MonoField(placeholder: "en-GB,en", text: optionalBinding(draft, \.acceptLanguages))
                            .frame(maxWidth: 300)
                    }
                    FieldRow(label: "Time zone") {
                        MonoField(placeholder: "Europe/London", text: optionalBinding(draft, \.timezone))
                            .frame(maxWidth: 300)
                    }
                    FieldRow(label: "Homepage") {
                        MonoField(placeholder: "https://amiunique.org/", text: optionalBinding(draft, \.homepage))
                            .frame(maxWidth: 300)
                    }
                    FieldRow(label: "Extra arguments") {
                        TextField(
                            "One per line",
                            text: Binding(
                                get: { draft.wrappedValue.settings.extraArgs.joined(separator: "\n") },
                                set: {
                                    draft.wrappedValue.settings.extraArgs = $0
                                        .split(separator: "\n", omittingEmptySubsequences: true)
                                        .map { $0.trimmingCharacters(in: .whitespaces) }
                                        .filter { !$0.isEmpty }
                                }
                            ),
                            axis: .vertical
                        )
                        .textFieldStyle(.plain)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2...5)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                        )
                        .frame(maxWidth: 300)
                    }

                    Text("Language and time zone are applied over CDP as the browser launches. Identity geo overrides these when attached. Homepage sets Chrome --homepage, Preferences startup URLs, and the first window.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func extensionsCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Extensions")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Extension paths") {
                        VStack(alignment: .leading, spacing: 6) {
                            TextField(
                                "One directory path per line",
                                text: Binding(
                                    get: { draft.wrappedValue.settings.extensions.joined(separator: "\n") },
                                    set: {
                                        draft.wrappedValue.settings.extensions = $0
                                            .split(separator: "\n", omittingEmptySubsequences: true)
                                            .map { $0.trimmingCharacters(in: .whitespaces) }
                                            .filter { !$0.isEmpty }
                                    }
                                ),
                                axis: .vertical
                            )
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...6)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                            .frame(maxWidth: 360)

                            Button {
                                let panel = NSOpenPanel()
                                panel.canChooseFiles = false
                                panel.canChooseDirectories = true
                                panel.allowsMultipleSelection = true
                                panel.message = "Choose unpacked extension directories"
                                panel.prompt = "Add"
                                if panel.runModal() == .OK {
                                    var current = draft.wrappedValue.settings.extensions
                                    for url in panel.urls {
                                        let path = url.path(percentEncoded: false)
                                        if !current.contains(path) {
                                            current.append(path)
                                        }
                                    }
                                    draft.wrappedValue.settings.extensions = current
                                }
                            } label: {
                                Label("Browse…", systemImage: "folder")
                            }
                            .buttonStyle(SlabButtonStyle())
                        }
                    }

                    Text("Each path is a directory containing a Chrome extension manifest.json. Chrome loads these as code — only add extensions you trust.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func networkCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Network")
            Card {
                FieldRow(label: "Proxy") {
                    Picker("Proxy", selection: draft.proxyId) {
                        Text("None — connect directly").tag(String?.none)
                        ForEach(model.proxies) { proxy in
                            Text("\(proxy.name) · \(proxy.kind.label)").tag(String?.some(proxy.id))
                        }
                    }
                    .labelsHidden()
                    .tint(Palette.accent)
                    .frame(maxWidth: 300)
                }
                Text("A profile's proxy is resolved at launch time and cannot be overridden per call. Set Expected country on the proxy for geo checks and for Match language & timezone.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .padding(.top, 2)
            }
        }
    }

    /// The identifiers a user needs when reporting something, kept monospaced
    /// so they can be copied without a transcription slip.
    private func identifiersCard(profile: Profile) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Identifiers")
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    idRow("ID", profile.id)
                    if let identityId = profile.identityId {
                        idRow("IDENTITY", identityId)
                    }
                    if let personaId = profile.personaId {
                        idRow("PERSONA", personaId)
                    }
                    if let ip = profile.observedEgressIp {
                        idRow("EGRESS", ip)
                    }
                    idRow("CREATED", profile.createdAt)
                }
            }
        }
    }

    private func idRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 64, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    /// Explains what Match language & timezone will do for the current draft.
    ///
    /// Documents the "geo unknown" cases in the UI: no proxy, no expected
    /// country on the proxy, or (after save) values left unchanged.
    private func proxyGeoHelp(_ draft: ProfileDraft) -> String {
        guard draft.settings.autoAdjustFromProxyGeo else {
            return "When on, Save and Launch set language and timezone from the proxy's expected country. Off by default."
        }
        if draft.identityId != nil {
            return "Identity is attached — its timezone and languages win at launch. Proxy-geo values still fill the free-form fields on Save for when you detach the identity."
        }
        guard let proxyId = draft.proxyId,
              let proxy = model.proxies.first(where: { $0.id == proxyId }) else {
            return "No proxy attached. Attach one with an Expected country, or turn this off and set language/timezone yourself."
        }
        if let country = proxy.expectedCountry?.trimmingCharacters(in: .whitespacesAndNewlines),
           !country.isEmpty {
            return "On Save/Launch, language and timezone follow proxy country \(country.uppercased()). Unlisted countries leave your free-form values unchanged."
        }
        return "Proxy “\(proxy.name)” has no Expected country — geo unknown. Free-form language/timezone stay as set; add a country on the proxy to auto-fill."
    }

    /// Wraps an optional string field so the view deals in `String` and the
    /// nil-ness stays in the model.
    private func optionalBinding(
        _ draft: Binding<ProfileDraft>,
        _ keyPath: WritableKeyPath<BrowserSettings, String?>
    ) -> Binding<String> {
        Binding(
            get: { draft.wrappedValue.settings[keyPath: keyPath] ?? "" },
            set: { draft.wrappedValue.settings[keyPath: keyPath] = $0.isEmpty ? nil : $0 }
        )
    }
}

// MARK: - Header

private struct ProfileHeader: View {
    let profile: Profile
    let isRunning: Bool
    let debugPort: Int?
    let isBusy: Bool
    let isDirty: Bool
    let serverUp: Bool
    let onLaunch: (Bool) -> Void
    let onStop: () -> Void
    let onSave: () -> Void
    let onDuplicate: () -> Void
    let onDelete: () -> Void

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false

    var body: some View {
        HStack(spacing: 12) {
            profileLamp(profile.color, running: isRunning, size: 11)

            VStack(alignment: .leading, spacing: 2) {
                Text(profile.name)
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                HStack(spacing: 6) {
                    if isRunning, let debugPort {
                        Text("RUNNING")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.live)
                        Text("cdp://127.0.0.1:\(debugPort)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    } else {
                        Text("STOPPED")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }

            Spacer(minLength: 12)

            if isRunning {
                Button(action: onStop) {
                    Label("Stop", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .disabled(isBusy)
            } else {
                // Menu must not use SlabButtonStyle — custom ButtonStyle swallows
                // the menu trigger. Style the label only.
                Menu {
                    Button {
                        onLaunch(defaultLaunchThemed)
                    } label: {
                        Label(
                            defaultLaunchThemed ? "Launch themed" : "Launch",
                            systemImage: defaultLaunchThemed ? "paintpalette.fill" : "play.fill"
                        )
                    }
                    Button {
                        onLaunch(!defaultLaunchThemed)
                    } label: {
                        Label(
                            defaultLaunchThemed ? "Launch plain" : "Launch themed",
                            systemImage: defaultLaunchThemed ? "play.fill" : "paintpalette.fill"
                        )
                    }
                } label: {
                    Label(
                        defaultLaunchThemed ? "Launch themed" : "Launch",
                        systemImage: defaultLaunchThemed ? "paintpalette.fill" : "play.fill"
                    )
                    .slabMenuLabel(tint: Palette.live, filled: true)
                }
                .menuStyle(.borderlessButton)
                .disabled(isBusy || !serverUp)
                .help("Default launch follows Preferences → Launch themed by default")
                .accessibilityLabel(defaultLaunchThemed ? "Launch themed" : "Launch")
            }

            Button(action: onSave) {
                Text(isDirty ? "Save •" : "Save")
            }
            .buttonStyle(SlabButtonStyle(tint: isDirty ? Palette.accent : Palette.textDim, filled: isDirty))
            .keyboardShortcut("s")
            .disabled(!isDirty || !serverUp)

            Button(action: onDuplicate) {
                Image(systemName: "plus.square.on.square")
            }
            .buttonStyle(SlabButtonStyle())
            .help("Duplicate profile")
            .disabled(isBusy || !serverUp)
            .accessibilityLabel("Duplicate profile")

            Button(action: onDelete) {
                Image(systemName: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
            .disabled(isBusy)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.stroke).frame(height: 1) }
        .zIndex(1)
    }
}

// MARK: - Optional integer field

/// An integer field where empty means "unset".
///
/// The value is held as text while focused so a half-typed number is not
/// pushed through `Int(_:)` and turned into nil behind the user's back; the
/// parse happens on blur.
private struct IntField: View {
    @Binding var value: Int?
    @State private var text: String = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField("—", text: $text)
            .textFieldStyle(.plain)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .multilineTextAlignment(.trailing)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
            .focused($focused)
            .onAppear(perform: syncFromValue)
            .onChange(of: value) { syncFromValue() }
            .onChange(of: text) { _, _ in
                // Commit valid numbers while typing so ⌘S / Save with focus
                // still in the field persists the new geometry, not the prior value.
                guard focused else { return }
                commitLive()
            }
            .onChange(of: focused) { _, isFocused in
                if !isFocused { commit() } else { text = value.map(String.init) ?? "" }
            }
    }

    private func syncFromValue() {
        guard !focused else { return }
        text = value.map(String.init) ?? ""
    }

    private func commitLive() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed) {
            value = parsed
        }
        // Partial / non-numeric text keeps the last good value until blur.
    }

    private func commit() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed) {
            value = parsed
        } else {
            // Not a number: restore the last good value rather than silently
            // clearing the field.
            syncFromValue()
        }
    }
}

// MARK: - User Agent Switcher

struct UserAgentPreset: Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let platform: String
    let icon: String
    let userAgent: String

    static let all: [UserAgentPreset] = [
        UserAgentPreset(
            id: "macos-chrome",
            name: "Chrome 133 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
        ),
        UserAgentPreset(
            id: "macos-safari",
            name: "Safari 18.3 (macOS)",
            platform: "macOS",
            icon: "safari",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15"
        ),
        UserAgentPreset(
            id: "win-chrome",
            name: "Chrome 133 (Windows 11)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
        ),
        UserAgentPreset(
            id: "win-edge",
            name: "Edge 133 (Windows 11)",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36 Edg/133.0.0.0"
        ),
        UserAgentPreset(
            id: "linux-chrome",
            name: "Chrome 133 (Linux)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
        ),
        UserAgentPreset(
            id: "ios-safari",
            name: "Safari 18.3 (iPhone 16 Pro)",
            platform: "iOS",
            icon: "iphone",
            userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1"
        ),
        UserAgentPreset(
            id: "android-chrome",
            name: "Chrome 133 (Pixel 9)",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Mobile Safari/537.36"
        ),
    ]
}

struct UserAgentStudio: View {
    @Binding var userAgent: String?
    @State private var copied: Bool = false

    private var isOverridden: Binding<Bool> {
        Binding(
            get: { userAgent != nil && !(userAgent?.isEmpty ?? true) },
            set: { enabled in
                withAnimation(Harmonica.spring()) {
                    if enabled {
                        if userAgent == nil || (userAgent?.isEmpty ?? true) {
                            userAgent = UserAgentPreset.all.first?.userAgent
                        }
                    } else {
                        userAgent = nil
                    }
                }
            }
        )
    }

    private var matchingPreset: UserAgentPreset? {
        guard let ua = userAgent, !ua.isEmpty else { return nil }
        return UserAgentPreset.all.first { $0.userAgent == ua }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Mode Header Row
            HStack {
                Toggle("Override user agent string", isOn: isOverridden)
                    .toggleStyle(.switch)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)

                Spacer()

                if isOverridden.wrappedValue {
                    Button {
                        withAnimation(Harmonica.spring()) {
                            userAgent = nil
                        }
                    } label: {
                        Label("Reset to Default", systemImage: "arrow.counterclockwise")
                            .font(Typo.monoSmall)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                }
            }

            // Presets Bar (always visible for quick one-click switching)
            VStack(alignment: .leading, spacing: 7) {
                Text("PRESETS")
                    .font(Typo.heading)
                    .foregroundStyle(Palette.textFaint)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        let isDefault = userAgent == nil || (userAgent?.isEmpty ?? true)
                        Button {
                            withAnimation(Harmonica.spring()) {
                                userAgent = nil
                            }
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "sparkles")
                                    .font(.system(size: 11))
                                Text("Default Engine")
                                    .font(Typo.small)
                                if isDefault {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 9, weight: .bold))
                                }
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                        }
                        .buttonStyle(SlabButtonStyle(
                            tint: isDefault ? Palette.accent : Palette.textDim
                        ))

                        ForEach(UserAgentPreset.all) { preset in
                            let isSelected = userAgent == preset.userAgent
                            Button {
                                withAnimation(Harmonica.spring()) {
                                    userAgent = preset.userAgent
                                }
                            } label: {
                                HStack(spacing: 6) {
                                    Image(systemName: preset.icon)
                                        .font(.system(size: 11))
                                    Text("\(preset.platform) · \(preset.name)")
                                        .font(Typo.small)
                                    if isSelected {
                                        Image(systemName: "checkmark")
                                            .font(.system(size: 9, weight: .bold))
                                    }
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                            }
                            .buttonStyle(SlabButtonStyle(
                                tint: isSelected ? Palette.accent : Palette.textDim
                            ))
                        }
                    }
                    .padding(.vertical, 2)
                }
            }

            // String Inspector / Text Editor
            if isOverridden.wrappedValue {
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        if let preset = matchingPreset {
                            Text(preset.platform.uppercased() + " · " + preset.name.uppercased())
                                .font(Typo.monoSmall)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Palette.accent.opacity(0.18))
                                .foregroundStyle(Palette.accent)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        } else {
                            Text("CUSTOM UA")
                                .font(Typo.monoSmall)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Palette.textDim.opacity(0.18))
                                .foregroundStyle(Palette.textDim)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }

                        if let count = userAgent?.count {
                            Text("\(count) characters")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                        }

                        Spacer()

                        Button {
                            if let text = userAgent {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(text, forType: .string)
                                copied = true
                                Task {
                                    try? await Task.sleep(for: .seconds(2))
                                    copied = false
                                }
                            }
                        } label: {
                            Label(copied ? "Copied" : "Copy UA", systemImage: copied ? "checkmark" : "doc.on.doc")
                                .font(Typo.monoSmall)
                        }
                        .buttonStyle(SlabButtonStyle(tint: copied ? Palette.live : Palette.textDim))
                    }

                    TextField(
                        "User agent string",
                        text: Binding(
                            get: { userAgent ?? "" },
                            set: { userAgent = $0.isEmpty ? nil : $0 }
                        ),
                        axis: .vertical
                    )
                    .textFieldStyle(.plain)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2...5)
                    .padding(8)
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
                }
                .padding(10)
                .background(Palette.inset.opacity(0.6))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            } else {
                HStack(spacing: 8) {
                    Image(systemName: "info.circle")
                        .foregroundStyle(Palette.textDim)
                    Text("Chrome default user agent is active. Client hints and architecture signals are matched automatically.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                .padding(.vertical, 2)
            }

            Text("Overrides navigator.userAgent and CDP Network/Emulation domains with matching Sec-CH-UA client hints.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
        }
    }
}
