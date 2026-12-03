//
//  CreateProfileSheet.swift
//  Hollow
//
//  3-Step Tactical Profile Composer:
//  01 Identity & Blueprint → 02 Proxy & Geo Route → 03 Agent Presence & Launch
//

import SwiftUI

private enum BlueprintFamilyFilter: String, CaseIterable, Identifiable {
    case random = "Random"
    case macos = "macOS"
    case windows = "Windows"
    case android = "Android"
    case linux = "Linux"
    case host = "Host"

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .random: "dice"
        case .macos: "laptopcomputer"
        case .windows: "desktopcomputer"
        case .android: "iphone"
        case .linux: "terminal"
        case .host: "macstudio"
        }
    }
}

struct CreateProfileSheet: View {
    @Bindable var model: AppModel
    var onDismiss: () -> Void

    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @Environment(\.colorScheme) private var colorScheme

    private func ink(_ tint: Color) -> Color {
        Palette.readableInk(for: tint, scheme: colorScheme)
    }

    @State private var name = ""
    @State private var color = "#4f8ef7"
    @State private var homepage = "about:blank"
    @State private var proxyId: String? = nil
    @State private var identityId: String? = nil
    @State private var osFilter: BlueprintFamilyFilter = .random
    @State private var blueprintSelection: String = "random"
    @State private var randomPreviewPreset: HardwareFootprintPreset = HardwareFootprintPreset.macosPresets.first ?? HardwareFootprintPreset.all[0]
    @State private var agentPresence: AgentPresenceMode = .whisper
    @State private var creating = false
    @State private var launchingAfterCreate = false
    @State private var creationError: String?
    @FocusState private var nameFocused: Bool

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa",
    ]

    private var selectedClaimedOs: ClaimedOs? {
        identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
    }

    private var presetsForActiveFamily: [HardwareFootprintPreset] {
        switch osFilter {
        case .macos: HardwareFootprintPreset.macosPresets
        case .windows: HardwareFootprintPreset.windowsPresets
        case .android: HardwareFootprintPreset.mobilePresets
        case .linux: HardwareFootprintPreset.linuxPresets
        case .random, .host: []
        }
    }

    private var previewBlueprint: HardwareFootprintPreset? {
        switch osFilter {
        case .host:
            return nil
        case .random:
            if let claimed = selectedClaimedOs {
                return HardwareFootprintPreset.defaultFor(claimedOs: claimed)
            }
            return randomPreviewPreset
        case .macos, .windows, .android, .linux:
            return HardwareFootprintPreset.all.first { $0.id == blueprintSelection }
                ?? presetsForActiveFamily.first
        }
    }

    var body: some View {
        ScrollViewReader { scrollProxy in
            VStack(alignment: .leading, spacing: 0) {
                composerHeader { anchor in
                    withAnimation(Harmonica.spring()) {
                        scrollProxy.scrollTo(anchor, anchor: .top)
                    }
                }

                Rectangle().fill(Palette.stroke).frame(height: 1)

                ScrollView {
                    VStack(alignment: .leading, spacing: 8) {
                        step01IdentityAndBlueprint
                            .id("step-01")
                        step02ProxyAndGeoRoute
                            .id("step-02")
                        step03AgentPresence
                            .id("step-03")
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 9)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                Rectangle().fill(Palette.stroke).frame(height: 1)

                composerFooter
            }
        }
        .frame(
            minWidth: 480,
            idealWidth: 600,
            maxWidth: 660,
            minHeight: 480,
            idealHeight: min(650, max(500, (NSScreen.main?.visibleFrame.height ?? 860) - 80)),
            maxHeight: max(520, (NSScreen.main?.visibleFrame.height ?? 860) - 64)
        )
        .background(Palette.panel)
        .environment(\.colorScheme, lightColorScheme ? .light : .dark)
        .onAppear {
            randomPreviewPreset = HardwareFootprintPreset.randomCommon(for: selectedClaimedOs)
            nameFocused = true
        }
    }

    // MARK: - Header & Step Strip

    private func composerHeader(onJump: @escaping (String) -> Void) -> some View {
        let routeSummary: String = {
            if let pid = proxyId, let p = model.proxies.first(where: { $0.id == pid }) {
                return p.kind.rawValue.uppercased()
            }
            return "Direct"
        }()

        return VStack(alignment: .leading, spacing: 7) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("TACTICAL PROFILE COMPOSER")
                        .font(Typo.heading)
                        .tracking(0.95)
                        .foregroundStyle(ink(Palette.accent))
                    Text("New Browser Profile")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                }

                Spacer(minLength: 8)

                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 26, height: 26)
                        .background(Palette.elevated.opacity(0.65))
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(creating)
                .help("Close composer (Esc)")
                .accessibilityLabel("Close new profile")
            }

            // 3-Step Live Configuration Summary Strip
            HStack(spacing: 5) {
                stepHeaderPill(
                    num: "01",
                    label: "Blueprint · \(osFilter.rawValue)",
                    action: { onJump("step-01") }
                )
                Image(systemName: "chevron.right")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(Palette.textFaint)
                stepHeaderPill(
                    num: "02",
                    label: "Route · \(routeSummary)",
                    action: { onJump("step-02") }
                )
                Image(systemName: "chevron.right")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(Palette.textFaint)
                stepHeaderPill(
                    num: "03",
                    label: "Presence · \(agentPresence.label)",
                    action: { onJump("step-03") }
                )
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(Palette.panel)
    }

    private func stepHeaderPill(num: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(num)
                    .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(ink(Palette.accent))
                    .padding(.horizontal, 4)
                    .padding(.vertical, 1)
                    .background(Palette.accent.opacity(0.14))
                    .clipShape(RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                Text(label)
                    .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 3.5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: - Step 01: Identity & Hardware Blueprint

    private var step01IdentityAndBlueprint: some View {
        VStack(alignment: .leading, spacing: 5) {
            stepSectionHeader("01", "Identity & Hardware Blueprint", trailing: osFilter.rawValue.uppercased())

            Card(padding: 9) {
                VStack(alignment: .leading, spacing: 7) {
                    // Name + Colour row
                    HStack(alignment: .top, spacing: 12) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("PROFILE NAME")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textFaint)
                            MonoField(placeholder: "Auto-named if left blank", text: $name)
                                .focused($nameFocused)
                                .accessibilityLabel("Profile name")
                        }
                        .frame(maxWidth: .infinity)

                        VStack(alignment: .leading, spacing: 3) {
                            Text("LAMP COLOUR")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textFaint)
                            HStack(spacing: 6) {
                                ForEach(Self.colorPresets, id: \.self) { swatch in
                                    let isSelected = color.lowercased() == swatch.lowercased()
                                    Button {
                                        color = swatch
                                    } label: {
                                        Circle()
                                            .fill(Color(hex: swatch) ?? Palette.accent)
                                            .frame(width: 15, height: 15)
                                            .padding(2)
                                            .overlay(
                                                Circle()
                                                    .strokeBorder(
                                                        isSelected ? Palette.accent : Palette.strokeStrong.opacity(0.65),
                                                        lineWidth: isSelected ? 1.5 : 1
                                                    )
                                            )
                                    }
                                    .buttonStyle(.plain)
                                    .help("Select colour \(swatch)")
                                    .accessibilityLabel("Colour \(swatch)")
                                    .accessibilityAddTraits(isSelected ? [.isSelected] : [])
                                }

                                ColorPicker(
                                    "Profile colour",
                                    selection: Binding(
                                        get: { Color(hex: color) ?? .accentColor },
                                        set: { color = $0.hexString }
                                    ),
                                    supportsOpacity: false
                                )
                                .labelsHidden()
                                .scaleEffect(0.84)
                                .frame(width: 24, height: 20)
                                .clipped()
                            }
                            .fixedSize(horizontal: true, vertical: false)
                            .padding(.vertical, 3)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Instant OS Filter Pills
                    VStack(alignment: .leading, spacing: 5) {
                        HStack {
                            Text("OS BLUEPRINT FAMILY")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textFaint)
                            Spacer()
                            if osFilter != .host {
                                Button {
                                    rerollBlueprint()
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: "dice")
                                            .font(.system(size: 10, weight: .semibold))
                                        Text("Re-roll")
                                            .font(Typo.monoMicro)
                                    }
                                    .foregroundStyle(ink(Palette.accent))
                                }
                                .buttonStyle(.plain)
                                .help("Pick another crowd-blending blueprint")
                            }
                        }

                        HStack(spacing: 5) {
                            ForEach(BlueprintFamilyFilter.allCases) { family in
                                let isSelected = osFilter == family
                                Button {
                                    selectFamily(family)
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: family.icon)
                                            .font(.system(size: 9.5, weight: .semibold))
                                        Text(family.rawValue)
                                            .font(.system(size: 11, weight: isSelected ? .semibold : .medium))
                                            .lineLimit(1)
                                    }
                                    .foregroundStyle(isSelected ? ink(Palette.accent) : Palette.textDim)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4.5)
                                    .background(
                                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                                            .fill(isSelected ? Palette.accent.opacity(0.15) : Palette.inset)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                                            .strokeBorder(isSelected ? Palette.accent.opacity(0.42) : Palette.stroke, lineWidth: 1)
                                    )
                                }
                                .buttonStyle(.plain)
                                .fixedSize(horizontal: true, vertical: false)
                            }
                            Spacer(minLength: 0)
                        }
                    }

                    // Specific Device Blueprint Picker when an OS family is active
                    if !presetsForActiveFamily.isEmpty {
                        HStack(spacing: 10) {
                            Text("Device model")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .frame(width: 92, alignment: .leading)

                            Picker("Footprint", selection: $blueprintSelection) {
                                ForEach(presetsForActiveFamily) { preset in
                                    Text("\(preset.name) · \(preset.windowWidth)×\(preset.windowHeight)")
                                        .tag(preset.id)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }

                    // Live Footprint Preview Strip (CPU · RAM · WebGL · Viewport)
                    liveFootprintStrip
                }
            }
        }
    }

    private var liveFootprintStrip: some View {
        let preset = previewBlueprint
        let cpuText = preset.map { "\($0.hardwareConcurrency) CORES" } ?? "HOST CPU"
        let ramText = preset.map { "\($0.deviceMemory) GB RAM" } ?? "HOST RAM"
        let gpuText: String = {
            guard let r = preset?.webglRenderer else { return "Unmodified Host WebGL" }
            if let range = r.range(of: "Apple M[^,)]+", options: .regularExpression) {
                return "ANGLE " + String(r[range])
            }
            if let range = r.range(of: "(RTX|GTX) [0-9]{4}( Ti| Laptop GPU)?", options: .regularExpression) {
                return "D3D11 " + String(r[range])
            }
            if r.contains("Iris") { return "D3D11 Iris Xe" }
            if r.contains("UHD") { return "D3D11 Intel UHD" }
            if r.contains("Arc") { return "D3D11 Intel Arc" }
            if r.contains("Adreno") { return "GLES Adreno" }
            if r.contains("Mali") { return "GLES ARM Mali" }
            if r.contains("Xclipse") { return "GLES Xclipse" }
            if r.contains("Radeon") { return "ANGLE Radeon" }
            return String(r.prefix(22))
        }()
        let viewportText = preset.map { "\($0.windowWidth)×\($0.windowHeight)" } ?? "AUTO"

        return HStack(spacing: 8) {
            footprintPill(icon: "cpu", text: cpuText)
            footprintPill(icon: "memorychip", text: ramText)
            footprintPill(icon: "cube.transparent", text: gpuText)
            Spacer(minLength: 4)
            PillBadge(text: viewportText, tint: Palette.accent)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5.5)
        .background(Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private func footprintPill(icon: String, text: String) -> some View {
        HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(ink(Palette.accent))
            Text(text)
                .font(Typo.monoMicro)
                .monospacedDigit()
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        }
    }

    // MARK: - Step 02: Proxy & Geo Route

    private var step02ProxyAndGeoRoute: some View {
        let routeTag: String = {
            if let pid = proxyId, let p = model.proxies.first(where: { $0.id == pid }) {
                return p.kind.rawValue.uppercased()
            }
            return "DIRECT"
        }()

        return VStack(alignment: .leading, spacing: 5) {
            stepSectionHeader("02", "Proxy & Geo Route", trailing: routeTag)

            Card(padding: 9) {
                VStack(alignment: .leading, spacing: 6) {
                    FieldRow(label: "Proxy Tunnel") {
                        Picker("Proxy", selection: $proxyId) {
                            Text("Direct egress (no proxy)").tag(String?.none)
                            ForEach(model.proxies) { proxy in
                                let country = proxy.expectedCountry.map { " · \($0.uppercased())" } ?? ""
                                Text("\(proxy.name) (\(proxy.kind.rawValue.uppercased())\(country))")
                                    .tag(String?.some(proxy.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                    }

                    FieldRow(label: "Geo Identity") {
                        Picker("Geo identity", selection: $identityId) {
                            Text("None — follow proxy / profile locale").tag(String?.none)
                            ForEach(model.identities) { identity in
                                Text("\(identity.timezone) · \(identity.language)")
                                    .tag(String?.some(identity.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                    }

                    FieldRow(label: "Start URL") {
                        MonoField(placeholder: "about:blank", text: $homepage)
                            .accessibilityLabel("Homepage")
                    }
                }
            }
        }
    }

    // MARK: - Step 03: Agent Presence & Launch

    private var step03AgentPresence: some View {
        VStack(alignment: .leading, spacing: 5) {
            stepSectionHeader("03", "Agent Presence & Launch", trailing: agentPresence.label.uppercased())

            Card(padding: 9) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        ForEach(AgentPresenceMode.allCases, id: \.self) { mode in
                            let isSelected = agentPresence == mode
                            Button {
                                agentPresence = mode
                            } label: {
                                VStack(alignment: .leading, spacing: 2.5) {
                                    HStack(spacing: 5) {
                                        Image(systemName: presenceIcon(mode))
                                            .font(.system(size: 10.5, weight: .semibold))
                                            .foregroundStyle(isSelected ? ink(Palette.accent) : Palette.textDim)
                                        Text(mode.label)
                                            .font(Typo.small.weight(.semibold))
                                            .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                                        Spacer(minLength: 0)
                                    }
                                    Text(presenceShortNote(mode))
                                        .font(Typo.monoMicro)
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                }
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5.5)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .fill(isSelected ? Palette.accent.opacity(0.14) : Palette.inset)
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(isSelected ? Palette.accent.opacity(0.45) : Palette.stroke, lineWidth: 1)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    Text(agentPresence.subtitle)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                }
            }
        }
    }

    // MARK: - Footer

    private var composerFooter: some View {
        VStack(alignment: .leading, spacing: 7) {
            if creating {
                HStack(spacing: 7) {
                    ProgressView().controlSize(.small)
                    Text(launchingAfterCreate ? "Composing and launching browser…" : "Composing profile…")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            } else if !model.serverState.isRunning {
                HStack(spacing: 6) {
                    Image(systemName: "bolt.slash.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(ink(Palette.starting))
                    Text("Start the local daemon to persist or launch this profile.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }

            if let creationError {
                InlineError(message: creationError)
            }

            HStack(spacing: 8) {
                Button("Cancel") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .disabled(creating)
                    .keyboardShortcut(.cancelAction)

                Spacer(minLength: 8)

                Button("Create") {
                    Task { await create(launchImmediately: false) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .disabled(creating || !model.serverState.isRunning)

                Button {
                    Task { await create(launchImmediately: true) }
                } label: {
                    Label("Create & Launch", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(creating || !model.serverState.isRunning)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(Palette.panel)
    }

    // MARK: - Helpers & Actions

    private func stepSectionHeader(_ num: String, _ title: String, trailing: String) -> some View {
        HStack(spacing: 6) {
            Text(num)
                .font(Typo.monoMicro.weight(.bold))
                .foregroundStyle(ink(Palette.accent))
                .padding(.horizontal, 5)
                .padding(.vertical, 1.5)
                .background(Palette.accent.opacity(0.14))
                .clipShape(RoundedRectangle(cornerRadius: 3.5, style: .continuous))
            SectionLabel(text: title, trailing: trailing)
        }
    }

    private func selectFamily(_ family: BlueprintFamilyFilter) {
        osFilter = family
        switch family {
        case .random:
            blueprintSelection = "random"
            randomPreviewPreset = HardwareFootprintPreset.randomCommon(for: selectedClaimedOs)
        case .host:
            blueprintSelection = "host"
        case .macos:
            blueprintSelection = HardwareFootprintPreset.macosPresets.first?.id ?? "random"
        case .windows:
            blueprintSelection = HardwareFootprintPreset.windowsPresets.first?.id ?? "random"
        case .android:
            blueprintSelection = HardwareFootprintPreset.mobilePresets.first?.id ?? "random"
        case .linux:
            blueprintSelection = HardwareFootprintPreset.linuxPresets.first?.id ?? "random"
        }
    }

    private func rerollBlueprint() {
        switch osFilter {
        case .random:
            randomPreviewPreset = HardwareFootprintPreset.randomCommon(
                for: selectedClaimedOs,
                avoidingUserAgent: randomPreviewPreset.userAgent,
                avoidingRenderer: randomPreviewPreset.webglRenderer
            )
        case .macos, .windows, .android, .linux:
            let pool = presetsForActiveFamily
            let others = pool.filter { $0.id != blueprintSelection }
            if let pick = (others.isEmpty ? pool : others).randomElement() {
                blueprintSelection = pick.id
            }
        case .host:
            break
        }
    }

    private func presenceIcon(_ mode: AgentPresenceMode) -> String {
        switch mode {
        case .whisper: "waveform.path.ecg"
        case .coPilot: "sparkles"
        case .cockpit: "sidebar.right"
        }
    }

    private func presenceShortNote(_ mode: AgentPresenceMode) -> String {
        switch mode {
        case .whisper: "0 px idle · ⌘K summon"
        case .coPilot: "✦ fill + Tab diffs"
        case .cockpit: "⌘⇧A Side Panel"
        }
    }

    private func create(launchImmediately: Bool) async {
        creationError = nil
        let previousBannerID = model.banner?.id
        launchingAfterCreate = launchImmediately
        creating = true
        defer { creating = false }

        let resolvedBlueprint: HardwareFootprintPreset? = switch osFilter {
        case .host:
            nil
        case .random:
            selectedClaimedOs.map { HardwareFootprintPreset.randomCommon(for: $0) } ?? randomPreviewPreset
        case .macos, .windows, .android, .linux:
            HardwareFootprintPreset.all.first { $0.id == blueprintSelection }
                ?? presetsForActiveFamily.first
        }

        let created = await model.createProfile(
            name: name,
            color: color.isEmpty ? nil : color,
            proxyId: proxyId,
            homepage: homepage,
            identityId: identityId,
            hardwarePreset: resolvedBlueprint,
            agentPresence: agentPresence
        )
        guard let created else {
            creationError = model.banner?.id != previousBannerID && model.banner?.level == .failure
                ? model.banner?.text
                : "Could not create the profile. Check the server and try again."
            return
        }
        if launchImmediately {
            let preLaunchBannerID = model.banner?.id
            await model.launch(profileId: created.id, themed: defaultLaunchThemed)
            if model.banner?.id == preLaunchBannerID {
                model.banner = Banner(level: .failure, text: "The profile was created, but launch could not be requested. Refresh and try launching it again.")
            }
        }
        onDismiss()
    }
}
