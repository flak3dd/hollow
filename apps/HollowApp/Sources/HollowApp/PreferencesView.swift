//
//  PreferencesView.swift
//  Hollow
//
//  App-local preferences (UserDefaults / @AppStorage). Distinct from the
//  server-side Appearance skin: these gate client behaviour only.
//

import SwiftUI
import AppKit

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
    /// Legacy on/off light workspace switch. Read only to migrate an explicit
    /// earlier choice into `appearanceMode`; never written any more.
    static let lightColorScheme = "hollow.lightColorScheme"
    static let appearanceMode = "hollow.appearanceMode"
}

/// Which appearance the workspace uses. `.system` follows macOS (the default).
enum AppearanceMode: String, CaseIterable, Identifiable, Sendable {
    case system, light, dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: "Follow macOS"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    var icon: String {
        switch self {
        case .system: "circle.lefthalf.filled"
        case .light: "sun.max"
        case .dark: "moon.stars"
        }
    }

    /// The scheme to force, or nil to follow macOS.
    var colorScheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }

    /// The app-wide AppKit appearance, or nil to follow macOS.
    @MainActor var nsAppearance: NSAppearance? {
        switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }

    /// The `@AppStorage` default: an explicit choice made with the old light
    /// workspace switch is kept, otherwise follow macOS. Earlier versions
    /// forced dark unless that switch was turned on.
    static var storedDefault: String {
        storedDefault(in: .standard)
    }

    static func storedDefault(in defaults: UserDefaults) -> String {
        guard defaults.object(forKey: HollowPrefs.lightColorScheme) != nil else {
            return AppearanceMode.system.rawValue
        }
        return (defaults.bool(forKey: HollowPrefs.lightColorScheme) ? AppearanceMode.light : .dark).rawValue
    }

    static func from(_ raw: String) -> AppearanceMode {
        AppearanceMode(rawValue: raw) ?? .system
    }
}

struct PreferencesView: View {
    var model: AppModel? = nil
    @Environment(\.openURL) private var openURL
    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @AppStorage(HollowPrefs.autoStartServer) private var autoStartServer = true
    @AppStorage(HollowPrefs.visualEffects) private var visualEffectsRaw = VisualEffectsPref.full.rawValue
    @AppStorage(HollowPrefs.confirmQuitWhenLive) private var confirmQuitWhenLive = true
    @AppStorage(HollowPrefs.appearanceMode) private var appearanceModeRaw = AppearanceMode.storedDefault

