//
//  TaskReplayAndOnboarding.swift
//  Hollow
//
//  Phase 2 UX refinements:
//  - `QuickConnectModelSheet` (#14): 1-step first-run model connection sheet with
//    provider presets (Ollama, DGX/LAN, LM Studio, OpenRouter, OpenAI) and live
//    health probe, preserving the operator's typed composer prompt.
//  - `TaskReplaySheet` (#15): Interactive deterministic Step Replay Viewer with
//    timeline scrubber, auto-play, per-step timing/token pills, ghost-diff preview,
//    and captured viewport screenshot frames.
//  - `DataUrlImageView`: Safe base64 `data:image/...` decoder for step thumbnails.
//

import SwiftUI
import AppKit

// MARK: - Data URL Image Renderer (#8, #13, #15)

struct DataUrlImageView: View {
    let dataUrl: String
    var maxHeight: CGFloat = 220

    private var decodedImage: NSImage? {
        guard let commaIdx = dataUrl.firstIndex(of: ",") else { return nil }
        let b64 = String(dataUrl[dataUrl.index(after: commaIdx)...])
        guard let data = Data(base64Encoded: b64, options: .ignoreUnknownCharacters) else {
            return nil
        }
        return NSImage(data: data)
    }

    var body: some View {
        if let nsImage = decodedImage {
            Image(nsImage: nsImage)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .frame(maxHeight: maxHeight)
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
        } else {
            HStack(spacing: 6) {
                Image(systemName: "photo")
                    .font(.system(size: 11))
                    .foregroundStyle(Palette.textFaint)
                Text("Screenshot frame unavailable")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
            }
            .padding(8)
            .background(Palette.inset)
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
    }
}

// MARK: - First-Run Model Onboarding Sheet (#14)

struct ModelProviderQuickPreset: Identifiable, Hashable {
    let id: String
    let title: String
    let subtitle: String
    let icon: String
    let endpointName: String
    let baseUrl: String
    let defaultModel: String
    let requiresKey: Bool
    let visionRecommended: Bool
    let contextWindow: Int

    static let catalog: [ModelProviderQuickPreset] = [
        ModelProviderQuickPreset(
            id: "ollama",
            title: "Ollama (Local Mac)",
            subtitle: "Zero API spend · Runs on Apple Silicon",
            icon: "laptopcomputer",
            endpointName: "Local Ollama",
            baseUrl: "http://127.0.0.1:11434/v1",
            defaultModel: "qwen2.5-vl:7b",
            requiresKey: false,
            visionRecommended: true,
            contextWindow: 32_768
        ),
        ModelProviderQuickPreset(
            id: "dgx-lan",
            title: "DGX Spark / LAN vLLM",
            subtitle: "Tailscale or LAN OpenAI-compatible router",
            icon: "server.rack",
            endpointName: "DGX Spark",
            baseUrl: "http://100.67.13.78:9999/v1",
            defaultModel: "DGX",
            requiresKey: false,
            visionRecommended: false,
            contextWindow: 65_536
        ),
        ModelProviderQuickPreset(
            id: "lmstudio",
            title: "LM Studio (Local)",
            subtitle: "Local workstation server on :1234",
            icon: "cpu",
            endpointName: "LM Studio",
            baseUrl: "http://127.0.0.1:1234/v1",
            defaultModel: "qwen2.5-7b-instruct",
            requiresKey: false,
            visionRecommended: false,
            contextWindow: 32_768
        ),
        ModelProviderQuickPreset(
            id: "openrouter",
            title: "OpenRouter",
            subtitle: "Claude, Qwen, Gemini & DeepSeek via one key",
            icon: "network",
            endpointName: "OpenRouter",
            baseUrl: "https://openrouter.ai/api/v1",
            defaultModel: "anthropic/claude-sonnet-4",
            requiresKey: true,
            visionRecommended: true,
            contextWindow: 131_072
        ),
        ModelProviderQuickPreset(
            id: "openai",
            title: "OpenAI",
            subtitle: "Hosted GPT-4.1 with native JSON outputs & vision",
            icon: "sparkles",
            endpointName: "OpenAI",
            baseUrl: "https://api.openai.com/v1",
            defaultModel: "gpt-4.1",
            requiresKey: true,
            visionRecommended: true,
            contextWindow: 128_000
        ),
    ]
}

struct QuickConnectModelSheet: View {
    @Bindable var model: AppModel
    var onConnected: (() -> Void)? = nil
    let onDismiss: () -> Void

