//
//  VaultSettingsView.swift
//  HollowiOS
//
//  Tab 4: Paired Desktop Hosts (QR & manual Tailscale/LAN TLS pairing),
//  Keychain-sealed @vault + live RFC 6238 TOTP Authenticator, E2EE Cloud Sync,
//  Face ID App Lock, and Appearance settings.
//

import HollowKit
import SwiftUI

struct VaultSettingsView: View {
    @Bindable var store: HollowAppStore
    @State private var showQRScanner = false
    @State private var showManualPair = false
    @State private var showAddVaultItem = false

    var body: some View {
        NavigationStack {
            List {
                pairedHostsSection
                totpVaultSection
                cloudVaultSection
                securityAppearanceSection
            }
            .scrollContentBackground(.hidden)
            .background(HollowPalette.void.ignoresSafeArea())
            .navigationTitle("Vault & Hosts")
            .sheet(isPresented: $showQRScanner) {
                QRScannerSheet { scanned in
                    showQRScanner = false
                    Task { _ = await store.pair(rawPayload: scanned) }
                }
            }
            .sheet(isPresented: $showManualPair) {
                ManualPairingSheet(store: store)
            }
            .sheet(isPresented: $showAddVaultItem) {
                AddVaultSecretSheet(store: store)
            }
        }
    }

    private var pairedHostsSection: some View {
        Section {
            HStack(spacing: 10) {
                Button {
                    showQRScanner = true
                } label: {
                    Label("Scan Desktop QR", systemImage: "qrcode.viewfinder")
                        .font(.subheadline.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                }
                .buttonStyle(.borderedProminent)
                .tint(HollowPalette.accent)

                Button {
                    showManualPair = true
                } label: {
                    Label("Manual", systemImage: "link.badge.plus")
                        .font(.subheadline.weight(.semibold))
                        .padding(.vertical, 8)
                }
                .buttonStyle(.bordered)
            }
            .listRowBackground(HollowPalette.panel)

            if store.pairedHosts.isEmpty {
                HStack {
                    HollowStatusDot(color: HollowPalette.caution, size: 8)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Demo Workspace Active")
                            .font(.subheadline.weight(.medium))
                        Text("Pair with Hollow Desktop (Server → Start HTTPS Tunnel → Pair iPhone QR) to connect over Wi-Fi or 5G.")
                            .font(.caption)
                            .foregroundStyle(HollowPalette.textDim)
                    }
                }
                .listRowBackground(HollowPalette.raised)
            } else {
                ForEach(store.pairedHosts) { host in
                    HStack {
                        HollowStatusDot(
                            color: store.activeHostId == host.id && store.hostConnected ? HollowPalette.live : HollowPalette.textFaint,
                            size: 8,
                            pulsing: store.activeHostId == host.id && store.hostConnected
                        )
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text(host.name)
                                    .font(.subheadline.weight(.semibold))
                                Label(host.transportKind.label, systemImage: host.transportKind.isEncrypted ? "lock.shield.fill" : "network")
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(host.transportKind.isEncrypted ? HollowPalette.live : HollowPalette.caution)
                            }
                            Text(host.baseUrl)
                                .font(.caption.monospaced())
                                .foregroundStyle(HollowPalette.textDim)
                                .lineLimit(1)
                        }
                        Spacer()
                        if store.activeHostId == host.id {
                            Text("ACTIVE")
                                .font(.caption2.monospaced().weight(.bold))
                                .foregroundStyle(HollowPalette.live)
                        } else {
                            Button("Connect") {
                                Task { await store.selectHost(host) }
                            }
                            .font(.caption.weight(.semibold))
                        }
                    }
                    .listRowBackground(HollowPalette.raised)
                    .swipeActions {
                        Button(role: .destructive) {
                            store.removeHost(host)
                        } label: {
                            Label("Unlink", systemImage: "trash")
                        }
                    }
                }

                if !store.isDemoMode {
                    Button("Switch to Offline Demo Workspace") {
                        store.switchToDemoMode()
                    }
                    .font(.caption)
                    .foregroundStyle(HollowPalette.textDim)
                    .listRowBackground(HollowPalette.panel)
                }
            }
        } header: {
            Text("Paired Desktop Hosts (hlw_tok_ Scoped)")
        }
    }

    private var totpVaultSection: some View {
        Section {
            TimelineView(.periodic(from: .now, by: 1.0)) { context in
                ForEach(store.localVaultItems) { item in
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("@vault:\(item.alias)")
                                .font(.subheadline.monospaced().weight(.semibold))
                                .foregroundStyle(HollowPalette.text)
                            Text("\(item.username) · \(item.origin)")
                                .font(.caption)
                                .foregroundStyle(HollowPalette.textDim)
                                .lineLimit(1)
                        }
                        Spacer()
                        if let totp = store.totpCode(for: item, at: context.date) {
                            Button {
                                UIPasteboard.general.string = totp.code
                                store.showToast("Copied 2FA code \(totp.code)")
                            } label: {
                                VStack(alignment: .trailing, spacing: 2) {
                                    Text(formatCode(totp.code))
                                        .font(.system(.callout, design: .monospaced).weight(.bold))
                                        .foregroundStyle(HollowPalette.live)
                                    Text("\(totp.secondsRemaining)s")
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(totp.secondsRemaining <= 5 ? HollowPalette.caution : HollowPalette.textFaint)
                                }
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .listRowBackground(HollowPalette.raised)
                    .swipeActions {
                        Button(role: .destructive) {
                            store.deleteLocalVaultItem(item)
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                    }
                }
            }

            Button {
                showAddVaultItem = true
            } label: {
                Label("Add @vault Entry & 2FA Secret", systemImage: "plus.circle")
            }
            .listRowBackground(HollowPalette.panel)
        } header: {
            Text("Keychain @vault & RFC 6238 TOTP")
        } footer: {
            Text("Secrets are sealed in the iOS Keychain (ThisDeviceOnly) and never leave your device in plaintext.")
        }
    }

    private var cloudVaultSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                Label("XChaCha20-Poly1305 Zero-Knowledge Sync", systemImage: "lock.icloud.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(HollowPalette.accent)
                Text("Compatible with Hollow Cloud Vault, BYO S3/R2, and encrypted iCloud Drive folders with a 15-minute Active-Profile Lease Guard preventing split-brain launches.")
                    .font(.caption)
                    .foregroundStyle(HollowPalette.textDim)
            }
            .padding(.vertical, 4)
            .listRowBackground(HollowPalette.raised)
        } header: {
            Text("Zero-Knowledge Cloud Vault")
        }
    }

    private var securityAppearanceSection: some View {
        Section("Security & Appearance") {
            Toggle(isOn: $store.appLockEnabled) {
                Label("Require Face ID on Launch", systemImage: "faceid")
            }
            .listRowBackground(HollowPalette.raised)

            Picker("Theme", selection: $store.appearance) {
                ForEach(HollowAppearanceChoice.allCases) { choice in
                    Text(choice.label).tag(choice)
                }
            }
            .listRowBackground(HollowPalette.raised)
        }
    }

    private func formatCode(_ code: String) -> String {
        guard code.count == 6 else { return code }
        let idx = code.index(code.startIndex, offsetBy: 3)
        return "\(code[..<idx]) \(code[idx...])"
    }
}

