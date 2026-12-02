//
//  FleetView.swift
//  HollowiOS
//
//  Tab 1: Calm Fleet overview unifying Paired Desktop profiles (Mode A) and
//  On-Device Isolated WKWebView profiles (Mode B) with 10-gate coherence audit
//  and 1-tap Auto-fix.
//

import HollowKit
import SwiftUI

enum FleetScopeFilter: String, CaseIterable, Identifiable {
    case all = "All"
    case desktop = "Desktop"
    case onDevice = "On-Device"

    var id: String { rawValue }
}

struct FleetView: View {
    @Bindable var store: HollowAppStore
    @State private var scope: FleetScopeFilter = .all
    @State private var selectedDesktopProfile: HollowProfile?
    @State private var showCreateMobileProfile = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    connectionHeaderCard

                    if let gateTask = store.pendingHumanGateTask {
                        humanGateCallout(gateTask)
                    }

                    Picker("Scope", selection: $scope) {
                        ForEach(FleetScopeFilter.allCases) { item in
                            Text(item.rawValue).tag(item)
                        }
                    }
                    .pickerStyle(.segmented)

                    if let err = store.errorBanner {
                        errorCard(err)
                    }

                    if scope == .all || scope == .desktop {
                        desktopSection
                    }

                    if scope == .all || scope == .onDevice {
                        onDeviceSection
                    }
                }
                .padding(16)
            }
            .background(HollowPalette.void.ignoresSafeArea())
            .navigationTitle("Hollow Fleet")
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    HollowHexMark(size: 24)
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button {
                        showCreateMobileProfile = true
                    } label: {
                        Image(systemName: "plus.circle.fill")
                            .foregroundStyle(HollowPalette.accent)
                    }
                    .accessibilityLabel("New On-Device Profile")
                }
            }
            .refreshable {
                await store.refreshAll()
            }
            .sheet(item: $selectedDesktopProfile) { profile in
                DesktopProfileDetailSheet(store: store, profile: profile)
            }
            .sheet(isPresented: $showCreateMobileProfile) {
                CreateMobileProfileSheet(store: store)
            }
        }
    }

    private var connectionHeaderCard: some View {
        HStack(spacing: 12) {
            HollowStatusDot(
                color: store.hostConnected ? HollowPalette.live : HollowPalette.caution,
                size: 10,
                pulsing: store.hostConnected
            )
            VStack(alignment: .leading, spacing: 2) {
                Text(store.isDemoMode ? "Demo Workspace · Ready" : (store.activeHost?.name ?? "Paired Host"))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(HollowPalette.text)
                Text("\(store.runningCount) live browsers · \(store.profiles.count) desktop · \(store.mobileProfiles.count) on-device" + (store.hostLatencyMs.map { " · \($0)ms" } ?? ""))
                    .font(.caption)
                    .foregroundStyle(HollowPalette.textDim)
            }
            Spacer()
            if store.isDemoMode {
                Button("Pair Mac") {
                    store.selectedTab = .vault
                }
                .font(.caption.weight(.semibold))
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(HollowPalette.accent.opacity(0.18))
                .foregroundStyle(HollowPalette.accent)
                .clipShape(Capsule())
            }
        }
        .padding(14)
        .background(HollowPalette.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(HollowPalette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private func humanGateCallout(_ task: HollowAgentTask) -> some View {
        Button {
            store.focusedHumanGateTaskId = task.id
            store.selectedTab = .cockpit
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "hand.raised.fill")
                    .foregroundStyle(HollowPalette.caution)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Approval Needed · \(store.profileName(for: task.profileId))")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(HollowPalette.text)
                    Text(task.humanGate?.reason ?? task.task)
                        .font(.caption2)
                        .foregroundStyle(HollowPalette.textDim)
                        .lineLimit(1)
                }
                Spacer(minLength: 4)
                Text("Review")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(HollowPalette.caution)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .background(HollowPalette.raised)
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .stroke(HollowPalette.caution.opacity(0.55), lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private var desktopSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(store.isDemoMode ? "DESKTOP FLEET (DEMO)" : "PAIRED DESKTOP FLEET")
                    .font(.caption.weight(.semibold))
                    .tracking(1.2)
                    .foregroundStyle(HollowPalette.textFaint)
                Spacer()
                Text("\(store.runningCount) running")
                    .font(.caption2.monospaced())
                    .foregroundStyle(HollowPalette.live)
            }

            ForEach(store.profiles) { profile in
                DesktopProfileCard(
                    profile: profile,
                    isRunning: store.runningPids[profile.id] != nil,
                    proxy: store.proxy(for: profile.proxyId),
                    report: store.coherenceByProfile[profile.id],
                    onSelect: { selectedDesktopProfile = profile },
                    onToggleLaunch: { Task { await store.toggleLaunch(profile: profile) } },
                    onAutoFix: { Task { await store.autoFix(profile: profile) } }
                )
            }
        }
    }

    private var onDeviceSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("ON-DEVICE ISOLATED PROFILES (WKWEBVIEW)")
                    .font(.caption.weight(.semibold))
                    .tracking(1.2)
                    .foregroundStyle(HollowPalette.textFaint)
                Spacer()
                Button("+ New") {
                    showCreateMobileProfile = true
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(HollowPalette.accent)
            }

            ForEach(store.mobileProfiles) { profile in
                HStack(spacing: 12) {
                    Text(profile.regionFlag)
                        .font(.title2)
                        .frame(width: 40, height: 40)
                        .background(HollowPalette.elevated)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

                    VStack(alignment: .leading, spacing: 3) {
                        Text(profile.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(HollowPalette.text)
                        Text(profile.proxy?.displayAddress ?? "Direct iOS Network · Isolated Container")
                            .font(.caption)
                            .foregroundStyle(HollowPalette.textDim)
                            .lineLimit(1)
                    }

                    Spacer()

                    Button {
                        store.openInMobileBrowser(profile)
                    } label: {
                        Label("Browse", systemImage: "arrow.up.right")
                            .font(.caption.weight(.semibold))
                            .padding(.horizontal, 12)
                            .padding(.vertical, 7)
                            .background(HollowPalette.accent.opacity(0.18))
                            .foregroundStyle(HollowPalette.accent)
                            .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)
                }
                .padding(14)
                .background(HollowPalette.raised)
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .stroke(HollowPalette.stroke, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                .contextMenu {
                    Button(role: .destructive) {
                        Task { await store.deleteMobileProfile(profile) }
                    } label: {
                        Label("Delete Profile & Wipe Storage", systemImage: "trash")
                    }
                }
            }
        }
    }

    private func errorCard(_ message: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(HollowPalette.veto)
            Text(message)
                .font(.caption)
                .foregroundStyle(HollowPalette.text)
            Spacer()
            Button("Dismiss") { store.errorBanner = nil }
                .font(.caption.weight(.semibold))
                .foregroundStyle(HollowPalette.textDim)
        }
        .padding(12)
        .background(HollowPalette.veto.opacity(0.14))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(HollowPalette.veto.opacity(0.4), lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

private struct DesktopProfileCard: View {
    let profile: HollowProfile
    let isRunning: Bool
    let proxy: HollowProxy?
    let report: HollowCoherenceReport?
    let onSelect: () -> Void
    let onToggleLaunch: () -> Void
    let onAutoFix: () -> Void

    private var bandColor: Color {
        switch report?.band {
        case .ready: HollowPalette.live
        case .caution: HollowPalette.caution
        case .veto: HollowPalette.veto
        case nil: HollowPalette.textDim
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 10) {
                HollowStatusDot(
                    color: isRunning ? HollowPalette.live : bandColor,
                    size: 9,
                    pulsing: isRunning
                )
                .padding(.top, 5)

                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(profile.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(HollowPalette.text)
                        Text(profile.engine == .hollow ? "NATIVE" : "STD")
                            .font(.system(size: 9, weight: .bold, design: .monospaced))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(HollowPalette.elevated)
                            .foregroundStyle(HollowPalette.textDim)
                            .clipShape(Capsule())
                    }

                    let routeLine = [
                        proxy?.name,
                        profile.observedEgressIp,
                        profile.settings.timezone
                    ].compactMap { $0 }.joined(separator: " · ")

                    Text(routeLine.isEmpty ? "Direct local route" : routeLine)
                        .font(.caption)
                        .foregroundStyle(HollowPalette.textDim)
                        .lineLimit(1)
                }

                Spacer()

                if let report {
                    Text("\(report.band.label) · \(Int(report.score))")
                        .font(.caption2.monospaced().weight(.semibold))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(bandColor.opacity(0.16))
                        .foregroundStyle(bandColor)
                        .clipShape(Capsule())
                }
            }

            HStack(spacing: 8) {
                Button(action: onToggleLaunch) {
                    Label(isRunning ? "Stop" : "Launch", systemImage: isRunning ? "stop.fill" : "play.fill")
                        .font(.caption.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(isRunning ? HollowPalette.veto.opacity(0.16) : HollowPalette.live.opacity(0.16))
                        .foregroundStyle(isRunning ? HollowPalette.veto : HollowPalette.live)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                .buttonStyle(.plain)

                if let report, report.autoFixableCount > 0 {
                    Button(action: onAutoFix) {
                        Label("Auto-fix (\(report.autoFixableCount))", systemImage: "wand.and.stars")
                            .font(.caption.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .background(HollowPalette.caution.opacity(0.18))
                            .foregroundStyle(HollowPalette.caution)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                    .buttonStyle(.plain)
                } else {
                    Button(action: onSelect) {
                        Label("Inspect", systemImage: "slider.horizontal.3")
                            .font(.caption.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .background(HollowPalette.elevated)
                            .foregroundStyle(HollowPalette.text)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(14)
        .background(HollowPalette.raised)
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(report?.band == .veto ? HollowPalette.veto.opacity(0.45) : HollowPalette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        .onTapGesture(perform: onSelect)
    }
}

struct DesktopProfileDetailSheet: View {
    @Bindable var store: HollowAppStore
    let profile: HollowProfile
    @Environment(\.dismiss) private var dismiss
    @State private var quickPrompt = ""
    @State private var showViewport = false

    private var report: HollowCoherenceReport? { store.coherenceByProfile[profile.id] }
    private var isRunning: Bool { store.runningPids[profile.id] != nil }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    // Header Summary
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            HollowStatusDot(color: isRunning ? HollowPalette.live : HollowPalette.textFaint, size: 10, pulsing: isRunning)
                            Text(isRunning ? "Running on Desktop" : "Standby")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(isRunning ? HollowPalette.live : HollowPalette.textDim)
                            Spacer()
                            if let report {
                                Text("Coherence \(Int(report.score))/100")
                                    .font(.caption.monospaced().weight(.bold))
                                    .foregroundStyle(report.band == .ready ? HollowPalette.live : HollowPalette.veto)
                            }
                        }

                        if let ip = profile.observedEgressIp {
                            Label("Exit IP: \(ip) · \(profile.settings.timezone ?? "Auto TZ")", systemImage: "network")
                                .font(.caption)
                                .foregroundStyle(HollowPalette.textDim)
                        }
                        if let gpu = profile.settings.webglRenderer {
                            Label(gpu, systemImage: "cpu")
                                .font(.caption)
                                .foregroundStyle(HollowPalette.textDim)
                                .lineLimit(1)
                        }
                    }
                    .padding(14)
                    .background(HollowPalette.panel)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

                    // Action Row
                    HStack(spacing: 10) {
                        Button {
                            Task { await store.toggleLaunch(profile: profile) }
                        } label: {
                            Label(isRunning ? "Stop Browser" : "Launch Browser", systemImage: isRunning ? "stop.fill" : "play.fill")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(isRunning ? HollowPalette.veto : HollowPalette.live)

                        if isRunning {
                            Button {
                                showViewport = true
                            } label: {
                                Label("Viewport", systemImage: "rectangle.inset.filled.and.person.filled")
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.bordered)
                        }
                    }

                    // 10-Gate Coherence Findings
                    if let report {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack {
                                Text("COHERENCE GATES")
                                    .font(.caption.weight(.semibold))
                                    .tracking(1.1)
                                    .foregroundStyle(HollowPalette.textFaint)
                                Spacer()
                                if report.autoFixableCount > 0 {
                                    Button("1-Tap Auto-fix") {
                                        Task { await store.autoFix(profile: profile) }
                                    }
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(HollowPalette.caution)
                                }
                            }

                            ForEach(report.gates) { gate in
                                HStack(alignment: .top, spacing: 10) {
                                    Image(systemName: gate.status == .pass ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                        .foregroundStyle(gate.status == .pass ? HollowPalette.live : (gate.status == .veto ? HollowPalette.veto : HollowPalette.caution))
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(gate.name)
                                            .font(.subheadline.weight(.medium))
                                            .foregroundStyle(HollowPalette.text)
                                        Text(gate.summary)
                                            .font(.caption)
                                            .foregroundStyle(HollowPalette.textDim)
                                    }
                                }
                                .padding(12)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(HollowPalette.raised)
                                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            }
                        }
                    }

                    // Quick Agent Run
                    VStack(alignment: .leading, spacing: 8) {
                        Text("DISPATCH PROFILE AGENT")
                            .font(.caption.weight(.semibold))
                            .tracking(1.1)
                            .foregroundStyle(HollowPalette.textFaint)
                        HStack {
                            TextField("Ask Hollow to run a task on \(profile.name)…", text: $quickPrompt)
                                .textFieldStyle(.roundedBorder)
                            Button("Run") {
                                let p = quickPrompt
                                quickPrompt = ""
                                Task {
                                    await store.startAgentTask(profileId: profile.id, prompt: p, url: nil, closureTier: "human_gate")
                                    dismiss()
                                    store.selectedTab = .cockpit
                                }
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(quickPrompt.trimmingCharacters(in: .whitespaces).isEmpty)
                        }
                    }
                }
                .padding(16)
            }
            .background(HollowPalette.void.ignoresSafeArea())
            .navigationTitle(profile.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
            .sheet(isPresented: $showViewport) {
                ViewportTakeoverSheet(store: store, profile: profile)
            }
        }
    }
}

struct CreateMobileProfileSheet: View {
    @Bindable var store: HollowAppStore
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var regionCode = "US"
    @State private var timezone = TimeZone.current.identifier
    @State private var homepage = "https://browserleaks.com/ip"
    @State private var enableProxy = false
    @State private var proxyKind: HollowProxyKind = .socks5
    @State private var proxyHost = ""
    @State private var proxyPort = "1080"
    @State private var proxyUsername = ""
    @State private var proxyPassword = ""
    @State private var autoPurgeWaf = true

    private let regions = [
        ("US", "America/New_York"),
        ("DE", "Europe/Berlin"),
        ("GB", "Europe/London"),
        ("JP", "Asia/Tokyo"),
        ("SG", "Asia/Singapore"),
        ("AU", "Australia/Sydney")
    ]

    var body: some View {
        NavigationStack {
            Form {
                Section("Isolated Mobile Container") {
                    TextField("Profile Name (e.g. Berlin Mobile)", text: $name)
                    Picker("Region", selection: $regionCode) {
                        ForEach(regions, id: \.0) { code, _ in
                            Text(code).tag(code)
                        }
                    }
                    .onChange(of: regionCode) { _, newCode in
                        if let match = regions.first(where: { $0.0 == newCode }) {
                            timezone = match.1
                        }
                    }
                    TextField("Timezone", text: $timezone)
                    TextField("Homepage URL", text: $homepage)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                }

                Section {
                    Toggle("Dedicated Profile Proxy (iOS 17+)", isOn: $enableProxy)
                    if enableProxy {
                        Picker("Protocol", selection: $proxyKind) {
                            Text("SOCKS5").tag(HollowProxyKind.socks5)
                            Text("HTTP CONNECT").tag(HollowProxyKind.http)
                        }
                        TextField("Proxy Host", text: $proxyHost)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        TextField("Port", text: $proxyPort)
                            .keyboardType(.numberPad)
                        TextField("Username (optional)", text: $proxyUsername)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        SecureField("Password (sealed in Keychain)", text: $proxyPassword)
                    }
                } header: {
                    Text("Per-Profile Network Route")
                } footer: {
                    Text("Each profile gets its own WKWebsiteDataStore(forIdentifier:) container and independent ProxyConfiguration with zero cross-profile cookie bleed.")
                }

                Section("Hygiene") {
                    Toggle("Auto-purge WAF cookies on clear", isOn: $autoPurgeWaf)
                }
            }
            .navigationTitle("New On-Device Profile")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") {
                        store.createMobileProfile(
                            name: name,
                            regionCode: regionCode,
                            timezone: timezone,
                            homepage: homepage,
                            proxyKind: enableProxy ? proxyKind : nil,
                            proxyHost: proxyHost,
                            proxyPort: Int(proxyPort),
                            proxyUsername: proxyUsername,
                            proxyPassword: proxyPassword,
                            autoPurgeWaf: autoPurgeWaf
                        )
                        dismiss()
                    }
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }
}
