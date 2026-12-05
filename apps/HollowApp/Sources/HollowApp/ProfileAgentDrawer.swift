//
//  ProfileAgentDrawer.swift
//  Hollow
//
//  Focused per-profile Grok Build & 4-Tier Fallback workspace (`ProfileAgentDrawer`):
//  1. Single Clean Header (Profile name, route/coherence subtitle, active Harness Tier badge, Settings & Launch/Stop)
//  2. Live Mirrored Viewport (when running headed or expanded) or `HeadlessLiveTickerStrip`
//  3. Prompt Composer (`@tab` / `@vault` mention chips, Co-Pilot vs Background posture, 1-click Run)
//  4. `GrokPlanApprovalCard` (inline step editing + `Approve & Run` / `Cancel`)
//  5. Unified `AgentNeedsYouCard` + `StructuredAgentVerdictView` with collapsible `ActionJournal` proof trail
//

import AppKit
import Observation
import SwiftUI

typealias ProfileAgentPane = ProfileAgentDrawer

// MARK: - Shared Mission Guard Options

@MainActor
@Observable
final class AgentMissionOptions {
    var maxStepsInput: String = ""
    var closureTierSelection: String = "human_gate"
    var autoApprove: Bool = UserDefaults.standard.bool(forKey: HollowPrefs.agentAutoApprove) {
        didSet {
            UserDefaults.standard.set(autoApprove, forKey: HollowPrefs.agentAutoApprove)
        }
    }
    var headless: Bool = UserDefaults.standard.bool(forKey: HollowPrefs.agentHeadless) {
        didSet {
            UserDefaults.standard.set(headless, forKey: HollowPrefs.agentHeadless)
        }
    }
    var posture: AgentExecutionPosture = (
        UserDefaults.standard.bool(forKey: HollowPrefs.agentHeadless)
            && UserDefaults.standard.bool(forKey: HollowPrefs.agentAutoApprove)
    ) ? .background : .coPilot
    var extraProfileIds: Set<String> = []
    var inputRealismSelection: String = "profile_default"
    var proofEntries: [ProofSpecInputModel] = []
    var credentialEntries: [SiteCredentialModel] = []

    var hasConfiguredOptions: Bool {
        !maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !credentialEntries.isEmpty
            || autoApprove
            || headless
            || posture != .coPilot
            || !extraProfileIds.isEmpty
            || closureTierSelection != "human_gate"
            || inputRealismSelection != "profile_default"
            || !proofEntries.isEmpty
    }

    func applyPosture(_ next: AgentExecutionPosture) {
        posture = next
        switch next {
        case .coPilot:
            headless = false
            autoApprove = false
        case .background:
            headless = true
            autoApprove = true
        }
    }

    func reset() {
        maxStepsInput = ""
        closureTierSelection = "human_gate"
        autoApprove = false
        headless = false
        posture = .coPilot
        extraProfileIds = []
        inputRealismSelection = "profile_default"
        proofEntries = []
        credentialEntries = []
    }
}

// MARK: - Grok Plan-Mode Review Card

struct GrokPlanApprovalCard: View {
    let taskId: String
    let taskGoal: String
    let proposedSteps: [HarnessPlanStepModel]
    let onApprove: ([String]) -> Void
    let onCancel: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @State private var editableSteps: [String] = []
    @State private var seededStepsHash: Int = 0