    @State private var selectedPresetId: String = "ollama"
    @State private var nameInput: String = "Local Ollama"
    @State private var baseUrlInput: String = "http://127.0.0.1:11434/v1"
    @State private var modelInput: String = "qwen2.5-vl:7b"
    @State private var apiKeyInput: String = ""
    @State private var visionEnabled: Bool = true
    @State private var structuredOutputs: Bool = true
    @State private var timeoutSecsInput: String = "120"
    @State private var contextWindowInput: String = "32768"
    @State private var savingAndTesting = false
    @State private var probeFeedback: String? = nil
    @State private var probeSucceeded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                Image(systemName: "bolt.horizontal.circle.fill")
                    .font(.system(size: 20, weight: .semibold))
                    .foregroundStyle(Palette.accentInk)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Connect a Model Endpoint")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Pick a local or hosted OpenAI-compatible provider. Your task prompt in the composer is preserved.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
                Button("Close") { onDismiss() }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            SectionLabel(text: "1-Click Provider Presets")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(ModelProviderQuickPreset.catalog) { preset in
                        let selected = selectedPresetId == preset.id
                        Button {
                            applyPreset(preset)
                        } label: {
                            VStack(alignment: .leading, spacing: 4) {
                                HStack(spacing: 6) {
                                    Image(systemName: preset.icon)
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(selected ? Palette.accentInk : Palette.textDim)
                                    Text(preset.title)
                                        .font(Typo.small.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                }
                                Text(preset.subtitle)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                                    .lineLimit(1)
                            }
                            .padding(.horizontal, 11)
                            .padding(.vertical, 8)
                            .background(selected ? Palette.accent.opacity(0.16) : Palette.inset)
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

            Card {
                VStack(alignment: .leading, spacing: 11) {
                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Name") {
                            MonoField(placeholder: "Endpoint label", text: $nameInput)
                        }
                    } trailing: {
                        FieldRow(label: "Model") {
                            MonoField(placeholder: "Model identifier", text: $modelInput)
                        }
                    }

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Base URL") {
                            MonoField(placeholder: "http://127.0.0.1:11434/v1", text: $baseUrlInput)
                        }
                    } trailing: {
                        FieldRow(label: "API Key") {
                            SecureMonoField(placeholder: "Optional for local / Tailscale", text: $apiKeyInput)
                        }
                    }

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Timeout (s)") {
                            MonoField(placeholder: "120", text: $timeoutSecsInput)
                        }
                    } trailing: {
                        FieldRow(label: "Context tok") {
                            MonoField(placeholder: "32768", text: $contextWindowInput)
                        }
                    }

