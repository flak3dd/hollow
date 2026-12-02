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

    @State private var licenseKeyInput: String = ""
    @State private var storedLicense: StoredLicenseSession? = nil
    @State private var isVerifyingLicense = false
    @State private var licenseStatusMessage: String? = nil
    @State private var isCheckingUpdates = false
    @State private var updateStatusMessage: String? = nil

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
                        .font(.system(size: 21, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("These settings apply to Hollow on this Mac. Appearance separately controls the web panel and themed browser skin.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Workspace")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            preferenceToggle("Use light workspace", detail: "Switch Hollow between its light and dark workspace surfaces. This does not change the panel or browser skin.", value: $lightColorScheme)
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
                                Text("Controls tactical status-lamp glow pulses and spring motion across the studio. System Reduce Motion is always respected.")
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
                        preferenceToggle("Launch themed by default", detail: "The default launch action uses the Appearance skin when enabled. A themed launch requires a compatible engine pinned in Hollow’s data root; you can still choose a launch mode from the menu.", value: $defaultLaunchThemed)
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "License & updates")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            licenseSection
                            Rectangle().fill(Palette.stroke).frame(height: 1)
                            updatesSection
                        }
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
        .onAppear {
            loadLicenseSession()
        }
    }

    private var licenseSessionURL: URL {
        if let root = model?.server.dataRoot {
            return root.appending(path: "license-session.json")
        }
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appending(path: "Library/Application Support")
        return appSupport.appending(path: "Hollow/license-session.json")
    }

    private var currentVersionString: String {
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "0.1.0"
    }

    private var licenseSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("Subscription license")
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)
                if let session = storedLicense {
                    PillBadge(
                        text: "\(session.tier.uppercased()) · \(session.status.uppercased())",
                        tint: session.valid ? Palette.live : Palette.starting
                    )
                } else {
                    PillBadge(text: "COMMUNITY / LOCAL", tint: Palette.textDim)
                }
                Spacer()
            }
            HStack(spacing: 8) {
                MonoField(placeholder: "hlw_lic_...", text: $licenseKeyInput)
                    .frame(maxWidth: 360)
                    .accessibilityLabel("License key")
                Button {
                    Task { await verifyLicenseKey() }
                } label: {
                    Label(isVerifyingLicense ? "Verifying…" : "Verify key", systemImage: "checkmark.seal")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(isVerifyingLicense || licenseKeyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                if storedLicense != nil {
                    Button("Clear") {
                        storedLicense = nil
                        licenseKeyInput = ""
                        licenseStatusMessage = "Removed stored license key."
                        try? FileManager.default.removeItem(at: licenseSessionURL)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                }
            }
            if let msg = licenseStatusMessage {
                Text(msg)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Text("Enter a Hollow Pro or Team license key (hlw_lic_...) to bind subscription entitlements on this Mac.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var updatesSection: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Hollow v\(currentVersionString)")
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)
                Text(updateStatusMessage ?? "Checks the signed release feed for notarized macOS builds.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 12)
            Button {
                Task { await checkForUpdates() }
            } label: {
                Label(isCheckingUpdates ? "Checking…" : "Check for updates", systemImage: "arrow.triangle.2.circlepath")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
            .disabled(isCheckingUpdates)
        }
    }

    private func loadLicenseSession() {
        guard let data = try? Data(contentsOf: licenseSessionURL),
              let session = try? JSONDecoder().decode(StoredLicenseSession.self, from: data) else {
            return
        }
        storedLicense = session
        licenseKeyInput = session.maskedKey
    }

    private func saveLicenseSession(_ session: StoredLicenseSession) {
        let dir = licenseSessionURL.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(session) {
            try? data.write(to: licenseSessionURL, options: .atomic)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: licenseSessionURL.path)
        }
    }

    @MainActor
    private func verifyLicenseKey() async {
        let key = licenseKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard key.hasPrefix("hlw_lic_"), key.count >= 20 else {
            licenseStatusMessage = "License keys begin with hlw_lic_ followed by your subscription token."
            return
        }
        isVerifyingLicense = true
        defer { isVerifyingLicense = false }

        let endpoint = ProcessInfo.processInfo.environment["HOLLOW_LICENSE_URL"] ?? "https://hollow.dev/api/license/verify"
        guard let url = URL(string: endpoint) else {
            licenseStatusMessage = "Invalid HOLLOW_LICENSE_URL."
            return
        }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.timeoutInterval = 8
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let payload = ["licenseKey": key, "appVersion": currentVersionString]
        req.httpBody = try? JSONSerialization.data(withJSONObject: payload)

        do {
            let (data, response) = try await URLSession.shared.data(for: req)
            if let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode),
               let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                let valid = (json["valid"] as? Bool) ?? false
                let tier = (json["tier"] as? String) ?? "pro"
                let status = (json["status"] as? String) ?? (valid ? "active" : "invalid")
                let masked = (json["maskedKey"] as? String) ?? Self.maskKey(key)
                if valid {
                    let session = StoredLicenseSession(
                        maskedKey: masked,
                        tier: tier,
                        status: status,
                        valid: true,
                        verifiedAt: ISO8601DateFormatter().string(from: Date())
                    )
                    storedLicense = session
                    licenseKeyInput = masked
                    saveLicenseSession(session)
                    licenseStatusMessage = "Verified \(tier.uppercased()) license (\(status))."
                } else {
                    let reason = (json["reason"] as? String) ?? "unrecognized_or_inactive"
                    licenseStatusMessage = "License check rejected key (\(reason))."
                }
            } else {
                licenseStatusMessage = "License server returned an unexpected response."
            }
        } catch {
            licenseStatusMessage = "Could not reach license server (\(error.localizedDescription))."
        }
    }

    @MainActor
    private func checkForUpdates() async {
        isCheckingUpdates = true
        defer { isCheckingUpdates = false }
        let endpoint = ProcessInfo.processInfo.environment["HOLLOW_RELEASES_URL"] ?? "https://hollow.dev/api/releases/latest"
        guard let url = URL(string: endpoint) else {
            updateStatusMessage = "Invalid HOLLOW_RELEASES_URL."
            return
        }
        var req = URLRequest(url: url)
        req.timeoutInterval = 8
        do {
            let (data, response) = try await URLSession.shared.data(for: req)
            if let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode),
               let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let latest = json["version"] as? String {
                if latest == currentVersionString {
                    updateStatusMessage = "Hollow v\(currentVersionString) is up to date."
                } else {
                    updateStatusMessage = "Update available: v\(latest) (installed: v\(currentVersionString))."
                }
            } else {
                updateStatusMessage = "Could not read release feed."
            }
        } catch {
            updateStatusMessage = "Release feed unreachable (\(error.localizedDescription))."
        }
    }

    private static func maskKey(_ key: String) -> String {
        guard key.count > 14 else { return "hlw_lic_****" }
        return "\(key.prefix(12))…\(key.suffix(4))"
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

private struct StoredLicenseSession: Codable, Equatable {
    let maskedKey: String
    let tier: String
    let status: String
    let valid: Bool
    let verifiedAt: String
}
