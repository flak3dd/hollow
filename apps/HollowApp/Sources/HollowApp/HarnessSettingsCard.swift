//
//  HarnessSettingsCard.swift
//  Hollow
//
//  Shared Automation Engine (Grok Build + 4-Tier Fallback + External ACP CLI Presets)
//  and BYOM Model Provider configuration cards used in PreferencesView, AppearanceView,
//  and AgentsView Setup tab.
//

import AppKit
import SwiftUI

/// 1-click BYOM provider presets materialized into `.grok/config.toml` (`env_key = "HOLLOW_MODEL_API_KEY"`).
struct BYOMProviderPreset: Identifiable, Equatable, Sendable {
    let id: String
    let title: String
    let subtitle: String
    let icon: String
    let endpointName: String
    let baseUrl: String
    let defaultModel: String
    let requiresKey: Bool

    static let presets: [BYOMProviderPreset] = [
        BYOMProviderPreset(
            id: "xai",
            title: "xAI / Grok",
            subtitle: "Native Grok 4 reasoning & tool use",
            icon: "bolt.horizontal.circle.fill",
            endpointName: "xAI Grok",
            baseUrl: "https://api.x.ai/v1",
            defaultModel: "grok-4-latest",
            requiresKey: true
        ),
        BYOMProviderPreset(
            id: "openrouter",
            title: "OpenRouter",
            subtitle: "Grok, Claude, Qwen & DeepSeek with one key",
            icon: "network",
            endpointName: "OpenRouter",
            baseUrl: "https://openrouter.ai/api/v1",
            defaultModel: "x-ai/grok-4",
            requiresKey: true
        ),
        BYOMProviderPreset(
            id: "openai",
            title: "OpenAI",
            subtitle: "GPT-4.1 / o4-mini OpenAI API",
            icon: "sparkles",
            endpointName: "OpenAI",
            baseUrl: "https://api.openai.com/v1",
            defaultModel: "gpt-4.1",
            requiresKey: true
        ),
        BYOMProviderPreset(
            id: "ollama",
            title: "Local Ollama",
            subtitle: "On-device Mac inference · No API key needed",
            icon: "laptopcomputer",
            endpointName: "Local Ollama",
            baseUrl: "http://127.0.0.1:11434/v1",
            defaultModel: "qwen2.5-vl:7b",
            requiresKey: false
        ),
        BYOMProviderPreset(
            id: "custom",
            title: "Custom OpenAI URL",
            subtitle: "LM Studio, vLLM, or Tailscale GPU node",
            icon: "server.rack",
            endpointName: "Custom Endpoint",
            baseUrl: "http://127.0.0.1:8000/v1",
            defaultModel: "",
            requiresKey: false
        ),
    ]
}

struct HarnessSettingsCard: View {
    @Bindable var model: AppModel
    var includeBYOMProviderCard: Bool = true

    @Environment(\.colorScheme) private var colorScheme

    @State private var selectedPolicy: ProfileHarness = .vendored
    @State private var selectedPreset: ExternalAcpPreset = .claude
    @State private var customAcpCommand: String = ""
    @State private var selectedGrokModel: String = "grok-4.6"

    @State private var selectedProviderId: String = "xai"
    @State private var endpointName: String = "xAI Grok"
    @State private var baseUrl: String = "https://api.x.ai/v1"
    @State private var modelName: String = "grok-4-latest"
    @State private var apiKeyInput: String = ""
    @State private var showAddOrEditEndpoint: Bool = false
    @State private var editingEndpointId: String? = nil
    @State private var seededFromConfig: Bool = false

    private var validSavedEndpoints: [LocalEndpointView] {
        (model.agentConfig?.endpoints ?? []).filter {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            automationEngineSection
            if includeBYOMProviderCard {
                byomProviderSection
            }
        }
        .onAppear {
            syncFromModelConfig()
        }
        .onChange(of: model.agentConfig?.activeEndpointId) { _, _ in
            syncFromModelConfig()
        }
        .task {
            if model.serverState.isRunning && model.harnessStatus == nil {
                await model.refreshHarnessStatus()
            }
        }
    }

