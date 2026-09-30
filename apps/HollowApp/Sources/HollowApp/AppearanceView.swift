//
//  AppearanceView.swift
//  Hollow
//
//  Panel skin. Changes apply to the HTML panel and regenerate the browser
//  theme extension, so both stay in step — the server derives the extension
//  from this same record rather than letting the two be written separately.
//

import SwiftUI

struct AppearanceView: View {
    @Bindable var model: AppModel
    @State private var draft: Skin = .default
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SectionLabel(text: "Appearance", trailing: "panel + browser theme")
            Text("Apply updates the HTML panel immediately. Use Profile → Launch themed (or enable Preferences → Launch themed by default) so a running browser loads this skin as an engine extension.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .fixedSize(horizontal: false, vertical: true)

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    preview

                    VStack(alignment: .leading, spacing: 12) {
                        SectionLabel(text: "Skin")
                        Card {
                            VStack(alignment: .leading, spacing: 13) {
                                FieldRow(label: "Theme") {
                                    segmented(Theme.allCases, selected: $draft.theme)
                                }
                                FieldRow(label: "Accent") {
                                    segmented(Accent.allCases, selected: $draft.accent)
                                }
                                FieldRow(label: "Corners") {
                                    segmented(Radius.allCases, selected: $draft.radius)
                                }
                                FieldRow(label: "Density") {
                                    segmented(Density.allCases, selected: $draft.density)
                                }

                                Rectangle().fill(Palette.stroke).frame(height: 1)

                                HStack(spacing: 9) {
                                    Button {
                                        Task { await model.setSkin(draft) }
                                    } label: {
                                        Text("Apply")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                                    .keyboardShortcut(.defaultAction)
                                    .disabled(!model.serverState.isRunning)

                                    if draft != model.skin {
                                        Button {
                                            draft = model.skin
                                        } label: {
                                            Text("Revert")
                                        }
                                        .buttonStyle(SlabButtonStyle())
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .task(id: model.skin) {
            // Seed from the server, but not on every keystroke: the draft is the
            // user's, and Apply is what writes it.
            guard loaded || model.serverState.isRunning else { return }
            draft = model.skin
            loaded = true
        }
    }

    // MARK: - Segmented controls

    /// A row of choices, over the raw values the server stores.
    ///
    /// Generic over the enum rather than written four times: all four skin
    /// enums are `RawRepresentable` with `String` values, and the caption is
    /// the capitalised raw value, which is already what the panel shows.
    private func segmented<T: Hashable & RawRepresentable>(
        _ options: [T],
        selected: Binding<T>
    ) -> some View where T.RawValue == String {
        HStack(spacing: 5) {
            ForEach(options, id: \.self) { option in
                let isOn = option == selected.wrappedValue
                Button {
                    selected.wrappedValue = option
                } label: {
                    Text(option.rawValue.capitalized)
                        .font(Typo.small)
                        .foregroundStyle(isOn ? Palette.void : Palette.textDim)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(isOn ? Palette.accent : Color.white.opacity(0.05))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(isOn ? .clear : Palette.stroke, lineWidth: 1)
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Spacer()
        }
    }

    // MARK: - Preview

    private var preview: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Preview")
            Card {
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(accentColor)
                        .frame(width: 22, height: 22)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Sample profile")
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        Text(draft.theme.rawValue.capitalized + " · " + draft.accent.rawValue)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    Spacer()
                    Text("Apply")
                        .font(Typo.small)
                        .foregroundStyle(Palette.void)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 5)
                        .background(accentColor)
                        .clipShape(RoundedRectangle(cornerRadius: radiusValue, style: .continuous))
                }
            }
        }
    }

    /// The accent swatch, in the same order the CSS uses so the preview cannot
    /// disagree with the panel.
    private var accentColor: Color {
        switch draft.accent {
        case .indigo: Color(red: 0.486, green: 0.545, blue: 0.965)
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