                    HStack(spacing: 16) {
                        Toggle("Structured JSON mode (auto-fallback)", isOn: $structuredOutputs)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Toggle("Vision screenshots on demand", isOn: $visionEnabled)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Spacer()
                    }
                }
            }

            if let probeFeedback {
                HStack(spacing: 8) {
                    Image(systemName: probeSucceeded ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(probeSucceeded ? Palette.liveInk : Palette.startingInk)
                    Text(probeFeedback)
                        .font(Typo.monoSmall)
                        .foregroundStyle(probeSucceeded ? Palette.liveInk : Palette.text)
                        .lineLimit(3)
                    Spacer()
                }
                .padding(10)
                .background((probeSucceeded ? Palette.live : Palette.starting).opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }

            HStack(spacing: 10) {
                Button {
                    saveAndProbe(closeOnSuccess: true)
                } label: {
                    HStack(spacing: 6) {
                        if savingAndTesting {
                            ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                        } else {
                            Image(systemName: "checkmark.seal.fill")
                        }
                        Text(savingAndTesting ? "Saving & probing…" : "Save & Connect")
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(
                    savingAndTesting
                        || !model.serverState.isRunning
                        || nameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || baseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || modelInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                )

                Button("Test Only") {
                    saveAndProbe(closeOnSuccess: false)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                .disabled(savingAndTesting || !model.serverState.isRunning)

                Spacer()
            }
        }
        .padding(20)
        .frame(width: 660)
        .background(Palette.void)
    }

    private func applyPreset(_ preset: ModelProviderQuickPreset) {
        selectedPresetId = preset.id
        nameInput = preset.endpointName
        baseUrlInput = preset.baseUrl
        modelInput = preset.defaultModel
        visionEnabled = preset.visionRecommended
        contextWindowInput = "\(preset.contextWindow)"
        probeFeedback = nil
    }

    private func saveAndProbe(closeOnSuccess: Bool) {
        let cleanName = nameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanBase = baseUrlInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanModel = modelInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let timeoutVal = Int(timeoutSecsInput.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 120
        let ctxVal = Int(contextWindowInput.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 32_768
        savingAndTesting = true
        probeFeedback = nil

        Task {
            var existing: [LocalEndpointInput] = (model.agentConfig?.endpoints ?? []).compactMap { ep in
                guard !ep.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                      !ep.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                    return nil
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
            let newId = UUID().uuidString
            existing.append(
                LocalEndpointInput(
                    id: newId,
                    name: cleanName,
                    baseUrl: cleanBase,
                    model: cleanModel,
                    apiKey: apiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : apiKeyInput,
                    timeoutSecs: min(max(timeoutVal, 5), 600),
                    structuredOutputs: structuredOutputs,
                    visionEnabled: visionEnabled,
                    contextWindowTokens: min(max(ctxVal, 4096), 2_000_000)
                )
            )
            await model.saveAgentEndpoints(endpoints: existing, activeEndpointId: newId)
            await model.checkAgentConfigHealth()
            savingAndTesting = false
            if let health = model.agentConfigHealth {
                probeSucceeded = health.reachable
                probeFeedback = health.reachable
                    ? "Connected to \(health.model) (\(health.latencyMs) ms)."
                    : (health.error ?? "Saved endpoint, but probe did not succeed yet.")
                if health.reachable && closeOnSuccess {
                    onConnected?()
                    onDismiss()
                }
            }
        }
    }
}

// MARK: - Deterministic Step Replay Viewer (#15)

struct TaskReplaySheet: View {
    let task: AgentTaskView
    let profileName: String
    let onDismiss: () -> Void

    @State private var currentIndex: Int = 0
    @State private var isPlaying: Bool = false
    @State private var playbackTask: Task<Void, Never>? = nil

    private var clampedIndex: Int {
        guard !task.steps.isEmpty else { return 0 }
        return min(max(currentIndex, 0), task.steps.count - 1)
    }

    private var activeStep: AgentStep? {
        guard !task.steps.isEmpty else { return nil }
        return task.steps[clampedIndex]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Header
            HStack(alignment: .center, spacing: 12) {
                Image(systemName: "play.rectangle.on.rectangle.fill")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.accentInk)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text("Step Replay · \(profileName)")
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                        PillBadge(
                            text: task.state.uppercased(),
                            tint: task.isDone ? Palette.live : (task.isFailed ? Palette.failed : Palette.starting)
                        )
                        if let fk = task.failureKindLabel {
                            PillBadge(text: fk, tint: Palette.failed)
                        }
                    }
                    Text(task.task)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(2)
                }
                Spacer()
                Button("Close") {
                    stopPlayback()
                    onDismiss()
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            // Aggregate telemetry strip
            HStack(spacing: 8) {
                PillBadge(text: "\(task.steps.count) STEPS", tint: Palette.accent)
                if task.totalDurationMs > 0 {
                    PillBadge(text: formatDuration(task.totalDurationMs), tint: Palette.textDim)
                }
                if let u = task.usage, u.totalTokens > 0 {
                    PillBadge(
                        text: "\(u.totalTokens) TOK (\(u.promptTokens) IN / \(u.completionTokens) OUT)",
                        tint: Palette.accent
                    )
                    PillBadge(
                        text: u.estimatedCostUsd > 0
                            ? String(format: "$%.4f EST", u.estimatedCostUsd)
                            : "$0.00 LOCAL",
                        tint: Palette.live
                    )
                }
                Spacer()
            }

            if let step = activeStep {
                // Scrubber & transport controls
                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 10) {
                            Button {
                                stopPlayback()
                                currentIndex = max(0, clampedIndex - 1)
                            } label: {
                                Image(systemName: "backward.frame.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            .disabled(clampedIndex == 0)

                            Button {
                                togglePlayback()
                            } label: {
                                Label(isPlaying ? "Pause" : "Play", systemImage: isPlaying ? "pause.fill" : "play.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(task.steps.count <= 1)

                            Button {
                                stopPlayback()
                                currentIndex = min(task.steps.count - 1, clampedIndex + 1)
                            } label: {
                                Image(systemName: "forward.frame.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            .disabled(clampedIndex >= task.steps.count - 1)

                            Text("Step \(clampedIndex + 1) of \(task.steps.count) (#\(step.index))")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)

                            Spacer()

                            if let ms = step.durationMs {
                                PillBadge(text: formatDuration(ms), tint: Palette.textDim)
                            }
                            if let su = step.usage, su.totalTokens > 0 {
                                PillBadge(text: "\(su.totalTokens) tok", tint: Palette.accent)
                            }
                        }

                        if task.steps.count > 1 {
                            Slider(
                                value: Binding(
                                    get: { Double(clampedIndex) },
                                    set: { newVal in
                                        stopPlayback()
                                        currentIndex = Int(newVal.rounded())
                                    }
                                ),
                                in: 0...Double(max(task.steps.count - 1, 1)),
                                step: 1
                            )
                            .tint(Palette.accent)
                        }

                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 5) {
                                ForEach(Array(task.steps.enumerated()), id: \.offset) { idx, item in
                                    let selected = idx == clampedIndex
                                    Button {
                                        stopPlayback()
                                        currentIndex = idx
                                    } label: {
                                        Text("#\(item.index) \(item.action.action)")
                                            .font(Typo.monoSmall)
                                            .padding(.horizontal, 8)
                                            .padding(.vertical, 4)
                                            .background(selected ? Palette.accent.opacity(0.22) : Palette.inset)
                                            .foregroundStyle(selected ? Palette.accentInk : Palette.textDim)
                                            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }
                }

                // Step Inspector
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        Card {
                            VStack(alignment: .leading, spacing: 10) {
                                HStack(spacing: 8) {
                                    PillBadge(text: step.action.action.uppercased(), tint: Palette.accent)
                                    if let target = step.action.targetSummary, !target.isEmpty {
                                        Text(target)
                                            .font(Typo.mono)
                                            .foregroundStyle(Palette.text)
                                            .textSelection(.enabled)
                                    }
                                    Spacer()
                                }

                                if let thought = step.action.thought, !thought.isEmpty {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text("MODEL THOUGHT")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                        Text(thought)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.text)
                                            .fixedSize(horizontal: false, vertical: true)
                                            .textSelection(.enabled)
                                    }
                                }

                                if let fields = step.action.fields, !fields.isEmpty {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text("STAGED GHOST-DIFF FIELDS")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.liveInk)
                                        ForEach(Array(fields.enumerated()), id: \.offset) { _, f in
                                            Text("✦ \(f.label ?? f.reference) [\(f.reference)] ← “\(f.value)”")
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.liveInk)
                                        }
                                    }
                                }

                                VStack(alignment: .leading, spacing: 4) {
                                    Text("OUTCOME")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                    Text(step.outcome)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                        .padding(9)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(Palette.inset)
                                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                        .textSelection(.enabled)
                                }

                                if let dataUrl = step.screenshotDataUrl, !dataUrl.isEmpty {
                                    VStack(alignment: .leading, spacing: 5) {
                                        Text("CAPTURED VIEWPORT FRAME")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                        DataUrlImageView(dataUrl: dataUrl, maxHeight: 260)
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                Card {
                    Text("This task recorded no steps.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
        .padding(20)
        .frame(width: 740, height: 580)
        .background(Palette.void)
        .onDisappear {
            stopPlayback()
        }
    }

    private func togglePlayback() {
        if isPlaying {
            stopPlayback()
            return
        }
        if clampedIndex >= task.steps.count - 1 {
            currentIndex = 0
        }
        isPlaying = true
        playbackTask = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(1350))
                if Task.isCancelled { break }
                let finished = await MainActor.run { () -> Bool in
                    if currentIndex + 1 < task.steps.count {
                        currentIndex += 1
                        return false
                    } else {
                        isPlaying = false
                        return true
                    }
                }
                if finished { break }
            }
        }
    }

    private func stopPlayback() {
        isPlaying = false
        playbackTask?.cancel()
        playbackTask = nil
    }

    private func formatDuration(_ ms: Int) -> String {
        if ms >= 1000 {
            return String(format: "%.1fs", Double(ms) / 1000.0)
        }
        return "\(ms)ms"
    }
}
