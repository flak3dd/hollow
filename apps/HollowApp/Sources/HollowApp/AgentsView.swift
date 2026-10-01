//
//  AgentsView.swift
//  Hollow
//
//  Configure how AI agents connect to and use Hollow.
//
//  Hollow exposes two agent-facing surfaces: an MCP stdio server and a
//  bearer-authenticated HTTP API. This view helps a user wire either of
//  them into a model client (Claude Desktop, Cursor, a custom harness)
//  without hunting through docs or hand-assembling JSON blocks.
//
//  Additionally, this view features first-class integration with Browser Use
//  Cloud and its flagship `bu-ultra` vision-reasoning model for cloud automation
//  and local CDP steering.
//

import SwiftUI
import AppKit

// MARK: - Agent preset model

/// A named agent configuration. Stored locally in the app, not on the server.
struct AgentPreset: Identifiable, Codable, Hashable, Sendable {
    var id = UUID()
    var name: String = ""
    var provider: AgentProvider = .browserUse
    /// Profile ids this agent is allowed to operate on. Empty means "all".
    var allowedProfiles: [String] = []
    var capabilities: AgentCapabilities = AgentCapabilities()
    var notes: String = ""
}

enum AgentProvider: String, Codable, Hashable, Sendable, CaseIterable {
    case browserUse = "Browser Use Cloud (bu-ultra)"
    case claude = "Claude"
    case openai = "OpenAI"
    case cursor = "Cursor"
    case custom = "Custom"

    var icon: String {
        switch self {
        case .browserUse: "sparkles.rectangle.stack"
        case .claude: "brain.head.profile"
        case .openai: "sparkle"
        case .cursor: "cursorarrow.rays"
        case .custom: "wrench.and.screwdriver"
        }
    }
}

/// What an agent is allowed to do through the API.
struct AgentCapabilities: Codable, Hashable, Sendable {
    var canLaunch: Bool = true
    var canStop: Bool = true
    var canCreateProfiles: Bool = true
    var canDeleteProfiles: Bool = false
    var canManageProxies: Bool = false
    var canFingerprint: Bool = true
    var canManageCookies: Bool = true
    var canSetAppearance: Bool = false
}

// MARK: - View

struct AgentsView: View {
    @Bindable var model: AppModel

    @State private var presets: [AgentPreset] = []
    @State private var selectedPresetId: UUID?
    @State private var showingDeleteConfirm = false
    @State private var copiedField: String?

    // MARK: - Browser Use Cloud (bu-ultra) State
    @State private var buConfig = BrowserUseConfig()
    @State private var buApiKeyInput: String = ""
    @State private var showApiKey: Bool = false
    @State private var buTaskPrompt: String = "Navigate to https://news.ycombinator.com and summarize the top 3 stories"
    @State private var isBuExecuting: Bool = false
    @State private var buCurrentRun: BrowserUseRun?
    @State private var buStatusText: String?
    @State private var buPollingTask: Task<Void, Never>?
    @State private var selectedRecipeTab: Int = 0

    // MARK: - Local agent state

    @State private var agentModelInput: String = ""
    @State private var agentBaseUrlInput: String = ""
    @State private var agentApiKeyInput: String = ""
    @State private var agentEndpointNameInput: String = ""
    /// Endpoint currently loaded into the edit form (nil while composing a new one).
    @State private var editingEndpointId: String? = nil
    @State private var showAgentKey: Bool = false
    @State private var agentProfileId: String?
    @State private var agentPrompt: String = ""
    @State private var agentTargetUrl: String = ""
    @State private var credentialEntries: [SiteCredentialModel] = []

    private var agentTaskForSelectedProfile: AgentTaskView? {
        guard let pid = agentProfileId else { return nil }
        return model.agentTasks.first { $0.profileId == pid && $0.isLive }
    }

    private var isAgentRunning: Bool {
        agentProfileId.map { model.agentBusy.contains($0) } ?? false
            || (agentTaskForSelectedProfile?.isLive ?? false)
    }

