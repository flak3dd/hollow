//
//  AppearanceView.swift
//  Hollow
//
//  Panel skin and generated browser theme extension.
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct AppearanceView: View {
    @Bindable var model: AppModel
    @State private var draft: Skin = .default
    @State private var loaded = false
    @State private var pinnedEngine: String?
    @State private var engineStatus: InstalledEngineStatus?
    @State private var localCfT: (bundle: URL, version: String)?
    @State private var installingEngine = false

    init(model: AppModel, initialPinnedEngine: String? = nil) {
        self.model = model
        self._pinnedEngine = State(initialValue: initialPinnedEngine)
    }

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

                themedEngineCard

                HarnessSettingsCard(model: model, includeBYOMProviderCard: false)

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
        .onAppear {
            refreshEngineState()
        }
        .task(id: model.skin) {
            // Seed from the server, but not on every keystroke: the draft is the
            // user's, and Apply is what writes it.
            guard loaded || model.serverState.isRunning else { return }
            draft = model.skin
            loaded = true
        }
    }

    private var themedEngineCard: some View {
        let activePinned = pinnedEngine ?? engineStatus?.pinnedVersion
        let activeHollow = engineStatus?.pinnedHollowManifest
        let isHollowPinned = activeHollow != nil

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Browser engines — Hollow Fork & Chrome for Testing")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .center, spacing: 8) {
                        StatusDot(
                            color: isHollowPinned ? Palette.live : (activePinned != nil ? Palette.accent : Palette.starting),
                            size: 8,
                            glow: activePinned != nil
                        )
                        if let manifest = activeHollow, let version = activePinned {
                            Text("Pinned Hollow Engine \(version)")
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                            Spacer(minLength: 6)
                            Text("Native C++ · Schema v\(manifest.specSchema)")
                                .font(Typo.micro)
                                .foregroundStyle(Palette.liveInk)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Palette.live.opacity(0.14))
                                .clipShape(Capsule())
                        } else if let version = activePinned {
                            Text("Pinned Chrome for Testing \(version)")
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                            Spacer(minLength: 6)
                            Text("CDP Overrides")
                                .font(Typo.micro)
                                .foregroundStyle(Palette.accentInk)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Palette.accent.opacity(0.14))
                                .clipShape(Capsule())
                        } else {
                            Text("No vendored engine pinned")
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                        }
                    }

                    Text("When installed under \(model.server.dataRoot.appendingPathComponent("engines").path), profiles using Auto or Hollow Engine apply identity and hardware specs natively inside C++/Blink before any page script executes.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)

                    if let status = engineStatus,
                       status.hasHollowInstalled || !status.installedStockVersions.isEmpty
                    {
                        HStack(spacing: 6) {
                            ForEach(status.installedHollowVersions) { item in
                                let isCurrent = item.version == activePinned
                                Button {
                                    pinExistingVersion(item.version)
                                } label: {
                                    Text(isCurrent ? "✓ \(item.version)" : "Use \(item.version)")
                                        .font(Typo.micro)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: isCurrent, compact: true))
                                .disabled(installingEngine || isCurrent)
                            }
                            ForEach(status.installedStockVersions, id: \.self) { ver in
                                let isCurrent = ver == activePinned
                                Button {
                                    pinExistingVersion(ver)
                                } label: {
                                    Text(isCurrent ? "✓ CfT \(ver)" : "Use CfT \(ver)")
                                        .font(Typo.micro)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: isCurrent, compact: true))
                                .disabled(installingEngine || isCurrent)
                            }
                        }
                    }

                    HStack(spacing: 9) {
                        if let localHollow = engineStatus?.localHollowSource, !isHollowPinned {
                            Button(installingEngine ? "Installing…" : "Install local Hollow Engine") {
                                installHollowFromURL(localHollow)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                            .disabled(installingEngine)
                        }

                        Button(installingEngine ? "Importing…" : "Import Hollow Engine…") {
                            pickAndInstallHollowArchive()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: !isHollowPinned && engineStatus?.localHollowSource == nil))
                        .disabled(installingEngine)

                        if let local = localCfT, activePinned != local.version {
                            Button(installingEngine ? "Pinning…" : "Pin Chrome for Testing (\(local.version))") {
                                pinLocalEngine(local)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: false))
                            .disabled(installingEngine)
                        }

                        Button(installingEngine ? "Installing…" : (activePinned == nil ? "Download Chrome for Testing" : "Update Chrome for Testing")) {
                            downloadEngine()
                        }
                        .buttonStyle(SlabButtonStyle())
                        .disabled(installingEngine)

                        Button("Reveal engines folder") {
                            ThemedEngineInstaller.revealEnginesFolder(in: model.server.dataRoot)
                        }
                        .buttonStyle(SlabButtonStyle())
                    }
                }
            }
        }
    }

    private func refreshEngineState() {
        let status = ThemedEngineInstaller.inspectEngineStatus(in: model.server.dataRoot)
        engineStatus = status
        if let diskPin = status.pinnedVersion {
            pinnedEngine = diskPin
        }
        localCfT = ThemedEngineInstaller.localChromeForTestingBundle()
    }

    private func pinExistingVersion(_ version: String) {
        installingEngine = true
        let root = model.server.dataRoot
        Task {
            defer {
                installingEngine = false
                refreshEngineState()
            }
            do {
                try await Task.detached(priority: .userInitiated) {
                    try ThemedEngineInstaller.pinInstalledVersion(version, in: root)
                }.value
                model.banner = Banner(
                    level: .success,
                    text: "Pinned engine \(version). Stop any running profile to launch with it."
                )
            } catch {
                model.banner = Banner(level: .failure, text: error.localizedDescription)
            }
        }
    }

    private func pickAndInstallHollowArchive() {
        let panel = NSOpenPanel()
        panel.title = "Select Hollow Engine Archive or App Bundle"
        panel.message = "Choose a packaged hollow-engine-mac-arm64.zip archive or Hollow Chromium.app bundle."
        panel.allowedContentTypes = [.zip, .gzip, .applicationBundle]
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        installHollowFromURL(url)
    }

    private func installHollowFromURL(_ url: URL) {
        installingEngine = true
        let root = model.server.dataRoot
        Task {
            defer {
                installingEngine = false
                refreshEngineState()
            }
            do {
                let (version, manifest) = try await Task.detached(priority: .userInitiated) {
                    try ThemedEngineInstaller.installHollowArchive(url, into: root)
                }.value
                model.banner = Banner(
                    level: .success,
                    text: "Installed and pinned Hollow Engine \(version) (schema v\(manifest.specSchema))."
                )
            } catch {
                model.banner = Banner(level: .failure, text: error.localizedDescription)
            }
        }
    }

    private func pinLocalEngine(_ local: (bundle: URL, version: String)) {
        installingEngine = true
        let root = model.server.dataRoot
        Task {
            defer {
                installingEngine = false
                refreshEngineState()
            }
            do {
                let version = try await Task.detached(priority: .userInitiated) {
                    try ThemedEngineInstaller.installBundle(local.bundle, version: local.version, into: root)
                }.value
                model.banner = Banner(
                    level: .success,
                    text: "Pinned Chrome for Testing \(version). Stop any running profile and click Launch themed."
                )
            } catch {
                model.banner = Banner(level: .failure, text: error.localizedDescription)
            }
        }
    }

    private func downloadEngine() {
        installingEngine = true
        let root = model.server.dataRoot
        Task {
            defer {
                installingEngine = false
                refreshEngineState()
            }
            do {
                let version = try await ThemedEngineInstaller.downloadAndInstallLatest(into: root)
                model.banner = Banner(
                    level: .success,
                    text: "Downloaded and pinned Chrome for Testing \(version). Stop any running profile and click Launch themed."
                )
            } catch {
                model.banner = Banner(level: .failure, text: error.localizedDescription)
            }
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
