//
//  AgentsStudios+Providers.swift
//  Hollow
//
//  Agents → Setup Tab:
//  - 1-click AI Model setup (Ollama, OpenAI, Claude, OpenRouter, LM Studio, Custom)
//    with only required fields upfront and technical knobs tucked under Advanced
//  - 1-click Desktop AI Apps card (Claude Desktop & Cursor)
//  - Developer API & External Scripts disclosure (API Keys, HTTP, Browser Use Cloud)
//

import SwiftUI
import AppKit

struct SimpleSetupProviderOption: Identifiable {
    let id: String
    let title: String
    let subtitle: String
    let icon: String
    let endpointName: String
    let baseUrl: String
    let defaultModel: String
    let requiresKey: Bool
    let isCustom: Bool

    static let options: [SimpleSetupProviderOption] = [
        SimpleSetupProviderOption(
            id: "ollama",
            title: "Ollama (On This Mac)",
            subtitle: "Free & private · No API key needed",
            icon: "laptopcomputer",
            endpointName: "Local Ollama",
            baseUrl: "http://127.0.0.1:11434/v1",
            defaultModel: "qwen2.5-vl:7b",
            requiresKey: false,
            isCustom: false
        ),
        SimpleSetupProviderOption(
            id: "openai",
            title: "OpenAI",
            subtitle: "GPT-4.1 / GPT-5 with vision",
            icon: "sparkles",
            endpointName: "OpenAI",
            baseUrl: "https://api.openai.com/v1",
            defaultModel: "gpt-4.1",
            requiresKey: true,
            isCustom: false
        ),
        SimpleSetupProviderOption(
            id: "anthropic",
            title: "Claude (Anthropic)",
            subtitle: "Claude Sonnet with computer vision",
            icon: "brain.head.profile",
            endpointName: "Claude",
            baseUrl: "https://api.anthropic.com/v1",
            defaultModel: "claude-sonnet-4-6",
            requiresKey: true,
            isCustom: false
        ),
        SimpleSetupProviderOption(
            id: "openrouter",
            title: "OpenRouter",
            subtitle: "Claude, Qwen, Gemini & DeepSeek with one key",
            icon: "network",
            endpointName: "OpenRouter",
            baseUrl: "https://openrouter.ai/api/v1",
            defaultModel: "anthropic/claude-sonnet-4",
            requiresKey: true,
            isCustom: false
        ),
        SimpleSetupProviderOption(
            id: "lmstudio",
            title: "LM Studio (Local)",
            subtitle: "Local Mac server on port 1234",
            icon: "cpu",
            endpointName: "LM Studio",
            baseUrl: "http://127.0.0.1:1234/v1",
            defaultModel: "qwen2.5-7b-instruct",
            requiresKey: false,
            isCustom: false
        ),
        SimpleSetupProviderOption(
            id: "custom",
            title: "Custom Server",
            subtitle: "Any OpenAI-compatible URL or LAN GPU",
            icon: "server.rack",
            endpointName: "Custom AI Server",
            baseUrl: "http://127.0.0.1:8000/v1",
            defaultModel: "",
            requiresKey: false,
            isCustom: true
        ),
    ]
}

extension AgentsView {
    @ViewBuilder
    var setupTabContent: some View {
        aiModelSetupCard

        desktopAppsCard

        CalmDisclosure(
            title: "Developer API, Memory & Cloud Runners",
            detail: showDeveloperApiSection ? "Hide" : "Show",
            isExpanded: $showDeveloperApiSection
        ) {
            VStack(alignment: .leading, spacing: 16) {
                threeTierMemoryCard
                apiAccessKeysCard
                httpConfigCard
                manualMcpSnippetsCard
                browserUseUltraCard
            }
            .padding(.top, 10)
        }
    }

    // MARK: - Section 1: 1-Click AI Model Setup

    private var selectedProviderOption: SimpleSetupProviderOption {
        SimpleSetupProviderOption.options.first { $0.id == selectedSetupProviderId }
            ?? SimpleSetupProviderOption.options[0]
    }