    private var automationEngineSection: some View {
        let status = model.harnessStatus
        let isVerified = status?.installed == true && status?.verified == true
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Automation Engine — Grok Build & 4-Tier Fallback",
                trailing: status?.badgeText
            )
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .center, spacing: 10) {
                        StatusDot(
                            color: isVerified ? Palette.live : Palette.starting,
                            size: 8,
                            glow: isVerified
                        )
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text(status?.badgeText ?? "Grok Build + 4-Tier Fallback")
                                    .font(Typo.value)
                                    .foregroundStyle(Palette.text)
                                if let src = status?.source, !src.isEmpty {
                                    PillBadge(text: src.uppercased(), tint: isVerified ? Palette.live : Palette.accent)
                                }
                            }
                            Text(
                                status?.diagnostic
                                    ?? "Sandboxed via macOS Seatbelt with lease-fenced worker MCP tools and secret redaction."
                            )
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 8)
                        Button {
                            Task { await model.installGrokBuildHarness() }
                        } label: {
                            Label(
                                model.installingHarness
                                    ? "Installing…"
                                    : (isVerified ? "Update Grok Build" : "Install Grok Build"),
                                systemImage: "arrow.down.circle.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: isVerified ? Palette.accent : Palette.live, filled: !isVerified, compact: true))
                        .disabled(!model.serverState.isRunning || model.installingHarness)
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    grokXaiLoginRow(status: status, isHarnessInstalled: status?.installed == true)

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    HStack(alignment: .center, spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Fallback policy")
                                .font(Typo.body)
                                .foregroundStyle(Palette.text)
                            Text(selectedPolicy.subtitle)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 12)
                        Picker("Fallback policy", selection: $selectedPolicy) {
                            ForEach(ProfileHarness.allCases) { policy in
                                Text(policy.label).tag(policy)
                            }
                        }
                        .labelsHidden()
                        .accessibilityLabel("Fallback policy")
                        .frame(maxWidth: 270)
                        .onChange(of: selectedPolicy) { _, next in
                            saveHarnessPolicy(policy: next, preset: selectedPreset, customCmd: customAcpCommand)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("Tier 2 External ACP CLI")
                                .font(Typo.body)
                                .foregroundStyle(Palette.text)
                            Spacer()
                            let detected = status?.externalAcpAvailable ?? []
                            if !detected.isEmpty {
                                Text("Detected: \(detected.joined(separator: ", "))")
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(liveInk)
                            }
                        }

                        HStack(spacing: 8) {
                            ForEach(ExternalAcpPreset.allCases) { preset in
                                let isChosen = selectedPreset == preset
                                let isAvailable = preset.binaryName.map { (status?.externalAcpAvailable ?? []).contains($0) } ?? true
                                Button {
                                    selectedPreset = preset
                                    if preset != .custom {
                                        saveHarnessPolicy(policy: selectedPolicy, preset: preset, customCmd: customAcpCommand)
                                    }
                                } label: {
                                    HStack(spacing: 5) {
                                        if isAvailable, preset != .custom {
                                            Image(systemName: "checkmark.circle.fill")
                                                .font(.system(size: 11))
                                                .foregroundStyle(isChosen ? Palette.contrastingInk(on: Palette.accent, scheme: colorScheme) : liveInk)
                                        }
                                        Text(preset.label)
                                            .font(Typo.small.weight(.medium))
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: isChosen ? Palette.accent : Palette.textDim, filled: isChosen, compact: true))
                            }
                        }

                        if selectedPreset == .custom {
                            HStack(spacing: 8) {
                                MonoField(
                                    placeholder: "/usr/local/bin/custom-acp agent stdio",
                                    text: $customAcpCommand
                                )
                                .accessibilityLabel("Custom External ACP Command")
                                Button("Save Command") {
                                    saveHarnessPolicy(policy: selectedPolicy, preset: .custom, customCmd: customAcpCommand)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                .disabled(!model.serverState.isRunning)
                            }
                        } else {
                            Text("Used automatically if Tier 1 is unavailable (or as primary when Fallback Policy is External ACP CLI). Tier 3 Built-in Micro-Loop remains armed with zero external binary.")
                                .font(Typo.small)
                                .foregroundStyle(accentInk.opacity(0.9))
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
    }

    private var byomProviderSection: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        let grokSignedIn = model.harnessStatus?.grokAuth?.signedIn == true
        let usingGrokOAuth = grokSignedIn && (model.agentConfig?.useGrokLogin == true || validSavedEndpoints.isEmpty)
        let trailingLabel: String = {
            if usingGrokOAuth { return "Grok xAI Sign-In Active" }
            return validSavedEndpoints.isEmpty ? "Not configured" : "Sealed on Mac"
        }()

        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Model Provider (BYOM)",
                trailing: trailingLabel
            )
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    if !validSavedEndpoints.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Text("Saved model connections")
                                    .font(Typo.small.weight(.semibold))
                                    .foregroundStyle(Palette.text)
                                Spacer()
                                if !showAddOrEditEndpoint {
                                    Button("+ Add Provider") {
                                        editingEndpointId = nil
                                        applyProviderPreset(BYOMProviderPreset.presets[0])
                                        showAddOrEditEndpoint = true
                                    }
                                    .font(Typo.small.weight(.medium))
                                    .foregroundStyle(accentInk)
                                    .buttonStyle(.plain)
                                }
                            }

                            ForEach(validSavedEndpoints) { ep in
                                let isActive = ep.id == model.agentConfig?.activeEndpointId && !usingGrokOAuth
                                HStack(spacing: 10) {
                                    StatusDot(color: isActive ? Palette.live : Palette.textFaint, size: 7, glow: isActive)
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(ep.name)
                                                .font(Typo.body.weight(.semibold))
                                                .foregroundStyle(Palette.text)
                                            if isActive {
                                                PillBadge(text: "Active", tint: Palette.live)
                                            }
                                            if ep.hasApiKey {
                                                PillBadge(text: "Key Sealed", tint: Palette.accent)
                                            }
                                        }
                                        Text("\(ep.model) · \(ep.baseUrl)")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    if !isActive {
                                        Button("Use") {
                                            Task {
                                                await model.saveAgentConfig(
                                                    AgentConfigInput(
                                                        activeEndpointId: ep.id,
                                                        useGrokLogin: false
                                                    )
                                                )
                                                await model.checkAgentConfigHealth()
                                            }
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                    }
                                    Button("Edit") {
                                        editingEndpointId = ep.id
                                        endpointName = ep.name
                                        baseUrl = ep.baseUrl
                                        modelName = ep.model
                                        apiKeyInput = ""
                                        showAddOrEditEndpoint = true
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                }
                                .padding(10)
                                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                            }
                        }

                        if let health = model.agentConfigHealth {
                            HStack(spacing: 8) {
                                Image(systemName: health.reachable ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                    .foregroundStyle(health.reachable ? liveInk : failedInk)
                                Text(
                                    health.reachable
                                        ? "Endpoint reachable (\(health.latencyMs) ms)."
                                        : (health.error ?? "Endpoint unreachable.")
                                )
                                .font(Typo.small)
                                .foregroundStyle(health.reachable ? liveInk : failedInk)
                                Spacer()
                            }
                        }
                    }

                    if validSavedEndpoints.isEmpty || showAddOrEditEndpoint {
                        if !validSavedEndpoints.isEmpty {
                            Rectangle().fill(Palette.stroke).frame(height: 1)
                        }
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 8) {
                                ForEach(BYOMProviderPreset.presets) { preset in
                                    let selected = selectedProviderId == preset.id
                                    Button {
                                        applyProviderPreset(preset)
                                    } label: {
                                        Label(preset.title, systemImage: preset.icon)
                                            .font(Typo.small.weight(.medium))
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: selected ? Palette.accent : Palette.textDim, filled: selected, compact: true))
                                }
                            }

                            HStack(spacing: 10) {
                                FieldRow(label: "Label") {
                                    MonoField(placeholder: "xAI Grok", text: $endpointName)
                                }
                                FieldRow(label: "Model") {
                                    MonoField(placeholder: "grok-4-latest", text: $modelName)
                                }
                            }

                            HStack(spacing: 10) {
                                FieldRow(label: "Base URL") {
                                    MonoField(placeholder: "https://api.x.ai/v1", text: $baseUrl)
                                }
                                FieldRow(label: "API Key (injected in-memory only)") {
                                    SecureField("sk-... or xai-... (blank keeps saved key)", text: $apiKeyInput)
                                        .textFieldStyle(.roundedBorder)
                                        .font(Typo.monoSmall)
                                }
                            }

                            HStack(spacing: 8) {
                                if !validSavedEndpoints.isEmpty {
                                    Button("Cancel") {
                                        showAddOrEditEndpoint = false
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                }
                                Spacer()
                                Button {
                                    saveEndpoint()
                                } label: {
                                    Label("Save Provider", systemImage: "lock.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                .disabled(
                                    !model.serverState.isRunning
                                        || baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                        || modelName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func grokXaiLoginRow(status: HarnessStatusViewModel?, isHarnessInstalled: Bool) -> some View {
        let auth = status?.grokAuth ?? GrokAuthStatusModel()
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let usingGrokOAuth = auth.signedIn && (model.agentConfig?.useGrokLogin == true || validSavedEndpoints.isEmpty)

        VStack(alignment: .leading, spacing: 10) {
            if auth.signedIn {
                HStack(alignment: .center, spacing: 10) {
                    StatusDot(color: Palette.live, size: 8, glow: true)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text("Signed in with Grok")
                                .font(Typo.body.weight(.semibold))
                                .foregroundStyle(Palette.text)
                            PillBadge(text: "XAI OAUTH", tint: Palette.live)
                            if let acct = auth.accountLabel, !acct.isEmpty {
                                Text(acct)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                            }
                            if usingGrokOAuth {
                                PillBadge(text: "ACTIVE", tint: Palette.accent)
                            }
                        }
                        Text("Authenticating Tier 1 Grok Build sessions natively with auto-refreshing xAI session tokens.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 8)
                    Picker("Grok Model", selection: $selectedGrokModel) {
                        Text("Grok 4.6").tag("grok-4.6")
                        Text("Grok 4.5").tag("grok-4.5")
                    }
                    .labelsHidden()
                    .frame(width: 120)
                    .onChange(of: selectedGrokModel) { _, next in
                        Task {
                            await model.saveAgentConfig(AgentConfigInput(useGrokLogin: true, grokModel: next))
                            await model.checkAgentConfigHealth()
                        }
                    }

                    if !usingGrokOAuth {
                        Button("Use for Automation") {
                            Task {
                                await model.saveAgentConfig(
                                    AgentConfigInput(useGrokLogin: true, grokModel: selectedGrokModel)
                                )
                                await model.checkAgentConfigHealth()
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                    }

                    Button("Sign Out") {
                        Task { await model.logoutGrokXai() }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .disabled(!model.serverState.isRunning)
                }
            } else if auth.isAwaitingBrowser {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        ProgressView()
                            .controlSize(.small)
                        Text("Waiting for xAI sign-in in your browser…")
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.text)
                        Spacer()
                        if let rawUrl = auth.authUrl, let url = URL(string: rawUrl) {
                            Button {
                                NSWorkspace.shared.open(url)
                            } label: {
                                Label("Open Sign-In Page", systemImage: "arrow.up.right.square")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        }
                        Button("Cancel") {
                            Task { await model.logoutGrokXai() }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }

                    if let code = auth.userCode, !code.isEmpty {
                        HStack(spacing: 8) {
                            Text("Verification code:")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                            Text(code)
                                .font(Typo.mono.weight(.bold))
                                .foregroundStyle(liveInk)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                            Button("Copy Code") {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(code, forType: .string)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        }
                    } else {
                        Text("Complete authorization on auth.x.ai — Hollow detects your session automatically.")
                            .font(Typo.small)
                            .foregroundStyle(accentInk)
                    }
                }
            } else {
                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Image(systemName: "bolt.horizontal.circle.fill")
                                .foregroundStyle(accentInk)
                            Text("Grok xAI Account")
                                .font(Typo.body.weight(.medium))
                                .foregroundStyle(Palette.text)
                        }
                        Text(
                            isHarnessInstalled
                                ? "Sign in with your grok.com / xAI account to run Grok 4.6 browser agents without managing API keys."
                                : "Install Grok Build above first, then sign in with your xAI account."
                        )
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 10)
                    Button {
                        Task { await model.startGrokXaiLogin(mode: "device_code") }
                    } label: {
                        Text("Device Code")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .disabled(!model.serverState.isRunning || !isHarnessInstalled || model.signingInGrok)

                    Button {
                        Task { await model.startGrokXaiLogin(mode: "oauth") }
                    } label: {
                        Label(
                            model.signingInGrok ? "Opening…" : "Sign in with Grok",
                            systemImage: "person.badge.key.fill"
                        )
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .disabled(!model.serverState.isRunning || !isHarnessInstalled || model.signingInGrok)
                }

                if let err = auth.error, !err.isEmpty {
                    Text(err)
                        .font(Typo.small)
                        .foregroundStyle(failedInk)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func syncFromModelConfig() {
        guard let cfg = model.agentConfig else { return }
        selectedPolicy = cfg.defaultHarness ?? .vendored
        selectedPreset = cfg.externalAcpPreset ?? .claude
        customAcpCommand = cfg.externalAcpCommand ?? ""
        if let gm = cfg.grokModel, !gm.isEmpty {
            selectedGrokModel = gm
        }
        if !seededFromConfig {
            seededFromConfig = true
            if let first = validSavedEndpoints.first {
                endpointName = first.name
                baseUrl = first.baseUrl
                modelName = first.model
            }
        }
    }

    private func applyProviderPreset(_ preset: BYOMProviderPreset) {
        selectedProviderId = preset.id
        endpointName = preset.endpointName
        baseUrl = preset.baseUrl
        if !preset.defaultModel.isEmpty {
            modelName = preset.defaultModel
        }
    }

    private func saveHarnessPolicy(policy: ProfileHarness, preset: ExternalAcpPreset, customCmd: String) {
        guard model.serverState.isRunning else { return }
        let trimmedCmd = customCmd.trimmingCharacters(in: .whitespacesAndNewlines)
        let input = AgentConfigInput(
            defaultHarness: policy,
            externalAcpPreset: preset,
            externalAcpCommand: preset == .custom ? trimmedCmd : nil
        )
        Task {
            await model.saveAgentConfig(input)
            await model.refreshHarnessStatus()
        }
    }

    private func saveEndpoint() {
        let id = editingEndpointId ?? UUID().uuidString.lowercased()
        let trimmedKey = apiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        var nextEndpoints: [LocalEndpointInput] = validSavedEndpoints.map { ep in
            if ep.id == id {
                return LocalEndpointInput(
                    id: id,
                    name: endpointName.trimmingCharacters(in: .whitespacesAndNewlines),
                    baseUrl: baseUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                    model: modelName.trimmingCharacters(in: .whitespacesAndNewlines),
                    apiKey: trimmedKey.isEmpty ? nil : trimmedKey,
                    visionEnabled: true
                )
            }
            return LocalEndpointInput(
                id: ep.id,
                name: ep.name,
                baseUrl: ep.baseUrl,
                model: ep.model,
                apiKey: nil,
                timeoutSecs: ep.timeoutSecs,
                structuredOutputs: ep.structuredOutputs,
                visionEnabled: ep.visionEnabled,
                contextWindowTokens: ep.contextWindowTokens,
                costPer1mInputUsd: ep.costPer1mInputUsd,
                costPer1mOutputUsd: ep.costPer1mOutputUsd
            )
        }
        if !nextEndpoints.contains(where: { $0.id == id }) {
            nextEndpoints.append(
                LocalEndpointInput(
                    id: id,
                    name: endpointName.trimmingCharacters(in: .whitespacesAndNewlines),
                    baseUrl: baseUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                    model: modelName.trimmingCharacters(in: .whitespacesAndNewlines),
                    apiKey: trimmedKey.isEmpty ? nil : trimmedKey,
                    visionEnabled: true
                )
            )
        }
        apiKeyInput = ""
        showAddOrEditEndpoint = false
        Task {
            await model.saveAgentConfig(
                AgentConfigInput(
                    endpoints: nextEndpoints,
                    activeEndpointId: id,
                    useGrokLogin: false
                )
            )
            await model.checkAgentConfigHealth()
            await model.refreshHarnessStatus()
        }
    }
}
