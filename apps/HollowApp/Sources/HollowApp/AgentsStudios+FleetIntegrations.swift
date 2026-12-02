//
//  AgentsStudios+FleetIntegrations.swift
//  Hollow
//
//  Batches, Schedules & MCP / HTTP API studio tab (#10).
//

import SwiftUI
import AppKit

extension AgentsView {
    // MARK: - Multi-Profile Fleet Batches

    var fleetBatchesSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Multi-Profile Fleet Batches",
                trailing: model.fleetBatches.isEmpty ? nil : "\(model.fleetBatches.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Dispatch an agent task or saved playbook across multiple isolated profiles in parallel, optionally enforcing unique verified proxy egress IPs across every partition.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 10) {
                        MonoField(placeholder: "Batch name", text: $batchNameInput)
                        Picker("Workload", selection: $batchWorkloadKind) {
                            Text("Agent Task Prompt").tag("task")
                            Text("Saved Playbook").tag("playbook")
                        }
                        .labelsHidden()
                        .pickerStyle(.segmented)
                        .frame(width: 240)
                        Stepper("Concurrency: \(batchConcurrency)", value: $batchConcurrency, in: 1...8)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }

                    if !model.profiles.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                Button(batchSelectedProfiles.count == model.profiles.count ? "Clear All" : "Select All") {
                                    if batchSelectedProfiles.count == model.profiles.count {
                                        batchSelectedProfiles.removeAll()
                                    } else {
                                        batchSelectedProfiles = Set(model.profiles.map(\.id))
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                                ForEach(model.profiles) { p in
                                    let on = batchSelectedProfiles.contains(p.id)
                                    Button {
                                        if on { batchSelectedProfiles.remove(p.id) }
                                        else { batchSelectedProfiles.insert(p.id) }
                                    } label: {
                                        HStack(spacing: 5) {
                                            profileLamp(p.color, running: model.running[p.id] != nil, size: 6)
                                            Text(p.name).font(Typo.monoSmall)
                                            if on { Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)) }
                                        }
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 5)
                                        .background(on ? Palette.accent.opacity(0.2) : Palette.inset)
                                        .foregroundStyle(on ? Palette.accent : Palette.textDim)
                                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    if batchWorkloadKind == "playbook" {
                        Picker("Playbook", selection: $batchPlaybookId) {
                            Text("Select saved playbook").tag(String?.none)
                            ForEach(model.savedPlaybooks) { pb in
                                Text(pb.name).tag(String?.some(pb.id))
                            }
                        }
                        .tint(Palette.accent)
                    } else {
                        MonoField(placeholder: "Task prompt for every selected profile…", text: $batchTaskPrompt)
                    }

                    HStack(spacing: 14) {
                        Toggle("Enforce unique egress IP across batch", isOn: $batchEnforceUniqueIp)
                            .toggleStyle(.switch)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .controlSize(.small)
                        Toggle("Stop launched browsers on completion", isOn: $batchStopOnComplete)
                            .toggleStyle(.switch)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .controlSize(.small)
                        Spacer()
                        Button {
                            let workload: BatchWorkloadInputModel = batchWorkloadKind == "playbook"
                                ? BatchWorkloadInputModel(kind: "playbook", playbookId: batchPlaybookId, params: [:])
                                : BatchWorkloadInputModel(
                                    kind: "task",
                                    spec: AgentTaskSpec(
                                        task: batchTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines),
                                        url: nil,
                                        maxSteps: 24,
                                        credentials: []
                                    )
                                )
                            let spec = BatchSpecInputModel(
                                name: batchNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "Fleet Run" : batchNameInput,
                                profileIds: Array(batchSelectedProfiles),
                                workload: workload,
                                concurrency: batchConcurrency,
                                enforceUniqueEgressIp: batchEnforceUniqueIp,
                                stopBrowserOnComplete: batchStopOnComplete
                            )
                            Task { await model.startFleetBatch(spec) }
                        } label: {
                            Label("Start Fleet Batch", systemImage: "bolt.horizontal.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(
                            !model.serverState.isRunning
                                || batchSelectedProfiles.isEmpty
                                || (batchWorkloadKind == "task" && batchTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                                || (batchWorkloadKind == "playbook" && batchPlaybookId == nil)
                        )
                    }

                    if !model.fleetBatches.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        VStack(spacing: 8) {
                            ForEach(model.fleetBatches) { b in
                                HStack(spacing: 8) {
                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 6) {
                                            Text(b.name)
                                                .font(Typo.small.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                            PillBadge(
                                                text: b.state.uppercased(),
                                                tint: b.isLive ? Palette.starting : (b.failedCount == 0 ? Palette.live : Palette.failed)
                                            )
                                            PillBadge(
                                                text: "\(b.succeededCount)/\(b.partitions.count) OK · \(b.failedCount) FAIL",
                                                tint: Palette.textDim
                                            )
                                        }
                                        Text(
                                            b.partitions.map { p in
                                                let pName = model.profiles.first(where: { $0.id == p.profileId })?.name ?? String(p.profileId.prefix(6))
                                                return "\(pName):\(p.state)"
                                            }.joined(separator: " · ")
                                        )
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                    }
                                    Spacer()
                                    if b.isLive {
                                        Button("Cancel") {
                                            Task { await model.cancelFleetBatch(id: b.id) }
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                    }
                                }
                                .padding(9)
                                .background(Palette.inset)
                                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Recurring Schedules

    var schedulesSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Recurring Schedules & Jitter",
                trailing: model.agentSchedules.isEmpty ? nil : "\(model.agentSchedules.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Run recurring profile tasks on a cron expression or fixed interval with configurable human timing jitter.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Name") {
                            MonoField(placeholder: "Morning inbox triage", text: $scheduleNameInput)
                        }
                    } trailing: {
                        FieldRow(label: "Profile") {
                            Picker("Schedule profile", selection: $scheduleProfileId) {
                                Text("Select profile").tag(String?.none)
                                ForEach(model.profiles) { p in
                                    Text(p.name).tag(String?.some(p.id))
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                        }
                    }

                    MonoField(placeholder: "Task prompt to run on schedule…", text: $scheduleTaskInput)

                    HStack(spacing: 10) {
                        Picker("Cadence", selection: $scheduleMode) {
                            Text("Cron / Preset").tag("cron")
                            Text("Interval (min)").tag("interval")
                        }
                        .labelsHidden()
                        .pickerStyle(.segmented)
                        .frame(width: 210)

                        if scheduleMode == "cron" {
                            MonoField(placeholder: "hourly, daily, or */30 * * * *", text: $scheduleCronInput)
                        } else {
                            MonoField(placeholder: "Minutes (e.g. 60)", text: $scheduleIntervalMinsInput)
                                .frame(width: 150)
                        }

                        MonoField(placeholder: "Jitter s (45)", text: $scheduleJitterSecsInput)
                            .frame(width: 120)

                        Button {
                            guard let pid = scheduleProfileId else { return }
                            let jitter = Int(scheduleJitterSecsInput)
                            let mins = max(1, Int(scheduleIntervalMinsInput) ?? 60)
                            let spec = ScheduleSpecModel(
                                name: scheduleNameInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                profileId: pid,
                                task: scheduleTaskInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                cronish: scheduleMode == "cron" ? scheduleCronInput.trimmingCharacters(in: .whitespacesAndNewlines) : nil,
                                repeatWindowSecs: scheduleMode == "interval" ? mins * 60 : nil,
                                jitterSecs: jitter
                            )
                            Task {
                                if await model.createAgentSchedule(spec) {
                                    scheduleNameInput = ""
                                    scheduleTaskInput = ""
                                }
                            }
                        } label: {
                            Label("Add Schedule", systemImage: "calendar.badge.plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(
                            !model.serverState.isRunning
                                || scheduleProfileId == nil
                                || scheduleNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                || scheduleTaskInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        )
                    }

                    if !model.agentSchedules.isEmpty {
                        Rectangle().fill(Palette.stroke).frame(height: 1)
                        VStack(spacing: 6) {
                            ForEach(model.agentSchedules) { sc in
                                let pName = model.profiles.first(where: { $0.id == sc.profileId })?.name ?? String(sc.profileId.prefix(8))
                                HStack(spacing: 8) {
                                    StatusDot(color: sc.active ? Palette.live : Palette.textFaint, size: 6, glow: sc.active)
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(sc.name)
                                                .font(Typo.small.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                            PillBadge(text: pName, tint: Palette.accent)
                                            PillBadge(text: sc.cadenceLabel, tint: Palette.textDim)
                                            if let j = sc.spec.jitterSecs, j > 0 {
                                                PillBadge(text: "±\(j)s JITTER", tint: Palette.textDim)
                                            }
                                        }
                                        Text(sc.spec.task)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    Button(sc.active ? "Pause" : "Resume") {
                                        Task { await model.toggleAgentSchedule(id: sc.id, active: !sc.active) }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: sc.active ? Palette.starting : Palette.live, compact: true))
                                    Button {
                                        Task { await model.deleteAgentSchedule(id: sc.id) }
                                    } label: {
                                        Image(systemName: "trash")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                .padding(8)
                                .background(Palette.inset)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - MCP & HTTP Integrations

    var mcpConfigCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "MCP Server")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Let Claude Desktop or Cursor drive your profiles. Hollow adds itself to the app's MCP settings after you confirm, and keeps a backup of the old file. The MCP server speaks stdio — no token is needed.")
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

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    configSnippet(
                        title: "Claude Desktop",
                        subtitle: "Add to ~/Library/Application Support/Claude/claude_desktop_config.json",
                        content: claudeDesktopConfig,
                        id: "claude-desktop"
                    )

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    configSnippet(
                        title: "Cursor / Generic MCP",
                        subtitle: "Add to your MCP client's server list",
                        content: cursorConfig,
                        id: "cursor"
                    )

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 8) {
                        Text("Available MCP Tools (\(Self.mcpTools.count))")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)

                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 4) {
                            ForEach(Self.mcpTools, id: \.0) { tool, desc in
                                HStack(spacing: 6) {
                                    Text(tool)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.accent)
                                        .lineLimit(1)
                                    Text(desc)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                }
                            }
                        }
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
        return HStack(spacing: 8) {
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
                    Label(installed ? "In \(client.rawValue) · update" : "Add to \(client.rawValue)",
                          systemImage: installed ? "checkmark.circle.fill" : "plus.circle")
                }
                .buttonStyle(SlabButtonStyle(tint: installed ? Palette.live : Palette.accent, filled: !installed))
                .disabled(installer == nil)
                .help(installer == nil
                      ? "hollow-mcp wasn't found next to the app, so there's nothing to point \(client.rawValue) at."
                      : "Shows the exact change before anything is written")
            }
        }
    }

    /// One line per AI app that has used hollow-mcp: "Connected · last seen …".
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
                            .foregroundStyle(seen.connected ? Palette.live : Palette.textDim)
                    }
                    .accessibilityElement(children: .combine)
                    .help(seen.version.map { "\(seen.name) \($0)" } ?? seen.name)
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
                 ? "This rewrites \(plan.url.path). The current file is copied next to it as a .hollow-backup first. Other servers in it are kept."
                 : "This creates \(plan.url.path).")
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
            .frame(height: 220)
            .background(Palette.inset, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            Text("Restart \(plan.client.rawValue) afterwards so it picks up the change.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            HStack {
                Spacer()
                Button("Cancel") { installPlan = nil }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button(plan.alreadyInstalled ? "Update" : "Add") {
                    do {
                        let backup = try installer?.apply(plan)
                        installMessage = "Added Hollow to \(plan.client.rawValue)." + (backup.map { " Backup: \($0.path)" } ?? "") + " Restart \(plan.client.rawValue) to use it."
                    } catch {
                        installMessage = "Couldn't write \(plan.url.path): \(error.localizedDescription)"
                    }
                    installPlan = nil
                    installRefresh += 1
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 560)
        .background(Palette.panel)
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

    var httpConfigCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "HTTP API")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("For agents that call the REST API directly. Prefer scoped tokens (`hlw_tok_…`) from Vault & Tokens for external scripts.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    if case let .running(port) = model.serverState {
                        row("BASE URL", "http://127.0.0.1:\(port)")
                        row("TOKEN", model.server.dataRoot.appending(path: "api.token").path)

                        Rectangle().fill(Palette.stroke).frame(height: 1)

                        configSnippet(
                            title: "Example: curl",
                            subtitle: "Read the token, then call any endpoint",
                            content: curlExample(port: port),
                            id: "curl"
                        )
                    } else {
                        HStack(spacing: 8) {
                            Image(systemName: "exclamationmark.circle")
                                .font(.system(size: 12))
                                .foregroundStyle(Palette.textFaint)
                            Text("Start the server to see connection details.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }
                }
            }
        }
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