    private var visualEffects: Binding<VisualEffectsPref> {
        Binding(
            get: { VisualEffectsPref(rawValue: visualEffectsRaw) ?? .full },
            set: { visualEffectsRaw = $0.rawValue }
        )
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Preferences")
                        .font(.system(.title, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("These settings apply to Hollow on this Mac.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if let model {
                    accountSection(model: model)
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Workspace")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            VStack(alignment: .leading, spacing: 6) {
                                HStack {
                                    Text("Appearance")
                                        .font(Typo.body)
                                        .foregroundStyle(Palette.text)
                                    Spacer(minLength: 12)
                                    Picker("Appearance", selection: $appearanceModeRaw) {
                                        ForEach(AppearanceMode.allCases) { mode in
                                            Text(mode.label).tag(mode.rawValue)
                                        }
                                    }
                                    .labelsHidden()
                                    .accessibilityLabel("Appearance")
                                    .frame(maxWidth: 150)
                                }
                                Text("Light or dark for Hollow’s own windows. Follow macOS switches with the system setting.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            Rectangle().fill(Palette.stroke).frame(height: 1)
                            VStack(alignment: .leading, spacing: 6) {
                                HStack {
                                    Text("Visual effects")
                                        .font(Typo.body)
                                        .foregroundStyle(Palette.text)
                                    Spacer(minLength: 12)
                                    Picker("Visual effects", selection: visualEffects) {
                                        ForEach(VisualEffectsPref.allCases) { pref in
                                            Text(pref.label).tag(pref)
                                        }
                                    }
                                    .labelsHidden()
                                    .accessibilityLabel("Visual effects")
                                    .frame(maxWidth: 150)
                                }
                                Text("Off pauses the background animation. The system Reduce Motion setting also reduces motion.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Startup and quit")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            preferenceToggle("Start server when Hollow opens", detail: "Turn this off to start the local API manually from Server.", value: $autoStartServer)
                            Rectangle().fill(Palette.stroke).frame(height: 1)
                            preferenceToggle("Confirm quit while browsers are live", detail: "Ask before quitting when browser sessions are still running.", value: $confirmQuitWhenLive)
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Browser launch")
                    Card {
                        preferenceToggle("Launch themed by default", detail: "The default launch action uses the panel & browser skin when enabled. A themed launch requires a compatible engine pinned in Hollow’s data root; you can still choose a launch mode from the menu.", value: $defaultLaunchThemed)
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Getting started")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            Text("Review the setup and first-run guidance again.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                            Button(model == nil ? "Show tour next time Hollow opens" : "Show getting-started tour") {
                                UserDefaults.standard.set(false, forKey: HollowPrefs.hasSeenFirstRunTour)
                                model?.presentFirstRunTour = true
                            }
                            .buttonStyle(SlabButtonStyle())
                            .help(model == nil ? "Show the tour the next time Hollow opens" : "Open the getting-started tour")
                        }
                    }
                }
            }
            .frame(maxWidth: 800, alignment: .leading)
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    @ViewBuilder
    private func accountSection(model: AppModel) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Account & Access Key")
            Card {
                if let session = model.licenseSession {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack(alignment: .center, spacing: 10) {
                            StatusDot(color: session.isActiveStatus ? Palette.live : Palette.failed, size: 7, glow: session.isActiveStatus)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(session.email)
                                        .font(Typo.body.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: session.status.uppercased(), tint: session.isActiveStatus ? Palette.live : Palette.failed)
                                    PillBadge(text: "\(session.keyPrefix)…", tint: Palette.accent)
                                }
                                Text(licenseDetailLine(session))
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer(minLength: 8)
                        }

                        HStack(spacing: 10) {
                            Button {
                                Task { await model.verifyStoredLicenseInBackground(interactive: true) }
                            } label: {
                                Label(
                                    model.verifyingLicense ? "Verifying…" : "Verify key",
                                    systemImage: "checkmark.shield"
                                )
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            .disabled(model.verifyingLicense)

                            Button {
                                openURL(LicenseClient.ordersURL)
                            } label: {
                                Label("Manage billing", systemImage: "arrow.up.right")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                            Spacer(minLength: 0)

                            Button {
                                Task { await model.signOutLicense() }
                            } label: {
                                Label("Sign out", systemImage: "rectangle.portrait.and.arrow.right")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }
                } else {
                    HStack(spacing: 10) {
                        Image(systemName: "key")
                            .font(.system(.body))
                            .foregroundStyle(Palette.textFaint)
                        Text("Not signed in. Enter your billing email and Hollow Access Key to activate this Mac.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Spacer(minLength: 8)
                        Button {
                            openURL(LicenseClient.subscribeURL)
                        } label: {
                            Label("Get Access Key", systemImage: "arrow.up.right")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                    }
                }
            }
        }
    }

    private func licenseDetailLine(_ session: LicenseSession) -> String {
        var parts: [String] = []
        if let end = session.currentPeriodEnd {
            let date = Date(timeIntervalSince1970: TimeInterval(end))
                .formatted(date: .abbreviated, time: .omitted)
            parts.append(session.cancelAtPeriodEnd ? "Access ends \(date)" : "Renews \(date)")
        }
        let verified = session.lastVerifiedAt.formatted(date: .abbreviated, time: .shortened)
        parts.append("Verified \(verified)")
        return parts.joined(separator: " · ")
    }

    private func preferenceToggle(_ title: String, detail: String, value: Binding<Bool>) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle(title, isOn: value)
                .toggleStyle(.switch)
                .tint(Palette.accent)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
            Text(detail)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
