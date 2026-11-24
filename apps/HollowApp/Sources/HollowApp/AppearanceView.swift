//
//  AppearanceView.swift
//  Hollow
//
//  Panel skin and generated browser theme extension.
//

import SwiftUI

struct AppearanceView: View {
    @Bindable var model: AppModel
    @State private var draft: Skin = .default
    @State private var loaded = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Panel & browser skin")
                        .font(.system(.title, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Choose a skin for the web panel and themed browser launches. Hollow’s own light and dark mode is under Preferences › Appearance.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Skin")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            skinPicker("Theme", options: Theme.allCases, selected: $draft.theme)
                            skinPicker("Accent", options: Accent.allCases, selected: $draft.accent)
                            skinPicker("Corners", options: Radius.allCases, selected: $draft.radius)
                            skinPicker("Density", options: Density.allCases, selected: $draft.density)

                            Rectangle().fill(Palette.stroke).frame(height: 1)

                            if !model.serverState.isRunning {
                                Text("Start the server to load and apply appearance settings.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            } else if draft != model.skin {
                                Text("Unsaved changes")
                                    .font(Typo.small.weight(.medium))
                                    .foregroundStyle(Palette.text)
                            } else {
                                Text("No local changes")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }

                            HStack(spacing: 9) {
                                Button("Apply skin") {
                                    Task { await model.setSkin(draft) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                                .keyboardShortcut(.defaultAction)
                                .disabled(!model.serverState.isRunning)

                                if draft != model.skin {
                                    Button("Revert changes") {
                                        draft = model.skin
                                    }
                                    .buttonStyle(SlabButtonStyle())
                                }
                            }
                        }
                    }
                }

                preview

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "How it applies")
                    Card {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Apply saves the skin for the web panel. To use it in a browser, launch the profile with Launch themed; a browser already running must be relaunched.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                            Text("Themed launch requires a compatible engine pinned in Hollow’s data root. Theme and accent affect the browser; corners and density apply to the panel only. See Help for setup notes.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
            .frame(maxWidth: 800, alignment: .leading)
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .task(id: model.skin) {
            // Seed from the server, but not on every keystroke: the draft is the
            // user's, and Apply is what writes it.
            guard loaded || model.serverState.isRunning else { return }
            draft = model.skin
            loaded = true
        }
    }

    /// Native menu pickers provide keyboard and accessibility selection semantics
    /// and remain usable when the detail pane is narrow.
    private func skinPicker<T: Hashable & RawRepresentable>(
        _ label: String,
        options: [T],
        selected: Binding<T>
    ) -> some View where T.RawValue == String {
        HStack(alignment: .center, spacing: 12) {
            Text(label)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
            Spacer(minLength: 12)
            Picker(label, selection: selected) {
                ForEach(options, id: \.self) { option in
                    Text(Self.displayName(option.rawValue)).tag(option)
                }
            }
            .labelsHidden()
            .accessibilityLabel(label)
            .pickerStyle(.menu)
            .frame(maxWidth: 200)
        }
    }

    private var preview: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Preview", trailing: "illustrative")
            Card {
                HStack(spacing: 12) {
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(accentColor)
                        .frame(width: 26, height: 26)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Sample profile")
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        Text("\(draft.theme.rawValue.capitalized) theme · \(Self.displayName(draft.accent.rawValue)) accent")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 0)
                    Text("Sample")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Color.black.opacity(0.85))
                        .padding(.horizontal, 12)
                        .padding(.vertical, 5)
                        .background(accentColor)
                        .clipShape(RoundedRectangle(cornerRadius: radiusValue, style: .continuous))
                        .accessibilityLabel("Sample shape: \(draft.radius.rawValue)")
                }
            }
            Text("This sample illustrates accent and corners, not the complete panel or browser.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    /// "indigo" is the wire name of the shared Hollow accent, so it is shown as
    /// Hollow blue; every other option shows its own name.
    static func displayName(_ raw: String) -> String {
        raw == Accent.indigo.rawValue ? "Hollow blue" : raw.capitalized
    }

    private var accentColor: Color {
        switch draft.accent {
        // The shared Hollow accent (design/tokens.json), wire name "indigo".
        case .indigo: Palette.accent
        case .teal: Color(red: 0.157, green: 0.702, blue: 0.702)
        case .amber: Color(red: 0.910, green: 0.678, blue: 0.259)
        case .rose: Color(red: 0.918, green: 0.443, blue: 0.518)
        case .moss: Color(red: 0.435, green: 0.655, blue: 0.443)
        case .slate: Color(red: 0.478, green: 0.545, blue: 0.616)
        }
    }

    private var radiusValue: CGFloat {
        switch draft.radius {
        case .sharp: 0
        case .rounded: 6
        case .pill: 999
        }
    }
}
