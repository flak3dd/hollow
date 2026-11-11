//
//  PreferencesView.swift
//  Hollow
//
//  App-local preferences (UserDefaults / @AppStorage). Distinct from the
//  server-side Appearance skin: these gate client behaviour only.
//

import SwiftUI

enum VisualEffectsPref: String, CaseIterable, Identifiable {
    case full
    case reduce
    case off

    var id: String { rawValue }

    var label: String {
        switch self {
        case .full: "Full"
        case .reduce: "Reduce"
        case .off: "Off"
        }
    }
}

enum HollowPrefs {
    static let defaultLaunchThemed = "hollow.defaultLaunchThemed"
    static let autoStartServer = "hollow.autoStartServer"
    static let visualEffects = "hollow.visualEffects"
    static let confirmQuitWhenLive = "hollow.confirmQuitWhenLive"
    static let hasSeenFirstRunTour = "hollow.hasSeenFirstRunTour"
    static let lightColorScheme = "hollow.lightColorScheme"
}

struct PreferencesView: View {
    var model: AppModel? = nil
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @AppStorage(HollowPrefs.autoStartServer) private var autoStartServer = true
    @AppStorage(HollowPrefs.visualEffects) private var visualEffectsRaw = VisualEffectsPref.full.rawValue
    @AppStorage(HollowPrefs.confirmQuitWhenLive) private var confirmQuitWhenLive = true
    @AppStorage(HollowPrefs.lightColorScheme) private var lightColorScheme = false

    private var visualEffects: Binding<VisualEffectsPref> {
        Binding(
            get: { VisualEffectsPref(rawValue: visualEffectsRaw) ?? .full },
            set: { visualEffectsRaw = $0.rawValue }
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SectionLabel(text: "Preferences")
            Text("These settings stay on this Mac. Panel/browser skin lives under Appearance.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Card {
                        VStack(alignment: .leading, spacing: 12) {
                            Toggle("Daylight surface theme (lighter workspace shades)", isOn: $lightColorScheme)
                                .toggleStyle(.switch)
                                .tint(Palette.accent)
                                .font(Typo.body)
                                .foregroundStyle(Palette.textDim)
                            Text("Switch between the elevated Slate-Blue workspace and the bright Daylight Pearl workspace. You can also toggle this anytime in the top status bar.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)

                            Rectangle().fill(Palette.stroke).frame(height: 1)

                            Toggle("Launch themed by default", isOn: $defaultLaunchThemed)
                                .toggleStyle(.switch)
                                .tint(Palette.accent)
                                .font(Typo.body)
                                .foregroundStyle(Palette.textDim)
                            Text("When on, the plain Launch control uses the Appearance skin extension. You can still pick Launch / Launch themed from the menu.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)

                            Toggle("Start server when Hollow opens", isOn: $autoStartServer)
                                .toggleStyle(.switch)
                                .tint(Palette.accent)
                                .font(Typo.body)
                                .foregroundStyle(Palette.textDim)

                            Toggle("Confirm quit while browsers are live", isOn: $confirmQuitWhenLive)
                                .toggleStyle(.switch)
                                .tint(Palette.accent)
                                .font(Typo.body)
                                .foregroundStyle(Palette.textDim)

                            FieldRow(label: "Effects") {
                                Picker("Effects", selection: visualEffects) {
                                    ForEach(VisualEffectsPref.allCases) { pref in
                                        Text(pref.label).tag(pref)
                                    }
                                }
                                .labelsHidden()
                                .tint(Palette.accent)
                                .frame(maxWidth: 180)
                            }
                            Text("Off pauses the Matrix rain background. Reduce Motion in System Settings also damps motion.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)

                            Button("Show getting-started tour again") {
                                UserDefaults.standard.set(false, forKey: HollowPrefs.hasSeenFirstRunTour)
                                model?.presentFirstRunTour = true
                            }
                            .buttonStyle(SlabButtonStyle())
                            .help("Opens the getting-started tour immediately")
                        }
                    }
                }
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}