private struct ManualPairingSheet: View {
    @Bindable var store: HollowAppStore
    @Environment(\.dismiss) private var dismiss

    @State private var pairingUriOrJson = ""
    @State private var baseUrl = ""
    @State private var token = ""
    @State private var hostName = "Hollow Desktop"
    @State private var certPin = ""
    @State private var isPairing = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Paste hollow://pair URI or QR JSON") {
                    TextField("hollow://pair?v=1&url=…", text: $pairingUriOrJson, axis: .vertical)
                        .lineLimit(2...4)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }

                Section("Or Enter Host & Scoped Token Manually") {
                    TextField("Host Name", text: $hostName)
                    TextField("Base URL (e.g. https://….trycloudflare.com or https://mac.ts.net)", text: $baseUrl)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    SecureField("Scoped Token (hlw_tok_…)", text: $token)
                    TextField("TLS Leaf SHA-256 Pin (optional)", text: $certPin)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            }
            .navigationTitle("Pair Hollow Host")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(isPairing ? "Pairing…" : "Connect") {
                        isPairing = true
                        let payloadStr: String
                        if !pairingUriOrJson.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            payloadStr = pairingUriOrJson
                        } else {
                            let p = CompanionPairingPayload(
                                baseUrl: baseUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                                token: token.trimmingCharacters(in: .whitespacesAndNewlines),
                                hostName: hostName.trimmingCharacters(in: .whitespacesAndNewlines),
                                certSha256: certPin.isEmpty ? nil : certPin
                            )
                            payloadStr = p.toPairingURI()
                        }
                        Task {
                            let ok = await store.pair(rawPayload: payloadStr)
                            isPairing = false
                            if ok { dismiss() }
                        }
                    }
                    .disabled(isPairing || (pairingUriOrJson.isEmpty && (baseUrl.isEmpty || token.isEmpty)))
                }
            }
        }
    }
}

private struct AddVaultSecretSheet: View {
    @Bindable var store: HollowAppStore
    @Environment(\.dismiss) private var dismiss

    @State private var alias = ""
    @State private var origin = "https://"
    @State private var username = ""
    @State private var password = ""
    @State private var totpSecret = ""

    var body: some View {
        NavigationStack {
            Form {
                Section("Origin-Bound @vault Identity") {
                    TextField("Alias (e.g. eu_checkout)", text: $alias)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Primary Origin (https://example.com)", text: $origin)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Username / Email", text: $username)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    SecureField("Password (Keychain-sealed)", text: $password)
                    TextField("TOTP Base32 Secret or otpauth:// URI (optional)", text: $totpSecret)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            }
            .navigationTitle("New @vault Secret")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        store.addLocalVaultItem(
                            alias: alias,
                            origin: origin,
                            username: username,
                            password: password,
                            totpSecret: totpSecret
                        )
                        dismiss()
                    }
                    .disabled(alias.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }
}
