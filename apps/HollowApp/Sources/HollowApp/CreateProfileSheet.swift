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

    @State private var name = ""
    @State private var color = "#adb1eb"
    @State private var homepage = "https://amiunique.org/"
    @State private var proxyId: String? = nil
    @State private var creating = false
    @FocusState private var nameFocused: Bool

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
                Text("Choose a name and optional proxy. You can attach identity and persona after create.")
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
                            HStack(spacing: 9) {
                                ColorPicker(
                                    "",
                                    selection: Binding(
                                        get: { Color(hex: color) ?? .accentColor },
                                        set: { color = $0.hexString }
                                    ),
                                    supportsOpacity: false
                                )
                                .labelsHidden()
                                .frame(width: 60)
                                Text(color.uppercased())
                                    .font(Typo.mono)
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
                    }
                }
            }
            .padding(18)

            Spacer(minLength: 0)

            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack {
                Spacer()
                Button("Cancel") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button {
                    Task { await create() }
                } label: {
                    if creating {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("Create")
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(creating || !model.serverState.isRunning)
                .keyboardShortcut(.defaultAction)
            }
            .padding(18)
        }
        .frame(width: 440, height: 410)
        .background(Palette.panel)
        .environment(\.colorScheme, .dark)
        .onAppear { nameFocused = true }
    }

    private func create() async {
        creating = true
        defer { creating = false }
        await model.createProfile(
            name: name,
            color: color.isEmpty ? nil : color,
            proxyId: proxyId,
            homepage: homepage
        )
        onDismiss()
    }
}
