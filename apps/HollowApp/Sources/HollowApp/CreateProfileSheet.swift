//
//  CreateProfileSheet.swift
//  Hollow
//
//  Create-profile dialog (C10): name, colour, optional proxy before POST.
//

import SwiftUI

struct CreateProfileSheet: View {
    @Bindable var model: AppModel
    var onDismiss: () -> Void

    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false

    @State private var name = ""
    @State private var color = "#4f8ef7"
    @State private var homepage = "about:blank"
    @State private var proxyId: String? = nil
    @State private var identityId: String? = nil
    @State private var blueprintSelection: String = "random"
    @State private var agentPresence: AgentPresenceMode = .whisper
    @State private var creating = false
    @State private var launchingAfterCreate = false
    @State private var creationError: String?
    @FocusState private var nameFocused: Bool

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa", "#f472b6",
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("New profile")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Set up a browser profile, then create it or launch it immediately.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer(minLength: 8)
                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(creating)
                .foregroundStyle(Palette.textDim)
                .help("Close new profile")
                .accessibilityLabel("Close new profile")
            }
            .padding(18)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 9) {
                        SectionLabel(text: "Profile")
                        Card {
                            VStack(alignment: .leading, spacing: 12) {
                                FieldRow(label: "Name") {
                                    MonoField(placeholder: "New profile", text: $name)
                                        .focused($nameFocused)
                                        .accessibilityLabel("Profile name")
                                }
                                Text("Leave the name blank to generate a unique name.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)

                                FieldRow(label: "Colour") {
                                    HStack(spacing: 8) {
                                        ColorPicker(
                                            "Profile colour",
                                            selection: Binding(
                                                get: { Color(hex: color) ?? .accentColor },
                                                set: { color = $0.hexString }
                                            ),
                                            supportsOpacity: false
                                        )
                                        .labelsHidden()
                                        .frame(width: 44)

                                        ForEach(Self.colorPresets, id: \.self) { swatch in
                                            let isSelected = color.lowercased() == swatch.lowercased()
                                            Button {
                                                color = swatch
                                            } label: {
                                                Circle()
                                                    .fill(Color(hex: swatch) ?? Palette.accent)
                                                    .frame(width: 18, height: 18)
                                                    .overlay(
                                                        Circle()
                                                            .strokeBorder(isSelected ? Palette.text : Palette.strokeStrong, lineWidth: isSelected ? 2 : 1)
                                                    )
                                                    .frame(width: 22, height: 26)
                                                    .contentShape(Rectangle())
                                            }
                                            .buttonStyle(.plain)
                                            .help("Select colour \(swatch)")
                                            .accessibilityLabel("Colour \(swatch)")
                                            .accessibilityAddTraits(isSelected ? [.isSelected] : [])
                                        }
                                    }
                                }
                                Text("Selected colour: \(color.uppercased())")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)

                                FieldRow(label: "Homepage") {
                                    MonoField(placeholder: "about:blank", text: $homepage)
                                        .accessibilityLabel("Homepage")
                                        .accessibilityHint("Leave blank for no custom homepage.")
                                }
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: 9) {
                        SectionLabel(text: "Network & identity")
                        Card {
                            VStack(alignment: .leading, spacing: 12) {
                                FieldRow(label: "Proxy") {
                                    Picker("Proxy", selection: $proxyId) {
                                        Text("None — connect directly").tag(String?.none)
                                        ForEach(model.proxies) { proxy in
                                            Text(proxy.name).tag(String?.some(proxy.id))
                                        }
                                    }
                                    .labelsHidden()
                                    .tint(Palette.accent)
                                }
                                FieldRow(label: "Geo identity") {
                                    Picker("Geo identity", selection: $identityId) {
                                        Text("None").tag(String?.none)
                                        ForEach(model.identities) { identity in
                                            Text("\(identity.timezone) · \(identity.language)").tag(String?.some(identity.id))
                                        }
                                    }
                                    .labelsHidden()
                                    .tint(Palette.accent)
                                }
                                Text("A proxy selection configures the profile; it does not test the connection.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: 9) {
                        SectionLabel(text: "Browser footprint")
                        Card {
                            VStack(alignment: .leading, spacing: 10) {
                                FieldRow(label: "Footprint") {
                                    Picker("Footprint", selection: $blueprintSelection) {
                                        Text("Common crowd (recommended)").tag("random")
                                        Text("Host hardware (unmodified)").tag("host")
                                        Divider()
                                        Section("macOS (15 Apple Silicon Blueprints)") {
                                            ForEach(HardwareFootprintPreset.macosPresets) { preset in
                                                Text("macOS · \(preset.name) (\(preset.windowWidth)×\(preset.windowHeight))").tag(preset.id)
                                            }
                                        }
                                        Divider()
                                        Section("Windows (15 Desktop & Laptop Blueprints)") {
                                            ForEach(HardwareFootprintPreset.windowsPresets) { preset in
                                                Text("Windows · \(preset.name) (\(preset.windowWidth)×\(preset.windowHeight))").tag(preset.id)
                                            }
                                        }
                                        Divider()
                                        Section("Mobile (15 Android Devices)") {
                                            ForEach(HardwareFootprintPreset.mobilePresets) { preset in
                                                Text("Android · \(preset.name) (\(preset.windowWidth)×\(preset.windowHeight))").tag(preset.id)
                                            }
                                        }
                                        Divider()
                                        Section("Linux") {
                                            ForEach(HardwareFootprintPreset.linuxPresets) { preset in
                                                Text("Linux · \(preset.name) (\(preset.windowWidth)×\(preset.windowHeight))").tag(preset.id)
                                            }
                                        }
                                    }
                                    .labelsHidden()
                                    .tint(Palette.accent)
                                }
                                FieldRow(label: "Presence") {
                                    Picker("Agent presence", selection: $agentPresence) {
                                        ForEach(AgentPresenceMode.allCases, id: \.self) { mode in
                                            Text(mode.label).tag(mode)
                                        }
                                    }
                                    .labelsHidden()
                                    .pickerStyle(.segmented)
                                }
                                Text(agentPresence.subtitle)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }
                    }
                }
                .padding(18)
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            Rectangle().fill(Palette.stroke).frame(height: 1)
            VStack(alignment: .leading, spacing: 10) {
                if creating {
                    HStack(spacing: 7) {
                        ProgressView().controlSize(.small)
                        Text(launchingAfterCreate ? "Creating and launching profile…" : "Creating profile…")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                } else if !model.serverState.isRunning {
                    Label("Start the server to create a profile.", systemImage: "exclamationmark.circle")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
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
            .padding(18)
        }
        .frame(minWidth: 460, idealWidth: 520, maxWidth: 560, minHeight: 440, idealHeight: 600, maxHeight: 650)
        .background(Palette.panel)
        .environment(\.colorScheme, lightColorScheme ? .light : .dark)
        .onAppear { nameFocused = true }
    }

    private func create(launchImmediately: Bool) async {
        creationError = nil
        let previousBannerID = model.banner?.id
        launchingAfterCreate = launchImmediately
        creating = true
        defer { creating = false }
        let selectedClaimedOs: ClaimedOs? = identityId.flatMap { id in
            model.identities.first(where: { $0.id == id })?.claimedOs
        }
        let resolvedBlueprint: HardwareFootprintPreset? = switch blueprintSelection {
        case "host":
            nil
        case "random":
            HardwareFootprintPreset.randomCommon(for: selectedClaimedOs)
        default:
            HardwareFootprintPreset.all.first { $0.id == blueprintSelection }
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
