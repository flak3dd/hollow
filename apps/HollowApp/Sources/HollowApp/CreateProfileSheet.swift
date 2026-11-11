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
    @State private var homepage = "https://amiunique.org/"
    @State private var proxyId: String? = nil
    @State private var identityId: String? = nil
    @State private var blueprintSelection: String = "random"
    @State private var creating = false
    @FocusState private var nameFocused: Bool

    private static let colorPresets = [
        "#4f8ef7", "#38e09b", "#ffc43d", "#ff6b6b", "#a78bfa", "#f472b6",
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("New profile")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Spacer()
                Button {
                    onDismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close")
            }
            .padding(18)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            VStack(alignment: .leading, spacing: 14) {
                Text("Choose a name and optional proxy and geo identity.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)

                Card {
                    VStack(alignment: .leading, spacing: 11) {
                        FieldRow(label: "Name") {
                            MonoField(placeholder: "Work", text: $name)
                                .frame(maxWidth: 320)
                                .focused($nameFocused)
                        }
                        FieldRow(label: "Colour") {
                            HStack(spacing: 8) {
                                ColorPicker(
                                    "",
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
                                            .frame(width: 16, height: 16)
                                            .overlay(
                                                Circle()
                                                    .strokeBorder(isSelected ? Palette.text : Palette.strokeStrong, lineWidth: isSelected ? 2 : 1)
                                            )
                                    }
                                    .buttonStyle(.plain)
                                    .help("Select \(swatch)")
                                }

                                Text(color.uppercased())
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }
                        FieldRow(label: "Homepage") {
                            MonoField(placeholder: "https://amiunique.org/", text: $homepage)
                                .frame(maxWidth: 320)
                        }
                        FieldRow(label: "Proxy") {
                            Picker("Proxy", selection: $proxyId) {
                                Text("None").tag(String?.none)
                                ForEach(model.proxies) { proxy in
                                    Text(proxy.name).tag(String?.some(proxy.id))
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 320)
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
                            .frame(maxWidth: 320)
                        }
                        FieldRow(label: "Footprint") {
                            Picker("Footprint", selection: $blueprintSelection) {
                                Text("Common Crowd Fingerprint (Recommended)").tag("random")
                                Text("Host Hardware (Unmodified)").tag("host")
                                Divider()
                                ForEach(HardwareFootprintPreset.all) { preset in
                                    Text("\(preset.platform) · \(preset.name)").tag(preset.id)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 320)
                        }
                    }
                }
            }
            .padding(18)

            Spacer(minLength: 0)

            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack(spacing: 8) {
                Spacer()
                Button("Cancel") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)

                Button {
                    Task { await create(launchImmediately: false) }
                } label: {
                    Text("Create")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .disabled(creating || !model.serverState.isRunning)

                Button {
                    Task { await create(launchImmediately: true) }
                } label: {
                    if creating {
                        ProgressView().controlSize(.small)
                    } else {
                        Label("Create & Launch", systemImage: "play.fill")
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                .disabled(creating || !model.serverState.isRunning)
                .keyboardShortcut(.defaultAction)
            }
            .padding(18)
        }
        .frame(width: 460, height: 515)
        .background(Palette.panel)
        .environment(\.colorScheme, lightColorScheme ? .light : .dark)
        .onAppear { nameFocused = true }
    }

    private func create(launchImmediately: Bool) async {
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
        await model.createProfile(
            name: name,
            color: color.isEmpty ? nil : color,
            proxyId: proxyId,
            homepage: homepage,
            identityId: identityId,
            hardwarePreset: resolvedBlueprint
        )
        if launchImmediately, let createdId = model.selectedProfileId {
            await model.launch(profileId: createdId, themed: defaultLaunchThemed)
        }
        onDismiss()
    }
}
