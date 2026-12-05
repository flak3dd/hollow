//
//  CompanionPairingSheet.swift
//  HollowApp (macOS)
//
//  Generates a scoped `hlw_tok_` QR code (`hollow://pair?...`) for pairing
//  Hollow on iPhone / iPad — with built-in 1-click HTTPS Tunnel startup.
//

import AppKit
import CoreImage.CIFilterBuiltins
import HollowKit
import SwiftUI

struct CompanionPairingSheet: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var deviceName = "My iPhone"
    @State private var companionBaseUrl = ""
    @State private var hostName = Host.current().localizedName ?? "Hollow Mac"
    @State private var scopePreset = "full"
    @State private var includeMailboxGrant = true
    @State private var pairingResult: APIClient.CompanionPairResponse?
    @State private var errorMessage: String?
    @State private var isMinting = false
    @State private var isStartingTunnel = false
    @State private var copied = false

    private let ciContext = CIContext()

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                HollowHexMark(size: 26)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Pair Hollow for iOS / iPadOS")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Mints a least-privilege hlw_tok_ scoped token (never exposes /panel or root api.token).")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
            }

            tunnelBanner

            if let res = pairingResult {
                VStack(spacing: 12) {
                    if let qrImage = renderQRCode(from: res.pairingUri) {
                        Image(nsImage: qrImage)
                            .interpolation(.none)
                            .resizable()
                            .scaledToFit()
                            .frame(width: 210, height: 210)
                            .padding(14)
                            .background(Color.white)
                            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    }

                    Text("Scan in Hollow for iPhone → Connect → Scan Mac QR (or Settings → Server)")
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)

                    Text(res.baseUrl)
                        .font(Typo.mono)
                        .foregroundStyle(res.baseUrl.hasPrefix("https://") ? Palette.liveInk : Palette.textDim)
                        .textSelection(.enabled)

                    if let nid = res.nodeId {
                        Text("\(res.nodeName ?? hostName) (\(nid)) · \((res.grantedScopes ?? []).count) scope(s)")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }

                    HStack(spacing: 10) {
                        Button {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(res.pairingUri, forType: .string)
                            copied = true
                        } label: {
                            Label(copied ? "Copied pairing URI" : "Copy hollow://pair URI", systemImage: copied ? "checkmark" : "doc.on.doc")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))

                        Button("Generate New") {
                            pairingResult = nil
                            copied = false
                        }
                        .buttonStyle(SlabButtonStyle())
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Device label")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.textDim)
                    TextField("e.g. Hayden's iPhone 17 Pro", text: $deviceName)
                        .textFieldStyle(.roundedBorder)

                    Text("Reachable Companion URL (auto-uses active HTTPS Tunnel when blank)")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.textDim)
                    TextField(
                        model.server.tunnelStatus?.publicUrl ?? "https://… (or click Start HTTPS Tunnel above)",
                        text: $companionBaseUrl
                    )
                    .textFieldStyle(.roundedBorder)

                    Text("Node display name")
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Palette.textDim)
                    TextField("Hollow Mac", text: $hostName)
                        .textFieldStyle(.roundedBorder)

                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Node permissions")
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.textDim)
                            Picker("Node permissions", selection: $scopePreset) {
                                Text("Full Operator (Recommended)").tag("full")
                                Text("Run Tasks & Routines Only").tag("tasks_only")
                                Text("Read & Monitor Only").tag("readonly")
                            }
                            .labelsHidden()
                        }
                        Spacer()
                        Toggle("Encrypted Mailbox grant", isOn: $includeMailboxGrant)
                            .font(Typo.small)
                            .toggleStyle(.checkbox)
                            .help("Includes a write-only XChaCha20-Poly1305 mailbox key when Cloud Vault is configured so offline jobs can queue while this Mac sleeps.")
                    }

                    if let errorMessage {
                        Text(errorMessage)
                            .font(Typo.small)
                            .foregroundStyle(Palette.failedInk)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }

            if !pairedCompanionTokens.isEmpty {
                pairedDevicesSection
            }

            HStack {
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                if pairingResult == nil {
                    Button {
                        Task { await mintPairToken() }
                    } label: {
                        Label(isMinting ? "Minting…" : "Generate Pairing QR", systemImage: "qrcode")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live))
                    .disabled(isMinting || isStartingTunnel || deviceName.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .padding(22)
        .frame(width: 490)
        .background(Palette.panel)
        .task {
            let status = await model.server.refreshTunnelStatus()
            if companionBaseUrl.isEmpty, let url = status?.publicUrl {
                companionBaseUrl = url
            }
            await model.loadAgentsStudioData()
        }
    }

    private var pairedCompanionTokens: [ScopedTokenViewModel] {
        model.scopedTokens.filter { $0.name.hasPrefix("ios-companion:") }
    }

    private var pairedDevicesSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Paired iPhones & iPads (\(pairedCompanionTokens.count))")
                .font(Typo.small.weight(.semibold))
                .foregroundStyle(Palette.textDim)
            ForEach(pairedCompanionTokens.prefix(4)) { tok in
                HStack(spacing: 8) {
                    Image(systemName: "iphone")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.accentInk)
                    Text(tok.name.replacingOccurrences(of: "ios-companion:", with: ""))
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                    Spacer()
                    Text(tok.tokenPrefix)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.textFaint)
                    Button("Revoke") {
                        Task { await model.revokeScopedAutomationToken(id: tok.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                }
                .padding(.vertical, 3)
            }
        }
        .padding(10)
        .background(Palette.raised)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    @ViewBuilder
    private var tunnelBanner: some View {
        let status = model.server.tunnelStatus
        HStack(alignment: .center, spacing: 10) {
            StatusDot(
                color: (status?.active == true) ? Palette.live : Palette.starting,
                size: 8,
                glow: status?.active == true
            )
            VStack(alignment: .leading, spacing: 2) {
                if let url = status?.publicUrl, status?.active == true {
                    Text("HTTPS Tunnel Live (CA-Trusted TLS)")
                        .font(Typo.small.weight(.semibold))
                        .foregroundStyle(Palette.liveInk)
                    Text(url)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else {
                    Text("No HTTPS Tunnel Running")
                        .font(Typo.small.weight(.semibold))
                        .foregroundStyle(Palette.text)
                    Text("Start a 1-click Cloudflare Quick HTTPS Tunnel so your iPhone can reach Hollow over Wi-Fi or 5G.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            if status?.active == true {
                Button("Stop") {
                    Task { await stopTunnel() }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .disabled(isStartingTunnel)
            } else {
                Button {
                    Task { await startQuickTunnel() }
                } label: {
                    Label(isStartingTunnel ? "Starting…" : "Start HTTPS Tunnel", systemImage: "lock.shield")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(isStartingTunnel)
            }
        }
        .padding(12)
        .background(Palette.raised)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func startQuickTunnel() async {
        isStartingTunnel = true
        errorMessage = nil
        defer { isStartingTunnel = false }
        do {
            let status = try await model.server.startTunnel(provider: "cloudflared_quick")
            if let url = status.publicUrl {
                companionBaseUrl = url
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func stopTunnel() async {
        isStartingTunnel = true
        defer { isStartingTunnel = false }
        do {
            _ = try await model.server.stopTunnel()
            companionBaseUrl = ""
            pairingResult = nil
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private var selectedScopesList: [String]? {
        switch scopePreset {
        case "tasks_only":
            return ["observe", "session_act", "run_tasks", "run_playbooks", "run_batches"]
        case "readonly":
            return ["observe", "fingerprint"]
        default:
            return nil
        }
    }

    private func mintPairToken() async {
        isMinting = true
        defer { isMinting = false }
        do {
            let trimmedUrl = companionBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            pairingResult = try await model.server.pairCompanionDevice(
                deviceName: deviceName.trimmingCharacters(in: .whitespacesAndNewlines),
                baseUrl: trimmedUrl.isEmpty ? nil : trimmedUrl,
                hostName: hostName.trimmingCharacters(in: .whitespacesAndNewlines),
                scopes: selectedScopesList,
                includeMailboxGrant: includeMailboxGrant
            )
            await model.loadAgentsStudioData()
            errorMessage = nil
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func renderQRCode(from string: String) -> NSImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(string.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        guard let cgImage = ciContext.createCGImage(scaled, from: scaled.extent) else { return nil }
        return NSImage(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
    }
}
