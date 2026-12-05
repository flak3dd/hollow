//
//  AgentsStudios+FleetIntegrations.swift
//  Hollow
//
//  Agents → Setup Tab Integrations:
//  - Clean 1-click Desktop AI Apps card (Claude Desktop & Cursor)
//  - Collapsed Developer API cards (API Access Keys, Local HTTP API, Manual MCP Config)
//

import SwiftUI
import AppKit

extension AgentsView {
    // MARK: - Section 2: 1-Click Desktop AI Apps (Claude Desktop & Cursor)

    var desktopAppsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Connect Desktop AI Apps")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Let Claude Desktop or Cursor control your Hollow profiles directly. Hollow backs up your app settings before adding itself — no API token required.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    installButtons
                    connectionRows

                    if let installMessage {
                        Text(installMessage)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }

    private var installer: MCPClientInstaller? {
        guard let binary = ServerController.resolveMcpBinary()?.path else { return nil }
        return MCPClientInstaller(
            home: installerHome ?? FileManager.default.homeDirectoryForCurrentUser,
            mcpBinary: binary,
            dataRoot: model.server.dataRoot.path
        )
    }

    private var installButtons: some View {
        let _ = installRefresh
        return HStack(spacing: 10) {
            ForEach(MCPClientInstaller.Client.allCases) { client in
                let installed = installer?.isInstalled(client) ?? false
                Button {
                    guard let installer else { return }
                    do {
                        installPlan = try installer.plan(for: client)
                    } catch {
                        installMessage = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
                    }
                } label: {
                    Label(
                        installed ? "Connected to \(client.rawValue) · Update" : "Add to \(client.rawValue)",
                        systemImage: installed ? "checkmark.circle.fill" : "plus.circle.fill"
                    )
                }
                .buttonStyle(SlabButtonStyle(tint: installed ? Palette.live : Palette.accent, filled: !installed))
                .disabled(installer == nil)
                .help(installer == nil
                      ? "Build or install Hollow.app so hollow-mcp is available next to the app."
                      : "Preview the exact config change before saving")
            }
        }
    }

    @ViewBuilder
    var connectionRows: some View {
        let now = MCPConnectionStatus.nowSeconds()
        let seenList = self.mcpSeen.isEmpty ? seededClients : self.mcpSeen
        let rows: [(String, MCPClientSeen)] =
            MCPClientInstaller.Client.allCases.compactMap { client in
                MCPConnectionStatus.latest(for: client, in: seenList).map { (client.rawValue, $0) }
            } + MCPConnectionStatus.others(in: seenList).map { ($0.name, $0) }
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(rows, id: \.1.id) { title, seen in
                    HStack(spacing: 6) {
                        Circle()
                            .fill(seen.connected ? Palette.live : Palette.textFaint)
                            .frame(width: 7, height: 7)
                            .accessibilityHidden(true)
                        Text(title)
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.text)
                        Text(MCPConnectionStatus.label(seen, now: now))
                            .font(Typo.small)
                            .foregroundStyle(seen.connected ? Palette.liveInk : Palette.textDim)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    func installConfirmSheet(_ plan: MCPClientInstaller.Plan) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(plan.alreadyInstalled ? "Update Hollow in \(plan.client.rawValue)?" : "Add Hollow to \(plan.client.rawValue)?")
                .font(Typo.title)
                .foregroundStyle(Palette.text)
            Text(plan.existed
                 ? "Hollow will back up your current \(plan.client.rawValue) settings file first and keep any other servers you have configured."
                 : "This creates \(plan.url.path) for \(plan.client.rawValue).")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                Text(plan.newContents)
                    .font(Typo.mono)
                    .foregroundStyle(Palette.text)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(height: 200)
            .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            Text("Restart \(plan.client.rawValue) afterwards so it picks up Hollow.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            HStack {
                Spacer()
                Button("Cancel") { installPlan = nil }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button(plan.alreadyInstalled ? "Update" : "Add") {
                    do {
                        _ = try installer?.apply(plan)
                        installMessage = "Added Hollow to \(plan.client.rawValue). Restart \(plan.client.rawValue) to start using it."
                    } catch {
                        installMessage = "Could not update \(plan.client.rawValue): \(error.localizedDescription)"
                    }
                    installPlan = nil
                    installRefresh += 1
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 540)
        .background(Palette.panel)
    }

    // MARK: - Developer API Section (Collapsed by Default)

    var apiAccessKeysCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "API Access Keys for External Scripts",
                trailing: model.scopedTokens.isEmpty ? nil : "\(model.scopedTokens.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Create limited access keys for custom scripts or CI pipelines instead of sharing Hollow's main local token.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)

                    if let minted = model.lastMintedScopedToken {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Label("Copy your new access key now — it is shown only once", systemImage: "key.horizontal.fill")
                                    .font(Typo.small.weight(.semibold))
                                    .foregroundStyle(Palette.liveInk)
                                Spacer()
                                Button("Copy Key") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(minted, forType: .string)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                Button("Dismiss") {
                                    model.lastMintedScopedToken = nil
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                            Text(minted)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                        }
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.live.opacity(0.10)))
                    }