    private var validSavedEndpoints: [LocalEndpointView] {
        (model.agentConfig?.endpoints ?? []).filter {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    var aiModelSetupCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "AI Model for Hollow Profiles",
                trailing: hasConnectedModel ? "Connected" : "Not connected"
            )
            Card {
                VStack(alignment: .leading, spacing: 16) {
                    // Saved Models Strip (only shown when at least 1 valid model is configured)
                    if !validSavedEndpoints.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Text("Connected models")
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Spacer()
                                if !showAddModelForm {
                                    Button("+ Add Another Model") {
                                        beginNewEndpoint()
                                        showAddModelForm = true
                                    }
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(Palette.accent)
                                    .buttonStyle(.plain)
                                }
                            }

                            ForEach(validSavedEndpoints) { ep in
                                let isActive = ep.id == model.agentConfig?.activeEndpointId
                                HStack(spacing: 10) {
                                    StatusDot(color: isActive ? Palette.live : Palette.textFaint, size: 7, glow: isActive)
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(ep.name)
                                                .font(.system(size: 13.5, weight: .semibold))
                                                .foregroundStyle(Palette.text)
                                            if isActive {
                                                PillBadge(text: "Active", tint: Palette.live)
                                            }
                                            if ep.hasApiKey {
                                                PillBadge(text: "Key saved", tint: Palette.accent)
                                            }
                                        }
                                        Text(ep.model)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                    }
                                    Spacer()
                                    if !isActive {
                                        Button("Use") {
                                            selectActiveEndpoint(id: ep.id)
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                    }
                                    Button("Edit") {
                                        loadEndpointIntoForm(ep)
                                        showAddModelForm = true
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                                    if validSavedEndpoints.count > 1 {
                                        Button {
                                            deleteEndpoint(id: ep.id)
                                        } label: {
                                            Image(systemName: "trash")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                        .help("Remove model")
                                    }
                                }
                                .padding(10)
                                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(isActive ? Palette.live.opacity(0.4) : Palette.stroke, lineWidth: 1)
                                )
                            }
                        }

                        if let health = model.agentConfigHealth {
                            HStack(spacing: 8) {
                                Image(systemName: health.reachable ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                    .foregroundStyle(health.reachable ? Palette.live : Palette.failed)
                                Text(
                                    health.reachable
                                        ? "Connection verified (\(health.latencyMs) ms)."
                                        : (health.error ?? "Could not reach model server. Check your API key or make sure the local server is running.")
                                )
                                .font(Typo.small)
                                .foregroundStyle(health.reachable ? Palette.live : Palette.failed)
                                Spacer()
                            }
                            .padding(10)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill((health.reachable ? Palette.live : Palette.failed).opacity(0.09)))
                        }

                        Rectangle().fill(Palette.stroke).frame(height: 1)
                    }

                    // 1-Click Provider Tiles (collapsed automatically once a model is connected unless adding/editing)
                    if validSavedEndpoints.isEmpty || showAddModelForm {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text(editingEndpointId == nil ? "Choose a provider" : "Edit model connection")
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Spacer()
                            if !validSavedEndpoints.isEmpty {
                                Button("Done") {
                                    showAddModelForm = false
                                }
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(Palette.textDim)
                                .buttonStyle(.plain)
                            }
                        }

