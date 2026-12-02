//
//  AgentsView.swift
//  Hollow
//
//  Agents hub: endpoints, Browser Use Cloud, recipes/presets, and
//  cross-profile task history. Day-to-day local run lives on Profile → Agent.
//
//  Hollow exposes an MCP stdio server and a bearer-authenticated HTTP API.
//  This view wires either into a model client and configures Browser Use Cloud
//  (`bu-ultra`) for cloud automation / local CDP steering.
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
    @State private var copiedBuResult: Bool = false

    // MARK: - Local agent state

    private static let endpointUrlTemplates: [(label: String, baseUrl: String, suggestedModel: String)] = [
        ("OpenRouter", "https://openrouter.ai/api/v1", "anthropic/claude-sonnet-4"),
        ("OpenAI", "https://api.openai.com/v1", "gpt-4o"),
        ("BytePlus ModelArk", "https://ark.ap-southeast.bytepluses.com/api/v3", ""),
        ("Ollama (Local)", "http://127.0.0.1:11434/v1", "qwen2.5-vl:32b"),
        ("LM Studio (Local)", "http://127.0.0.1:1234/v1", ""),
        ("vLLM (Local)", "http://127.0.0.1:8000/v1", ""),
    ]

    @State private var agentModelInput: String = ""
    @State private var agentBaseUrlInput: String = ""
    @State private var agentApiKeyInput: String = ""
    @State private var agentEndpointNameInput: String = ""
    /// Endpoint currently loaded into the edit form (nil while composing a new one).
    @State private var editingEndpointId: String? = nil
    @State private var showAgentKey: Bool = false
    @State private var recipeApplyProfileId: String?
    @State private var recipeCopiedHint = false
    @FocusState private var agentKeyFocused: Bool
    @FocusState private var buKeyFocused: Bool
    @FocusState private var buTaskFocused: Bool

    private var baseUrlHasStoredKey: Bool {
        model.agentConfig?.hasStoredKey(forBaseUrl: agentBaseUrlInput) ?? false
    }

    private var editingEndpointHasStoredKey: Bool {
        guard let editingId = editingEndpointId,
              let ep = model.agentConfig?.endpoints.first(where: { $0.id == editingId }) else {
            return false
        }
        return ep.hasApiKey
    }

    private var configuredSavedEndpoints: [LocalEndpointView] {
        (model.agentConfig?.endpoints ?? []).filter {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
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

                taskHistorySection

                promptHistorySection

                mcpConfigCard
                httpConfigCard

                presetsSection
            }
            .frame(maxWidth: 1040, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .center)
            .padding(18)
        }
        .onAppear {
            loadPresets()
            loadBuConfig()
            loadAgentConfig()
            if recipeApplyProfileId == nil {
                recipeApplyProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
            Task {
                // Observe-only: reattach to API-owned runs (no cancel on leave).
                await model.syncAgentTasksFromServer()
            }
        }
        .onChange(of: presets) { _, _ in savePresets() }
        .onChange(of: model.selectedProfileId) { _, id in
            if recipeApplyProfileId == nil { recipeApplyProfileId = id }
        }
        .onDisappear {
            if isBuExecuting {
                buStatusText = "Monitoring stopped after leaving this view. Check Browser Use Cloud for the run status."
                isBuExecuting = false
            }
            buPollingTask?.cancel()
            buPollingTask = nil
        }
    }

    // MARK: - Headline

    private var headline: some View {
        HStack(spacing: 12) {
            Image(systemName: "brain.head.profile")
                .font(.system(.title))
                .foregroundStyle(Palette.accent)
            VStack(alignment: .leading, spacing: 3) {
                Text("Agents")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Text("Configure model providers, run hosted tasks, and review local task history.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
        }
    }

    // MARK: - Connection overview

    private var connectionCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Local connection")
            Card {
                if case let .running(port) = model.serverState {
                    LazyVGrid(
                        columns: [
                            GridItem(.flexible(), spacing: 10),
                            GridItem(.flexible(), spacing: 10),
                            GridItem(.flexible(), spacing: 10),
                            GridItem(.flexible(), spacing: 10),
                        ],
                        spacing: 10
                    ) {
                        MetricTile(
                            icon: "circle.fill",
                            label: "Status",
                            value: "Online",
                            detail: "Local daemon active",
                            tint: Palette.live
                        )
                        MetricTile(
                            icon: "network",
                            label: "HTTP API",
                            value: "127.0.0.1:\(port)",
                            detail: "Bearer authenticated",
                            tint: Palette.accent
                        )
                        MetricTile(
                            icon: "terminal",
                            label: "MCP",
                            value: "stdio",
                            detail: "hollow-mcp",
                            tint: Palette.accent
                        )
                        MetricTile(
                            icon: "wrench.and.screwdriver",
                            label: "Tools",
                            value: "\(Self.mcpTools.count) tools",
                            detail: "MCP catalog ready",
                            tint: Palette.accent
                        )
                    }
                } else {
                    HStack(spacing: 10) {
                        Image(systemName: "exclamationmark.circle")
                            .font(.system(.body))
                            .foregroundStyle(Palette.textFaint)
                        Text("Server not running. Start it to use local agent connections and settings.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    // MARK: - Local Agentic Automation

    private var localAgentCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Local profile agent",
                trailing: (model.agentConfig?.endpoints.isEmpty == false)
                    ? "\(model.agentConfig?.endpoints.count ?? 0) endpoint\((model.agentConfig?.endpoints.count ?? 0) == 1 ? "" : "s")"
                    : nil
            )
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .center, spacing: 12) {
                        Image(systemName: "brain.head.profile")
                            .font(.system(.title3, weight: .medium))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 34, height: 34)
                            .background(Palette.accent.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .accessibilityHidden(true)

                        VStack(alignment: .leading, spacing: 3) {
                            Text("Model provider")
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                            Text("Configure OpenAI-compatible endpoints for Profile → Agent. Hollow runs the browser locally, while the model endpoint may be remote.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        Spacer(minLength: 0)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Local endpoints catalogue — pick which OpenAI-compat
                    // server on the LAN (or elsewhere) local agent tasks use.
                    HStack(spacing: 8) {
                        Text("SAVED ENDPOINTS")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        Spacer(minLength: 8)
                        if configuredSavedEndpoints.count > 1 {
                            Menu {
                                ForEach(configuredSavedEndpoints) { ep in
                                    let isCurrent = ep.id == model.agentConfig?.activeEndpointId
                                    Button {
                                        guard !isCurrent else { return }
                                        selectActiveEndpoint(id: ep.id)
                                    } label: {
                                        let keyTag = ep.hasApiKey ? " · Key ready" : ""
                                        let labelText = "\(ep.name) — \(ep.model) (\(ep.baseUrl))\(keyTag)"
                                        if isCurrent {
                                            Label(labelText, systemImage: "checkmark")
                                        } else {
                                            Text(labelText)
                                        }
                                    }
                                }
                            } label: {
                                HStack(spacing: 5) {
                                    Image(systemName: "arrow.triangle.2.circlepath")
                                        .font(.system(.caption, weight: .semibold))
                                    Text("Quick swap")
                                        .font(Typo.monoSmall)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .background(Palette.accent.opacity(0.14))
                                .foregroundStyle(Palette.accent)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(Palette.accent.opacity(0.35), lineWidth: 1)
                                )
                            }
                            .menuStyle(.borderlessButton)
                            .menuIndicator(.hidden)
                            .disabled(!model.serverState.isRunning)
                            .help("Swap active LLM config to any saved endpoint URL")
                        }
                        let hasKey = model.agentConfig?.hasApiKey
                        HStack(spacing: 6) {
                            StatusDot(color: hasKey == true ? Palette.live : Palette.textFaint, size: 6)
                            Text(hasKey.map { $0 ? "Active key configured" : "No key on active endpoint" } ?? "Key status unavailable")
                                .font(Typo.monoSmall)
                                .foregroundStyle(hasKey == true ? Palette.live : Palette.textDim)
                        }
                    }

                    if let endpoints = model.agentConfig?.endpoints, !endpoints.isEmpty {
                        VStack(spacing: 8) {
                            ForEach(endpoints) { ep in
                                let isActive = ep.id == model.agentConfig?.activeEndpointId
                                let isEditing = editingEndpointId == ep.id
                                let epHealth = model.endpointHealthById[ep.id]
                                let isProbingThis = model.checkingEndpointHealthIds.contains(ep.id)
                                HStack(spacing: 10) {
                                    StatusDot(
                                        color: isActive ? Palette.live : Palette.textFaint,
                                        size: 7,
                                        glow: isActive
                                    )
                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 6) {
                                            Text(ep.name)
                                                .font(Typo.small.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                            PillBadge(
                                                text: isActive ? "ACTIVE" : "SAVED",
                                                tint: isActive ? Palette.live : Palette.textDim
                                            )
                                            if ep.hasApiKey {
                                                PillBadge(text: "KEY STORED", tint: Palette.live)
                                            }
                                            if let epHealth {
                                                PillBadge(
                                                    text: epHealth.reachable
                                                        ? "OK · \(epHealth.latencyMs) ms"
                                                        : (epHealth.statusCode.map { "HTTP \($0)" } ?? "OFFLINE"),
                                                    tint: epHealth.reachable ? Palette.live : Palette.failed
                                                )
                                            }
                                            if isEditing {
                                                PillBadge(text: "EDITING", tint: Palette.accent)
                                            }
                                        }
                                        Text("\(ep.model) · \(ep.baseUrl)")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                    }

                                    Spacer(minLength: 8)

                                    HStack(spacing: 6) {
                                        if !isActive {
                                            Button {
                                                selectActiveEndpoint(id: ep.id)
                                            } label: {
                                                Label("Use", systemImage: "checkmark.circle")
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                            .disabled(!model.serverState.isRunning)
                                            .accessibilityLabel("Set \(ep.name) as active endpoint")
                                            .help("Swap active LLM to this saved config")
                                        }

                                        if !ep.baseUrl.isEmpty && !ep.model.isEmpty {
                                            Button {
                                                Task { await model.checkAgentConfigHealth(endpointId: ep.id) }
                                            } label: {
                                                if isProbingThis {
                                                    ProgressView().scaleEffect(0.5).frame(width: 11, height: 11)
                                                } else {
                                                    Label("Test", systemImage: "antenna.radiowaves.left.and.right")
                                                }
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                            .disabled(!model.serverState.isRunning || isProbingThis)
                                            .accessibilityLabel("Test endpoint \(ep.name)")
                                            .help("Probe this endpoint directly without changing the active LLM")

                                            Button {
                                                beginNewEndpoint(forBaseUrl: ep.baseUrl)
                                            } label: {
                                                Label("Add model", systemImage: "plus.square.on.square")
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                            .disabled(!model.serverState.isRunning)
                                            .accessibilityLabel("Add another model on \(ep.baseUrl)")
                                            .help("Create another saved config on this endpoint URL reusing its stored API key")
                                        }

                                        Button {
                                            loadEndpointIntoForm(ep)
                                        } label: {
                                            Label("Edit", systemImage: "pencil")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: isEditing ? Palette.accent : Palette.textDim, compact: true))
                                        .accessibilityLabel("Edit endpoint \(ep.name)")

                                        Button {
                                            deleteEndpoint(id: ep.id)
                                        } label: {
                                            Label("Delete", systemImage: "trash")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                        .accessibilityLabel("Delete endpoint \(ep.name)")
                                        .disabled(endpoints.count <= 1 || !model.serverState.isRunning)
                                        .help(endpoints.count <= 1
                                              ? "Keep at least one endpoint"
                                              : "Remove this saved endpoint (its URL API key remains reusable)")
                                    }
                                }
                                .padding(.horizontal, 11)
                                .padding(.vertical, 9)
                                .background(Palette.inset)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(
                                            isActive ? Palette.live.opacity(0.42)
                                                : (isEditing ? Palette.accent.opacity(0.45) : Palette.stroke),
                                            lineWidth: 1
                                        )
                                )
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }
                        }
                    } else {
                        Text(model.serverState.isRunning ? "No endpoints loaded. Add an endpoint below." : "Start the server to load saved endpoints.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }

                    if let keyUrls = model.agentConfig?.configuredKeyUrls, !keyUrls.isEmpty {
                        VStack(alignment: .leading, spacing: 7) {
                            HStack(spacing: 6) {
                                Image(systemName: "key.fill")
                                    .font(.system(.caption2))
                                    .foregroundStyle(Palette.live)
                                Text("CONFIGURED ENDPOINT URLS (API KEY SAVED)")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Spacer(minLength: 0)
                            }

                            VStack(spacing: 6) {
                                ForEach(keyUrls, id: \.self) { url in
                                    let matchingEndpoints = configuredSavedEndpoints.filter {
                                        normalizeAgentEndpointUrl($0.baseUrl) == normalizeAgentEndpointUrl(url)
                                    }
                                    let isActiveUrl = normalizeAgentEndpointUrl(model.agentConfig?.baseUrl ?? "") == normalizeAgentEndpointUrl(url)
                                    HStack(spacing: 8) {
                                        StatusDot(color: isActiveUrl ? Palette.live : Palette.accent, size: 6)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(url)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                                .truncationMode(.middle)
                                            Text(
                                                matchingEndpoints.isEmpty
                                                    ? "Stored API key ready — select to create a config without re-entering the key"
                                                    : "\(matchingEndpoints.count) saved config\(matchingEndpoints.count == 1 ? "" : "s") · \(matchingEndpoints.map(\.model).joined(separator: ", "))"
                                            )
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .lineLimit(1)
                                            .truncationMode(.tail)
                                        }
                                        Spacer(minLength: 8)

                                        if !matchingEndpoints.isEmpty && !isActiveUrl {
                                            Button {
                                                selectActiveEndpointUrl(url)
                                            } label: {
                                                Label("Swap", systemImage: "arrow.triangle.2.circlepath")
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                            .disabled(!model.serverState.isRunning)
                                            .help("Switch active agent LLM to this configured endpoint URL")
                                        }

                                        Button {
                                            beginNewEndpoint(forBaseUrl: url)
                                        } label: {
                                            Label("Use URL", systemImage: "plus")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                        .disabled(!model.serverState.isRunning)
                                        .help("Create a new model config on this URL reusing its stored API key")

                                        Button {
                                            Task {
                                                await model.forgetAgentKeyUrl(url)
                                                applyAgentConfigToForm()
                                            }
                                        } label: {
                                            Label("Forget key", systemImage: "key.slash")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                        .disabled(!model.serverState.isRunning)
                                        .help("Remove the saved API key for this endpoint URL")
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                                    .background(Palette.elevated.opacity(0.35))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                                            .strokeBorder(isActiveUrl ? Palette.live.opacity(0.35) : Palette.stroke, lineWidth: 1)
                                    )
                                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                }
                            }
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(spacing: 8) {
                        Text(editingEndpointId == nil ? "NEW ENDPOINT" : "EDIT ENDPOINT")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        PillBadge(
                            text: editingEndpointId == nil ? "CREATE" : "EDITING",
                            tint: Palette.accent
                        )
                        if baseUrlHasStoredKey {
                            PillBadge(text: "KEY READY FOR URL", tint: Palette.live)
                        }
                        Spacer(minLength: 0)
                    }

                    // 2-column structured field grid: Name + Model, Base URL + API Key
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .top, spacing: 12) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("Name")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "e.g. OpenRouter Sonnet", text: $agentEndpointNameInput)
                                    .accessibilityLabel("Endpoint name")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("Model")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                MonoField(placeholder: "e.g. anthropic/claude-sonnet-4", text: $agentModelInput)
                                    .accessibilityLabel("Model name")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        HStack(alignment: .top, spacing: 12) {
                            VStack(alignment: .leading, spacing: 5) {
                                HStack(spacing: 6) {
                                    Text("Base URL")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                    Spacer(minLength: 4)
                                    Menu {
                                        if let keyUrls = model.agentConfig?.configuredKeyUrls, !keyUrls.isEmpty {
                                            Section("Configured URLs (API key saved)") {
                                                ForEach(keyUrls, id: \.self) { url in
                                                    Button {
                                                        applyConfiguredBaseUrl(url)
                                                    } label: {
                                                        Label(url, systemImage: "key.fill")
                                                    }
                                                }
                                            }
                                        }
                                        Section("Provider templates") {
                                            ForEach(Self.endpointUrlTemplates, id: \.baseUrl) { tpl in
                                                Button {
                                                    agentBaseUrlInput = tpl.baseUrl
                                                    if agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                                        agentEndpointNameInput = tpl.label
                                                    }
                                                    if agentModelInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !tpl.suggestedModel.isEmpty {
                                                        agentModelInput = tpl.suggestedModel
                                                    }
                                                } label: {
                                                    Text("\(tpl.label) — \(tpl.baseUrl)")
                                                }
                                            }
                                        }
                                    } label: {
                                        HStack(spacing: 4) {
                                            Image(systemName: "link")
                                                .font(.system(.caption2))
                                            Text("Pick URL")
                                                .font(Typo.monoSmall)
                                        }
                                        .foregroundStyle(Palette.accent)
                                    }
                                    .menuStyle(.borderlessButton)
                                    .menuIndicator(.hidden)
                                    .help("Pick an endpoint URL you already configured an API key for, or a provider template")
                                }
                                MonoField(placeholder: "https://openrouter.ai/api/v1", text: $agentBaseUrlInput)
                                    .accessibilityLabel("Endpoint base URL")
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("API Key")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                HStack(spacing: 8) {
                                    let keyPlaceholder = baseUrlHasStoredKey
                                        ? "Stored key ready — leave blank to reuse"
                                        : "Optional for local servers; write-only"
                                    if showAgentKey {
                                        TextField(keyPlaceholder, text: $agentApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($agentKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    } else {
                                        SecureField(keyPlaceholder, text: $agentApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($agentKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    }
                                    Button {
                                        showAgentKey.toggle()
                                    } label: {
                                        Image(systemName: showAgentKey ? "eye.slash" : "eye")
                                            .font(.system(.subheadline))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel(showAgentKey ? "Hide model provider API key" : "Show model provider API key")
                                    .help(showAgentKey ? "Hide API key" : "Show API key")
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(
                                            agentKeyFocused
                                                ? Palette.accent
                                                : (baseUrlHasStoredKey ? Palette.live.opacity(0.45) : Palette.strokeStrong),
                                            lineWidth: 1
                                        )
                                )
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }

                    if baseUrlHasStoredKey && agentApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        HStack(spacing: 6) {
                            Image(systemName: "checkmark.shield.fill")
                                .font(.system(.caption))
                                .foregroundStyle(Palette.live)
                            Text("An API key is already stored for this endpoint URL. Leave API Key blank to reuse it automatically, or enter a new key to rotate it.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.live)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    } else {
                        Text("Stored keys are write-only and remembered per endpoint URL, so you can swap to alternate configured URLs or add models without re-entering keys.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    HStack(spacing: 10) {
                        Button {
                            saveAgentConfig(asNew: editingEndpointId == nil, activate: true)
                        } label: {
                            Label(
                                editingEndpointId == nil ? "Save & activate" : "Save changes",
                                systemImage: editingEndpointId == nil ? "plus" : "checkmark"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning)
                        .help(model.serverState.isRunning
                              ? "Save this LLM config to agent.json and make it active"
                              : "Start the server to save agent configuration")

                        if editingEndpointId != nil {
                            Button {
                                saveAgentConfig(asNew: true, activate: true)
                            } label: {
                                Label("Save as new", systemImage: "plus.square.on.square")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            .disabled(!model.serverState.isRunning)
                            .help("Save the current fields as a separate saved config without overwriting the selected endpoint")
                        } else {
                            Button {
                                saveAgentConfig(asNew: true, activate: false)
                            } label: {
                                Label("Save to library", systemImage: "tray.and.arrow.down")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            .disabled(!model.serverState.isRunning)
                            .help("Save to your endpoint library without switching the active LLM")
                        }

                        Button {
                            beginNewEndpoint()
                        } label: {
                            Label(
                                editingEndpointId == nil ? "Reset fields" : "New endpoint",
                                systemImage: editingEndpointId == nil ? "arrow.counterclockwise" : "plus.square"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        .disabled(!model.serverState.isRunning)

                        if editingEndpointHasStoredKey {
                            Button {
                                clearEditingEndpointKey()
                            } label: {
                                Label("Clear key", systemImage: "key.slash")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            .disabled(!model.serverState.isRunning)
                            .help("Clear the API key stored on this endpoint")
                        }

                        Button {
                            Task { await model.checkAgentConfigHealth() }
                        } label: {
                            HStack(spacing: 6) {
                                if model.checkingAgentHealth {
                                    ProgressView().scaleEffect(0.55).frame(width: 11, height: 11)
                                } else {
                                    Image(systemName: "antenna.radiowaves.left.and.right")
                                        .font(.system(.subheadline))
                                }
                                Text(model.checkingAgentHealth ? "Testing…" : "Test active")
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(!model.serverState.isRunning || model.checkingAgentHealth)
                        .help("Send a minimal /chat/completions probe to verify the active endpoint responds with JSON")

                        Spacer(minLength: 0)

                        if let health = model.agentConfigHealth {
                            PillBadge(
                                text: health.reachable
                                    ? "OK · \(health.latencyMs) ms"
                                    : (health.statusCode.map { "HTTP \($0)" } ?? "UNREACHABLE"),
                                tint: health.reachable ? Palette.live : Palette.failed
                            )
                        }
                    }

                    if let health = model.agentConfigHealth, !health.reachable, let err = health.error {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.failed)
                                .padding(.top, 1)
                            Text(err)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.failed)
                                .fixedSize(horizontal: false, vertical: true)
                                .textSelection(.enabled)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.failed.opacity(0.08))
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(alignment: .center, spacing: 10) {
                        Image(systemName: "arrow.right.circle.fill")
                            .font(.system(.body))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Run tasks from Profile → Agent")
                                .font(Typo.small.weight(.semibold))
                                .foregroundStyle(Palette.text)
                            Text("Select a profile in the sidebar and open its Agent tab to compose and monitor runs.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 8)
                        if let pid = model.selectedProfileId,
                           model.profiles.contains(where: { $0.id == pid }) {
                            Button {
                                model.openProfileAgent(profileId: pid)
                            } label: {
                                Label("Open profile Agent", systemImage: "arrow.right")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 9)
                    .background(Palette.elevated.opacity(0.45))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
        }
    }

    // MARK: - Task history (all profiles)

    private var taskHistorySection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Local task history",
                trailing: model.agentTasks.isEmpty ? nil : "\(model.agentTasks.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Tasks across profiles are owned by the local API. Open a running task to follow its steps, or request cancellation. This in-memory history clears when the API restarts.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if model.agentTasks.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "tray")
                                .font(.system(.callout))
                                .foregroundStyle(Palette.textFaint)
                            Text(model.serverState.isRunning ? "No tasks yet. Run one from Profile → Agent." : "Start the server to refresh local task history.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    } else {
                        let tasks = sortedAgentTasks
                        VStack(spacing: 0) {
                            ForEach(Array(tasks.enumerated()), id: \.element.id) { offset, task in
                                taskHistoryRow(task, isLast: offset == tasks.count - 1)
                            }
                        }
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                }
            }
        }
    }

    private var sortedAgentTasks: [AgentTaskView] {
        model.agentTasks.sorted { $0.updatedAt > $1.updatedAt }
    }

    private func taskHistoryRow(_ task: AgentTaskView, isLast: Bool) -> some View {
        let profileName = model.profiles.first(where: { $0.id == task.profileId })?.name
            ?? (String(task.profileId.prefix(8)) + "…")
        let statusColor: Color = task.isDone ? Palette.live
            : task.isFailed ? Palette.failed
            : Palette.starting
        return HStack(spacing: 8) {
            Button {
                // Live: reattach to step feed. Finished: reuse prompt in composer.
                if task.isLive {
                    model.openProfileAgent(profileId: task.profileId)
                } else {
                    model.openProfileAgent(profileId: task.profileId, prompt: task.task)
                }
            } label: {
                HStack(spacing: 10) {
                    StatusDot(color: statusColor, size: 6, glow: task.isLive)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(profileName)
                                .font(Typo.body)
                                .foregroundStyle(Palette.text)
                                .lineLimit(1)
                            PillBadge(text: task.state.uppercased(), tint: statusColor)
                        }
                        Text(task.task)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    Spacer(minLength: 8)
                    if !task.steps.isEmpty {
                        Text("\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    Image(systemName: "chevron.right")
                        .font(.system(.caption2, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(task.isLive
                  ? "Reattach to this running task on Profile → Agent"
                  : "Open profile Agent and fill this task description")

            if task.isAwaitingHuman {
                Button {
                    Task {
                        await model.resumeAgentTask(id: task.id)
                    }
                } label: {
                    Label("Resume", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
            }

            if task.isLive {
                Button {
                    cancelLocalTask(id: task.id)
                } label: {
                    Label("Cancel", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .padding(.trailing, 8)
                .help("Request cancellation of this task on the local API")
            }
        }
        .overlay(alignment: .bottom) {
            if !isLast {
                Rectangle().fill(Palette.stroke).frame(height: 0.5)
            }
        }
    }

    private func cancelLocalTask(id: String) {
        Task {
            await model.cancelAgentTask(id: id)
            let state = model.agentTasks.first(where: { $0.id == id })?.state
            if state != "cancelled", model.banner?.text == "Task cancelled." {
                model.banner = Banner(
                    level: .info,
                    text: state.map { "Cancellation requested. Latest task status: \($0)." }
                        ?? "Cancellation requested; the final task status is unavailable."
                )
            }
        }
    }

    // MARK: - Saved prompt history (local)

    private var promptHistorySection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Saved Prompts",
                trailing: model.agentPromptHistory.isEmpty ? nil : "\(model.agentPromptHistory.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Task descriptions you have started. Pick one to open Profile → Agent with the composer filled. Survives relaunch (unlike live run history above).")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if model.agentPromptHistory.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "text.badge.plus")
                                .font(.system(.callout))
                                .foregroundStyle(Palette.textFaint)
                            Text("No saved prompts yet. Run a task from Profile → Agent.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                    } else {
                        let history = model.agentPromptHistory
                        VStack(spacing: 0) {
                            ForEach(Array(history.enumerated()), id: \.offset) { offset, item in
                                promptHistoryRow(item, isLast: offset == history.count - 1)
                            }
                        }
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))

                        HStack {
                            Spacer(minLength: 0)
                            Button {
                                model.clearAgentPromptHistory()
                            } label: {
                                Label("Clear history", systemImage: "trash")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            .help("Remove all saved task descriptions")
                        }
                    }
                }
            }
        }
    }

    private func promptHistoryRow(_ item: String, isLast: Bool) -> some View {
        let profileId = recipeApplyProfileId ?? model.selectedProfileId ?? model.profiles.first?.id
        return Button {
            if let profileId {
                model.openProfileAgent(profileId: profileId, prompt: item)
            } else {
                model.pendingAgentPrompt = item
                model.banner = Banner(
                    level: .info,
                    text: "Create or select a profile, then open its Agent tab — the prompt is ready."
                )
            }
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "clock.arrow.circlepath")
                    .font(.system(.subheadline))
                    .foregroundStyle(Palette.textFaint)
                Text(item)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("Reuse")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.accent)
                Image(systemName: "chevron.right")
                    .font(.system(.caption2, weight: .semibold))
                    .foregroundStyle(Palette.textFaint)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .bottom) {
            if !isLast {
                Rectangle().fill(Palette.stroke).frame(height: 0.5)
            }
        }
        .help("Open Profile → Agent with this prompt")
    }

    private var browserUseUltraCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Browser Use Cloud · Hosted")

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    // Title and badge
                    HStack(alignment: .center, spacing: 12) {
                        Image(systemName: "sparkles.rectangle.stack")
                            .font(.system(.title3, weight: .medium))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 34, height: 34)
                            .background(Palette.accent.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .accessibilityHidden(true)

                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text("Hosted browser tasks")
                                    .font(Typo.value)
                                    .foregroundStyle(Palette.text)
                                PillBadge(text: "API V4", tint: Palette.accent)
                            }
                            Text("Run a separate hosted task with Browser Use Cloud. The task and selected model are sent to Browser Use; do not include sensitive information unless you intend to share it.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        Spacer(minLength: 0)
                    }

                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: "info.circle")
                            .font(.system(.subheadline))
                            .foregroundStyle(Palette.accent)
                            .padding(.top, 1)
                        Text("Hosted runs do not automatically control a Hollow profile. The profile picker below only selects a port for the separate CDP integration snippet.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 9)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Configuration: API Key, Model & CDP profile
                    VStack(alignment: .leading, spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("BROWSER USE API KEY")
                                .font(Typo.monoSmall)
                                .tracking(0.6)
                                .foregroundStyle(Palette.textFaint)

                            HStack(spacing: 8) {
                                HStack(spacing: 8) {
                                    if showApiKey {
                                        TextField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($buKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    } else {
                                        SecureField("Enter BROWSER_USE_API_KEY", text: $buApiKeyInput)
                                            .textFieldStyle(.plain)
                                            .focused($buKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                    }

                                    Button {
                                        showApiKey.toggle()
                                    } label: {
                                        Image(systemName: showApiKey ? "eye.slash" : "eye")
                                            .font(.system(.subheadline))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel(showApiKey ? "Hide Browser Use API key" : "Show Browser Use API key")
                                    .help(showApiKey ? "Hide API key" : "Show API key")
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(buKeyFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                                )
                                .frame(maxWidth: 420)

                                Button {
                                    buConfig.apiKey = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
                                    saveBuConfig()
                                } label: {
                                    Label("Save key", systemImage: "key.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                                Spacer(minLength: 0)
                            }

                            Text("Stored securely in macOS Keychain. Legacy keys saved in browser-use-config.json are migrated automatically.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        HStack(alignment: .top, spacing: 14) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("MODEL TIER")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Picker("Model Tier", selection: $buConfig.selectedModel) {
                                    ForEach(BrowserUseModelTier.allCases) { tier in
                                        Text(tier.label).tag(tier)
                                    }
                                }
                                .labelsHidden()
                                .tint(Palette.accent)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .onChange(of: buConfig.selectedModel) { _, _ in saveBuConfig() }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)

                            VStack(alignment: .leading, spacing: 5) {
                                Text("CDP SNIPPET PROFILE")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Picker("Profile for CDP snippet", selection: $buConfig.targetProfileId) {
                                    Text("None (example port)").tag(String?.none)
                                    ForEach(model.profiles) { profile in
                                        let isRunning = model.running[profile.id] != nil
                                        Text("\(profile.name) \(isRunning ? "(Running)" : "")").tag(String?.some(profile.id))
                                    }
                                }
                                .labelsHidden()
                                .accessibilityLabel("Profile for CDP integration snippet")
                                .tint(Palette.accent)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .onChange(of: buConfig.targetProfileId) { _, _ in saveBuConfig() }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        if let targetId = buConfig.targetProfileId, let port = model.running[targetId] {
                            HStack(spacing: 6) {
                                StatusDot(color: Palette.live, size: 6, glow: true)
                                Text("Running profile port for snippet: 127.0.0.1:\(String(port))")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                            }
                        } else {
                            Text("No running profile selected; the CDP snippet uses example port 9222. Verify the port before using it.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Interactive Task Runner
                    VStack(alignment: .leading, spacing: 10) {
                        Text("HOSTED TASK PROMPT")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)

                        TextField("Describe the browser automation task...", text: $buTaskPrompt, axis: .vertical)
                            .textFieldStyle(.plain)
                            .focused($buTaskFocused)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...5)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 9)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(buTaskFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                            )
                            .accessibilityLabel("Browser Use Cloud task description")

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
                                            .font(.system(.footnote))
                                    }
                                    Text(isBuExecuting ? "Hosted task in progress…" : "Run hosted task")
                                }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .disabled(isBuExecuting || buTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                            if isBuExecuting {
                                Button {
                                    cancelBrowserUseTask()
                                } label: {
                                    Label("Request cancellation", systemImage: "stop.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                                .help("Stop monitoring and request cancellation if a run ID is available; cancellation is not verified")
                            }

                            Spacer(minLength: 0)
                        }

                        recipeApplyBar(prompt: buTaskPrompt)

                        // Execution status & output
                        if let status = buStatusText {
                            Text(status)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        if let run = buCurrentRun {
                            let runTint = run.isCompleted ? Palette.live : (run.isFailed ? Palette.failed : Palette.starting)
                            VStack(alignment: .leading, spacing: 8) {
                                HStack(spacing: 8) {
                                    Text("RUN \(run.id.prefix(12))…")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)

                                    PillBadge(
                                        text: "\(isBuExecuting ? "STATUS" : "LAST REPORTED") · \(run.status.uppercased())",
                                        tint: runTint
                                    )

                                    if let modelUsed = run.model {
                                        PillBadge(text: modelUsed, tint: Palette.accent)
                                    }

                                    Spacer()

                                    if let res = run.result, !res.isEmpty {
                                        Button {
                                            NSPasteboard.general.clearContents()
                                            NSPasteboard.general.setString(res, forType: .string)
                                            copiedBuResult = true
                                            Task {
                                                try? await Task.sleep(for: .seconds(2))
                                                copiedBuResult = false
                                            }
                                        } label: {
                                            Label(
                                                copiedBuResult ? "Copied" : "Copy result",
                                                systemImage: copiedBuResult ? "checkmark" : "doc.on.doc"
                                            )
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: copiedBuResult ? Palette.live : Palette.textDim, compact: true))
                                    }
                                }

                                if let res = run.result, !res.isEmpty {
                                    Text(res)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.text)
                                        .padding(10)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.inset)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                                        )
                                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                        .textSelection(.enabled)
                                }

                                if let err = run.error, !err.isEmpty {
                                    Text(err)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.failed)
                                        .padding(10)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.failed.opacity(0.08))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                                        )
                                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                }
                            }
                            .padding(.top, 4)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Integration recipes
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Integration recipes")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Picker("Integration recipe", selection: $selectedRecipeTab) {
                            Text("Python SDK").tag(0)
                            Text("CDP Bridge").tag(1)
                            Text("cURL").tag(2)
                            Text("TypeScript").tag(3)
                        }
                        .labelsHidden()
                        .accessibilityLabel("Integration recipe")
                        .pickerStyle(.segmented)
                        .frame(maxWidth: 400)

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
                                    subtitle: "Separate local script; not attached to the hosted task above. Verify the CDP port before use.",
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

    private func escapedStringLiteral(_ value: String) -> String {
        value
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "\r", with: "\\r")
            .replacingOccurrences(of: "\n", with: "\\n")
    }

    private func shellSingleQuoted(_ value: String) -> String {
        "'\(value.replacingOccurrences(of: "'", with: "'\\''"))'"
    }

    private var pythonSdkSnippet: String {
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n    model=\"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        import os
        from browser_use_sdk.v4 import BrowserUse

        client = BrowserUse(api_key=os.environ["BROWSER_USE_API_KEY"])
        run = client.runs.create(
            task="\(safeTask)"\(modelArg)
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
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        from browser_use import Agent, Browser

        # Connect Browser Use agent directly to Hollow's stealth profile over CDP
        browser = Browser(cdp_url="http://127.0.0.1:\(port)")
        agent = Agent(
            task="\(safeTask)",
            browser=browser
        )
        agent.run()
        """
    }

    private var buCurlSnippet: String {
        let modelLine = buConfig.selectedModel == .auto ? "" : ",\n    \"model\": \"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        let payload = """
        {
          "task": "\(safeTask)"\(modelLine)
        }
        """
        return """
        curl https://api.browser-use.com/api/v4/runs \\
          -H "X-Browser-Use-API-Key: $BROWSER_USE_API_KEY" \\
          -H "Content-Type: application/json" \\
          -d \(shellSingleQuoted(payload))
        """
    }

    private var tsSdkSnippet: String {
        let modelArg = buConfig.selectedModel == .auto ? "" : ",\n  model: \"\(buConfig.selectedModel.rawValue)\""
        let safeTask = escapedStringLiteral(buTaskPrompt)
        return """
        import { BrowserUse } from "browser-use-sdk/v4";

        const client = new BrowserUse({ apiKey: process.env.BROWSER_USE_API_KEY ?? "" });
        const run = await client.runs.create({
          task: "\(safeTask)"\(modelArg)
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
            agentModelInput = ""
            agentBaseUrlInput = ""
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

    private func beginNewEndpoint(forBaseUrl presetUrl: String? = nil) {
        editingEndpointId = nil
        agentEndpointNameInput = ""
        agentModelInput = ""
        agentBaseUrlInput = presetUrl ?? "https://"
        agentApiKeyInput = ""
    }

    private func applyConfiguredBaseUrl(_ url: String) {
        agentBaseUrlInput = url
        agentApiKeyInput = ""
        if agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
           let host = URL(string: url)?.host {
            agentEndpointNameInput = host
        }
    }

    private func selectActiveEndpoint(id: String) {
        Task {
            await model.setActiveAgentEndpoint(id: id)
            applyAgentConfigToForm()
        }
    }

    private func selectActiveEndpointUrl(_ baseUrl: String) {
        Task {
            await model.setActiveAgentEndpoint(baseUrl: baseUrl)
            applyAgentConfigToForm()
        }
    }

    private func deleteEndpoint(id: String) {
        Task {
            await model.deleteAgentEndpoint(id: id)
            applyAgentConfigToForm()
        }
    }

    private func clearEditingEndpointKey() {
        guard let editingId = editingEndpointId,
              let ep = model.agentConfig?.endpoints.first(where: { $0.id == editingId }) else {
            return
        }
        let payload = LocalEndpointInput(
            id: ep.id,
            name: ep.name,
            baseUrl: ep.baseUrl,
            model: ep.model,
            apiKey: ""
        )
        Task {
            let ok = await model.upsertAgentEndpoint(
                payload,
                activate: model.agentConfig?.activeEndpointId == ep.id
            )
            if ok {
                applyAgentConfigToForm()
                agentApiKeyInput = ""
            }
        }
    }

    private func saveAgentConfig(asNew: Bool = false, activate: Bool = true) {
        let name = agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let modelName = agentModelInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = agentBaseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !modelName.isEmpty, !base.isEmpty else {
            model.banner = Banner(level: .failure, text: "Name, model, and base URL are required.")
            return
        }

        let trimmedKey = agentApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let targetId: String? = asNew ? nil : editingEndpointId
        let payload = LocalEndpointInput(
            id: targetId,
            name: name,
            baseUrl: base,
            model: modelName,
            apiKey: trimmedKey.isEmpty ? nil : trimmedKey
        )

        Task {
            let ok = await model.upsertAgentEndpoint(payload, activate: activate)
            guard ok else { return }
            if activate {
                applyAgentConfigToForm()
            } else {
                beginNewEndpoint()
            }
            agentApiKeyInput = ""
        }
    }

    // MARK: - Recipe → Profile Agent

    private func recipeApplyBar(prompt: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("SEND TO LOCAL PROFILE AGENT")
                .font(Typo.monoSmall)
                .tracking(0.6)
                .foregroundStyle(Palette.textFaint)
            HStack(spacing: 8) {
                Picker("Profile for prompt", selection: $recipeApplyProfileId) {
                    Text("Select a profile").tag(String?.none)
                    ForEach(model.profiles) { profile in
                        Text(profile.name).tag(String?.some(profile.id))
                    }
                }
                .labelsHidden()
                .accessibilityLabel("Profile for prompt reuse")
                .tint(Palette.accent)
                .frame(maxWidth: 240)

                Button {
                    applyRecipePrompt(prompt)
                } label: {
                    Label("Open local agent", systemImage: "arrow.up.right.square")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .disabled(
                    recipeApplyProfileId == nil
                        || prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                )
                .help("Prefill Profile → Agent with this prompt; this does not start a task")

                Button {
                    copyRecipePrompt(prompt)
                } label: {
                    Label(
                        recipeCopiedHint ? "Copied" : "Copy prompt",
                        systemImage: recipeCopiedHint ? "checkmark" : "doc.on.doc"
                    )
                }
                .buttonStyle(SlabButtonStyle(tint: recipeCopiedHint ? Palette.live : Palette.textDim, compact: true))
                .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .background(Palette.elevated.opacity(0.4))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func applyRecipePrompt(_ prompt: String) {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let pid = recipeApplyProfileId, !trimmed.isEmpty else {
            copyRecipePrompt(prompt)
            model.banner = Banner(
                level: .info,
                text: "Prompt copied — open a profile’s Agent tab to paste."
            )
            return
        }
        model.openProfileAgent(profileId: pid, prompt: trimmed)
    }

    private func copyRecipePrompt(_ prompt: String) {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(trimmed, forType: .string)
        recipeCopiedHint = true
        Task {
            try? await Task.sleep(for: .seconds(2))
            recipeCopiedHint = false
        }
    }

    // MARK: - Task Execution

    private func executeBrowserUseTask() {
        let trimmedInput = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedInput.isEmpty && trimmedInput != buConfig.apiKey {
            buConfig.apiKey = trimmedInput
            saveBuConfig()
        }

        let apiKey = buConfig.apiKey
        guard !apiKey.isEmpty else {
            buStatusText = "Please enter and save your Browser Use API key first."
            return
        }

        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = true
        buStatusText = "Dispatching task to Browser Use Cloud…"
        buCurrentRun = nil

        let client = BrowserUseClient(apiKey: apiKey)
        let task = buTaskPrompt
        let modelChoice = buConfig.selectedModel == .auto ? nil : buConfig.selectedModel.rawValue

        buPollingTask = Task {
            do {
                var run = try await client.createRun(task: task, model: modelChoice)
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.buCurrentRun = run
                    self.buStatusText = "Run created (\(run.id.prefix(8))…). Checking status…"
                }

                // Poll run status every 2 seconds
                while run.isRunning && !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(2))
                    if Task.isCancelled { break }
                    let updated = try await client.getRun(id: run.id)
                    guard !Task.isCancelled else { return }
                    run = updated
                    await MainActor.run {
                        self.buCurrentRun = run
                    }
                }

                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.isBuExecuting = false
                    if run.isCompleted {
                        self.buStatusText = "Task completed successfully."
                    } else if run.isFailed {
                        self.buStatusText = run.error.map { "Run ended (\(run.status)): \($0)" }
                            ?? "Run ended with status: \(run.status)."
                    } else {
                        self.buStatusText = "Monitoring stopped. The last reported status is shown below."
                    }
                }
            } catch {
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.isBuExecuting = false
                    self.buStatusText = self.buCurrentRun == nil
                        ? "Could not confirm the hosted run: \(error.localizedDescription). Check Browser Use Cloud if the request may have reached it."
                        : "Monitoring error: \(error.localizedDescription). The hosted run may still be active; check Browser Use Cloud."
                }
            }
        }
    }

    private func cancelBrowserUseTask() {
        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = false
        if let run = buCurrentRun {
            let apiKey = buConfig.apiKey
            let runId = run.id
            buStatusText = "Sending cancellation request to Browser Use Cloud…"
            Task {
                let client = BrowserUseClient(apiKey: apiKey)
                do {
                    try await client.cancelRun(id: runId)
                    await MainActor.run {
                        self.buStatusText = "Cancellation confirmed by Browser Use Cloud."
                        self.buCurrentRun?.status = "cancelled"
                    }
                } catch {
                    await MainActor.run {
                        self.buStatusText = "Could not cancel run on Browser Use Cloud: \(error.localizedDescription). Check cloud.browser-use.com."
                    }
                }
            }
        } else {
            buStatusText = "Monitoring stopped before a run ID was available. No cancellation request could be sent; check Browser Use Cloud."
        }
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

    static let mcpTools: [(String, String)] = [
        ("list_profiles", "List all browser profiles"),
        ("get_profile", "Inspect a single profile"),
        ("create_profile", "Create a new profile"),
        ("update_profile", "Update profile settings or attachments"),
        ("delete_profile", "Delete a profile"),
        ("launch_profile", "Start a profile's browser"),
        ("stop_profile", "Stop a profile's browser"),
        ("list_running", "List running profiles and CDP ports"),
        ("fingerprint_profile", "Probe a running browser"),
        ("coherence_profile", "Run a profile's Checks"),
        ("fix_coherence", "Apply every Checks quick fix"),
        ("fix_coherence_finding", "Fix one Checks finding"),
        ("purge_waf_tokens", "Clear WAF clearance cookies"),
        ("list_proxies", "List configured proxies"),
        ("get_proxy", "Read one proxy's config"),
        ("test_proxy", "Test a saved proxy's tunnel & exit IP"),
        ("create_proxy", "Store a new proxy"),
        ("update_proxy", "Replace a proxy's config"),
        ("delete_proxy", "Remove a proxy"),
        ("list_identities", "List geo identities"),
        ("get_identity", "Read one geo identity"),
        ("create_identity", "Store a new geo identity"),
        ("update_identity", "Replace a geo identity"),
        ("delete_identity", "Remove a geo identity"),
        ("list_cookies", "List cookies in a running profile"),
        ("import_cookies", "Import or stage Netscape/JSON cookies"),
        ("delete_cookie", "Delete one cookie by name and domain"),
        ("clear_cookies", "Clear all cookies in a running profile"),
        ("export_cookies", "Export cookies as Netscape or JSON"),
        ("export_profile", "Export a stopped profile to an archive"),
        ("inspect_archive", "Read an archive manifest"),
        ("import_archive", "Import an archive as a new profile"),
        ("get_appearance", "Read the panel skin"),
        ("set_appearance", "Change the panel skin"),
        ("run_task", "Run an agent task on a profile"),
        ("list_tasks", "List all agent tasks"),
        ("get_task", "Read a task's steps and result"),
        ("cancel_task", "Cancel a running task"),
        ("resume_task", "Resume a task paused awaiting human review"),
        ("get_agent_config", "Read the model provider settings"),
        ("set_agent_config", "Change the model provider"),
        ("list_vault_secrets", "List origin-pinned vault handles"),
        ("create_vault_secret", "Store an encrypted vault secret"),
        ("update_vault_secret", "Update a vault secret"),
        ("delete_vault_secret", "Remove a vault secret"),
        ("list_wallet", "List saved cards and presets, masked"),
        ("session_fill_card", "Fill a saved card after your approval"),
        ("session_fill_details", "Fill a personal-details preset"),
        ("open_session", "Open an imperative automation session"),
        ("list_sessions", "List active automation sessions"),
        ("get_session", "Read one session's status and budget"),
        ("close_session", "Close an automation session"),
        ("session_observe", "Observe DOM snapshot and refs"),
        ("session_act", "Execute one of 14 typed browser verbs"),
        ("session_tabs", "List tabs in a browser session"),
        ("session_watch_network", "Capture filtered JSON/HTTP responses"),
        ("session_read_network", "Read captured network entries"),
        ("session_start_recording", "Record session steps into a playbook"),
        ("session_stop_recording", "Save recorded steps as a playbook"),
        ("list_playbooks", "List hybrid automation playbooks"),
        ("get_playbook", "Inspect a playbook and quarantined heals"),
        ("create_playbook", "Create a hybrid playbook"),
        ("update_playbook", "Update a hybrid playbook"),
        ("delete_playbook", "Delete a hybrid playbook"),
        ("run_playbook", "Execute a playbook on a profile"),
        ("promote_playbook_heals", "Promote quarantined selector heals"),
        ("discard_playbook_heals", "Discard quarantined selector heals"),
        ("start_batch", "Start a multi-profile fleet batch"),
        ("list_batches", "List fleet batches"),
        ("get_batch", "Read a fleet batch's partition status"),
        ("cancel_batch", "Cancel a running fleet batch"),
    ]

    private var toolsList: some View {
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
                                .font(.system(.callout))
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

    // MARK: - Agent presets

    private var presetsSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent Presets", trailing: presets.isEmpty ? nil : "\(presets.count)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Presets are local notes about an agent’s provider, profile access, and capabilities. They do not enforce access or configure the provider automatically.")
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
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))

                        Spacer()
                    }

                    if presets.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "tray")
                                .font(.system(.callout))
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
            ForEach(Array(presets.enumerated()), id: \.element.id) { offset, preset in
                presetRow(preset, isLast: offset == presets.count - 1)
            }
        }
        .background(Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
    }

    private func presetRow(_ preset: AgentPreset, isLast: Bool) -> some View {
        let isSelected = selectedPresetId == preset.id
        return HStack(spacing: 10) {
            Button {
                selectedPresetId = isSelected ? nil : preset.id
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: preset.provider.icon)
                        .font(.system(.callout))
                        .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                        .frame(width: 18)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(preset.name.isEmpty ? "Untitled" : preset.name)
                            .font(Typo.body.weight(isSelected ? .medium : .regular))
                            .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                            .lineLimit(1)
                        Text(preset.provider.rawValue)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    Spacer(minLength: 8)
                    if !preset.allowedProfiles.isEmpty {
                        PillBadge(
                            text: "\(preset.allowedProfiles.count) profile\(preset.allowedProfiles.count == 1 ? "" : "s")",
                            tint: Palette.textDim
                        )
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(isSelected ? "Selected" : "Not selected")
            .help("Show or hide this preset’s settings")

            Button {
                withAnimation {
                    presets.removeAll { $0.id == preset.id }
                    if selectedPresetId == preset.id { selectedPresetId = nil }
                }
            } label: {
                Label("Delete", systemImage: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            .accessibilityLabel("Delete preset \(preset.name.isEmpty ? "Untitled" : preset.name)")
            .help("Delete this preset")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(isSelected ? Palette.accent.opacity(0.12) : .clear)
        .overlay(alignment: .bottom) {
            if !isLast {
                Rectangle().fill(Palette.stroke).frame(height: 0.5)
            }
        }
    }

    private func presetEditor(preset: Binding<AgentPreset>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Configure: \(preset.wrappedValue.name.isEmpty ? "Untitled" : preset.wrappedValue.name)")
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    // Name & provider side by side
                    HStack(alignment: .top, spacing: 12) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text("NAME")
                                .font(Typo.monoSmall)
                                .tracking(0.6)
                                .foregroundStyle(Palette.textFaint)
                            MonoField(placeholder: "Agent name", text: preset.name)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)

                        VStack(alignment: .leading, spacing: 5) {
                            Text("PROVIDER")
                                .font(Typo.monoSmall)
                                .tracking(0.6)
                                .foregroundStyle(Palette.textFaint)
                            Picker("Provider", selection: preset.provider) {
                                ForEach(AgentProvider.allCases, id: \.self) { p in
                                    Label(p.rawValue, systemImage: p.icon).tag(p)
                                }
                            }
                            .labelsHidden()
                            .tint(Palette.accent)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Profile access
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Profile Access")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Text(preset.wrappedValue.allowedProfiles.isEmpty
                            ? "No profile restriction recorded (all profiles)"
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
                                            if selected {
                                                Image(systemName: "checkmark")
                                                    .font(.system(.caption2, weight: .semibold))
                                            }
                                        }
                                        .padding(.horizontal, 9)
                                        .padding(.vertical, 5)
                                        .background(selected ? Palette.accent.opacity(0.2) : Palette.inset)
                                        .foregroundStyle(selected ? Palette.accent : Palette.textDim)
                                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                                .strokeBorder(selected ? Palette.accent.opacity(0.5) : Palette.strokeStrong, lineWidth: 1)
                                        )
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityValue(selected ? "Selected" : "Not selected")
                                    .accessibilityHint("Toggle this profile in the preset")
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

                    // Notes (can seed Profile → Agent composer)
                    VStack(alignment: .leading, spacing: 5) {
                        Text("NOTES / DEFAULT PROMPT")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        TextField("Optional notes / task prompt for this agent", text: preset.notes, axis: .vertical)
                            .textFieldStyle(.plain)
                            .font(Typo.mono)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...4)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                    }

                    recipeApplyBar(prompt: preset.wrappedValue.notes)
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
                .buttonStyle(SlabButtonStyle(tint: copiedField == id ? Palette.live : Palette.textDim, compact: true))
            }

            Text(content)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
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
        var loaded = BrowserUseConfig()
        var migratedLegacyPlaintext = false
        if let data = try? Data(contentsOf: buConfigURL),
           let decoded = try? JSONDecoder().decode(BrowserUseConfig.self, from: data) {
            loaded = decoded
            if !decoded.apiKey.isEmpty {
                // Migrate legacy plaintext key from JSON into macOS Keychain.
                if BrowserUseKeychain.save(decoded.apiKey) {
                    migratedLegacyPlaintext = true
                }
            }
        }
        if let keychainKey = BrowserUseKeychain.load(), !keychainKey.isEmpty {
            loaded.apiKey = keychainKey
        } else if loaded.apiKey.isEmpty,
                  let envKey = ProcessInfo.processInfo.environment["BROWSER_USE_API_KEY"],
                  !envKey.isEmpty {
            loaded.apiKey = envKey
        }
        buConfig = loaded
        buApiKeyInput = loaded.apiKey
        if migratedLegacyPlaintext {
            saveBuConfig()
        }
    }

    private func saveBuConfig() {
        ensureDataRoot()
        let savedToKeychain = BrowserUseKeychain.save(buConfig.apiKey)
        var diskConfig = buConfig
        if savedToKeychain {
            diskConfig.apiKey = ""
        }
        guard let data = try? JSONEncoder().encode(diskConfig) else { return }
        try? data.write(to: buConfigURL, options: .atomic)
        try? FileManager.default.setAttributes(
            [.posixPermissions: 0o600],
            ofItemAtPath: buConfigURL.path
        )
    }
}