                    HStack(spacing: 10) {
                        MonoField(placeholder: "Key label (e.g. my-python-script)", text: $tokenNameInput)
                        MonoField(placeholder: "Expires in days (30)", text: $tokenTtlDaysInput)
                            .frame(width: 140)
                        Button {
                            let rpm = Int(tokenRateLimitInput) ?? 120
                            let days = max(1, Int(tokenTtlDaysInput) ?? 30)
                            let input = ScopedTokenInputModel(
                                name: tokenNameInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                allowedProfiles: Array(tokenAllowedProfiles).sorted(),
                                capabilities: tokenCapabilities,
                                rateLimitPerMin: rpm,
                                ttlSeconds: days * 86400
                            )
                            Task {
                                await model.mintScopedAutomationToken(input)
                                tokenNameInput = ""
                            }
                        } label: {
                            Label("Create Key", systemImage: "plus.circle.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning || tokenNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }

                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 6) {
                        capToggle("Read pages & tabs", isOn: $tokenCapabilities.observe)
                        capToggle("Run AI tasks", isOn: $tokenCapabilities.runTasks)
                        capToggle("Run routines", isOn: $tokenCapabilities.runPlaybooks)
                        capToggle("Click & type actions", isOn: $tokenCapabilities.sessionAct)
                        capToggle("Multi-profile runs", isOn: $tokenCapabilities.runBatches)
                        capToggle("Manage cookies", isOn: $tokenCapabilities.manageCookies)
                        capToggle("Profile health checks", isOn: $tokenCapabilities.fingerprint)
                        capToggle("Create/edit profiles", isOn: $tokenCapabilities.manageProfiles)
                        capToggle("Manage saved logins", isOn: $tokenCapabilities.manageVault)
                    }

                    if !model.scopedTokens.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        VStack(spacing: 6) {
                            ForEach(model.scopedTokens) { tok in
                                HStack(spacing: 8) {
                                    Text(tok.name)
                                        .font(Typo.small.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: "\(tok.tokenPrefix)…", tint: Palette.accent)
                                    if let exp = tok.expiresAt {
                                        Text("Expires \(exp.prefix(10))")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    Spacer()
                                    Button("Revoke") {
                                        Task { await model.revokeScopedAutomationToken(id: tok.id) }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                .padding(8)
                                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                            }
                        }
                    }
                }
            }
        }
    }

    var httpConfigCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Local HTTP API")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    if case let .running(port) = model.serverState {
                        row("URL", "http://127.0.0.1:\(port)")
                        row("TOKEN", model.server.dataRoot.appending(path: "api.token").path)
                        configSnippet(
                            title: "Example cURL Request",
                            subtitle: "List profiles over local loopback",
                            content: curlExample(port: port),
                            id: "curl"
                        )
                    } else {
                        Text("Start the local server to view HTTP connection details.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    var manualMcpSnippetsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Manual MCP Configuration & Tool List")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    configSnippet(
                        title: "Claude Desktop JSON",
                        subtitle: "~/Library/Application Support/Claude/claude_desktop_config.json",
                        content: claudeDesktopConfig,
                        id: "claude-desktop"
                    )
                    configSnippet(
                        title: "Cursor / Other MCP Clients",
                        subtitle: "Standard stdio MCP server entry",
                        content: cursorConfig,
                        id: "cursor"
                    )

                    CalmDisclosure(
                        title: "View all \(Self.mcpTools.count) MCP tools",
                        detail: showMcpToolCatalog ? "Hide" : "Show",
                        isExpanded: $showMcpToolCatalog
                    ) {
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 4) {
                            ForEach(Self.mcpTools, id: \.0) { tool, desc in
                                HStack(spacing: 6) {
                                    Text(tool)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.accentInk)
                                        .lineLimit(1)
                                    Text(desc)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                }
                            }
                        }
                        .padding(.top, 8)
                    }
                }
            }
        }
    }

    private var claudeDesktopConfig: String {
        let dataRoot = model.server.dataRoot.path
        let binary = ServerController.resolveMcpBinary()?.path ?? "/path/to/hollow-mcp"
        return """
        {
          "mcpServers": {
            "hollow": {
              "command": "\(binary)",
              "env": {
                "HOLLOW_DATA_DIR": "\(dataRoot)"
              }
            }
          }
        }
        """
    }

    private var cursorConfig: String {
        let dataRoot = model.server.dataRoot.path
        let binary = ServerController.resolveMcpBinary()?.path ?? "/path/to/hollow-mcp"
        return """
        {
          "hollow": {
            "command": "\(binary)",
            "args": [],
            "env": {
              "HOLLOW_DATA_DIR": "\(dataRoot)"
            }
          }
        }
        """
    }

    private func curlExample(port: Int) -> String {
        let tokenPath = model.server.dataRoot.appending(path: "api.token").path
        return """
        TOKEN=$(cat \(shellSingleQuoted(tokenPath)))
        curl -s http://127.0.0.1:\(port)/profiles \\
          -H "Authorization: Bearer $TOKEN"
        """
    }
}