    private var selectedPreset: Binding<AgentPreset>? {
        guard let id = selectedPresetId,
              let index = presets.firstIndex(where: { $0.id == id }) else { return nil }
        return $presets[index]
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                headline

                connectionCard

                localAgentCard

                browserUseUltraCard

                mcpConfigCard
                httpConfigCard

                presetsSection
            }
            .padding(18)
        }
        .onAppear {
            loadPresets()
            loadBuConfig()
            loadAgentConfig()
        }
        .onChange(of: presets) { _, _ in savePresets() }
    }

    // MARK: - Headline

    private var headline: some View {
        HStack(spacing: 12) {
            Image(systemName: "brain.head.profile")
                .font(.system(size: 22))
                .foregroundStyle(Palette.accent)
            VStack(alignment: .leading, spacing: 3) {
                Text("Agent Integrations")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Text("Configure AI agent integrations, Browser Use Cloud (bu-ultra), MCP tools, and local CDP bridges.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
            Spacer()
        }
    }

    // MARK: - Connection overview

    private var connectionCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Hollow Environment")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    if case let .running(port) = model.serverState {
                        row("STATUS", "Online", tint: Palette.live)
                        row("API", "http://127.0.0.1:\(port)")
                        row("MCP", "stdio · hollow-mcp")
                        row("TOOLS", "18 MCP tools available")
                    } else {
                        HStack(spacing: 8) {
                            Image(systemName: "exclamationmark.circle")
                                .font(.system(size: 12))
                                .foregroundStyle(Palette.textFaint)
                            Text("Start the server to enable agent connections.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }
                }
            }
        }
    }

    // MARK: - Local Agentic Automation

    private var localAgentCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Local Agentic Automation")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "brain.head.profile")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Hollow Agent")
                                .font(Typo.heading)
                                .foregroundStyle(Palette.text)
                            Text("Drives the profile's own browser. Starts it if stopped, records every step. Needs a model provider configured below.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Local endpoints catalogue — pick which OpenAI-compat
                    // server on the LAN (or elsewhere) local agent tasks use.
                    Text("Local model endpoints")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)

                    FieldRow(label: "Active") {
                        Picker("Active endpoint", selection: Binding(
                            get: { model.agentConfig?.activeEndpointId ?? editingEndpointId },
                            set: { newId in
                                guard let newId else { return }
                                selectActiveEndpoint(id: newId)
                            }
                        )) {
                            ForEach(model.agentConfig?.endpoints ?? []) { ep in
                                Text("\(ep.name) · \(ep.model)").tag(String?.some(ep.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 320)
                        .disabled(!(model.agentConfig?.endpoints.isEmpty == false) || !model.serverState.isRunning)
                    }

                    if let endpoints = model.agentConfig?.endpoints, !endpoints.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(endpoints) { ep in
                                HStack(spacing: 8) {
                                    StatusDot(
                                        color: ep.id == model.agentConfig?.activeEndpointId
                                            ? Palette.live : Palette.textFaint,
                                        size: 6
                                    )
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(ep.name)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.text)
                                        Text("\(ep.model) @ \(ep.baseUrl)")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .lineLimit(1)
                                    }
                                    Spacer(minLength: 8)
                                    if ep.hasApiKey {
                                        Text("key")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.live)
                                    }
                                    Button("Edit") {
                                        loadEndpointIntoForm(ep)
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.strokeStrong))
                                    .controlSize(.small)
                                    Button("Delete") {
                                        deleteEndpoint(id: ep.id)
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                                    .controlSize(.small)
                                    .disabled((model.agentConfig?.endpoints.count ?? 0) <= 1
                                              || !model.serverState.isRunning)
                                    .help((model.agentConfig?.endpoints.count ?? 0) <= 1
                                          ? "Keep at least one endpoint"
                                          : "Remove this saved endpoint")
                                }
                                .padding(.vertical, 2)
                            }
                        }
                    }

                    FieldRow(label: "Name") {
                        TextField("e.g. GX10 Venus", text: $agentEndpointNameInput)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .frame(maxWidth: 260)
                    }

                    FieldRow(label: "Model") {
                        TextField("e.g. UI-Venus", text: $agentModelInput)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .frame(maxWidth: 260)
                    }

                    FieldRow(label: "Base URL") {
                        TextField("http://gx10.local:8002/v1", text: $agentBaseUrlInput)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .frame(maxWidth: 260)
                    }

                    FieldRow(label: "API Key") {
                        HStack(spacing: 8) {
                            if showAgentKey {
                                TextField("Enter API key", text: $agentApiKeyInput)
                                    .textFieldStyle(.plain)
                                    .font(Typo.mono)
                            } else {
                                SecureField("Enter API key", text: $agentApiKeyInput)
                                    .textFieldStyle(.plain)
                                    .font(Typo.mono)
                            }
                            Button {
                                showAgentKey.toggle()
                            } label: {
                                Image(systemName: showAgentKey ? "eye.slash" : "eye")
                                    .font(.system(size: 11))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    HStack(spacing: 8) {
                        Button {
                            beginNewEndpoint()
                        } label: { Text("New").font(Typo.monoSmall) }
                            .buttonStyle(SlabButtonStyle(tint: Palette.strokeStrong))
                            .disabled(!model.serverState.isRunning)

                        Button {
                            saveAgentConfig()
                        } label: {
                            Text(editingEndpointId == nil ? "Add endpoint" : "Save endpoint")
                                .font(Typo.monoSmall)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(!model.serverState.isRunning)
                        .help(model.serverState.isRunning
                              ? "Write endpoints to agent.json under the data directory"
                              : "Start the server to save agent configuration")

                        Spacer()

                        let hasKey = model.agentConfig?.hasApiKey ?? false
                        StatusDot(color: hasKey ? Palette.live : Palette.textFaint, size: 6)
                        Text(hasKey ? "Active key stored" : "No key on active")
                            .font(Typo.monoSmall)
                            .foregroundStyle(hasKey ? Palette.live : Palette.textFaint)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Task runner
                    FieldRow(label: "Profile") {
                        Picker("Profile", selection: $agentProfileId) {
                            Text("(pick one)").tag(String?.none)
                            ForEach(model.profiles) { profile in
                                let running = model.running[profile.id] != nil
                                Text("\(profile.name)\(running ? " (Running)" : "")").tag(String?.some(profile.id))
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 280)
                    }

                    TextField("Task description...", text: $agentPrompt, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(Typo.body)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2...4)
                        .padding(8)
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                        )

                    FieldRow(label: "Start URL") {
                        TextField("https://example.com", text: $agentTargetUrl)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .frame(maxWidth: 260)
                    }

                    // Credentials
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("Credentials")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .frame(width: 80, alignment: .leading)
                            Button {
                                credentialEntries.append(SiteCredentialModel(site: "", username: "", password: ""))
                            } label: {
                                HStack(spacing: 4) {
                                    Image(systemName: "plus.circle").font(.system(size: 10))
                                    Text("Add").font(Typo.monoSmall)
                                }
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(Palette.accent)
                            Button {
                                importCredentialFile()
                            } label: {
                                HStack(spacing: 4) {
                                    Image(systemName: "doc.badge.arrow.up").font(.system(size: 10))
                                    Text("File").font(Typo.monoSmall)
                                }
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(Palette.accent)
                        }

                        ForEach($credentialEntries.indices, id: \.self) { i in
                            let entry = $credentialEntries[i]
                            VStack(spacing: 4) {
                                TextField("Site (https://example.com)", text: entry.site)
                                    .textFieldStyle(.plain)
                                    .font(Typo.monoSmall)
                                    .padding(4)
                                    .background(Palette.inset)
                                HStack(spacing: 6) {
                                    TextField("Username", text: entry.username)
                                        .textFieldStyle(.plain)
                                        .font(Typo.monoSmall)
                                        .padding(4)
                                        .background(Palette.inset)
                                    SecureField("Password", text: entry.password)
                                        .textFieldStyle(.plain)
                                        .font(Typo.monoSmall)
                                        .padding(4)
                                        .background(Palette.inset)
                                    Button {
                                        credentialEntries.remove(at: i)
                                    } label: {
                                        Image(systemName: "xmark.circle.fill")
                                            .font(.system(size: 12))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(6)
                            .background(Palette.inset.opacity(0.5))
                            .overlay(
                                RoundedRectangle(cornerRadius: 4, style: .continuous)
                                    .strokeBorder(Palette.stroke, lineWidth: 1)
                            )
                        }
                    }

                    HStack(spacing: 10) {
                        Button {
                            executeLocalTask()
                        } label: {
                            HStack(spacing: 6) {
                                if isAgentRunning {
                                    ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                                } else {
                                    Image(systemName: "play.fill").font(.system(size: 10))
                                }
                                Text(isAgentRunning ? "Task running…" : "Run Task")
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(isAgentRunning || agentPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || agentProfileId == nil)

                        if isAgentRunning {
                            Button { cancelLocalTask() } label: { Text("Cancel") }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                        }
                        Spacer()
                    }

                    // Live task view
                    if let task = agentTaskForSelectedProfile {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 8) {
                                Text("TASK \(task.id.prefix(12))…")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                                Text(task.state.uppercased())
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(
                                        task.isDone ? Palette.live
                                            : task.isFailed ? Palette.failed
                                            : Palette.starting
                                    )
                                    .padding(.horizontal, 5).padding(.vertical, 1)
                                    .background(
                                        (task.isDone ? Palette.live
                                            : task.isFailed ? Palette.failed
                                            : Palette.starting).opacity(0.12)
                                    )
                                    .clipShape(RoundedRectangle(cornerRadius: 3))
                                Spacer()
                                if !task.steps.isEmpty {
                                    Text("\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                }
                            }

                            if !task.steps.isEmpty {
                                VStack(alignment: .leading, spacing: 3) {
                                    ForEach(task.steps.suffix(6), id: \.index) { step in
                                        HStack(spacing: 6) {
                                            Text("\(step.index).")
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textFaint)
                                                .frame(width: 20, alignment: .leading)
                                            Text(step.action.action)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.accent)
                                                .frame(width: 72, alignment: .leading)
                                            Text(step.outcome)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textDim)
                                                .lineLimit(1)
                                                .truncationMode(.middle)
                                        }
                                    }
                                    if task.steps.count > 6 {
                                        Text("… \(task.steps.count - 6) more steps")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                }
                                .padding(.top, 2)
                            }

                            if !task.isLive, let summary = task.error ?? task.result {
                                Text(summary)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(task.isDone ? Palette.text : Palette.failed)
                                    .padding(8)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Palette.inset)
                                    .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Palette.strokeStrong, lineWidth: 1))
                                    .textSelection(.enabled)
                            }
                        }
                        .padding(.top, 4)
                    }
                }
            }
        }
    }

    private var browserUseUltraCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                SectionLabel(text: "AI Automation · Browser Use Cloud")
                Spacer()
                Text("bu-ultra")
                    .font(.system(size: 9, weight: .bold, design: .monospaced))
                    .foregroundStyle(Palette.live)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Palette.live.opacity(0.15))
                    .clipShape(RoundedRectangle(cornerRadius: 3))
            }

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    // Title and badge
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "sparkles.rectangle.stack")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.live)

                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text("bu-ultra Automation Engine")
                                    .font(Typo.heading)
                                    .foregroundStyle(Palette.text)
                                Text("API V4")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Text("Browser Use Cloud's flagship vision-augmented model for multi-step web automation. Run hosted tasks or connect to local stealth Hollow profiles via CDP.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Configuration: API Key & Model
                    VStack(alignment: .leading, spacing: 10) {
                        FieldRow(label: "API Key") {
                            HStack(spacing: 8) {
                                if showApiKey {
                                    TextField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                        .textFieldStyle(.plain)
                                        .font(Typo.mono)
                                        .foregroundStyle(Palette.text)
                                } else {
                                    SecureField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                        .textFieldStyle(.plain)
                                        .font(Typo.mono)
                                        .foregroundStyle(Palette.text)
                                }

                                Button {
                                    showApiKey.toggle()
                                } label: {
                                    Image(systemName: showApiKey ? "eye.slash" : "eye")
                                        .font(.system(size: 11))
                                        .foregroundStyle(Palette.textFaint)
                                }
                                .buttonStyle(.plain)

                                Button {
                                    buConfig.apiKey = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
                                    saveBuConfig()
                                } label: {
                                    Text("Save")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                            .frame(maxWidth: 360)
                        }

                        FieldRow(label: "Model") {
                            Picker("Model Tier", selection: $buConfig.selectedModel) {
                                ForEach(BrowserUseModelTier.allCases) { tier in
                                    Text(tier.label).tag(tier)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 320)
                            .onChange(of: buConfig.selectedModel) { _, _ in saveBuConfig() }
                        }

                        FieldRow(label: "Profile") {
                            Picker("Hollow Profile", selection: $buConfig.targetProfileId) {
                                Text("None (Standalone Cloud Browser)").tag(String?.none)
                                ForEach(model.profiles) { profile in
                                    let isRunning = model.running[profile.id] != nil
                                    Text("\(profile.name) \(isRunning ? "(Running)" : "")").tag(String?.some(profile.id))
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 320)
                            .onChange(of: buConfig.targetProfileId) { _, _ in saveBuConfig() }
                        }

                        if let targetId = buConfig.targetProfileId, let port = model.running[targetId] {
                            HStack(spacing: 6) {
                                StatusDot(color: Palette.live, size: 6, glow: true)
                                Text("Live CDP Bridge available: cdp://127.0.0.1:\(port)")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.live)
                            }
                            .padding(.leading, 80)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Interactive Task Runner
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Dispatch Task to Browser Use Cloud")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)

                        TextField("Describe the browser automation task...", text: $buTaskPrompt, axis: .vertical)
                            .textFieldStyle(.plain)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...4)
                            .padding(8)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )

                        HStack(spacing: 10) {
                            Button {
                                executeBrowserUseTask()
                            } label: {
                                HStack(spacing: 6) {
                                    if isBuExecuting {
                                        ProgressView()
                                            .scaleEffect(0.6)
                                            .frame(width: 12, height: 12)
                                    } else {
                                        Image(systemName: "play.fill")
                                            .font(.system(size: 10))
                                    }
                                    Text(isBuExecuting ? "Executing task…" : "Run Task with Browser Use Cloud")
                                }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                            .disabled(isBuExecuting || buTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                            if isBuExecuting {
                                Button {
                                    cancelBrowserUseTask()
                                } label: {
                                    Text("Cancel")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            }

                            Spacer()
                        }

                        // Execution status & output
                        if let run = buCurrentRun {
                            VStack(alignment: .leading, spacing: 6) {
                                HStack(spacing: 8) {
                                    Text("RUN \(run.id.prefix(12))…")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)

                                    Text(run.status.uppercased())
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(run.isCompleted ? Palette.live : (run.isFailed ? Palette.failed : Palette.starting))
                                        .padding(.horizontal, 5)
                                        .padding(.vertical, 1)
                                        .background((run.isCompleted ? Palette.live : (run.isFailed ? Palette.failed : Palette.starting)).opacity(0.12))
                                        .clipShape(RoundedRectangle(cornerRadius: 3))

                                    if let modelUsed = run.model {
                                        Text(modelUsed)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.accent)
                                    }

                                    Spacer()

                                    if let res = run.result, !res.isEmpty {
                                        Button {
                                            NSPasteboard.general.clearContents()
                                            NSPasteboard.general.setString(res, forType: .string)
                                        } label: {
                                            Label("Copy Result", systemImage: "doc.on.doc")
                                                .font(Typo.monoSmall)
                                        }
                                        .buttonStyle(.plain)
                                        .foregroundStyle(Palette.textDim)
                                    }
                                }

                                if let res = run.result, !res.isEmpty {
                                    Text(res)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.text)
                                        .padding(8)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.inset)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                                        )
                                        .textSelection(.enabled)
                                }

                                if let err = run.error, !err.isEmpty {
                                    Text(err)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.failed)
                                        .padding(8)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.failed.opacity(0.1))
                                }
                            }
                            .padding(.top, 4)
                        } else if let status = buStatusText {
                            Text(status)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Integration recipes
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("Integration Recipes & SDKs")
                                .font(Typo.heading)
                                .foregroundStyle(Palette.text)
                            Spacer()
                            Picker("", selection: $selectedRecipeTab) {
                                Text("Python SDK").tag(0)
                                Text("CDP Bridge").tag(1)
                                Text("cURL").tag(2)
                                Text("TypeScript").tag(3)
                            }
                            .pickerStyle(.segmented)
                            .frame(maxWidth: 320)
                        }

                        Group {
                            switch selectedRecipeTab {
                            case 0:
                                configSnippet(
                                    title: "Browser Use Cloud SDK (Python)",
                                    subtitle: "Install with `pip install --upgrade browser-use-sdk`",
                                    content: pythonSdkSnippet,
                                    id: "bu-python-sdk"
                                )
                            case 1:
                                configSnippet(
                                    title: "Hollow Local CDP Bridge",
                                    subtitle: "Drives Hollow's stealth profile locally with Browser Use engine",
                                    content: cdpBridgeSnippet,
                                    id: "bu-cdp-bridge"
                                )
                            case 2:
                                configSnippet(
                                    title: "Browser Use Cloud REST API v4",
                                    subtitle: "Direct HTTP call with bu-ultra model",
                                    content: buCurlSnippet,
                                    id: "bu-curl"
                                )
                            default:
                                configSnippet(
                                    title: "Browser Use Cloud TypeScript SDK",
                                    subtitle: "Install with `npm install browser-use-sdk@latest`",
                                    content: tsSdkSnippet,
                                    id: "bu-ts-sdk"
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Browser Use Snippets

    private var pythonSdkSnippet: String {
        let key = buConfig.apiKey.isEmpty ? "your_browser_use_api_key" : buConfig.apiKey
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n    model=\"\(buConfig.selectedModel.rawValue)\""
        return """
        from browser_use_sdk.v4 import BrowserUse

        client = BrowserUse(api_key="\(key)")
        run = client.runs.create(
            task="\(buTaskPrompt)"\(modelArg)
        )
        result = client.runs.wait_for_completion(run.id)
        print(result.result)
        """
    }

    private var cdpBridgeSnippet: String {
        let port: Int
        if let targetId = buConfig.targetProfileId, let runningPort = model.running[targetId] {
            port = runningPort
        } else {
            port = 9222
        }
        return """
        from browser_use import Agent, Browser

        # Connect Browser Use agent directly to Hollow's stealth profile over CDP
        browser = Browser(cdp_url="http://127.0.0.1:\(port)")
        agent = Agent(
            task="\(buTaskPrompt)",
            browser=browser
        )
        agent.run()
        """
    }

    private var buCurlSnippet: String {
        let key = buConfig.apiKey.isEmpty ? "$BROWSER_USE_API_KEY" : buConfig.apiKey
        let modelLine = buConfig.selectedModel == .auto ? "" : ",\n    \"model\": \"\(buConfig.selectedModel.rawValue)\""
        return """
        curl https://api.browser-use.com/api/v4/runs \\
          -H "X-Browser-Use-API-Key: \(key)" \\
          -H "Content-Type: application/json" \\
          -d '{
            "task": "\(buTaskPrompt)"\(modelLine)
          }'
        """
    }

    private var tsSdkSnippet: String {
        let key = buConfig.apiKey.isEmpty ? "your_browser_use_api_key" : buConfig.apiKey
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n  model: \"\(buConfig.selectedModel.rawValue)\""
        return """
        import { BrowserUse } from "browser-use-sdk/v4";

        const client = new BrowserUse({ apiKey: "\(key)" });
        const run = await client.runs.create({
          task: "\(buTaskPrompt)"\(modelArg)
        });
        const result = await client.runs.waitForCompletion(run.id);
        console.log(result.result);
        """
    }
    private func loadAgentConfig() {
        // Await the API read before seeding the fields. Two parallel Tasks used
        // to race: the copy often ran while agentConfig was still nil, so the
        // form showed defaults even when agent.json had real values — and the
        // next Save could overwrite them.
        Task {
            await model.loadAgentConfig()
            applyAgentConfigToForm()
        }
    }

    private func applyAgentConfigToForm() {
        guard let cfg = model.agentConfig else {
            agentEndpointNameInput = "Default"
            agentModelInput = "UI-Venus"
            agentBaseUrlInput = "http://gx10.local:8002/v1"
            agentApiKeyInput = ""
            editingEndpointId = "default"
            return
        }
        let activeId = cfg.activeEndpointId
        let active = cfg.endpoints.first(where: { $0.id == activeId }) ?? cfg.endpoints.first
        if let active {
            loadEndpointIntoForm(active)
        } else {
            agentEndpointNameInput = "Default"
            agentModelInput = cfg.model
            agentBaseUrlInput = cfg.baseUrl
            agentApiKeyInput = ""
            editingEndpointId = activeId
        }
    }

    private func loadEndpointIntoForm(_ ep: LocalEndpointView) {
        editingEndpointId = ep.id
        agentEndpointNameInput = ep.name
        agentModelInput = ep.model
        agentBaseUrlInput = ep.baseUrl
        // API key is write-only on the wire; never echo a stored value.
        agentApiKeyInput = ""
    }

    private func beginNewEndpoint() {
        editingEndpointId = nil
        agentEndpointNameInput = ""
        agentModelInput = ""
        agentBaseUrlInput = "http://"
        agentApiKeyInput = ""
    }

    private func selectActiveEndpoint(id: String) {
        Task {
            await model.setActiveAgentEndpoint(id: id)
            applyAgentConfigToForm()
        }
    }

    private func deleteEndpoint(id: String) {
        guard let cfg = model.agentConfig else { return }
        let remaining = cfg.endpoints.filter { $0.id != id }
        guard !remaining.isEmpty else { return }
        let inputs = remaining.map {
            LocalEndpointInput(id: $0.id, name: $0.name, baseUrl: $0.baseUrl, model: $0.model, apiKey: nil)
        }
        let nextActive = (cfg.activeEndpointId == id)
            ? remaining.first?.id
            : cfg.activeEndpointId
        Task {
            await model.saveAgentEndpoints(endpoints: inputs, activeEndpointId: nextActive)
            applyAgentConfigToForm()
        }
    }

    private func saveAgentConfig() {
        let name = agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let modelName = agentModelInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = agentBaseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !modelName.isEmpty, !base.isEmpty else {
            model.banner = Banner(level: .failure, text: "Name, model, and base URL are required.")
            return
        }

        Task {
            var list: [LocalEndpointInput] = (model.agentConfig?.endpoints ?? []).map {
                LocalEndpointInput(id: $0.id, name: $0.name, baseUrl: $0.baseUrl, model: $0.model, apiKey: nil)
            }
            if let editingId = editingEndpointId,
               let idx = list.firstIndex(where: { $0.id == editingId }) {
                list[idx] = LocalEndpointInput(
                    id: editingId,
                    name: name,
                    baseUrl: base,
                    model: modelName,
                    apiKey: agentApiKeyInput.isEmpty ? nil : agentApiKeyInput
                )
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: editingId)
            } else {
                let newId = UUID().uuidString
                list.append(LocalEndpointInput(
                    id: newId,
                    name: name,
                    baseUrl: base,
                    model: modelName,
                    apiKey: agentApiKeyInput.isEmpty ? nil : agentApiKeyInput
                ))
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: newId)
                editingEndpointId = newId
            }
            applyAgentConfigToForm()
            agentApiKeyInput = ""
        }
    }

    private func executeLocalTask() {
        guard let profileId = agentProfileId,
              !agentPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        Task {
            await model.startAgentTask(
                profileId: profileId,
                task: agentPrompt,
                url: agentTargetUrl.isEmpty ? nil : agentTargetUrl,
                credentials: credentialEntries.filter { !$0.site.isEmpty }
            )
        }
    }

    private func importCredentialFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json, .commaSeparatedText, .plainText]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            do {
                let data = try Data(contentsOf: url)
                let parsed = try JSONDecoder().decode([SiteCredentialModel].self, from: data)
                DispatchQueue.main.async {
                    self.credentialEntries.append(contentsOf: parsed)
                }
            } catch {
                // Try CSV: site,username,password per line
                do {
                    let text = try String(contentsOf: url, encoding: .utf8)
                    var entries: [SiteCredentialModel] = []
                    for line in text.split(separator: "\n") where !line.trimmingCharacters(in: .whitespaces).isEmpty {
                        let parts = line.split(separator: ",", omittingEmptySubsequences: false)
                        if parts.count >= 3 {
                            entries.append(SiteCredentialModel(
                                site: String(parts[0]).trimmingCharacters(in: .whitespaces),
                                username: String(parts[1]).trimmingCharacters(in: .whitespaces),
                                password: String(parts[2]).trimmingCharacters(in: .whitespaces)
                            ))
                        }
                    }
                    if !entries.isEmpty {
                        DispatchQueue.main.async {
                            self.credentialEntries.append(contentsOf: entries)
                        }
                    }
                } catch { /* silent */ }
            }
        }
    }

    private func cancelLocalTask() {
        guard let task = agentTaskForSelectedProfile else { return }
        Task { await model.cancelAgentTask(id: task.id) }
    }

    // MARK: - Task Execution

    private func executeBrowserUseTask() {
        let apiKey = buConfig.apiKey
        guard !apiKey.isEmpty else {
            buStatusText = "Please enter and save your Browser Use API key first."
            return
        }

        isBuExecuting = true
        buStatusText = "Dispatching task to Browser Use Cloud…"
        buCurrentRun = nil

        let client = BrowserUseClient(apiKey: apiKey)
        let task = buTaskPrompt
        let modelChoice = buConfig.selectedModel == .auto ? nil : buConfig.selectedModel.rawValue

        buPollingTask = Task {
            do {
                var run = try await client.createRun(task: task, model: modelChoice)
                await MainActor.run {
                    self.buCurrentRun = run
                    self.buStatusText = "Run started (\(run.id.prefix(8))…). Polling status…"
                }

                // Poll run status every 2 seconds
                while run.isRunning && !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(2))
                    if Task.isCancelled { break }
                    let updated = try await client.getRun(id: run.id)
                    run = updated
                    await MainActor.run {
                        self.buCurrentRun = run
                    }
                }

                await MainActor.run {
                    self.isBuExecuting = false
                    if run.isCompleted {
                        self.buStatusText = "Task completed successfully."
                    } else if run.isFailed {
                        self.buStatusText = run.error.map { "Failed: \($0)" } ?? "Run finished with failure."
                    }
                }
            } catch {
                await MainActor.run {
                    self.isBuExecuting = false
                    self.buStatusText = "Error: \(error.localizedDescription)"
                }
            }
        }
    }

    private func cancelBrowserUseTask() {
        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = false
        if let run = buCurrentRun {
            Task {
                let client = BrowserUseClient(apiKey: buConfig.apiKey)
                try? await client.cancelRun(id: run.id)
            }
        }
        buStatusText = "Task cancelled."
    }

    // MARK: - MCP configuration

    private var mcpConfigCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "MCP Server")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("The MCP server speaks stdio. An AI client launches it as a child process, so the process boundary is the trust boundary — no token is needed.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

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

                    toolsList
                }
            }
        }
    }

    private var claudeDesktopConfig: String {
        let dataRoot = model.server.dataRoot.path
        let binary = ServerController.resolveServerBinary()?.path ?? "/path/to/hollow-mcp"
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
        let binary = ServerController.resolveServerBinary()?.path ?? "/path/to/hollow-mcp"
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

    private var toolsList: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Available MCP Tools")
                .font(Typo.heading)
                .foregroundStyle(Palette.text)

            let tools: [(String, String)] = [
                ("list_profiles", "List all browser profiles"),
                ("create_profile", "Create a new profile"),
                ("delete_profile", "Delete a profile"),
                ("launch_profile", "Start a profile's browser"),
                ("stop_profile", "Stop a profile's browser"),
                ("fingerprint_profile", "Probe a running browser"),
                ("run_task", "Run an agent task on a profile"),
                ("get_task", "Read a task's steps and result"),
                ("cancel_task", "Cancel a running task"),
                ("list_proxies", "List configured proxies"),
                ("get_proxy", "Read one proxy's config"),
                ("create_proxy", "Store a new proxy"),
                ("update_proxy", "Replace a proxy's config"),
                ("delete_proxy", "Remove a proxy"),
                ("get_appearance", "Read the panel skin"),
                ("set_appearance", "Change the panel skin"),
                ("get_agent_config", "Read the model provider settings"),
                ("set_agent_config", "Change the model provider"),
            ]

            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], alignment: .leading, spacing: 4) {
                ForEach(tools, id: \.0) { tool, desc in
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

    // MARK: - HTTP API configuration

    private var httpConfigCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "HTTP API")
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("For agents that call the REST API directly. Every request needs the bearer token from the data root.")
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
        TOKEN=$(cat \(tokenPath))
        curl -s http://127.0.0.1:\(port)/profiles \\
          -H "Authorization: Bearer $TOKEN"
        """
    }

    // MARK: - Agent presets

    private var presetsSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent Presets", trailing: presets.isEmpty ? nil : "\(presets.count)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Named configurations for agents you use regularly. Presets record which profiles an agent should access and what it is allowed to do.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 8) {
                        Button {
                            let preset = AgentPreset(name: "bu-ultra Automation Agent", provider: .browserUse)
                            presets.append(preset)
                            selectedPresetId = preset.id
                        } label: {
                            Label("Add preset", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))

                        Spacer()
                    }

                    if presets.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "tray")
                                .font(.system(size: 12))
                                .foregroundStyle(Palette.textFaint)
                            Text("No presets yet. Add one to record an agent's configuration.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    } else {
                        presetList
                    }
                }
            }

            // Detail editor for the selected preset.
            if let preset = selectedPreset {
                presetEditor(preset: preset)
            }
        }
    }

    private var presetList: some View {
        VStack(spacing: 0) {
            ForEach(presets) { preset in
                presetRow(preset)
            }
        }
    }

    private func presetRow(_ preset: AgentPreset) -> some View {
        let isSelected = selectedPresetId == preset.id
        return Button {
            selectedPresetId = isSelected ? nil : preset.id
        } label: {
            HStack(spacing: 10) {
                Image(systemName: preset.provider.icon)
                    .font(.system(size: 11))
                    .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                    .frame(width: 16)
                VStack(alignment: .leading, spacing: 2) {
                    Text(preset.name.isEmpty ? "Untitled" : preset.name)
                        .font(Typo.body)
                        .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                        .lineLimit(1)
                    Text(preset.provider.rawValue)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                }
                Spacer(minLength: 8)
                if !preset.allowedProfiles.isEmpty {
                    Text("\(preset.allowedProfiles.count) profile\(preset.allowedProfiles.count == 1 ? "" : "s")")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                }
                Button {
                    withAnimation {
                        presets.removeAll { $0.id == preset.id }
                        if selectedPresetId == preset.id { selectedPresetId = nil }
                    }
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 8, weight: .bold))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isSelected ? Color.white.opacity(0.06) : .clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 0.5)
        }
    }

    private func presetEditor(preset: Binding<AgentPreset>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Configure: \(preset.wrappedValue.name.isEmpty ? "Untitled" : preset.wrappedValue.name)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    // Name & provider
                    HStack(spacing: 14) {
                        FieldRow(label: "Name") {
                            MonoField(placeholder: "Agent name", text: preset.name)
                                .frame(maxWidth: 200)
                        }
                        FieldRow(label: "Provider") {
                            Picker("Provider", selection: preset.provider) {
                                ForEach(AgentProvider.allCases, id: \.self) { p in
                                    Label(p.rawValue, systemImage: p.icon).tag(p)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: 240)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Profile access
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Profile Access")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Text(preset.wrappedValue.allowedProfiles.isEmpty
                            ? "All profiles (no restriction)"
                            : "\(preset.wrappedValue.allowedProfiles.count) profile\(preset.wrappedValue.allowedProfiles.count == 1 ? "" : "s") selected")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)

                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                ForEach(model.profiles) { profile in
                                    let selected = preset.wrappedValue.allowedProfiles.contains(profile.id)
                                    Button {
                                        if selected {
                                            preset.wrappedValue.allowedProfiles.removeAll { $0 == profile.id }
                                        } else {
                                            preset.wrappedValue.allowedProfiles.append(profile.id)
                                        }
                                    } label: {
                                        HStack(spacing: 5) {
                                            profileLamp(profile.color, running: model.running[profile.id] != nil, size: 6)
                                            Text(profile.name)
                                                .font(Typo.monoSmall)
                                                .lineLimit(1)
                                        }
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 4)
                                        .background(selected ? Palette.accent.opacity(0.2) : Palette.inset)
                                        .foregroundStyle(selected ? Palette.accent : Palette.textDim)
                                        .clipShape(RoundedRectangle(cornerRadius: 4))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 4)
                                                .strokeBorder(selected ? Palette.accent.opacity(0.5) : Palette.strokeStrong, lineWidth: 1)
                                        )
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Capabilities
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Capabilities")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Text("Advisory — record what this agent is allowed to do. The server trusts any holder of the token; enforcement is the client's responsibility. Cookie routes need a running profile (same as the Cookies UI).")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)

                        let cols = [GridItem(.flexible()), GridItem(.flexible())]
                        LazyVGrid(columns: cols, alignment: .leading, spacing: 6) {
                            capToggle("Launch profiles", isOn: preset.capabilities.canLaunch)
                            capToggle("Stop profiles", isOn: preset.capabilities.canStop)
                            capToggle("Create profiles", isOn: preset.capabilities.canCreateProfiles)
                            capToggle("Delete profiles", isOn: preset.capabilities.canDeleteProfiles)
                            capToggle("Manage proxies", isOn: preset.capabilities.canManageProxies)
                            capToggle("Fingerprint", isOn: preset.capabilities.canFingerprint)
                            capToggle("Manage cookies", isOn: preset.capabilities.canManageCookies)
                            capToggle("Set appearance", isOn: preset.capabilities.canSetAppearance)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Notes
                    FieldRow(label: "Notes") {
                        TextField("Optional notes about this agent", text: preset.notes, axis: .vertical)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...4)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                            .frame(maxWidth: 360)
                    }
                }
            }
        }
    }

    private func capToggle(_ label: String, isOn: Binding<Bool>) -> some View {
        Toggle(label, isOn: isOn)
            .toggleStyle(.switch)
            .font(Typo.body)
            .foregroundStyle(Palette.textDim)
            .controlSize(.small)
    }

    // MARK: - Helpers

    private func row(_ label: String, _ value: String, tint: Color = Palette.textDim) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 64, alignment: .leading)
            Text(value)
                .font(Typo.mono)
                .foregroundStyle(tint)
                .textSelection(.enabled)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    private func configSnippet(title: String, subtitle: String, content: String, id: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(Typo.heading)
                        .foregroundStyle(Palette.text)
                    Text(subtitle)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                }
                Spacer(minLength: 8)
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(content, forType: .string)
                    copiedField = id
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        if copiedField == id { copiedField = nil }
                    }
                } label: {
                    Label(copiedField == id ? "Copied" : "Copy", systemImage: copiedField == id ? "checkmark" : "doc.on.doc")
                }
                .buttonStyle(SlabButtonStyle(tint: copiedField == id ? Palette.live : Palette.textDim))
            }

            Text(content)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
        }
    }

    // MARK: - Persistence

    private var presetsURL: URL {
        model.server.dataRoot.appending(path: "agent-presets.json")
    }

    private var buConfigURL: URL {
        model.server.dataRoot.appending(path: "browser-use-config.json")
    }

    private func loadPresets() {
        if let data = try? Data(contentsOf: presetsURL),
           let decoded = try? JSONDecoder().decode([AgentPreset].self, from: data) {
            presets = decoded
        } else {
            // Default preset showcasing bu-ultra
            presets = [
                AgentPreset(
                    name: "Browser Use bu-ultra Agent",
                    provider: .browserUse,
                    allowedProfiles: [],
                    capabilities: AgentCapabilities(
                        canLaunch: true,
                        canStop: true,
                        canCreateProfiles: true,
                        canDeleteProfiles: false,
                        canManageProxies: true,
                        canFingerprint: true,
                        canManageCookies: true,
                        canSetAppearance: false
                    ),
                    notes: "Flagship autonomous vision-reasoning web agent (bu-ultra) on Browser Use Cloud."
                )
            ]
            savePresets()
        }
    }

    private func ensureDataRoot() {
        try? FileManager.default.createDirectory(
            at: model.server.dataRoot,
            withIntermediateDirectories: true
        )
    }

    private func savePresets() {
        ensureDataRoot()
        guard let data = try? JSONEncoder().encode(presets) else { return }
        try? data.write(to: presetsURL, options: .atomic)
    }

    private func loadBuConfig() {
        if let data = try? Data(contentsOf: buConfigURL),
           let decoded = try? JSONDecoder().decode(BrowserUseConfig.self, from: data) {
            buConfig = decoded
            buApiKeyInput = decoded.apiKey
        } else if let envKey = ProcessInfo.processInfo.environment["BROWSER_USE_API_KEY"], !envKey.isEmpty {
            buConfig.apiKey = envKey
            buApiKeyInput = envKey
        }
    }

    private func saveBuConfig() {
        ensureDataRoot()
        guard let data = try? JSONEncoder().encode(buConfig) else { return }
        try? data.write(to: buConfigURL, options: .atomic)
    }
}