                        LazyVGrid(
                            columns: [
                                GridItem(.flexible(), spacing: 8),
                                GridItem(.flexible(), spacing: 8),
                                GridItem(.flexible(), spacing: 8),
                            ],
                            spacing: 8
                        ) {
                            ForEach(SimpleSetupProviderOption.options) { opt in
                                let selected = selectedSetupProviderId == opt.id
                                Button {
                                    applySetupProvider(opt)
                                } label: {
                                    VStack(alignment: .leading, spacing: 4) {
                                        HStack(spacing: 6) {
                                            Image(systemName: opt.icon)
                                                .font(.system(size: 12, weight: .semibold))
                                                .foregroundStyle(selected ? Palette.accent : Palette.textDim)
                                            Text(opt.title)
                                                .font(.system(size: 12.5, weight: .semibold))
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                            Spacer(minLength: 0)
                                        }
                                        Text(opt.subtitle)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textFaint)
                                            .lineLimit(1)
                                    }
                                    .padding(.horizontal, 11)
                                    .padding(.vertical, 9)
                                    .background(selected ? Palette.accent.opacity(0.15) : Palette.inset)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                                            .strokeBorder(selected ? Palette.accent : Palette.stroke, lineWidth: 1)
                                    )
                                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    // Minimal Required Inputs Only
                    let opt = selectedProviderOption
                    VStack(alignment: .leading, spacing: 10) {
                        if opt.isCustom {
                            TwoColumnRow(spacing: 12) {
                                FieldRow(label: "Display name") {
                                    MonoField(placeholder: "e.g. Home GPU Server", text: $agentEndpointNameInput)
                                }
                            } trailing: {
                                FieldRow(label: "Server URL") {
                                    MonoField(placeholder: "http://127.0.0.1:8000/v1", text: $agentBaseUrlInput)
                                }
                            }
                        }

                        TwoColumnRow(spacing: 12) {
                            FieldRow(label: "Model name") {
                                MonoField(placeholder: opt.defaultModel.isEmpty ? "e.g. qwen2.5-vl:7b" : opt.defaultModel, text: $agentModelInput)
                            }
                        } trailing: {
                            if opt.requiresKey || opt.isCustom {
                                FieldRow(label: opt.requiresKey ? "API Key" : "API Key (optional)") {
                                    HStack(spacing: 8) {
                                        if showAgentKey {
                                            TextField("Paste API key…", text: $agentApiKeyInput)
                                                .textFieldStyle(.plain)
                                                .focused($agentKeyFocused)
                                                .font(Typo.mono)
                                                .foregroundStyle(Palette.text)
                                        } else {
                                            SecureField(
                                                editingEndpointId == nil ? "Paste API key…" : "Leave blank to keep saved key",
                                                text: $agentApiKeyInput
                                            )
                                            .textFieldStyle(.plain)
                                            .focused($agentKeyFocused)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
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
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                                            .strokeBorder(agentKeyFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                                    )
                                }
                            } else {
                                VStack(alignment: .leading, spacing: 5) {
                                    Text("Privacy")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                    HStack(spacing: 6) {
                                        Image(systemName: "lock.shield.fill")
                                            .font(.system(size: 12))
                                            .foregroundStyle(Palette.live)
                                        Text("Runs locally on your Mac — no API key required.")
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                    }
                                    .padding(.vertical, 7)
                                }
                            }
                        }

                        CalmDisclosure(
                            title: "Advanced model settings",
                            detail: showAdvancedModelSettings ? "Hide" : "Server URL, timeout & screenshots",
                            isExpanded: $showAdvancedModelSettings
                        ) {
                            VStack(alignment: .leading, spacing: 10) {
                                if !opt.isCustom {
                                    TwoColumnRow(spacing: 12) {
                                        FieldRow(label: "Display name") {
                                            MonoField(placeholder: opt.endpointName, text: $agentEndpointNameInput)
                                        }
                                    } trailing: {
                                        FieldRow(label: "Server URL") {
                                            MonoField(placeholder: opt.baseUrl, text: $agentBaseUrlInput)
                                        }
                                    }
                                }

                                HStack(alignment: .top, spacing: 12) {
                                    FieldRow(label: "Step timeout (sec)") {
                                        MonoField(placeholder: "120", text: $agentTimeoutSecsInput)
                                    }
                                    FieldRow(label: "Context window") {
                                        MonoField(placeholder: "32768", text: $agentContextWindowInput)
                                    }
                                    FieldRow(label: "Input cost / 1M") {
                                        MonoField(placeholder: "Optional", text: $agentCostInputPer1m)
                                    }
                                    FieldRow(label: "Output cost / 1M") {
                                        MonoField(placeholder: "Optional", text: $agentCostOutputPer1m)
                                    }
                                }

                                HStack(spacing: 16) {
                                    Toggle("Attach page screenshots when helpful (Vision)", isOn: $agentVisionEnabled)
                                        .toggleStyle(.checkbox)
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                    Toggle("Structured JSON responses", isOn: $agentStructuredOutputs)
                                        .toggleStyle(.checkbox)
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                    Toggle(
                                        "Run agent tasks headless by default",
                                        isOn: Binding(
                                            get: { model.agentConfig?.defaultHeadless ?? UserDefaults.standard.bool(forKey: HollowPrefs.agentHeadless) },
                                            set: { enabled in Task { await model.setDefaultAgentHeadless(enabled) } }
                                        )
                                    )
                                    .toggleStyle(.checkbox)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    Spacer()
                                }
                            }
                            .padding(.top, 8)
                        }

                        HStack(spacing: 10) {
                            Button {
                                saveAgentConfigAndProbe()
                            } label: {
                                Label(
                                    hasConnectedModel && editingEndpointId != nil ? "Save & Test Model" : "Connect Model",
                                    systemImage: "checkmark.circle.fill"
                                )
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .disabled(!model.serverState.isRunning)

                            Spacer()
                        }
                    }
                    }
                }
            }
        }
    }

    private func applySetupProvider(_ opt: SimpleSetupProviderOption) {
        selectedSetupProviderId = opt.id
        editingEndpointId = nil
        agentEndpointNameInput = opt.endpointName
        agentBaseUrlInput = opt.baseUrl
        if !opt.defaultModel.isEmpty {
            agentModelInput = opt.defaultModel
        }
        agentApiKeyInput = ""
        agentVisionEnabled = opt.id != "lmstudio"
        agentStructuredOutputs = true
    }

    // MARK: -Endpoint Persistence Helpers

    func loadAgentConfig() {
        Task {
            await model.loadAgentConfig()
            applyAgentConfigToForm()
        }
    }

    func applyAgentConfigToForm() {
        guard let cfg = model.agentConfig else {
            applySetupProvider(SimpleSetupProviderOption.options[0])
            return
        }
        let activeId = cfg.activeEndpointId
        let active = cfg.endpoints.first(where: { $0.id == activeId }) ?? cfg.endpoints.first
        if let active, !active.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            loadEndpointIntoForm(active)
        } else {
            applySetupProvider(SimpleSetupProviderOption.options[0])
            editingEndpointId = active?.id
        }
    }

    func beginNewEndpoint() {
        applySetupProvider(SimpleSetupProviderOption.options[0])
        editingEndpointId = nil
        showAddModelForm = true
    }

    func loadEndpointIntoForm(_ ep: LocalEndpointView) {
        editingEndpointId = ep.id
        agentEndpointNameInput = ep.name
        agentModelInput = ep.model
        agentBaseUrlInput = ep.baseUrl
        agentApiKeyInput = ""
        agentTimeoutSecsInput = "\(ep.timeoutSecs ?? 120)"
        agentContextWindowInput = "\(ep.contextWindowTokens ?? 32_768)"
        agentStructuredOutputs = ep.structuredOutputs ?? true
        agentVisionEnabled = ep.visionEnabled ?? true
        agentCostInputPer1m = ep.costPer1mInputUsd.map { String($0) } ?? ""
        agentCostOutputPer1m = ep.costPer1mOutputUsd.map { String($0) } ?? ""

        let urlLower = ep.baseUrl.lowercased()
        if urlLower.contains("11434") {
            selectedSetupProviderId = "ollama"
        } else if urlLower.contains("api.openai.com") {
            selectedSetupProviderId = "openai"
        } else if urlLower.contains("anthropic.com") {
            selectedSetupProviderId = "anthropic"
        } else if urlLower.contains("openrouter.ai") {
            selectedSetupProviderId = "openrouter"
        } else if urlLower.contains("1234") {
            selectedSetupProviderId = "lmstudio"
        } else {
            selectedSetupProviderId = "custom"
        }
    }

    func selectActiveEndpoint(id: String) {
        Task {
            await model.setActiveAgentEndpoint(id: id)
            applyAgentConfigToForm()
        }
    }

    func deleteEndpoint(id: String) {
        guard let cfg = model.agentConfig else { return }
        let remaining = cfg.endpoints.filter { $0.id != id }
        guard !remaining.isEmpty else { return }
        let inputs = remaining.map {
            LocalEndpointInput(
                id: $0.id,
                name: $0.name,
                baseUrl: $0.baseUrl,
                model: $0.model,
                apiKey: nil,
                timeoutSecs: $0.timeoutSecs,
                structuredOutputs: $0.structuredOutputs,
                visionEnabled: $0.visionEnabled,
                contextWindowTokens: $0.contextWindowTokens,
                costPer1mInputUsd: $0.costPer1mInputUsd,
                costPer1mOutputUsd: $0.costPer1mOutputUsd
            )
        }
        let nextActive = (cfg.activeEndpointId == id) ? remaining.first?.id : cfg.activeEndpointId
        Task {
            await model.saveAgentEndpoints(endpoints: inputs, activeEndpointId: nextActive)
            applyAgentConfigToForm()
        }
    }

    func saveAgentConfigAndProbe() {
        let name = agentEndpointNameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let modelName = agentModelInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = agentBaseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !modelName.isEmpty, !base.isEmpty else {
            model.banner = Banner(level: .failure, text: "Please enter a model name and server URL.")
            return
        }
        let parsedTimeout = Int(agentTimeoutSecsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedCtx = Int(agentContextWindowInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedInCost = Double(agentCostInputPer1m.trimmingCharacters(in: .whitespacesAndNewlines))
        let parsedOutCost = Double(agentCostOutputPer1m.trimmingCharacters(in: .whitespacesAndNewlines))

        Task {
            var list: [LocalEndpointInput] = (model.agentConfig?.endpoints ?? []).compactMap { existing in
                if existing.id != editingEndpointId
                    && existing.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    return nil
                }
                return LocalEndpointInput(
                    id: existing.id,
                    name: existing.name,
                    baseUrl: existing.baseUrl,
                    model: existing.model,
                    apiKey: nil,
                    timeoutSecs: existing.timeoutSecs,
                    structuredOutputs: existing.structuredOutputs,
                    visionEnabled: existing.visionEnabled,
                    contextWindowTokens: existing.contextWindowTokens,
                    costPer1mInputUsd: existing.costPer1mInputUsd,
                    costPer1mOutputUsd: existing.costPer1mOutputUsd
                )
            }
            let updatedEntry = LocalEndpointInput(
                id: editingEndpointId ?? UUID().uuidString,
                name: name,
                baseUrl: base,
                model: modelName,
                apiKey: agentApiKeyInput.isEmpty ? nil : agentApiKeyInput,
                timeoutSecs: parsedTimeout.map { min(max($0, 5), 600) },
                structuredOutputs: agentStructuredOutputs,
                visionEnabled: agentVisionEnabled,
                contextWindowTokens: parsedCtx.map { min(max($0, 4096), 2_000_000) },
                costPer1mInputUsd: parsedInCost,
                costPer1mOutputUsd: parsedOutCost
            )
            if let editingId = editingEndpointId,
               let idx = list.firstIndex(where: { $0.id == editingId }) {
                list[idx] = updatedEntry
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: editingId)
            } else {
                let targetId = updatedEntry.id ?? UUID().uuidString
                list.append(updatedEntry)
                await model.saveAgentEndpoints(endpoints: list, activeEndpointId: targetId)
                editingEndpointId = targetId
            }
            applyAgentConfigToForm()
            agentApiKeyInput = ""
            showAddModelForm = false
            await model.checkAgentConfigHealth()
        }
    }

    // MARK: - Optional Browser Use Cloud Runner (Inside Developer Disclosure)

    var browserUseUltraCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Browser Use Cloud (Disposable Hosted Runner)")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Optional disposable cloud browser runner (separate from your local Hollow profiles and proxies).")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)

                    HStack(spacing: 8) {
                        SecureMonoField(placeholder: "Browser Use API Key", text: $buApiKeyInput)
                            .frame(maxWidth: 380)
                        Button("Save Key") {
                            buConfig.apiKey = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
                            saveBuConfig()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        Spacer()
                    }

                    TextField("Cloud research prompt…", text: $buTaskPrompt, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(Typo.body)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2...4)
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Palette.strokeStrong, lineWidth: 1))

                    HStack(spacing: 8) {
                        Button(isBuExecuting ? "Running…" : "Run Hosted Task") {
                            executeBrowserUseTask()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        .disabled(isBuExecuting || buTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                        if isBuExecuting {
                            Button("Stop") { cancelBrowserUseTask() }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                        Spacer()
                    }

                    if let status = buStatusText {
                        Text(status)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }

                    if let res = buCurrentRun?.result, !res.isEmpty {
                        Text(res)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.text)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                            .textSelection(.enabled)
                    }
                }
            }
        }
    }

    private func executeBrowserUseTask() {
        let trimmedInput = buApiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedInput.isEmpty && trimmedInput != buConfig.apiKey {
            buConfig.apiKey = trimmedInput
            saveBuConfig()
        }
        let apiKey = buConfig.apiKey
        guard !apiKey.isEmpty else {
            buStatusText = "Enter and save your Browser Use API key first."
            return
        }
        buPollingTask?.cancel()
        isBuExecuting = true
        buStatusText = "Starting hosted run…"
        buCurrentRun = nil
        let client = BrowserUseClient(apiKey: apiKey)
        let task = buTaskPrompt
        let modelChoice = buConfig.selectedModel == .auto ? nil : buConfig.selectedModel.rawValue
        buPollingTask = Task {
            do {
                var run = try await client.createRun(task: task, model: modelChoice)
                await MainActor.run { self.buCurrentRun = run }
                while run.isRunning && !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(2))
                    if Task.isCancelled { break }
                    run = try await client.getRun(id: run.id)
                    await MainActor.run { self.buCurrentRun = run }
                }
                await MainActor.run {
                    self.isBuExecuting = false
                    self.buStatusText = run.isCompleted ? "Completed." : (run.error ?? "Finished (\(run.status)).")
                }
            } catch {
                await MainActor.run {
                    self.isBuExecuting = false
                    self.buStatusText = error.localizedDescription
                }
            }
        }
    }

    var threeTierMemoryCard: some View {
        let tiers = model.cognitiveOverview?.memoryTiers
        let episodicPending = tiers?.episodicUnconsolidated ?? 0
        let semanticCount = tiers?.semanticFacts ?? 0
        let proceduralCount = tiers?.proceduralRecipes ?? 0
        let skillsCount = tiers?.skillsActive ?? UInt64(model.learnedSkills.count)

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Persistent 3-Tier Memory & Consolidation",
                trailing: episodicPending > 0 ? "\(episodicPending) pending" : "Synced"
            )
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .top, spacing: 12) {
                        Image(systemName: "brain")
                            .font(.system(size: 16, weight: .semibold))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 32, height: 32)
                            .background(Palette.accent.opacity(0.12))
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                        VStack(alignment: .leading, spacing: 3) {
                            Text("Three-Tier Cognitive Memory")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Text("Hollow logs raw interaction episodes, periodically compresses them into clean domain facts and reusable how-to recipes, and prunes noise.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        Spacer()

                        Button {
                            Task { await model.consolidateAgentMemoryNow() }
                        } label: {
                            Label(
                                model.consolidatingMemory ? "Consolidating…" : "Consolidate Now",
                                systemImage: "moon.stars.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: episodicPending > 0, compact: true))
                        .disabled(!model.serverState.isRunning || model.consolidatingMemory)
                    }

                    HStack(spacing: 8) {
                        PillBadge(text: "Episodic · \(tiers?.episodicRaw ?? 0) logs", tint: Palette.textDim)
                        PillBadge(text: "Semantic · \(semanticCount) facts", tint: Palette.live)
                        PillBadge(text: "Procedural · \(proceduralCount) recipes", tint: Palette.accent)
                        PillBadge(text: "Skills · \(skillsCount)", tint: Palette.accent)
                    }
                }
            }
        }
    }

    private func cancelBrowserUseTask() {
        buPollingTask?.cancel()
        buPollingTask = nil
        isBuExecuting = false
        guard let run = buCurrentRun else { return }
        let apiKey = buConfig.apiKey
        Task {
            let client = BrowserUseClient(apiKey: apiKey)
            try? await client.cancelRun(id: run.id)
        }
    }
}
