//
//  CloudVaultView.swift
//  Hollow
//
//  Optional Zero-Knowledge Encrypted Cloud Sync & Dedicated Vault.
//  Encrypts structured agent intelligence, playbooks, workspaces, learned site
//  trust, profiles, and @vault secrets locally via XChaCha20-Poly1305 before
//  uploading to Hollow Cloud, BYO S3/Cloudflare R2, or an encrypted folder.
//

import AppKit
import SwiftUI

struct CloudVaultView: View {
    @Bindable var model: AppModel

    @State private var enabled: Bool = true
    @State private var provider: CloudSyncProviderModel = .hollowCloud
    @State private var tenantId: String = ""
    @State private var deviceName: String = Host.current().localizedName ?? "Mac"
    @State private var endpointUrl: String = "https://vault.hollowbrowser.com"
    @State private var accountToken: String = ""

    @State private var s3Bucket: String = ""
    @State private var s3Region: String = "auto"
    @State private var s3AccessKeyId: String = ""
    @State private var s3SecretAccessKey: String = ""
    @State private var localFolderPath: String = ""

    @State private var vaultSecretKey: String = ""
    @State private var passphrase: String = ""
    @State private var scopes = CloudSyncScopesModel()
    @State private var enforceLeaseLock: Bool = true
    @State private var autoSyncOnStop: Bool = false
    @State private var copiedKey: Bool = false
    @State private var didSeedFromServer: Bool = false

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header
                statusStrip
                syncActionsCard
                encryptionKeysCard
                storageBackendCard
                scopesAndLeaseCard
                if !model.cloudLeases.isEmpty {
                    activeLeasesCard
                }
            }
            .frame(maxWidth: 1040, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .center)
            .padding(20)
        }
        .onAppear {
            Task {
                await model.loadCloudSyncStatus()
                applyLoadedStatus()
            }
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            Image(systemName: "lock.icloud.fill")
                .font(.system(size: 22))
                .foregroundStyle(Palette.accent)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text("Cloud Vault")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    PillBadge(text: "ZERO-KNOWLEDGE E2EE", tint: Palette.live)
                    PillBadge(text: "OPTIONAL · ZERO LOCK-IN", tint: Palette.accent)
                }
                Text("Dedicated client-side encrypted storage for your AI agent playbooks, workspaces, learned site trust, profiles, and @vault handles. Plaintext keys never leave this Mac.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
        }
    }

    private var statusStrip: some View {
        let st = model.cloudSyncStatus
        let isConfigured = st?.configured == true
        let isEnabled = st?.enabled == true
        return Card {
            LazyVGrid(columns: columns, spacing: 10) {
                MetricTile(
                    icon: isConfigured && isEnabled ? "checkmark.shield.fill" : "shield.lefthalf.filled",
                    label: "Vault Status",
                    value: isConfigured ? (isEnabled ? "Armed" : "Paused") : "Local-Only",
                    detail: st?.tenantId.isEmpty == false ? "Tenant: \(st?.tenantId ?? "")" : "Offline SQLite active",
                    tint: isConfigured && isEnabled ? Palette.live : Palette.textDim
                )
                MetricTile(
                    icon: "key.radiowaves.forward.fill",
                    label: "Cipher & KDF",
                    value: "XChaCha20",
                    detail: st?.hasEncryptionKey == true ? "210k PBKDF2 + Poly1305 AAD" : "Generate hlw-vk key below",
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "externaldrive.badge.icloud",
                    label: "Storage Backend",
                    value: (st?.provider ?? provider).label,
                    detail: st?.lastRevision ?? 0 > 0 ? "Revision #\(st?.lastRevision ?? 0)" : "No snapshot pushed yet",
                    tint: Palette.accent
                )
                MetricTile(
                    icon: "person.2.gobackward",
                    label: "Split-Brain Guard",
                    value: (st?.enforceLeaseLock ?? enforceLeaseLock) ? "Enforced" : "Off",
                    detail: "\(model.cloudLeases.count) active lease\(model.cloudLeases.count == 1 ? "" : "s")",
                    tint: (st?.enforceLeaseLock ?? enforceLeaseLock) ? Palette.live : Palette.starting
                )
            }
        }
    }

    private var syncActionsCard: some View {
        let st = model.cloudSyncStatus
        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Replica Sync")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 10) {
                        Button {
                            Task { await model.pushToCloudVault() }
                        } label: {
                            Label(
                                model.cloudSyncBusy ? "Encrypting & Pushing…" : "Push Encrypted Snapshot",
                                systemImage: "icloud.and.arrow.up.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning || model.cloudSyncBusy || st?.configured != true)

                        Button {
                            Task { await model.pullFromCloudVault() }
                        } label: {
                            Label(
                                model.cloudSyncBusy ? "Decrypting & Merging…" : "Pull & Re-Seal Locally",
                                systemImage: "icloud.and.arrow.down.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live))
                        .disabled(!model.serverState.isRunning || model.cloudSyncBusy || st?.configured != true)

                        Button {
                            Task {
                                await model.loadCloudSyncStatus()
                                applyLoadedStatus(force: true)
                            }
                        } label: {
                            Label("Refresh", systemImage: "arrow.clockwise")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        .disabled(!model.serverState.isRunning || model.cloudSyncBusy)

                        Spacer()

                        if st?.configured == true {
                            Button("Disconnect This Mac") {
                                Task {
                                    await model.disconnectCloudVault()
                                    if model.cloudSyncStatus?.configured != true {
                                        resetFormFields()
                                    }
                                }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }

                    if let last = model.lastCloudSyncResult {
                        HStack(spacing: 8) {
                            PillBadge(text: last.direction.uppercased(), tint: Palette.live)
                            Text("Rev #\(last.revision) · \(last.encryptedBytes) bytes · SHA-256 \(last.payloadSha256.prefix(12))… · \(last.counts.profiles) profiles, \(last.counts.playbooks) playbooks, \(last.counts.vaultSecrets) @vault secrets")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                    } else if let syncedAt = st?.lastSyncedAt {
                        Text("Last synced: \(syncedAt) · Revision #\(st?.lastRevision ?? 0) (\(st?.lastSnapshotBytes ?? 0) bytes)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }

                    if let err = st?.lastError, !err.isEmpty {
                        InlineError(message: err)
                    }
                }
            }
        }
    }

    private var encryptionKeysCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "1. Zero-Knowledge Encryption Keys (Client-Side Only)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Your Vault Secret Key (hlw-vk-…) and Master Passphrase are stretched locally via 210,000-round PBKDF2-HMAC-SHA256 + HKDF-SHA256 to derive an XChaCha20-Poly1305 encryption key. Save both in your password manager — neither Hollow nor your S3 provider can recover them.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if let genKey = model.generatedCloudVaultKey {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Label("Save your new Vault Secret Key in your recovery kit", systemImage: "key.fill")
                                    .font(Typo.small.weight(.semibold))
                                    .foregroundStyle(Palette.live)
                                Spacer()
                                Button(copiedKey ? "Copied" : "Copy Secret Key") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(genKey, forType: .string)
                                    copiedKey = true
                                    Task {
                                        try? await Task.sleep(for: .seconds(2))
                                        copiedKey = false
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                Button("Dismiss") {
                                    model.generatedCloudVaultKey = nil
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                            Text(genKey)
                                .font(Typo.mono)
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                        }
                        .padding(10)
                        .background(Palette.live.opacity(0.1))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    TwoColumnRow(spacing: 14) {
                        FieldRow(label: "Secret Key") {
                            HStack(spacing: 6) {
                                MonoField(
                                    placeholder: model.cloudSyncStatus?.hasEncryptionKey == true
                                        ? "Stored locally (leave blank to keep)"
                                        : "hlw-vk-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX",
                                    text: $vaultSecretKey
                                )
                                Button("Generate") {
                                    Task {
                                        if let fresh = await model.generateNewCloudVaultKey() {
                                            vaultSecretKey = fresh
                                        }
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                .disabled(!model.serverState.isRunning)
                            }
                        }
                    } trailing: {
                        FieldRow(label: "Passphrase") {
                            SecureMonoField(
                                placeholder: model.cloudSyncStatus?.hasEncryptionKey == true
                                    ? "Stored locally (leave blank to keep)"
                                    : "At least 8 characters",
                                text: $passphrase
                            )
                        }
                    }
                }
            }
        }
    }

    private var storageBackendCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "2. Dedicated Storage Destination")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Picker("Provider", selection: $provider) {
                        ForEach(CloudSyncProviderModel.allCases, id: \.self) { p in
                            Text(p.label).tag(p)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)

                    Text(provider.subtitle)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)

                    TwoColumnRow(spacing: 14) {
                        FieldRow(label: "Account ID") {
                            MonoField(placeholder: "e.g. zurich-ops-01", text: $tenantId)
                        }
                    } trailing: {
                        FieldRow(label: "This Mac") {
                            MonoField(placeholder: "MacBook-Pro", text: $deviceName)
                        }
                    }

                    switch provider {
                    case .hollowCloud:
                        TwoColumnRow(spacing: 14) {
                            FieldRow(label: "Vault URL") {
                                MonoField(placeholder: "https://vault.hollowbrowser.com", text: $endpointUrl)
                            }
                        } trailing: {
                            FieldRow(label: "Auth Token") {
                                SecureMonoField(
                                    placeholder: model.cloudSyncStatus?.hasAccountToken == true
                                        ? "Token stored (leave blank to keep)"
                                        : "Account bearer token",
                                    text: $accountToken
                                )
                            }
                        }
                    case .s3Compatible:
                        TwoColumnRow(spacing: 14) {
                            FieldRow(label: "S3 / R2 URL") {
                                MonoField(placeholder: "https://<acct>.r2.cloudflarestorage.com", text: $endpointUrl)
                            }
                        } trailing: {
                            FieldRow(label: "Bucket & Region") {
                                HStack(spacing: 6) {
                                    MonoField(placeholder: "hollow-vault", text: $s3Bucket)
                                    MonoField(placeholder: "auto", text: $s3Region)
                                        .frame(width: 90)
                                }
                            }
                        }
                        TwoColumnRow(spacing: 14) {
                            FieldRow(label: "Access Key") {
                                MonoField(placeholder: "Access Key ID", text: $s3AccessKeyId)
                            }
                        } trailing: {
                            FieldRow(label: "Secret Key") {
                                SecureMonoField(
                                    placeholder: model.cloudSyncStatus?.hasS3SecretKey == true
                                        ? "Secret stored (leave blank to keep)"
                                        : "Write-only Secret Access Key",
                                    text: $s3SecretAccessKey
                                )
                            }
                        }
                    case .localFolder:
                        FieldRow(label: "Vault Folder") {
                            HStack(spacing: 8) {
                                MonoField(
                                    placeholder: "/Users/you/Library/Mobile Documents/com~apple~CloudDocs/HollowVault",
                                    text: $localFolderPath
                                )
                                Button("Choose…") {
                                    let panel = NSOpenPanel()
                                    panel.canChooseDirectories = true
                                    panel.canChooseFiles = false
                                    panel.canCreateDirectories = true
                                    if panel.runModal() == .OK, let url = panel.url {
                                        localFolderPath = url.path
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                        }
                    }
                }
            }
        }
    }

    private var scopesAndLeaseCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "3. Synced Agent Data & Split-Brain Protection")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Raw Chromium cache directories and IP-bound WAF cookies (cf_clearance, _abck, datadome) are never synced.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)

                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 8) {
                        scopeToggle("Continuous-Learning Agent Memories", isOn: $scopes.agentMemories)
                        scopeToggle("Hybrid Playbooks & Selector Heals", isOn: $scopes.playbooks)
                        scopeToggle("Task Workspaces & Learned Site Trust", isOn: $scopes.workspacesAndTrust)
                        scopeToggle("Recurring Schedules & Jitter", isOn: $scopes.schedules)
                        scopeToggle("Profiles, Blueprints, Identities & Proxies", isOn: $scopes.profilesAndRoutes)
                        scopeToggle("Origin-Pinned @vault Secrets (re-wrapped E2EE)", isOn: $scopes.vaultSecrets)
                        scopeToggle("Staged Login Cookies (WAF tokens stripped)", isOn: $scopes.cleanCookies)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    scopeToggle("Enable Cloud Vault sync on this Mac", isOn: $enabled)
                    scopeToggle("Enforce distributed active-profile lease lock (block concurrent multi-Mac launch)", isOn: $enforceLeaseLock)
                    scopeToggle("Auto-push encrypted snapshot when a profile stops", isOn: $autoSyncOnStop)

                    HStack {
                        Spacer()
                        Button {
                            let input = CloudSyncConfigInputModel(
                                enabled: enabled,
                                provider: provider,
                                tenantId: tenantId.trimmingCharacters(in: .whitespacesAndNewlines),
                                deviceName: deviceName.trimmingCharacters(in: .whitespacesAndNewlines),
                                endpointUrl: endpointUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                                accountToken: accountToken.isEmpty ? nil : accountToken,
                                s3Bucket: s3Bucket.isEmpty ? nil : s3Bucket,
                                s3Region: s3Region.isEmpty ? nil : s3Region,
                                s3AccessKeyId: s3AccessKeyId.isEmpty ? nil : s3AccessKeyId,
                                s3SecretAccessKey: s3SecretAccessKey.isEmpty ? nil : s3SecretAccessKey,
                                localFolderPath: localFolderPath.isEmpty ? nil : localFolderPath,
                                vaultSecretKey: vaultSecretKey.isEmpty ? nil : vaultSecretKey,
                                passphrase: passphrase.isEmpty ? nil : passphrase,
                                scopes: scopes,
                                enforceLeaseLock: enforceLeaseLock,
                                autoSyncOnStop: autoSyncOnStop
                            )
                            Task {
                                if await model.saveCloudSyncConfig(input) {
                                    vaultSecretKey = ""
                                    passphrase = ""
                                    accountToken = ""
                                    s3SecretAccessKey = ""
                                }
                            }
                        } label: {
                            Label("Save Cloud Vault Configuration", systemImage: "checkmark.shield.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning || model.cloudSyncBusy || tenantId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
        }
    }

    private var activeLeasesCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Active Cross-Device Profile Leases", trailing: "\(model.cloudLeases.count)")
            Card {
                VStack(spacing: 8) {
                    ForEach(model.cloudLeases) { lease in
                        let pName = model.profiles.first(where: { $0.id == lease.profileId })?.name ?? String(lease.profileId.prefix(8))
                        HStack(spacing: 10) {
                            StatusDot(color: lease.isThisDevice ? Palette.live : Palette.starting, size: 7, glow: true)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(pName)
                                        .font(Typo.small.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(
                                        text: lease.isThisDevice ? "THIS MAC (\(lease.deviceName))" : "REMOTE (\(lease.deviceName))",
                                        tint: lease.isThisDevice ? Palette.live : Palette.starting
                                    )
                                }
                                Text("Expires \(lease.expiresAt.prefix(19))")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Spacer()
                            Button("Force Release") {
                                Task { await model.forceReleaseCloudLease(profileId: lease.profileId) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                        .padding(8)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                }
            }
        }
    }

    private func scopeToggle(_ label: String, isOn: Binding<Bool>) -> some View {
        Toggle(label, isOn: isOn)
            .toggleStyle(.switch)
            .font(Typo.small)
            .foregroundStyle(Palette.textDim)
            .controlSize(.small)
    }

    private func applyLoadedStatus(_ status: CloudSyncStatusModel? = nil, force: Bool = false) {
        let resolved = status ?? model.cloudSyncStatus
        guard force || !didSeedFromServer else { return }
        guard let st = resolved else { return }
        guard st.configured else {
            if force {
                resetFormFields()
            }
            return
        }
        didSeedFromServer = true
        enabled = st.enabled
        provider = st.provider
        tenantId = st.tenantId
        deviceName = st.deviceName
        endpointUrl = st.endpointUrl
        s3Bucket = st.s3Bucket ?? ""
        s3Region = st.s3Region ?? "auto"
        s3AccessKeyId = st.s3AccessKeyId ?? ""
        localFolderPath = st.localFolderPath ?? ""
        scopes = st.scopes
        enforceLeaseLock = st.enforceLeaseLock
        autoSyncOnStop = st.autoSyncOnStop
    }

    private func resetFormFields() {
        enabled = true
        provider = .hollowCloud
        tenantId = ""
        deviceName = Host.current().localizedName ?? "Mac"
        endpointUrl = "https://vault.hollowbrowser.com"
        accountToken = ""
        s3Bucket = ""
        s3Region = "auto"
        s3AccessKeyId = ""
        s3SecretAccessKey = ""
        localFolderPath = ""
        vaultSecretKey = ""
        passphrase = ""
        scopes = CloudSyncScopesModel()
        enforceLeaseLock = true
        autoSyncOnStop = false
        copiedKey = false
        didSeedFromServer = false
        model.generatedCloudVaultKey = nil
    }
}
