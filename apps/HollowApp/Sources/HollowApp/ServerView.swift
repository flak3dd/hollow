//
//  ServerView.swift
//  Hollow
//
//  Server status, diagnostics and controls.
//

import AppKit
import SwiftUI

struct ServerView: View {
    @Bindable var model: AppModel
    @State private var confirmStopServer = false
    @State private var confirmRestartServer = false
    @State private var confirmStopAllBrowsers = false
    @State private var showPairiOSSheet = false
    @State private var tunnelProvider = "cloudflared_quick"
    @State private var tunnelPublicUrl = ""
    @State private var tunnelToken = ""
    @State private var tunnelBusy = false
    @State private var tunnelError: String?
    @State private var copiedTunnelUrl = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                headline

                if case let .failed(reason) = model.serverState {
                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Startup or server error")
                        Card {
                            VStack(alignment: .leading, spacing: 8) {
                                Label("Server needs attention", systemImage: "exclamationmark.triangle.fill")
                                    .font(Typo.value)
                                    .foregroundStyle(Palette.failedInk)
                                Text(reason)
                                    .font(Typo.body)
                                    .foregroundStyle(Palette.text)
                                    .textSelection(.enabled)
                                    .fixedSize(horizontal: false, vertical: true)
                                Text("Check Logs for server output, then try Start server again. The hollow-api executable must be available to Hollow.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }

                controlsCard
                endpointsCard
                tunnelCard
                agentCard
                dataCard
            }
            .frame(maxWidth: 900, alignment: .leading)
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .task(id: model.serverState) {
            if model.serverState.isRunning {
                await model.server.refreshTunnelStatus()
            }
        }
    }

    private var headline: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Local server")
                .font(.system(.title, weight: .semibold))
                .foregroundStyle(Palette.text)
            Card {
                HStack(alignment: .top, spacing: 10) {
                    StatusDot(color: model.serverState.tint, size: 9, glow: model.serverState.isRunning)
                        .padding(.top, 5)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(statusTitle)
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        Text(statusDetail)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 0)
                }
            }
        }
    }

    private var statusTitle: String {
        switch model.serverState {
        case .running: "Running"
        case .starting: "Starting"
        case .stopped: "Stopped"
        case .failed: "Failed"
        }
    }

    private var statusDetail: String {
        switch model.serverState {
        case let .running(port):
            let agents = model.agentTasks.filter { $0.isLive }.count
            let agentPart = agents > 0 ? " · \(agents) active agent task\(agents == 1 ? "" : "s")" : ""
            guard model.hasCurrentWorkspaceData else {
                return "127.0.0.1:\(port) · Workspace data loading or unavailable\(agentPart)"
            }
            return "127.0.0.1:\(port) · \(model.profiles.count) profiles · \(model.running.count) live browsers\(agentPart)"
        case .starting:
            return "Waiting for the local API to become ready."
        case .stopped:
            return "Start the server to load profiles and use the local API."
        case .failed:
            return "The server is not available. Review the error below and Logs."
        }
    }

    private var controlsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Controls")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Stopping or restarting the server attempts to stop tracked browsers and ends in-memory agent tasks. Stop failures may not be reported.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 180), spacing: 8)], alignment: .leading, spacing: 8) {
                        Button {
                            Task { await model.startServer() }
                        } label: {
                            Label("Start server", systemImage: "play.fill")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(model.serverState.isRunning || model.serverState.isStarting)

                        Button {
                            if model.hasCurrentWorkspaceData && model.running.isEmpty && !model.agentTasks.contains(where: { $0.isLive }) {
                                Task { await model.stopServer() }
                            } else {
                                confirmStopServer = true
                            }
                        } label: {
                            Label("Stop server & browsers", systemImage: "stop.fill")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                        .disabled(!model.serverState.isRunning)
                        .confirmationDialog("Stop the server?", isPresented: $confirmStopServer, titleVisibility: .visible) {
                            Button("Stop server & browsers", role: .destructive) {
                                Task { await model.stopServer() }
                            }
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("Hollow will attempt to stop tracked browsers, then stop the API. In-memory agent tasks end, and unsaved browser work may be lost. Stop failures may not be reported.")
                        }

                        Button {
                            if !model.serverState.isRunning || (model.hasCurrentWorkspaceData && model.running.isEmpty && !model.agentTasks.contains(where: { $0.isLive })) {
                                Task { await model.restartServer() }
                            } else {
                                confirmRestartServer = true
                            }
                        } label: {
                            Label("Restart server", systemImage: "arrow.clockwise.circle")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(model.serverState.isStarting)
                        .help("Stop then start the local API")
                        .confirmationDialog("Restart the server?", isPresented: $confirmRestartServer, titleVisibility: .visible) {
                            Button("Restart (stop browsers first)", role: .destructive) {
                                Task { await model.restartServer() }
                            }
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("Hollow will attempt to stop tracked browsers before restarting. In-memory agent tasks end, and unsaved browser work may be lost. Stop failures may not be reported.")
                        }

                        Button {
                            confirmStopAllBrowsers = true
                        } label: {
                            Label("Stop all browsers", systemImage: "stop.circle")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.starting))
                        .disabled(model.running.isEmpty)
                        .help("Request stops for tracked browsers without stopping the API")
                        .confirmationDialog("Stop all tracked browsers?", isPresented: $confirmStopAllBrowsers, titleVisibility: .visible) {
                            Button("Stop all browsers", role: .destructive) {
                                Task { await model.stopAllLiveBrowsers() }
                            }
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("Unsaved changes may be lost. Stop failures may not be reported; check server status and logs.")
                        }

                        Button {
                            Task { await model.refresh() }
                        } label: {
                            Label("Refresh data", systemImage: "arrow.clockwise")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle())
                        .disabled(!model.serverState.isRunning)
                        .help("Reload profiles, libraries, and server settings")
                    }
                }
            }
        }
    }

    private var endpointsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Local endpoints")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    if case let .running(port) = model.serverState {
                        endpoint("API", "http://127.0.0.1:\(port)")
                        endpoint("Web panel", "http://127.0.0.1:\(port)/")
                        Text("The API listens on loopback. Protected API calls need the bearer token in api.token under the data root; keep it private. Open web panel uses a single-use bootstrap session rather than embedding api.token in HTML.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    } else if model.serverState.isStarting {
                        Text("Endpoints will appear when the server is ready.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    } else {
                        Text("The server is not listening. Start it to see the local endpoints.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                }
            }
        }
    }

    private var tunnelCard: some View {
        let status = model.server.tunnelStatus
        let selectedInfo = status?.availableProviders.first(where: { $0.id == tunnelProvider })
        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "HTTPS tunnel (iPhone & iPad companion)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    if !model.serverState.isRunning {
                        Text("Start the local server to launch an HTTPS tunnel for your iPhone or iPad.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    } else {
                        HStack(alignment: .center, spacing: 10) {
                            StatusDot(
                                color: (status?.active == true) ? Palette.live : Palette.textFaint,
                                size: 9,
                                glow: status?.active == true
                            )
                            VStack(alignment: .leading, spacing: 2) {
                                Text(status?.active == true ? "HTTPS Tunnel Active" : "Tunnel Offline (Loopback Only)")
                                    .font(Typo.value)
                                    .foregroundStyle(Palette.text)
                                Text("Admits least-privilege hlw_tok_ companion tokens only. /panel and root api.token stay strictly loopback-only.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer()
                        }

                        if let url = status?.publicUrl, status?.active == true {
                            endpoint("Public HTTPS URL", url)
                            HStack(spacing: 8) {
                                Button {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(url, forType: .string)
                                    copiedTunnelUrl = true
                                } label: {
                                    Label(copiedTunnelUrl ? "Copied HTTPS URL" : "Copy HTTPS URL", systemImage: copiedTunnelUrl ? "checkmark" : "doc.on.doc")
                                }
                                .buttonStyle(SlabButtonStyle())

                                Button {
                                    showPairiOSSheet = true
                                } label: {
                                    Label("Pair iPhone QR", systemImage: "qrcode")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                                Button {
                                    Task { await stopTunnel() }
                                } label: {
                                    Label(tunnelBusy ? "Stopping…" : "Stop Tunnel", systemImage: "stop.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                                .disabled(tunnelBusy)
                            }
                        } else {
                            VStack(alignment: .leading, spacing: 8) {
                                Picker("Provider", selection: $tunnelProvider) {
                                    Text("Cloudflare Quick Tunnel (Zero-Account HTTPS)").tag("cloudflared_quick")
                                    Text("Cloudflare Named Tunnel (Custom Domain)").tag("cloudflared_token")
                                    Text("Tailscale Serve (Private Tailnet HTTPS)").tag("tailscale_serve")
                                    Text("Tailscale Funnel (Public HTTPS)").tag("tailscale_funnel")
                                    Text("Custom HTTPS Reverse Proxy").tag("custom_https")
                                }
                                .pickerStyle(.menu)

                                if let detail = selectedInfo?.detail {
                                    Text(detail)
                                        .font(Typo.small)
                                        .foregroundStyle(selectedInfo?.available == false ? Palette.startingInk : Palette.textDim)
                                        .fixedSize(horizontal: false, vertical: true)
                                }

                                if tunnelProvider == "cloudflared_token" || tunnelProvider == "custom_https" {
                                    TextField("Public HTTPS URL (e.g. https://hollow.yourdomain.com)", text: $tunnelPublicUrl)
                                        .textFieldStyle(.roundedBorder)
                                }
                                if tunnelProvider == "cloudflared_token" {
                                    SecureField("Cloudflare Tunnel Token (passed via TUNNEL_TOKEN env)", text: $tunnelToken)
                                        .textFieldStyle(.roundedBorder)
                                }

                                HStack(spacing: 8) {
                                    Button {
                                        Task { await startTunnel() }
                                    } label: {
                                        Label(tunnelBusy ? "Starting HTTPS Tunnel…" : "Start HTTPS Tunnel", systemImage: "lock.shield.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                                    .disabled(tunnelBusy)

                                    Button {
                                        Task {
                                            tunnelError = nil
                                            await model.server.refreshTunnelStatus()
                                        }
                                    } label: {
                                        Label("Refresh", systemImage: "arrow.clockwise")
                                    }
                                    .buttonStyle(SlabButtonStyle())
                                    .disabled(tunnelBusy)
                                }
                            }
                        }

                        if let err = tunnelError ?? status?.lastError {
                            Text(err)
                                .font(Typo.small)
                                .foregroundStyle(Palette.failedInk)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
    }

    private func startTunnel() async {
        tunnelBusy = true
        tunnelError = nil
        copiedTunnelUrl = false
        defer { tunnelBusy = false }
        do {
            let trimmedUrl = tunnelPublicUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            let trimmedTok = tunnelToken.trimmingCharacters(in: .whitespacesAndNewlines)
            _ = try await model.server.startTunnel(
                provider: tunnelProvider,
                publicUrl: trimmedUrl.isEmpty ? nil : trimmedUrl,
                tunnelToken: trimmedTok.isEmpty ? nil : trimmedTok
            )
            tunnelToken = ""
        } catch {
            tunnelError = error.localizedDescription
        }
    }

    private func stopTunnel() async {
        tunnelBusy = true
        tunnelError = nil
        copiedTunnelUrl = false
        defer { tunnelBusy = false }
        do {
            _ = try await model.server.stopTunnel()
        } catch {
            tunnelError = error.localizedDescription
        }
    }

    private var agentCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Agent diagnostics")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    if !model.serverState.isRunning {
                        Text("Start the server to load agent configuration.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    } else if let cfg = model.agentConfig {
                        Text(cfg.hasApiKey ? "API key in last loaded configuration" : "No API key in last loaded configuration")
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        Text("A configured key has not necessarily been verified by the provider.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                        endpoint("Model", cfg.model)
                        endpoint("Endpoint", cfg.baseUrl)
                        let agentLive = model.agentTasks.filter { $0.isLive }.count
                        if agentLive > 0 {
                            endpoint("Active tasks", "\(agentLive)")
                        }
                    } else {
                        Text("Agent configuration is unavailable. Try Refresh data.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                }
            }
        }
    }

    private var dataCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Data")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    endpoint("Data root", model.server.dataRoot.path)
                    Text("Profiles, server data, and the API token are stored here.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 160), spacing: 8)], alignment: .leading, spacing: 8) {
                        Button {
                            model.server.revealDataRoot()
                        } label: {
                            Label("Reveal data in Finder", systemImage: "folder")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle())

                        Button {
                            model.server.openPanel()
                        } label: {
                            Label("Open web panel", systemImage: "safari")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle())
                        .disabled(!model.serverState.isRunning)

                        Button {
                            showPairiOSSheet = true
                        } label: {
                            Label("Pair iPhone / iPad", systemImage: "qrcode")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(!model.serverState.isRunning)
                    }
                }
            }
            .sheet(isPresented: $showPairiOSSheet) {
                CompanionPairingSheet(model: model)
            }
        }
    }

    private func endpoint(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label)
                .font(Typo.small.weight(.medium))
                .foregroundStyle(Palette.textDim)
            Text(value)
                .font(Typo.mono)
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