    var body: some View {
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "list.bullet.clipboard.fill")
                    .foregroundStyle(accentInk)
                Text("GROK PLAN-MODE REVIEW")
                    .font(Typo.monoMicro.weight(.semibold))
                    .foregroundStyle(accentInk)
                PillBadge(text: "\(editableSteps.count) step\(editableSteps.count == 1 ? "" : "s")", tint: Palette.accent)
                Spacer()
                Button("+ Add Step") {
                    editableSteps.append("")
                }
                .font(Typo.small.weight(.medium))
                .foregroundStyle(accentInk)
                .buttonStyle(.plain)
            }

            Text("Review or edit the proposed execution plan before Grok Build acts on this profile's browser.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)

            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(editableSteps.indices), id: \.self) { idx in
                    HStack(spacing: 8) {
                        Text("\(idx + 1).")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .frame(width: 22, alignment: .trailing)
                        MonoField(
                            placeholder: "Step \(idx + 1) instruction…",
                            text: Binding(
                                get: { idx < editableSteps.count ? editableSteps[idx] : "" },
                                set: { next in
                                    if idx < editableSteps.count {
                                        editableSteps[idx] = next
                                    }
                                }
                            )
                        )
                        if editableSteps.count > 1 {
                            Button {
                                editableSteps.remove(at: idx)
                            } label: {
                                Image(systemName: "minus.circle")
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .buttonStyle(.plain)
                            .help("Remove step")
                        }
                    }
                }
            }

            HStack(spacing: 8) {
                Button {
                    let cleaned = editableSteps
                        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                        .filter { !$0.isEmpty }
                    onApprove(cleaned)
                } label: {
                    Label("Approve & Run", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                .disabled(editableSteps.allSatisfy { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty })

                Button("Cancel", action: onCancel)
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                .fill(Palette.accent.opacity(colorScheme == .light ? 0.08 : 0.12))
        )
        .overlay(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                .strokeBorder(Palette.accent.opacity(0.35), lineWidth: 1)
        )
        .onAppear {
            seedSteps()
        }
        .onChange(of: proposedSteps) { _, _ in
            seedSteps()
        }
    }

    private func seedSteps() {
        let nextHash = proposedSteps.hashValue
        guard seededStepsHash != nextHash || editableSteps.isEmpty else { return }
        seededStepsHash = nextHash
        let titles = proposedSteps.map(\.title).filter { !$0.isEmpty }
        editableSteps = titles.isEmpty ? [taskGoal] : titles
    }
}

// MARK: - ProfileAgentDrawer

struct ProfileAgentDrawer: View {
    @Bindable var model: AppModel
    let profileId: String
    @Bindable var options: AgentMissionOptions
    var isSettingsOpen: Bool = false
    var onToggleSettings: (() -> Void)? = nil
    var onOpenInspectorLens: ((InspectorLens) -> Void)? = nil
    var onLaunchProfile: (() -> Void)? = nil
    var onDeleteProfile: (() -> Void)? = nil

    @State private var prompt: String = ""
    @State private var operatorNudgeInput: String = ""
    @State private var forceExpandViewport: Bool = false
    @State private var dismissedCadencePrompt: String = ""
    @State private var showQuickConnectModelSheet: Bool = false
    @State private var showAutomationOptionsSheet: Bool = false
    @State private var replayTaskTarget: AgentTaskView? = nil

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @Environment(\.colorScheme) private var colorScheme

    init(
        model: AppModel,
        profileId: String,
        options: AgentMissionOptions = AgentMissionOptions(),
        isSettingsOpen: Bool = false,
        onToggleSettings: (() -> Void)? = nil,
        onOpenInspectorLens: ((InspectorLens) -> Void)? = nil,
        onLaunchProfile: (() -> Void)? = nil,
        onDeleteProfile: (() -> Void)? = nil
    ) {
        self.model = model
        self.profileId = profileId
        self.options = options
        self.isSettingsOpen = isSettingsOpen
        self.onToggleSettings = onToggleSettings
        self.onOpenInspectorLens = onOpenInspectorLens
        self.onLaunchProfile = onLaunchProfile
        self.onDeleteProfile = onDeleteProfile
    }

    private var profile: Profile? {
        model.profiles.first { $0.id == profileId }
    }

    private var attachedProxy: ProxyView? {
        guard let pid = profile?.proxyId else { return nil }
        return model.proxies.first { $0.id == pid }
    }

    private var coherence: CoherenceReport? {
        model.coherenceReports[profileId]
    }

    private var mirrorFrame: AgentMirrorFrameModel? {
        model.agentMirrorFrames[profileId]
    }

    private var isBrowserRunning: Bool {
        model.running[profileId] != nil || mirrorFrame?.browserRunning == true
    }

