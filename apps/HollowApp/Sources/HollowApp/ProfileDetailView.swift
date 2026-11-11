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
    case overview, agent, browser, cookies, fingerprint

    var title: String {
        switch self {
        case .overview: "Overview"
        case .agent: "Agent"
        case .browser: "Browser"
        case .cookies: "Cookies"
        case .fingerprint: "Fingerprint"
        }
    }

    var icon: String {
        switch self {
        case .overview: "square.grid.2x2"
        case .agent: "brain.head.profile"
        case .browser: "slider.horizontal.3"
        case .cookies: "birthday.cake"
        case .fingerprint: "checkmark.shield"
        }
    }
}

struct ProfileDetailView: View {
    @Bindable var model: AppModel
    let profileId: String

    @State private var draft: ProfileDraft?
    @State private var showingDeleteConfirm = false
    @State private var showIdentifiers = false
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
            await model.syncRunningFromServer()
            if isRunning && CookiesBackend.ready && model.cookies[profileId] == nil {
                await model.loadCookies(profileId: profileId, silent: true)
            }
        }
        .task(id: "\(profileId)-\(isRunning)") {
            if isRunning && CookiesBackend.ready && model.cookies[profileId] == nil {
                await model.loadCookies(profileId: profileId, silent: true)
            }
        }
        .onChange(of: tab) { _, newTab in
            if newTab == .cookies && CookiesBackend.ready {
                Task { await model.loadCookies(profileId: profileId, silent: true) }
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

    private func subnavItems(draft: ProfileDraft) -> [SubnavTabItem<ProfileDetailTab>] {
        let cookieCount = model.cookies[profileId]?.count
        let fpReport = model.fingerprints[profileId]
        let hasLiveAgent = model.agentTasks.contains { $0.profileId == profileId && $0.isLive }
        return ProfileDetailTab.allCases.map { item in
            switch item {
            case .overview:
                return SubnavTabItem(tab: item, title: item.title, icon: item.icon)
            case .agent:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: hasLiveAgent ? "LIVE" : nil,
                    badgeTint: Palette.live
                )
            case .browser:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: draft.settings.hasHardwareFootprint ? "CUSTOM" : nil,
                    badgeTint: Palette.accent
                )
            case .cookies:
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: cookieCount.flatMap { $0 > 0 ? "\($0)" : nil },
                    badgeTint: Palette.textDim
                )
            case .fingerprint:
                let fpBadge: String?
                let fpTint: Color
                if let fpReport, fpReport.verified {
                    if fpReport.isCoherent {
                        fpBadge = "OK"
                        fpTint = Palette.live
                    } else {
                        fpBadge = "!\(fpReport.findings.count)"
                        fpTint = fpReport.fatalCount > 0 ? Palette.failed : Palette.starting
                    }
                } else {
                    fpBadge = nil
                    fpTint = Palette.textDim
                }
                return SubnavTabItem(
                    tab: item,
                    title: item.title,
                    icon: item.icon,
                    badge: fpBadge,
                    badgeTint: fpTint
                )
            }
        }
    }

    private func content(draft: Binding<ProfileDraft>, profile: Profile) -> some View {
        let proxyName: String? = draft.wrappedValue.proxyId.flatMap { pid in
            model.proxies.first(where: { $0.id == pid })?.name
        }
        return VStack(spacing: 0) {
            ProfileHeader(
                profile: profile,
                draft: draft.wrappedValue,
                proxyName: proxyName,
                isRunning: isRunning,
                debugPort: model.running[profileId],
                isBusy: isBusy,
                isDirty: isDirty,
                serverUp: model.serverState.isRunning,
                onLaunch: { themed in
                    Task {
                        if isDirty {
                            guard await model.save(profileId: profileId, spec: draft.wrappedValue.spec) else { return }
                        }
                        await model.launch(profileId: profileId, themed: themed)
                    }
                },
                onStop: { Task { await model.stop(profileId: profileId) } },
                onSave: { Task { await model.save(profileId: profileId, spec: draft.wrappedValue.spec) } },
                onRevert: { reload() },
                onVerify: {
                    tab = .fingerprint
                    Task { await model.inspectFingerprint(profileId: profileId) }
                },
                onDuplicate: { Task { await model.duplicateProfile(id: profileId) } },
                onDelete: { showingDeleteConfirm = true }
            )

            SubnavTabBar(
                items: subnavItems(draft: draft.wrappedValue),
                selection: $tab
            )

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    switch tab {
                    case .overview:
                        footprintSummaryCard(draft: draft)
                        identityCard(draft: draft)
                        attachmentsAndNetworkCard(draft: draft)
                        advancedCard(profile: profile)
                        identifiersCard(profile: profile)
                    case .agent:
                        ProfileAgentPane(model: model, profileId: profileId)
                    case .browser:
                        hardwareFootprintCard(draft: draft)
                        userAgentCard(draft: draft)
                        windowCard(draft: draft)
                        browserCard(draft: draft)
                        extensionsCard(draft: draft)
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
                            },
                            onLaunchAndLoad: {
                                Task {
                                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                                    await model.launch(profileId: profileId, themed: themed)
                                    await model.loadCookies(profileId: profileId)
                                }
                            }
                        )
                    case .fingerprint:
                        FingerprintView(
                            profileId: profileId,
                            isRunning: isRunning,
                            isChecking: model.checkingFingerprint.contains(profileId),
                            report: model.fingerprints[profileId],
                            onCheck: { Task { await model.inspectFingerprint(profileId: profileId) } },
                            onOpenBrowserSettings: { tab = .browser }
                        )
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
            Text("This removes the profile and its settings. Its browser and proxy endpoint are stopped first — a delete that could not stop them is refused rather than leaving them running.")
        }
    }

    // MARK: - Cards

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa", "#f472b6",
    ]

    private func footprintSummaryCard(draft: Binding<ProfileDraft>) -> some View {
        let s = draft.wrappedValue.settings
        let columns = [
            GridItem(.flexible(minimum: 180), spacing: 10),
            GridItem(.flexible(minimum: 180), spacing: 10),
        ]
        let osPlatform: String = {
            if let ua = s.userAgent?.lowercased(), !ua.isEmpty {
                if ua.contains("windows") { return "Windows · Chrome" }
                if ua.contains("macintosh") || ua.contains("mac os x") {
                    return ua.contains("version/") && !ua.contains("chrome/") ? "macOS · Safari" : "macOS · Chrome"
                }
                if ua.contains("linux") { return "Linux · Chrome" }
            }
            return "Host Default (macOS)"
        }()
        let gpuSummary: String = {
            if let r = s.webglRenderer, !r.isEmpty {
                return r
            }
            return "Host Apple Silicon / Metal"
        }()
        let cpuRamSummary: String = {
            let cores = s.hardwareConcurrency.map { "\($0) cores" } ?? "8 cores (default)"
            let mem = s.deviceMemory.map { "\($0) GB RAM" } ?? "8 GB RAM"
            return "\(cores) · \(mem)"
        }()
        let screenSummary: String = {
            if let w = s.screenWidth, let h = s.screenHeight {
                return "\(w)×\(h)"
            }
            return "1440×900 / 1920×1080"
        }()
        let noiseSummary: String = {
            var enabled: [String] = []
            if s.canvasNoise { enabled.append("Canvas") }
            if s.audioNoise { enabled.append("Audio") }
            if s.clientRectsNoise { enabled.append("Rects") }
            if s.mediaDevicesSpoof { enabled.append("Media") }
            return enabled.isEmpty ? "Noise: Off" : "Noise: \(enabled.joined(separator: " + "))"
        }()

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 8) {
                SectionLabel(text: "Active Footprint")
                if s.hasHardwareFootprint {
                    PillBadge(text: "COMMON CROWD BLUEPRINT", tint: Palette.accent)
                } else {
                    PillBadge(text: "HOST DEFAULT", tint: Palette.textDim)
                }
                Spacer()
                Button {
                    randomizeHardwareFootprint(draft: draft)
                } label: {
                    Label("Randomize Common", systemImage: "dice")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .help("Pick a coherent common crowd fingerprint (UA, WebGL GPU, CPU/RAM, screen & noise seed)")

                Button {
                    tab = .browser
                } label: {
                    Label("Customize in Browser →", systemImage: "slider.horizontal.3")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
            }

            LazyVGrid(columns: columns, spacing: 10) {
                MetricTile(
                    icon: "desktopcomputer",
                    label: "Platform & Browser",
                    value: osPlatform,
                    detail: s.userAgent ?? "Uses native Chrome user-agent",
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "cpu",
                    label: "CPU & Memory",
                    value: cpuRamSummary,
                    detail: "Common crowd hardware bucket",
                    tint: Palette.live
                )
                MetricTile(
                    icon: "cube.transparent",
                    label: "WebGL GPU",
                    value: s.webglVendor ?? "Google Inc.",
                    detail: gpuSummary,
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "display",
                    label: "Display & Anti-Fingerprinting",
                    value: screenSummary,
                    detail: noiseSummary,
                    tint: s.canvasNoise ? Palette.live : Palette.textDim
                )
            }
        }
    }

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
                        HStack(spacing: 8) {
                            ColorPicker(
                                "",
                                selection: Binding(
                                    get: { Color(hex: draft.wrappedValue.color) ?? .accentColor },
                                    set: { draft.wrappedValue.color = $0.hexString }
                                ),
                                supportsOpacity: false
                            )
                            .labelsHidden()
                            .frame(width: 44)

                            ForEach(Self.colorPresets, id: \.self) { swatch in
                                let isSelected = draft.wrappedValue.color.lowercased() == swatch.lowercased()
                                Button {
                                    draft.wrappedValue.color = swatch
                                } label: {
                                    Circle()
                                        .fill(Color(hex: swatch) ?? Palette.accent)
                                        .frame(width: 16, height: 16)
                                        .overlay(
                                            Circle()
                                                .strokeBorder(isSelected ? Palette.text : Palette.strokeStrong, lineWidth: isSelected ? 2 : 1)
                                        )
                                }
                                .buttonStyle(.plain)
                                .help("Select \(swatch)")
                            }

                            Text(draft.wrappedValue.color.uppercased())
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                    }
                    FieldRow(label: "Homepage") {
                        MonoField(placeholder: "https://amiunique.org/", text: optionalBinding(draft, \.homepage))
                            .frame(maxWidth: 320)
                    }
                }
            }
        }
    }

    private func attachmentsAndNetworkCard(draft: Binding<ProfileDraft>) -> some View {
        let hasIdentity = draft.wrappedValue.identityId != nil
        return VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Attachments, Network & Locale")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    FieldRow(label: "Proxy") {
                        Picker("Proxy", selection: draft.proxyId) {
                            Text("None — connect directly").tag(String?.none)
                            ForEach(model.proxies) { proxy in
                                let authTag = proxy.hasCredentials
                                    ? " · key"
                                    : (proxy.kind == .wireGuard ? "" : " · no auth")
                                Text("\(proxy.name) · \(proxy.kind.label) (\(proxy.host):\(proxy.port)\(authTag))")
                                    .tag(String?.some(proxy.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                    }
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

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    Toggle("Match language & timezone to proxy country", isOn: draft.settings.autoAdjustFromProxyGeo)
                        .toggleStyle(.switch)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .help("Uses the attached proxy's expected country. Off by default. An attached Identity still wins at launch.")
                    Text(proxyGeoHelp(draft.wrappedValue))
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)

                    if let identityId = draft.wrappedValue.identityId,
                       let identity = model.identities.first(where: { $0.id == identityId }) {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "info.circle.fill")
                                .font(.system(size: 10))
                                .foregroundStyle(Palette.accent)
                            Text("Identity geo active (\(identity.timezone) · \(identity.language) · \(identity.claimedOs.label) · \(String(format: "%.4f", identity.latitude)), \(String(format: "%.4f", identity.longitude))). Overrides free-form language, time zone, and unset hardware OS defaults at launch.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                            Spacer(minLength: 8)
                            Button("Sync \(identity.claimedOs.label) Blueprint") {
                                let preset = HardwareFootprintPreset.defaultFor(claimedOs: identity.claimedOs)
                                var updated = draft.wrappedValue
                                preset.apply(to: &updated.settings, geometry: &updated.geometry)
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        }
                    }

                    FieldRow(label: "Languages") {
                        MonoField(placeholder: "en-GB,en", text: optionalBinding(draft, \.acceptLanguages))
                            .frame(maxWidth: 320)
                            .opacity(hasIdentity ? 0.55 : 1.0)
                    }
                    FieldRow(label: "Time zone") {
                        MonoField(placeholder: "Europe/London", text: optionalBinding(draft, \.timezone))
                            .frame(maxWidth: 320)
                            .opacity(hasIdentity ? 0.55 : 1.0)
                    }

                    Text("A proxied launch disables non-proxied WebRTC UDP and QUIC at launch, and refuses loopback/link-local destinations.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func advancedCard(profile: Profile) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Archive")
            Card {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Export a portable archive of this profile’s data directory. Archives are unsigned.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                        if isRunning {
                            Text("Stop the browser before exporting.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.starting)
                        }
                    }
                    Spacer()
                    Button {
                        Task { _ = await model.exportArchive(profileId: profile.id) }
                    } label: {
                        Label("Export archive", systemImage: "square.and.arrow.up")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(!model.serverState.isRunning || model.busy.contains(profile.id) || isRunning)
                }
            }
        }
    }

    private func userAgentCard(draft: Binding<ProfileDraft>) -> some View {
        let mismatch = claimedOsMismatch(draft.wrappedValue)
        let claimedOs: ClaimedOs? = draft.wrappedValue.identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
        return VStack(alignment: .leading, spacing: 12) {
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
                VStack(alignment: .leading, spacing: 12) {
                    if let mismatch {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Palette.starting)
                            Text("Attached identity claims \(mismatch.claimed.label), but this user agent reports \(mismatch.uaPlatform). Sites may flag the platform mismatch.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Match \(mismatch.claimed.label)") {
                                let common = HardwareFootprintPreset.randomCommon(
                                    for: mismatch.claimed,
                                    avoidingUserAgent: draft.wrappedValue.settings.userAgent,
                                    avoidingRenderer: draft.wrappedValue.settings.webglRenderer
                                )
                                var updated = draft.wrappedValue
                                common.apply(to: &updated.settings, geometry: &updated.geometry, enableNoise: true)
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                        }
                        .padding(8)
                        .background(Palette.starting.opacity(0.10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.4), lineWidth: 1)
                        )
                    }
                    UserAgentStudio(
                        userAgent: draft.settings.userAgent,
                        claimedOs: claimedOs,
                        currentRenderer: draft.wrappedValue.settings.webglRenderer,
                        onApplyFootprint: { footprint in
                            var updated = draft.wrappedValue
                            updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                            footprint.apply(
                                to: &updated.settings,
                                geometry: &updated.geometry,
                                enableNoise: true
                            )
                            draft.wrappedValue = updated
                        }
                    )
                }
            }
        }
    }

    private func claimedOsMismatch(_ draft: ProfileDraft) -> (claimed: ClaimedOs, uaPlatform: String)? {
        guard let identityId = draft.identityId,
              let identity = model.identities.first(where: { $0.id == identityId }),
              let ua = draft.settings.userAgent, !ua.isEmpty else {
            return nil
        }
        let lower = ua.lowercased()
        let uaOs: ClaimedOs?
        let uaLabel: String
        if lower.contains("windows") {
            uaOs = .windows
            uaLabel = "Windows"
        } else if lower.contains("iphone") || lower.contains("ipad") {
            uaOs = nil
            uaLabel = "iOS"
        } else if lower.contains("android") {
            uaOs = nil
            uaLabel = "Android"
        } else if lower.contains("macintosh") || lower.contains("mac os x") {
            uaOs = .macos
            uaLabel = "macOS"
        } else if lower.contains("linux") || lower.contains("x11") {
            uaOs = .linux
            uaLabel = "Linux"
        } else {
            return nil
        }
        if uaOs != identity.claimedOs {
            return (identity.claimedOs, uaLabel)
        }
        return nil
    }

    private static let cpuCoreOptions: [Int?] = [nil, 4, 6, 8, 10, 12, 16, 24, 32]
    private static let deviceMemoryOptions: [Int?] = [nil, 4, 8, 16, 32, 64]

    private func hardwareFootprintCard(draft: Binding<ProfileDraft>) -> some View {
        let s = draft.wrappedValue.settings
        let gpuWarning = webglOsMismatch(draft.wrappedValue)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                SectionLabel(text: "Hardware & WebGL Footprint")
                Spacer()
                if s.hasHardwareFootprint {
                    PillBadge(text: "CUSTOM FOOTPRINT", tint: Palette.accent)
                } else {
                    PillBadge(text: "HOST HARDWARE", tint: Palette.textDim)
                }
            }
            Card {
                VStack(alignment: .leading, spacing: 13) {
                    HStack(alignment: .center, spacing: 8) {
                        Text("Apply a coherent device blueprint (User-Agent, CPU cores, RAM, WebGL GPU, window size & deterministic noise seed) or tune individual signals.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 8)
                        Button {
                            randomizeHardwareFootprint(draft: draft)
                        } label: {
                            Label("Randomize Blueprint", systemImage: "dice")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                        if s.hasHardwareFootprint {
                            Button {
                                draft.wrappedValue.settings.clearHardwareFootprint()
                            } label: {
                                Label("Reset to Host", systemImage: "arrow.counterclockwise")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        }
                    }

                    if let gpuWarning {
                        HStack(alignment: .center, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Palette.starting)
                            Text(gpuWarning.message)
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Apply \(gpuWarning.preset.name)") {
                                var updated = draft.wrappedValue
                                gpuWarning.preset.apply(
                                    to: &updated.settings,
                                    geometry: &updated.geometry
                                )
                                draft.wrappedValue = updated
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                        }
                        .padding(8)
                        .background(Palette.starting.opacity(0.10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.4), lineWidth: 1)
                        )
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Text("DEVICE BLUEPRINTS")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)

                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(HardwareFootprintPreset.all) { preset in
                                    let isSelected = s.userAgent == preset.userAgent
                                        && s.webglRenderer == preset.webglRenderer
                                        && s.hardwareConcurrency == preset.hardwareConcurrency
                                    Button {
                                        var updated = draft.wrappedValue
                                        preset.apply(
                                            to: &updated.settings,
                                            geometry: &updated.geometry
                                        )
                                        draft.wrappedValue = updated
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

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(spacing: 18) {
                        FieldRow(label: "CPU cores") {
                            Picker("CPU cores", selection: draft.settings.hardwareConcurrency) {
                               ForEach(Self.cpuCoreOptions, id: \.self) { cores in
                                    if let cores {
                                        Text("\(cores) cores").tag(Int?.some(cores))
                                    } else {
                                        Text("Host default").tag(Int?.none)
                                    }
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(width: 150)
                        }
                        FieldRow(label: "Device RAM") {
                            Picker("Device RAM", selection: draft.settings.deviceMemory) {
                                ForEach(Self.deviceMemoryOptions, id: \.self) { mem in
                                    if let mem {
                                        Text("\(mem) GB").tag(Int?.some(mem))
                                    } else {
                                        Text("Host default").tag(Int?.none)
                                    }
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(width: 150)
                        }
                    }

                    HStack(spacing: 18) {
                        FieldRow(label: "Screen width") {
                            IntField(value: draft.settings.screenWidth).frame(width: 96)
                        }
                        FieldRow(label: "Screen height") {
                            IntField(value: draft.settings.screenHeight).frame(width: 96)
                        }
                    }

                    FieldRow(label: "WebGL vendor") {
                        MonoField(
                            placeholder: "Host GPU vendor (e.g. Google Inc. (Apple))",
                            text: optionalBinding(draft, \.webglVendor)
                        )
                        .frame(maxWidth: 420)
                    }
                    FieldRow(label: "WebGL renderer") {
                        MonoField(
                            placeholder: "Host GPU renderer (e.g. ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, ...))",
                            text: optionalBinding(draft, \.webglRenderer)
                        )
                        .frame(maxWidth: 480)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 9) {
                        let syncNoiseSeed: () -> Void = {
                            let st = draft.wrappedValue.settings
                            let anyNoise = st.canvasNoise || st.audioNoise || st.clientRectsNoise || st.mediaDevicesSpoof
                            if anyNoise {
                                if draft.wrappedValue.settings.noiseSeed == nil {
                                    draft.wrappedValue.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                                }
                            } else {
                                draft.wrappedValue.settings.noiseSeed = profile?.settings.noiseSeed
                            }
                        }
                        HStack(spacing: 18) {
                            Toggle("Canvas 2D noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.canvasNoise },
                                set: { on in
                                    draft.wrappedValue.settings.canvasNoise = on
                                    syncNoiseSeed()
                                }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Toggle("AudioContext noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.audioNoise },
                                set: { on in
                                    draft.wrappedValue.settings.audioNoise = on
                                    syncNoiseSeed()
                                }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Spacer()
                        }

                        HStack(spacing: 18) {
                            Toggle("ClientRects sub-pixel noise", isOn: Binding(
                                get: { draft.wrappedValue.settings.clientRectsNoise },
                                set: { on in
                                    draft.wrappedValue.settings.clientRectsNoise = on
                                    syncNoiseSeed()
                                }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Toggle("MediaDevices ID spoofing", isOn: Binding(
                                get: { draft.wrappedValue.settings.mediaDevicesSpoof },
                                set: { on in
                                    draft.wrappedValue.settings.mediaDevicesSpoof = on
                                    syncNoiseSeed()
                                }
                            ))
                            .toggleStyle(.switch)
                            .font(Typo.body)
                            .foregroundStyle(Palette.textDim)

                            Spacer()

                            if s.canvasNoise || s.audioNoise || s.clientRectsNoise || s.mediaDevicesSpoof {
                                let seedHex = String(format: "0x%08X", UInt32(truncatingIfNeeded: s.noiseSeed ?? 0x9E37_79B9))
                                Text("SEED \(seedHex)")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                Button("New Seed") {
                                    draft.wrappedValue.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            }
                        }
                    }

                    Text("All overrides are cloaked with native Function.prototype.toString descriptors and applied before page scripts run across all tabs and iframes.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private func randomizeHardwareFootprint(draft: Binding<ProfileDraft>) {
        let claimed: ClaimedOs? = draft.wrappedValue.identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
        let chosen = HardwareFootprintPreset.randomCommon(
            for: claimed,
            avoidingUserAgent: draft.wrappedValue.settings.userAgent,
            avoidingRenderer: draft.wrappedValue.settings.webglRenderer
        )
        var updated = draft.wrappedValue
        updated.settings.noiseSeed = HardwareFootprintPreset.randomSeed()
        chosen.apply(
            to: &updated.settings,
            geometry: &updated.geometry,
            enableNoise: true
        )
        draft.wrappedValue = updated
    }

    private func webglOsMismatch(_ draft: ProfileDraft) -> (message: String, preset: HardwareFootprintPreset)? {
        guard let ua = draft.settings.userAgent?.lowercased(), !ua.isEmpty else { return nil }
        let renderer = (draft.settings.webglRenderer ?? "").lowercased()
        if ua.contains("windows") {
            if renderer.isEmpty || renderer.contains("apple") || renderer.contains("metal") {
                if let winPreset = HardwareFootprintPreset.all.first(where: { $0.platform == "Windows" }) {
                    return (
                        "User agent claims Windows, but WebGL renderer is \(renderer.isEmpty ? "still exposing the macOS host GPU" : "set to an Apple GPU"). Fingerprinting sites will flag this OS/GPU contradiction.",
                        winPreset
                    )
                }
            }
        } else if ua.contains("x11") || (ua.contains("linux") && !ua.contains("android")) {
            if renderer.isEmpty || renderer.contains("apple") || renderer.contains("metal") || renderer.contains("direct3d") {
                if let linuxPreset = HardwareFootprintPreset.all.first(where: { $0.platform == "Linux" }) {
                    return (
                        "User agent claims Linux, but WebGL renderer does not match a Linux OpenGL/Mesa GPU.",
                        linuxPreset
                    )
                }
            }
        } else if ua.contains("macintosh") || ua.contains("mac os x") {
            if renderer.contains("direct3d") || renderer.contains("d3d11") {
                if let macPreset = HardwareFootprintPreset.all.first(where: { $0.platform == "macOS" }) {
                    return (
                        "User agent claims macOS, but WebGL renderer names Direct3D (Windows).",
                        macPreset
                    )
                }
            }
        }
        return nil
    }

    private static let resolutionPresets: [(label: String, width: Int?, height: Int?)] = [
        ("Default", nil, nil),
        ("1280×800", 1280, 800),
        ("1440×900", 1440, 900),
        ("1512×982", 1512, 982),
        ("1920×1080", 1920, 1080),
    ]

    private func windowCard(draft: Binding<ProfileDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Window")
            Card {
                VStack(alignment: .leading, spacing: 11) {
                    HStack(spacing: 6) {
                        Text("PRESETS")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .padding(.trailing, 4)
                        ForEach(Self.resolutionPresets, id: \.label) { preset in
                            let isSelected = draft.wrappedValue.geometry.maxWidth == preset.width
                                && draft.wrappedValue.geometry.maxHeight == preset.height
                            Button(preset.label) {
                                draft.wrappedValue.geometry.maxWidth = preset.width
                                draft.wrappedValue.geometry.maxHeight = preset.height
                                if preset.width == nil {
                                    draft.wrappedValue.geometry.minWidth = nil
                                    draft.wrappedValue.geometry.minHeight = nil
                                }
                            }
                            .buttonStyle(SlabButtonStyle(
                                tint: isSelected ? Palette.accent : Palette.textDim,
                                filled: isSelected
                            ))
                        }
                    }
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
            SectionLabel(text: "Engine & Flags")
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

                    Rectangle().fill(Palette.stroke).frame(height: 1)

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

                    Text("To re-enable non-proxied WebRTC or QUIC on a proxied profile, add --force-webrtc-ip-handling-policy=default or --enable-quic under Extra arguments.")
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

    /// The identifiers a user needs when reporting something, kept monospaced
    /// so they can be copied without a transcription slip.
    private func identifiersCard(profile: Profile) -> some View {
        Card {
            DisclosureGroup(isExpanded: $showIdentifiers) {
                VStack(alignment: .leading, spacing: 8) {
                    idRow("ID", profile.id)
                    if let identityId = profile.identityId {
                        idRow("IDENTITY", identityId)
                    }
                    if let ip = profile.observedEgressIp {
                        idRow("EGRESS", ip)
                    }
                    idRow("CREATED", profile.createdAt)
                }
                .padding(.top, 8)
            } label: {
                HStack(spacing: 8) {
                    Text("Technical Identifiers")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.textDim)
                    Text(String(profile.id.prefix(8)))
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                    Spacer()
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(profile.id, forType: .string)
                    } label: {
                        Label("Copy ID", systemImage: "doc.on.doc")
                            .font(Typo.monoSmall)
                    }
                    .buttonStyle(SlabButtonStyle())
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
    let draft: ProfileDraft
    let proxyName: String?
    let isRunning: Bool
    let debugPort: Int?
    let isBusy: Bool
    let isDirty: Bool
    let serverUp: Bool
    let onLaunch: (Bool) -> Void
    let onStop: () -> Void
    let onSave: () -> Void
    let onRevert: () -> Void
    let onVerify: () -> Void
    let onDuplicate: () -> Void
    let onDelete: () -> Void

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false

    private var osLabel: String {
        if let ua = draft.settings.userAgent?.lowercased(), !ua.isEmpty {
            if ua.contains("windows") { return "WINDOWS" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "MACOS" }
            if ua.contains("linux") { return "LINUX" }
        }
        return "HOST OS"
    }

    var body: some View {
        HStack(spacing: 12) {
            profileLamp(draft.color, running: isRunning, size: 12)

            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(draft.name.isEmpty ? profile.name : draft.name)
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    if isDirty {
                        PillBadge(text: "UNSAVED EDITS", tint: Palette.starting)
                    }
                }
                HStack(spacing: 6) {
                    if isRunning, let debugPort {
                        PillBadge(text: "RUNNING · :\(debugPort)", tint: Palette.live)
                    } else {
                        PillBadge(text: "READY", tint: Palette.textDim)
                    }
                    PillBadge(
                        text: proxyName.map { "PROXY · \($0.uppercased())" } ?? "DIRECT",
                        tint: proxyName != nil ? Palette.accent : Palette.textDim
                    )
                    PillBadge(
                        text: osLabel,
                        tint: draft.settings.hasHardwareFootprint ? Palette.accent : Palette.textDim
                    )
                }
            }

            Spacer(minLength: 12)

            if isRunning {
                Button(action: onVerify) {
                    Label("Verify", systemImage: "checkmark.shield")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .help("Probe the live browser's fingerprint consistency")

                Button(action: onStop) {
                    Label("Stop", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, filled: true))
                .disabled(isBusy)
            } else {
                // Menu must not use SlabButtonStyle — custom ButtonStyle swallows
                // the menu trigger. Style the label only.
                let primaryTitle = defaultLaunchThemed
                    ? (isDirty ? "Save & Launch themed" : "Launch themed")
                    : (isDirty ? "Save & Launch" : "Launch")
                let altTitle = defaultLaunchThemed
                    ? (isDirty ? "Save & Launch plain" : "Launch plain")
                    : (isDirty ? "Save & Launch themed" : "Launch themed")
                Menu {
                    Button {
                        onLaunch(defaultLaunchThemed)
                    } label: {
                        Label(
                            primaryTitle,
                            systemImage: defaultLaunchThemed ? "paintpalette.fill" : "play.fill"
                        )
                    }
                    Button {
                        onLaunch(!defaultLaunchThemed)
                    } label: {
                        Label(
                            altTitle,
                            systemImage: defaultLaunchThemed ? "play.fill" : "paintpalette.fill"
                        )
                    }
                } label: {
                    Label(
                        primaryTitle,
                        systemImage: defaultLaunchThemed ? "paintpalette.fill" : "play.fill"
                    )
                    .slabMenuLabel(tint: Palette.live, filled: true)
                }
                .menuStyle(.borderlessButton)
                .disabled(isBusy || !serverUp)
                .help("Default launch follows Preferences → Launch themed by default")
                .accessibilityLabel(primaryTitle)
            }

            if isDirty {
                Button(action: onRevert) {
                    Text("Revert")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                .help("Discard unsaved changes")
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
        } else if let parsed = Int(trimmed), parsed > 0 {
            value = parsed
        }
        // Partial / non-numeric text keeps the last good value until blur.
    }

    private func commit() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            value = nil
        } else if let parsed = Int(trimmed), parsed > 0 {
            value = parsed
        } else {
            // Not a positive number: restore the last good value rather than
            // silently clearing the field.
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
    let footprint: HardwareFootprintPreset

    static let all: [UserAgentPreset] = [
        UserAgentPreset(
            id: "win-chrome",
            name: "Chrome 131 (Windows 11)",
            platform: "Windows",
            icon: "desktopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome",
                name: "Chrome 131 · Intel UHD Graphics",
                platform: "Windows",
                icon: "desktopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "win-chrome-134",
            name: "Chrome 134 (Windows 11)",
            platform: "Windows",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "win-chrome-134",
                name: "Chrome 134 · Intel Iris Xe",
                platform: "Windows",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "macos-chrome",
            name: "Chrome 131 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome",
                name: "Chrome 131 · Apple M1",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
                windowWidth: 1440,
                windowHeight: 900
            )
        ),
        UserAgentPreset(
            id: "macos-chrome-134",
            name: "Chrome 134 (macOS)",
            platform: "macOS",
            icon: "laptopcomputer",
            userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "macos-chrome-134",
                name: "Chrome 134 · Apple M1",
                platform: "macOS",
                icon: "laptopcomputer",
                userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Apple)",
                webglRenderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
                windowWidth: 1440,
                windowHeight: 900
            )
        ),
        UserAgentPreset(
            id: "win-edge",
            name: "Edge 131 (Windows 11)",
            platform: "Windows",
            icon: "window.shade.closed",
            userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
            footprint: HardwareFootprintPreset(
                id: "win-edge",
                name: "Edge 131 · Intel UHD Graphics",
                platform: "Windows",
                icon: "window.shade.closed",
                userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Intel(R) UHD Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "linux-chrome",
            name: "Chrome 131 (Linux)",
            platform: "Linux",
            icon: "terminal",
            userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "linux-chrome",
                name: "Chrome 131 · Mesa Intel UHD 620",
                platform: "Linux",
                icon: "terminal",
                userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (Intel)",
                webglRenderer: "ANGLE (Intel, Mesa Intel(R) UHD Graphics 620 (KBL GT2), OpenGL 4.6)",
                windowWidth: 1920,
                windowHeight: 1080
            )
        ),
        UserAgentPreset(
            id: "android-chrome",
            name: "Chrome 131 (Pixel 9)",
            platform: "Android",
            icon: "phone",
            userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
            footprint: HardwareFootprintPreset(
                id: "android-chrome",
                name: "Pixel 9 Mobile",
                platform: "Android",
                icon: "phone",
                userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
                hardwareConcurrency: 8,
                deviceMemory: 8,
                webglVendor: "Google Inc. (ARM)",
                webglRenderer: "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
                windowWidth: 412,
                windowHeight: 915
            )
        ),
    ]
}

struct UserAgentStudio: View {
    @Binding var userAgent: String?
    var claimedOs: ClaimedOs? = nil
    var currentRenderer: String? = nil
    var onApplyFootprint: ((HardwareFootprintPreset) -> Void)? = nil
    @State private var copied: Bool = false

    private var isOverridden: Binding<Bool> {
        Binding(
            get: { userAgent != nil && !(userAgent?.isEmpty ?? true) },
            set: { enabled in
                withAnimation(Harmonica.spring()) {
                    if enabled {
                        if userAgent == nil || (userAgent?.isEmpty ?? true) {
                            let common = HardwareFootprintPreset.randomCommon(
                                for: claimedOs,
                                avoidingUserAgent: userAgent,
                                avoidingRenderer: currentRenderer
                            )
                            if let onApplyFootprint {
                                onApplyFootprint(common)
                            } else {
                                userAgent = common.userAgent
                            }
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
            HStack(spacing: 8) {
                Toggle("Override user agent string", isOn: isOverridden)
                    .toggleStyle(.switch)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)

                Spacer()

                Button {
                    withAnimation(Harmonica.spring()) {
                        let common = HardwareFootprintPreset.randomCommon(
                            for: claimedOs,
                            avoidingUserAgent: userAgent,
                            avoidingRenderer: currentRenderer
                        )
                        if let onApplyFootprint {
                            onApplyFootprint(common)
                        } else {
                            userAgent = common.userAgent
                        }
                    }
                } label: {
                    Label("Randomize Common", systemImage: "dice")
                        .font(Typo.monoSmall)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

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
                                    if let onApplyFootprint {
                                        onApplyFootprint(preset.footprint)
                                    } else {
                                        userAgent = preset.userAgent
                                    }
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