    private var liveTask: AgentTaskView? {
        model.agentTasks.first { $0.profileId == profileId && $0.isLive }
    }

    private var displayedTask: AgentTaskView? {
        if let live = liveTask { return live }
        return model.agentTasks
            .filter { $0.profileId == profileId && !$0.isLive }
            .sorted { $0.updatedAt > $1.updatedAt }
            .first
    }

    private var matchingFillApproval: PendingFillApprovalViewModel? {
        if let live = liveTask,
           let matched = model.pendingFillApprovals.first(where: { $0.taskId == live.id }) {
            return matched
        }
        return model.pendingFillApprovals.first(where: { $0.profileId == profileId })
    }

    private var effectiveProfileStepLimit: Int {
        if let typed = Int(options.maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines)), typed > 0 {
            return min(typed, 200)
        }
        return profile?.settings.defaultMaxSteps ?? 24
    }

    var body: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 16) {
                profileHeader

                if (coherence?.band == .veto) || (isBrowserRunning && (liveTask?.isHeadless != true || forceExpandViewport)) {
                    liveViewportCard
                } else if let headlessTask = liveTask, headlessTask.isHeadless {
                    HeadlessLiveTickerStrip(
                        task: headlessTask,
                        mirrorFrame: mirrorFrame,
                        steerInput: $operatorNudgeInput,
                        onExpandViewport: { forceExpandViewport = true },
                        onShowWindow: { Task { await model.openAgentProfileWindow(profileId: profileId) } },
                        onSteer: { msg in Task { _ = await model.nudgeAgentTask(id: headlessTask.id, message: msg) } },
                        onStop: { Task { await model.cancelAgentTask(id: headlessTask.id) } }
                    )
                }

                promptComposerCard

                if let task = liveTask, task.isAwaitingPlanReview {
                    GrokPlanApprovalCard(
                        taskId: task.id,
                        taskGoal: task.task,
                        proposedSteps: task.planSteps ?? [],
                        onApprove: { steps in
                            Task { await model.approvePlanAndResumeTask(id: task.id, editedSteps: steps) }
                        },
                        onCancel: {
                            Task { await model.cancelAgentTask(id: task.id) }
                        }
                    )
                } else if (liveTask?.isAwaitingHuman == true) || matchingFillApproval != nil {
                    AgentNeedsYouCard(
                        model: model,
                        task: liveTask,
                        fillApproval: matchingFillApproval
                    )
                }

                if let task = displayedTask {
                    taskOutcomeOrProgressSection(task)
                }
            }
            .padding(.horizontal, isSettingsOpen ? 24 : 32)
            .padding(.vertical, 20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .sheet(isPresented: $showQuickConnectModelSheet) {
            QuickConnectModelSheet(model: model, onDismiss: { showQuickConnectModelSheet = false })
        }
        .sheet(isPresented: $showAutomationOptionsSheet) {
            ProfileAutomationOptionsSheet(
                model: model,
                profileId: profileId,
                options: options,
                onDismiss: { showAutomationOptionsSheet = false }
            )
        }
        .sheet(item: $replayTaskTarget) { target in
            TaskReplaySheet(task: target, profileName: profile?.name ?? "Profile", onDismiss: { replayTaskTarget = nil })
        }
        .onAppear {
            consumePrefillIfPresent()
        }
        .onChange(of: model.pendingAgentPrompt) { _, _ in
            consumePrefillIfPresent()
        }
        .onChange(of: model.pendingPresentProfileRules) { _, pending in
            if pending {
                model.pendingPresentProfileRules = false
                showAutomationOptionsSheet = true
            }
        }
        .task(id: profileId) {
            await model.loadAgentCopilotContext(profileId: profileId)
        }
    }

    private func consumePrefillIfPresent() {
        if let prefill = model.pendingAgentPrompt, !prefill.isEmpty {
            prompt = prefill
            model.pendingAgentPrompt = nil
        }
    }

    // MARK: - Header

    private var profileHeader: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let statusBadge = liveTask?.harnessTierBadgeLabel ?? model.harnessStatus?.badgeText

        return HStack(alignment: .center, spacing: 12) {
            StatusDot(
                color: isBrowserRunning ? Palette.live : Palette.textFaint,
                size: 8,
                glow: isBrowserRunning
            )

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(profile?.name ?? "Profile")
                        .font(Typo.pageTitle)
                        .foregroundStyle(Palette.text)
                    if let statusBadge {
                        PillBadge(text: statusBadge, tint: isBrowserRunning ? Palette.live : Palette.accent)
                    }
                    if let coh = coherence {
                        PillBadge(
                            text: "Coherence \(Int((coh.score * 100).rounded()))%",
                            tint: coh.band == .ready ? Palette.live : (coh.band == .veto ? Palette.failed : Palette.starting)
                        )
                    }
                }

                HStack(spacing: 8) {
                    Button {
                        onOpenInspectorLens?(.route)
                    } label: {
                        Text(attachedProxy.map { "\($0.name) (\($0.host):\($0.port))" } ?? "Direct Route")
                            .font(Typo.monoSmall)
                            .foregroundStyle(attachedProxy != nil ? liveInk : Palette.textDim)
                    }
                    .buttonStyle(.plain)

                    if let ip = profile?.observedEgressIp, !ip.isEmpty {
                        Text("· \(ip)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }

            Spacer(minLength: 12)

            if let onToggleSettings {
                Button {
                    onToggleSettings()
                } label: {
                    Label("Settings", systemImage: "slider.horizontal.3")
                }
                .buttonStyle(SlabButtonStyle(tint: isSettingsOpen ? Palette.accent : Palette.textDim, filled: isSettingsOpen, compact: true))
            }

            if isBrowserRunning {
                Button {
                    Task { await model.stop(profileId: profileId) }
                } label: {
                    Label("Stop Browser", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            } else {
                Button {
                    if let onLaunchProfile {
                        onLaunchProfile()
                    } else {
                        Task { await model.launch(profileId: profileId, themed: defaultLaunchThemed) }
                    }
                } label: {
                    Label("Launch Browser", systemImage: "globe")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                .disabled(!model.serverState.isRunning || model.busy.contains(profileId))
            }
        }
    }

    // MARK: - Live Viewport

    private var liveViewportCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "lock.fill")
                    .font(.system(size: 10))
                    .foregroundStyle(Palette.textFaint)
                Text(mirrorFrame?.url.isEmpty == false ? (mirrorFrame?.url ?? "") : (profile?.settings.homepage ?? "about:blank"))
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
                Spacer()
                Button("Open Window") {
                    Task { await model.openAgentProfileWindow(profileId: profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(Palette.panel)

            if let frameUrl = mirrorFrame?.frameDataUrl, !frameUrl.isEmpty {
                DataUrlImageView(dataUrl: frameUrl, maxHeight: 340)
                    .padding(10)
            } else {
                HStack(spacing: 8) {
                    Image(systemName: "safari")
                        .foregroundStyle(Palette.textFaint)
                    Text(isBrowserRunning ? "Browser window active — live mirror refreshes during automation steps." : "Browser is stopped — launch or run a task to open an isolated session.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(RoundedRectangle(cornerRadius: DesignTokens.Radius.lg, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.lg, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
    }

    // MARK: - Prompt Composer (`@tab` / `@vault` chips + Co-Pilot / Background + Run)

    private var promptComposerCard: some View {
        let tabs = model.profileTabs[profileId] ?? []
        let secrets = model.vaultSecretChips
        let cadence = (prompt == dismissedCadencePrompt) ? nil : NaturalCadenceDetector.detect(in: prompt)

        return Card {
            VStack(alignment: .leading, spacing: 10) {
                TextField(
                    "Describe what Grok Build should do on this profile (use @tab or @vault:<alias>)…",
                    text: $prompt,
                    axis: .vertical
                )
                .textFieldStyle(.plain)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
                .lineLimit(2...6)
                .accessibilityLabel("Automation task prompt")

                if !tabs.isEmpty || !secrets.isEmpty || !model.savedPlaybooks.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(Array(tabs.prefix(4))) { tab in
                                Button {
                                    appendChip("@tab:\(tab.id)")
                                } label: {
                                    Label(tab.title.isEmpty ? "Tab" : String(tab.title.prefix(22)), systemImage: "macwindow")
                                        .font(Typo.monoMicro)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                            ForEach(Array(secrets.prefix(5))) { chip in
                                Button {
                                    appendChip("@vault:\(chip.alias)")
                                } label: {
                                    Label("@vault:\(chip.alias)", systemImage: "key.fill")
                                        .font(Typo.monoMicro)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                            }
                            ForEach(model.savedPlaybooks.prefix(3)) { pb in
                                Button {
                                    Task { await model.runSavedPlaybook(profileId: profileId, playbook: pb) }
                                } label: {
                                    Label(pb.name, systemImage: "bolt.horizontal.fill")
                                        .font(Typo.monoMicro)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                        }
                    }
                }

                if let suggestion = cadence {
                    InlineCadenceSuggestionChip(
                        suggestion: suggestion,
                        onAccept: {
                            let goal = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                            guard !goal.isEmpty else { return }
                            if case let .schedule(_, cronish, _) = suggestion.kind {
                                Task {
                                    await model.scheduleAgentTask(
                                        name: String(goal.prefix(48)),
                                        profileId: profileId,
                                        task: goal,
                                        cronish: cronish,
                                        maxSteps: effectiveProfileStepLimit
                                    )
                                }
                            }
                            dismissedCadencePrompt = prompt
                        },
                        onDismiss: { dismissedCadencePrompt = prompt }
                    )
                }

                HStack(spacing: 8) {
                    MultiProfileScopeMenu(
                        profiles: model.profiles,
                        primaryProfileId: profileId,
                        extraProfileIds: $options.extraProfileIds
                    )

                    Picker("Posture", selection: Binding(
                        get: { options.posture },
                        set: { options.applyPosture($0) }
                    )) {
                        ForEach(AgentExecutionPosture.allCases) { posture in
                            Text(posture.title).tag(posture)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 128)

                    Button {
                        showAutomationOptionsSheet = true
                    } label: {
                        Image(systemName: "gearshape")
                    }
                    .buttonStyle(SlabButtonStyle(tint: options.hasConfiguredOptions ? Palette.accent : Palette.textDim, compact: true))
                    .help("Step budget, completion proofs & harness options")

                    Spacer(minLength: 8)

                    if let running = liveTask {
                        Button {
                            Task { await model.cancelAgentTask(id: running.id) }
                        } label: {
                            Label("Stop Run", systemImage: "stop.circle.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, filled: true, compact: true))
                    } else {
                        Button {
                            dispatchPrompt()
                        } label: {
                            Label(
                                options.extraProfileIds.isEmpty ? "Run" : "Run Fleet (\(options.extraProfileIds.count + 1))",
                                systemImage: "arrow.up.circle.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .disabled(!model.serverState.isRunning || prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
        }
    }

    private func appendChip(_ token: String) {
        let trimmed = prompt.trimmingCharacters(in: .whitespaces)
        prompt = trimmed.isEmpty ? "\(token) " : "\(trimmed) \(token) "
    }

    private func dispatchPrompt() {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let extra = options.extraProfileIds.subtracting([profileId])
        prompt = ""
        if extra.isEmpty {
            Task {
                await model.startAgentTask(
                    profileId: profileId,
                    task: trimmed,
                    url: nil,
                    maxSteps: effectiveProfileStepLimit,
                    credentials: options.credentialEntries,
                    requireActionApproval: !options.autoApprove,
                    autoApprove: options.autoApprove,
                    closureTier: options.autoApprove ? "auto" : options.closureTierSelection,
                    inputRealism: options.inputRealismSelection == "profile_default" ? nil : options.inputRealismSelection,
                    proofs: options.proofEntries.isEmpty ? nil : options.proofEntries,
                    headless: options.headless
                )
            }
        } else {
            let allIds = [profileId] + Array(extra).sorted()
            Task {
                await model.startFleetBatch(
                    BatchSpecInputModel(
                        name: String(trimmed.prefix(48)),
                        profileIds: allIds,
                        workload: BatchWorkloadInputModel(
                            kind: "agent_task",
                            spec: AgentTaskSpec(
                                task: trimmed,
                                url: nil,
                                maxSteps: effectiveProfileStepLimit,
                                credentials: [],
                                autoApprove: options.autoApprove,
                                headless: options.headless
                            )
                        )
                    )
                )
            }
        }
    }

    // MARK: - Live Step Progress Pill & Final Verdict

    @ViewBuilder
    private func taskOutcomeOrProgressSection(_ task: AgentTaskView) -> some View {
        if task.isLive {
            HStack(spacing: 10) {
                ProgressView().controlSize(.small)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(task.steps.last?.plainTitle ?? (task.phase?.replacingOccurrences(of: "_", with: " ").capitalized ?? "Starting session…"))
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.text)
                        if let tier = task.harnessTierBadgeLabel {
                            PillBadge(text: tier, tint: Palette.accent)
                        }
                    }
                    Text("Step \(task.steps.count) of \(task.effectiveMaxSteps) · \(task.task)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                }
                Spacer()
                if !task.steps.isEmpty {
                    Button("Replay") { replayTaskTarget = task }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                }
            }
            .padding(12)
            .background(RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
        } else if let verdict = task.result, !verdict.isEmpty {
            StructuredAgentVerdictView(
                title: "Verdict",
                promptGoal: task.task,
                rawText: verdict,
                isError: false,
                workspace: task.workspace,
                proofResults: task.proofResults,
                steps: task.steps,
                activeHarnessTier: task.activeHarnessTier
            )
        } else if task.isFailed {
            StructuredAgentVerdictView(
                title: task.failureKindLabel ?? "Task Stopped",
                promptGoal: task.task,
                rawText: task.errorMessage ?? task.error ?? task.summary,
                isError: true,
                workspace: task.workspace,
                proofResults: task.proofResults,
                steps: task.steps,
                activeHarnessTier: task.activeHarnessTier
            )
        }
    }
}

// MARK: - Per-Profile Automation Inspector & Options Sheet

struct ProfileAgentInspectorView: View {
    @Bindable var model: AppModel
    let profileId: String
    @Bindable var options: AgentMissionOptions

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Toggle("Ask before sensitive submits, purchases, or posts", isOn: Binding(
                get: { !options.autoApprove },
                set: { options.autoApprove = !$0 }
            ))
            .toggleStyle(.switch)
            .font(Typo.body)
            .foregroundStyle(Palette.text)

            Toggle("Run browser tasks headless in background (--headless=new)", isOn: $options.headless)
                .toggleStyle(.switch)
                .font(Typo.body)
                .foregroundStyle(Palette.text)

            HStack(spacing: 10) {
                FieldRow(label: "Max steps per run") {
                    MonoField(placeholder: "24 (up to 200)", text: $options.maxStepsInput)
                }
                FieldRow(label: "Typing cadence") {
                    Picker("Typing cadence", selection: $options.inputRealismSelection) {
                        Text("Profile default").tag("profile_default")
                        Text("Natural human pace").tag("natural_seeded")
                        Text("Instant").tag("instant")
                    }
                    .labelsHidden()
                }
            }
        }
    }
}

private struct ProfileAutomationOptionsSheet: View {
    @Bindable var model: AppModel
    let profileId: String
    @Bindable var options: AgentMissionOptions
    let onDismiss: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Profile Automation & Guardrails")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Spacer()
                Button("Done", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .keyboardShortcut(.defaultAction)
            }
            Card {
                ProfileAgentInspectorView(model: model, profileId: profileId, options: options)
            }
            Spacer(minLength: 0)
        }
        .padding(20)
        .frame(width: 480, height: 280)
        .background(Palette.panel)
    }
}
