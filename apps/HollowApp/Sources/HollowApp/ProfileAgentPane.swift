//
//  ProfileAgentPane.swift
//  Hollow
//
//  Hollow Calm active profile workspace — ONLY THREE FOCAL ELEMENTS:
//  1. Single Clean Header (Profile name + 1-click Route · Device · Health subtitle + Settings & Launch/Stop)
//  2. Clean Borderless Live Viewport (quiet 34pt URL bar + live page or calm standby — zero floating HUD clutter)
//  3. Single Calm Agent Prompt Bar (1-click unboxed ghost controls + Run) + quiet collapsible 1-line activity result
//
//  Plus `ProfileAgentInspectorView` used inside the Settings drawer's expandable
//  Memory Cloud / Proofs / Playbooks disclosure so zero features are removed.
//

import AppKit
import Observation
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Shared Mission Guard Options

@MainActor
@Observable
final class AgentMissionOptions {
    var maxStepsInput: String = ""
    /// Safe mode ("Ask before submitting") by default unless `autoApprove` is toggled on.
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
    var teamTopology: OrchestrationTopologyChoice = .hierarchicalDag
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
        case .deepTeam:
            break
        }
    }

    func reset() {
        maxStepsInput = ""
        closureTierSelection = "human_gate"
        autoApprove = false
        headless = false
        posture = .coPilot
        extraProfileIds = []
        teamTopology = .hierarchicalDag
        inputRealismSelection = "profile_default"
        proofEntries = []
        credentialEntries = []
    }
}

// MARK: - Active Calm Profile Workspace (Header + Viewport + Prompt Bar + Activity Line)

struct ProfileAgentPane: View {
    @Bindable var model: AppModel
    let profileId: String
    @Bindable var options: AgentMissionOptions
    var isSettingsOpen: Bool = false
    var onToggleSettings: (() -> Void)? = nil
    var onOpenInspectorLens: ((InspectorLens) -> Void)? = nil
    var onLaunchProfile: (() -> Void)? = nil
    var onDeleteProfile: (() -> Void)? = nil

    @State private var prompt: String = ""
    @State private var targetUrl: String = ""
    @State private var showStartUrlField: Bool = false
    @State private var copiedResult = false
    @State private var operatorResumeNote: String = ""
    @State private var pinnedTabId: String? = nil
    @State private var showActivityDetails = false
    @State private var expandedStepIndices: Set<Int> = []
    @State private var operatorNudgeInput: String = ""
    @State private var showQuickConnectModelSheet: Bool = false
    @State private var showRecipesPopover: Bool = false
    @State private var showProfileRulesSheet: Bool = false
    @State private var placeholderDrafts: [String: String] = [:]
    @State private var lastAutoExpandedTaskId: String? = nil
    @State private var replayTaskTarget: AgentTaskView? = nil
    @State private var showingSaveRecipe = false
    @State private var recipeName = ""
    @State private var showingSchedule = false
    @State private var scheduleName = ""
    @State private var schedulePreset = "daily_9am"
    @State private var scheduleCustomCron = "0 9 * * *"
    @State private var scheduleMaxStepsChoice: Int = 0
    @State private var workflowSheetTaskPrompt = ""
    @State private var forceExpandViewport: Bool = false
    @State private var dismissedCadencePrompt: String = ""

    @FocusState private var promptFocused: Bool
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

    private var isBrowserRunning: Bool {
        model.running[profileId] != nil || mirrorFrame?.browserRunning == true
    }

    private var isProfileBusy: Bool {
        model.busy.contains(profileId)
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

    private var mirrorFrame: AgentMirrorFrameModel? {
        model.agentMirrorFrames[profileId]
    }

    private var isAgentRunning: Bool {
        model.agentBusy.contains(profileId) || liveTask != nil
    }

    private var promptIsBlank: Bool {
        prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var effectiveProfileStepLimit: Int {
        if let typed = Int(options.maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines)), typed > 0 {
            return min(typed, 200)
        }
        return profile?.settings.defaultMaxSteps ?? 24
    }

    private var activeEndpoint: LocalEndpointView? {
        guard let cfg = model.agentConfig else { return nil }
        let candidate: LocalEndpointView?
        if let id = cfg.activeEndpointId,
           let ep = cfg.endpoints.first(where: { $0.id == id }) {
            candidate = ep
        } else {
            candidate = cfg.endpoints.first
        }
        guard let ep = candidate,
              !ep.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !ep.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return nil
        }
        return ep
    }

    private var mirrorLoopKey: String {
        "\(profileId)|\(isAgentRunning)|\(model.running[profileId] != nil)"
    }

    var body: some View {
        GeometryReader { geo in
            let horizontalPad: CGFloat = isSettingsOpen ? 24 : min(36, max(24, geo.size.width * 0.04))
            let viewportHeight: CGFloat = {
                let reserved: CGFloat = displayedTask != nil ? 290 : 240
                return min(480, max(240, geo.size.height - reserved))
            }()

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    // FOCAL ELEMENT 1 — Single Clean Header
                    calmProfileHeader
                        .padding(.bottom, 18)

                    // ELASTIC STAGE — Show full viewport only when running headed, expanded, or vetoed;
                    // show compact live ticker when headless; put Prompt Bar first when standby.
                    let isHeadlessLive = liveTask?.isHeadless == true
                    let showFullViewport = (coherence?.band == .veto)
                        || (isBrowserRunning && (!isHeadlessLive || forceExpandViewport))
                        || (forceExpandViewport && liveTask != nil)

                    if showFullViewport {
                        cleanLiveViewport
                            .frame(height: viewportHeight)
                    } else if let headlessTask = liveTask, headlessTask.isHeadless {
                        HeadlessLiveTickerStrip(
                            task: headlessTask,
                            mirrorFrame: mirrorFrame,
                            steerInput: $operatorNudgeInput,
                            onExpandViewport: {
                                withAnimation(.easeOut(duration: 0.16)) {
                                    forceExpandViewport = true
                                }
                            },
                            onShowWindow: {
                                Task { await model.openAgentProfileWindow(profileId: profileId) }
                            },
                            onSteer: { msg in
                                Task { _ = await model.nudgeAgentTask(id: headlessTask.id, message: msg) }
                            },
                            onStop: {
                                cancelTask(id: headlessTask.id)
                            }
                        )
                    }

                    // Inline pause bar ONLY when agent asks for human input
                    if let gateTask = liveTask, gateTask.isAwaitingHuman {
                        inlineHumanGateBar(task: gateTask)
                            .padding(.top, 12)
                    }

                    // FOCAL ELEMENT 3 — Single Calm Omni-Composer
                    calmAgentPromptBar
                        .padding(.top, showFullViewport || (liveTask?.isHeadless == true) ? 16 : 4)

                    // Compact 1-click Standby Quick-Start Strip when browser is idle & no live run
                    if !showFullViewport && liveTask == nil {
                        StandbyQuickStartStrip(
                            savedRecipes: model.agentRecipes,
                            coherenceBand: coherence?.band,
                            isServerRunning: model.serverState.isRunning,
                            isProfileBusy: isProfileBusy,
                            onPickRecipePrompt: { picked in
                                prompt = picked
                                placeholderDrafts = [:]
                                promptFocused = true
                            },
                            onPickStarter: { starter in
                                prompt = starter.prompt
                                placeholderDrafts = [:]
                                starter.applySettings(to: options)
                                promptFocused = true
                            },
                            onLaunchBrowser: { launchBrowser() }
                        )
                        .padding(.top, 14)
                    }

                    // Quiet Collapsible Activity Line (ONLY when running or finished)
                    if let task = displayedTask {
                        quietActivityRow(task: task)
                            .padding(.top, 10)
                    }
                }
                .frame(maxWidth: isSettingsOpen ? .infinity : 920, alignment: .leading)
                .padding(.horizontal, horizontalPad)
                .padding(.top, 26)
                .padding(.bottom, 28)
                .frame(maxWidth: .infinity, alignment: .center)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.base)
        .onAppear {
            consumePendingPrompt()
            Task {
                await model.loadAgentConfig()
                await model.loadAgentCopilotContext(profileId: profileId)
                await model.syncAgentTasksFromServer()
            }
        }
        .task(id: mirrorLoopKey) {
            while !Task.isCancelled {
                let shouldPollFast = isAgentRunning
                let shouldPollIdle = model.running[profileId] != nil
                if shouldPollFast || shouldPollIdle {
                    await model.refreshProfileAgentMirror(profileId: profileId)
                }
                let delayMs = shouldPollFast ? 420 : 2400
                try? await Task.sleep(for: .milliseconds(delayMs))
                if !shouldPollFast && !shouldPollIdle {
                    break
                }
            }
        }
        .onChange(of: model.pendingAgentPrompt) { _, pending in
            guard pending != nil else { return }
            consumePendingPrompt()
        }
        .onChange(of: liveTask?.id) { _, _ in
            forceExpandViewport = false
        }
        .onChange(of: displayedTask?.state) { _, _ in
            guard let task = displayedTask, !task.isLive else { return }
            let hasOutput = !(task.result?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "").isEmpty
            let hasError = !(task.error ?? "").isEmpty
            if (hasOutput || hasError) && lastAutoExpandedTaskId != task.id {
                lastAutoExpandedTaskId = task.id
                withAnimation(.easeOut(duration: 0.16)) {
                    showActivityDetails = true
                }
            }
        }
        .onChange(of: model.pendingPresentProfileRules) { _, pending in
            guard pending else { return }
            model.pendingPresentProfileRules = false
            showProfileRulesSheet = true
        }
        .sheet(isPresented: $showQuickConnectModelSheet) {
            QuickConnectModelSheet(model: model) {
                showQuickConnectModelSheet = false
            }
        }
        .sheet(isPresented: $showProfileRulesSheet) {
            ProfileRulesSheet(
                model: model,
                profileId: profileId,
                profileName: profile?.name ?? "Profile",
                options: options,
                onDismiss: { showProfileRulesSheet = false }
            )
        }
        .sheet(item: $replayTaskTarget) { target in
            TaskReplaySheet(
                task: target,
                profileName: profile?.name ?? "Profile",
                onDismiss: { replayTaskTarget = nil }
            )
        }
        .sheet(isPresented: $showingSaveRecipe) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Save as Routine")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Text("Reuse this task anytime on this profile or across multiple profiles.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                FieldRow(label: "Routine name") {
                    MonoField(placeholder: "e.g. Download monthly invoices", text: $recipeName)
                }
                FieldRow(label: "Instructions") {
                    TextField("What Hollow should do…", text: $workflowSheetTaskPrompt, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(Typo.body)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2...5)
                        .padding(9)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.strokeStrong, lineWidth: 1))
                }
                HStack {
                    Spacer()
                    Button("Cancel") { showingSaveRecipe = false }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                    Button("Save Routine") {
                        let name = recipeName.trimmingCharacters(in: .whitespacesAndNewlines)
                        let promptToSave = workflowSheetTaskPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !name.isEmpty, !promptToSave.isEmpty else { return }
                        Task {
                            await model.saveAgentRecipe(name: name, prompt: promptToSave)
                            showingSaveRecipe = false
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(20)
            .frame(width: 440)
            .background(Palette.panel)
        }
        .sheet(isPresented: $showingSchedule) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Repeat on a Schedule")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Text("Runs automatically on \(profile?.name ?? "this profile") with natural timing variation. Safe mode still pauses before payments, posts, or deletes.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                FieldRow(label: "Routine name") {
                    MonoField(placeholder: "e.g. Morning inbox check", text: $scheduleName)
                }
                FieldRow(label: "Repeat") {
                    Picker("Repeat", selection: $schedulePreset) {
                        Text("Every hour").tag("hourly")
                        Text("Every day at 9:00 AM").tag("daily_9am")
                        Text("Weekdays at 9:00 AM").tag("weekdays_9am")
                        Text("Every evening at 6:00 PM").tag("daily_6pm")
                        Text("Custom schedule…").tag("custom")
                    }
                    .labelsHidden()
                    .tint(Palette.accent)
                }
                if schedulePreset == "custom" {
                    FieldRow(label: "Custom schedule") {
                        MonoField(placeholder: "e.g. */30 * * * *", text: $scheduleCustomCron)
                    }
                }
                FieldRow(label: "Step limit") {
                    Picker("Step limit", selection: $scheduleMaxStepsChoice) {
                        Text("Browser default (\(effectiveProfileStepLimit) steps)").tag(0)
                        ForEach([12, 24, 40, 75, 120, 200], id: \.self) { count in
                            Text("\(count) steps").tag(count)
                        }
                    }
                    .labelsHidden()
                    .tint(Palette.accent)
                }
                HStack {
                    Spacer()
                    Button("Cancel") { showingSchedule = false }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                    Button("Save Schedule") {
                        let name = scheduleName.trimmingCharacters(in: .whitespacesAndNewlines)
                        let cron: String = {
                            switch schedulePreset {
                            case "hourly": return "hourly"
                            case "daily_9am": return "0 9 * * *"
                            case "weekdays_9am": return "0 9 * * 1-5"
                            case "daily_6pm": return "0 18 * * *"
                            default: return scheduleCustomCron.trimmingCharacters(in: .whitespacesAndNewlines)
                            }
                        }()
                        guard !name.isEmpty, !cron.isEmpty else { return }
                        let promptToSchedule = workflowSheetTaskPrompt
                        Task {
                            _ = await model.createAgentSchedule(
                                ScheduleSpecModel(
                                    name: name,
                                    profileId: profileId,
                                    task: promptToSchedule,
                                    cronish: cron,
                                    repeatWindowSecs: nil,
                                    jitterSecs: 45,
                                    maxSteps: scheduleMaxStepsChoice > 0 ? scheduleMaxStepsChoice : nil
                                )
                            )
                            showingSchedule = false
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(20)
            .frame(width: 440)
            .background(Palette.panel)
        }
    }

    // MARK: - Focal Element 1: Single Clean Header

    private var calmProfileHeader: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return HStack(alignment: .center, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                Text(profile?.name ?? "Profile")
                    .font(.system(size: 22, weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                    .truncationMode(.tail)

                // Single calm interactive subtitle line — each segment is a 1-click pathway
                HStack(spacing: 6) {
                    if isBrowserRunning {
                        HStack(spacing: 5) {
                            StatusDot(color: Palette.live, size: 6.5, glow: true)
                            Text("Running")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(liveInk)
                                .lineLimit(1)
                        }
                        .fixedSize(horizontal: true, vertical: false)
                        Text("·").foregroundStyle(Palette.textFaint)
                    }

                    // 1-click Route shortcut
                    Button {
                        onOpenInspectorLens?(.route)
                    } label: {
                        Text(shortRouteLabel)
                            .font(.system(size: 13))
                            .foregroundStyle(
                                (profile?.proxyRequired == true && attachedProxy == nil)
                                    ? warnInk
                                    : Palette.textDim
                            )
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .buttonStyle(.plain)
                    .help("Open Route settings (⌘1)")

                    Text("·").foregroundStyle(Palette.textFaint)

                    // 1-click Device shortcut
                    Button {
                        onOpenInspectorLens?(.hardware)
                    } label: {
                        Text(shortDeviceLabel)
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .buttonStyle(.plain)
                    .help("Open Device settings (⌘2)")

                    Text("·").foregroundStyle(Palette.textFaint)

                    // 1-click Health shortcut
                    Button {
                        onOpenInspectorLens?(.coherence)
                    } label: {
                        if let c = coherence {
                            let scoreInt = Int(c.score.rounded())
                            switch c.band {
                            case .ready:
                                Text("Ready · \(scoreInt)")
                                    .font(.system(size: 13, weight: .medium))
                                    .foregroundStyle(liveInk)
                                    .lineLimit(1)
                            case .caution:
                                Text("Check · \(scoreInt)")
                                    .font(.system(size: 13, weight: .medium))
                                    .foregroundStyle(warnInk)
                                    .lineLimit(1)
                            case .veto:
                                Text("Needs fix · \(scoreInt)")
                                    .font(.system(size: 13, weight: .medium))
                                    .foregroundStyle(failedInk)
                                    .lineLimit(1)
                            }
                        } else {
                            Text("Check health")
                                .font(.system(size: 13))
                                .foregroundStyle(Palette.textFaint)
                                .lineLimit(1)
                        }
                    }
                    .buttonStyle(.plain)
                    .fixedSize(horizontal: true, vertical: false)
                    .help("Open Health settings (⌘3)")

                    // Inline 1-click Auto-fix when profile has VETO or CAUTION findings
                    if let c = coherence, (c.band == .veto || c.band == .caution), c.autoFixableCount > 0 {
                        Text("·").foregroundStyle(Palette.textFaint)
                        Button {
                            Task { _ = await model.fixCoherence(profileId: profileId) }
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "wand.and.stars")
                                    .font(.system(size: 10.5, weight: .semibold))
                                Text(model.fixingCoherence.contains(profileId) ? "Fixing…" : "Auto-fix")
                                    .font(.system(size: 12.5, weight: .semibold))
                                    .lineLimit(1)
                            }
                            .foregroundStyle(accentInk)
                        }
                        .buttonStyle(.plain)
                        .fixedSize(horizontal: true, vertical: false)
                        .disabled(!model.serverState.isRunning || model.fixingCoherence.contains(profileId))
                        .help("Auto-fix \(c.autoFixableCount) profile issue\(c.autoFixableCount == 1 ? "" : "s")")
                    }
                }
            }
            .layoutPriority(1)

            // Explicit window drag handle in open header whitespace
            Spacer(minLength: 12)
                .frame(height: 36)
                .contentShape(Rectangle())
                .modifier(TitlebarDragModifier())

            // Right: Settings + Delete + Launch/Stop
            HStack(spacing: 10) {
                if let onToggleSettings {
                    Button(action: onToggleSettings) {
                        HStack(spacing: 6) {
                            Image(systemName: "slider.horizontal.3")
                                .font(.system(size: 12, weight: .medium))
                            Text("Settings")
                                .font(.system(size: 13, weight: .medium))
                        }
                        .foregroundStyle(isSettingsOpen ? accentInk : Palette.text)
                        .padding(.horizontal, 13)
                        .frame(height: 34)
                        .glassPillButton(cornerRadius: 8, tint: Palette.accent, isActive: isSettingsOpen)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Profile Settings (⌘I)")
                }

                let deleteDisabled = isProfileBusy || !model.serverState.isRunning
                Button {
                    if let onDeleteProfile {
                        onDeleteProfile()
                    } else {
                        model.requestDeleteProfile(id: profileId)
                    }
                } label: {
                    Image(systemName: "trash")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 34, height: 34)
                        .glassPillButton(cornerRadius: 8)
                        .opacity(deleteDisabled ? 0.45 : 1.0)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(deleteDisabled)
                .help("Delete profile (⌘⌫)")
                .accessibilityLabel("Delete profile")

                if isBrowserRunning {
                    Button {
                        Task { await model.stop(profileId: profileId) }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "stop.fill")
                                .font(.system(size: 10, weight: .bold))
                            Text("Stop")
                                .font(.system(size: 13, weight: .semibold))
                        }
                        .foregroundStyle(failedInk)
                        .padding(.horizontal, 15)
                        .frame(height: 34)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(Palette.failed.opacity(colorScheme == .light ? 0.12 : 0.15))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(Palette.failed.opacity(colorScheme == .light ? 0.36 : 0.34), lineWidth: 1)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isProfileBusy)
                    .help("Stop browser")
                } else {
                    let disabled = isProfileBusy || !model.serverState.isRunning
                    Button {
                        launchBrowser()
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "play.fill")
                                .font(.system(size: 10, weight: .bold))
                            Text(isProfileBusy ? "Launching…" : "Launch")
                                .font(.system(size: 13, weight: .semibold))
                        }
                        .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                        .padding(.horizontal, 16)
                        .frame(height: 34)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(Palette.live)
                        )
                        .opacity(disabled ? 0.45 : 1.0)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(disabled)
                    .help("Launch browser")
                }
            }
            .fixedSize(horizontal: true, vertical: false)
        }
    }

    // MARK: - Focal Element 2: Clean Borderless Live Viewport

    private var cleanLiveViewport: some View {
        let decodedImg: NSImage? = isBrowserRunning
            ? (mirrorFrame?.frameDataUrl.flatMap(decodeMirrorDataUrl)
                ?? displayedTask?.steps.reversed().compactMap(\.screenshotDataUrl).first.flatMap(decodeMirrorDataUrl))
            : nil
        let hasRealRaster = decodedImg.map { $0.size.width > 8 && $0.size.height > 8 } ?? false
        let displayUrl: String = {
            if let u = mirrorFrame?.url, !u.isEmpty { return u }
            if let nav = displayedTask?.steps.reversed().compactMap({ $0.action.url }).first { return nav }
            return profile?.settings.homepage ?? "about:blank"
        }()

        return VStack(spacing: 0) {
            if isBrowserRunning && hasRealRaster, let nsImg = decodedImg {
                // Ultra-quiet 34pt browser address strip (lock + URL + refresh only)
                HStack(spacing: 8) {
                    Image(systemName: displayUrl.hasPrefix("https") ? "lock.fill" : "globe")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(displayUrl.hasPrefix("https") ? Palette.readableInk(for: Palette.live, scheme: colorScheme) : Palette.textFaint)

                    Text(displayUrl)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                        .truncationMode(.middle)

                    Spacer(minLength: 8)

                    Button {
                        Task { await model.refreshProfileAgentMirror(profileId: profileId) }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                            .frame(width: 24, height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Refresh preview")
                }
                .padding(.horizontal, 14)
                .frame(height: 34)
                .background(Palette.deepRaised)

                HairlineDivider()

                // Pure unobstructed live mirrored viewport (aspect-fitted so the entire
                // desktop or mobile browser screen is visible without horizontal/vertical clipping)
                GeometryReader { geo in
                    let stageSize = geo.size
                    let fallbackW = max(Double(nsImg.size.width), 320)
                    let fallbackH = max(Double(nsImg.size.height), 240)
                    let vw = max(mirrorFrame?.viewportWidth ?? fallbackW, 320)
                    let vh = max(mirrorFrame?.viewportHeight ?? fallbackH, 240)
                    let scale = min(
                        max(stageSize.width, 1) / CGFloat(vw),
                        max(stageSize.height, 1) / CGFloat(vh)
                    )
                    let drawnW = CGFloat(vw) * scale
                    let drawnH = CGFloat(vh) * scale
                    let offsetX = (stageSize.width - drawnW) * 0.5
                    let offsetY = (stageSize.height - drawnH) * 0.5

                    ZStack(alignment: .topLeading) {
                        Image(nsImage: nsImg)
                            .resizable()
                            .interpolation(.high)
                            .frame(width: drawnW, height: drawnH)
                            .offset(x: offsetX, y: offsetY)

                        // Subtle target outline ONLY while agent is actively executing an action
                        if isAgentRunning, let r = mirrorFrame?.focusReticle {
                            let sx = drawnW / CGFloat(vw)
                            let sy = drawnH / CGFloat(vh)
                            let boxW = max(CGFloat(r.width) * sx, 32)
                            let boxH = max(CGFloat(r.height) * sy, 22)
                            let cx = offsetX + CGFloat(r.x + r.width * 0.5) * sx
                            let cy = offsetY + CGFloat(r.y + r.height * 0.5) * sy

                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(Palette.live.opacity(0.08))
                                .frame(width: boxW + 6, height: boxH + 6)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(Palette.live.opacity(0.85), lineWidth: 1.5)
                                )
                                .position(x: cx, y: cy)
                        }
                    }
                    .frame(width: stageSize.width, height: stageSize.height, alignment: .topLeading)
                    .clipped()
                }
            } else {
                calmStandbyStage
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.deep)
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var calmStandbyStage: some View {
        let isVeto = coherence?.band == .veto
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return VStack(spacing: 14) {
            if isVeto, let c = coherence {
                Image(systemName: "exclamationmark.shield.fill")
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(failedInk)
                    .frame(width: 46, height: 46)
                    .background(Palette.failed.opacity(colorScheme == .light ? 0.12 : 0.14))
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

                VStack(spacing: 6) {
                    Text("This profile needs a quick fix before launching")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .multilineTextAlignment(.center)

                    Text(plainEnglishVetoReason(c))
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.textDim)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 440)
                }

                HStack(spacing: 14) {
                    if c.autoFixableCount > 0 {
                        Button {
                            Task { _ = await model.fixCoherence(profileId: profileId) }
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "wand.and.stars")
                                    .font(.system(size: 11.5, weight: .semibold))
                                Text(model.fixingCoherence.contains(profileId) ? "Fixing…" : "Auto-fix \(c.autoFixableCount) issues")
                                    .font(.system(size: 13, weight: .semibold))
                            }
                            .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                            .padding(.horizontal, 16)
                            .frame(height: 36)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.live))
                        }
                        .buttonStyle(.plain)
                        .disabled(!model.serverState.isRunning || model.fixingCoherence.contains(profileId))
                    }

                    Button("Launch anyway") {
                        launchBrowser()
                    }
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(Palette.textDim)
                    .buttonStyle(.plain)
                    .disabled(!model.serverState.isRunning || isProfileBusy)
                }
                .padding(.top, 4)
            } else if isBrowserRunning {
                Image(systemName: "macwindow")
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                    .frame(width: 46, height: 46)
                    .background(Palette.live.opacity(0.12))
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

                VStack(spacing: 4) {
                    Text("Browser is running")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text(shortRouteLabel)
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.textDim)
                }

                Button("Capture preview") {
                    Task { await model.refreshProfileAgentMirror(profileId: profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .padding(.top, 2)
            } else {
                Image(systemName: "globe")
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(accentInk)
                    .frame(width: 46, height: 46)
                    .background(Palette.accent.opacity(colorScheme == .light ? 0.11 : 0.14))
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

                VStack(spacing: 5) {
                    Text(standbyLocationTitle)
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)

                    Text("\(shortDeviceLabel) · Ready to launch")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.textDim)
                }

                Button {
                    launchBrowser()
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "play.fill")
                            .font(.system(size: 10.5, weight: .bold))
                        Text(isProfileBusy ? "Launching…" : "Launch Browser")
                            .font(.system(size: 13.5, weight: .semibold))
                    }
                    .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                    .padding(.horizontal, 18)
                    .frame(height: 36)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.live))
                    .opacity((!model.serverState.isRunning || isProfileBusy) ? 0.45 : 1.0)
                }
                .buttonStyle(.plain)
                .disabled(!model.serverState.isRunning || isProfileBusy)
                .padding(.top, 4)
            }
        }
        .padding(28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Inline Human Gate Bar (Only when awaiting_human)

    private func inlineHumanGateBar(task: AgentTaskView) -> some View {
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)
        let gate = task.humanGate
        let isAutofillGate = gate?.kind == "autofill_approval"
        let matchingFill = model.pendingFillApprovals.first(where: { $0.taskId == task.id })
            ?? model.pendingFillApprovals.first(where: { $0.profileId == profileId })
        let isApprovalGate = task.pendingApproval != nil
            || gate?.kind == "high_stakes_commit"
            || gate?.kind == "action_approval"
            || gate?.kind == "closure_approval"
        let continueLabel = isApprovalGate ? "Approve & Continue" : "Continue"
        let submitResume = {
            let note = operatorResumeNote
            operatorResumeNote = ""
            Task { await model.resumeAgentTask(id: task.id, operatorNote: note) }
        }

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 9) {
                Image(systemName: isAutofillGate ? "creditcard.and.123" : (isApprovalGate ? "checkmark.shield.fill" : "hand.raised.fill"))
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(warnInk)
                    .padding(.top, 2)

                VStack(alignment: .leading, spacing: 2) {
                    Text(isAutofillGate
                         ? "Autofill approval required"
                         : (isApprovalGate ? "Confirmation required" : "Agent paused for your input"))
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(warnInk)
                    if let approval = task.pendingApproval {
                        Text(approval.label)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(Palette.text)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(approval.url)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(2)
                            .textSelection(.enabled)
                    } else if let gate {
                        Text(gate.reason)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(Palette.text)
                            .lineLimit(3)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if isAutofillGate, let fill = matchingFill {
                        Text("\(fill.presetLabel) · \(fill.presetSummary) → \(fill.origin)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                Spacer(minLength: 4)
            }

            if isAutofillGate {
                HStack(spacing: 8) {
                    if let fill = matchingFill, !fill.hardBlocked {
                        Button("Approve Fill") {
                            let keys = fill.fields.filter(\.selectedByDefault).map(\.fieldKey)
                            Task { _ = await model.approvePendingFill(fill, selectedFields: keys) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                        Button("Decline") {
                            Task { await model.rejectPendingFill(fill) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }

                    Button("Open Vault…") {
                        model.openVaultHub(tab: .vaultCards)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: matchingFill == nil, compact: true))

                    Spacer(minLength: 4)

                    Button("Extend 1h") {
                        Task { await model.extendAgentTask(id: task.id, extraSecs: 3_600) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button("Stop") {
                        cancelTask(id: task.id)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                }
            } else if task.pendingApproval != nil {
                let isSensitiveRead = task.pendingApproval?.risk == "sensitive_read"
                HStack(spacing: 8) {
                    Button("Approve") {
                        Task { await model.approveAgentTask(id: task.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                    if !isSensitiveRead {
                        Button {
                            options.autoApprove = true
                            Task { await model.setAgentTaskAutoApprove(id: task.id, enabled: true) }
                        } label: {
                            Label("Auto-Approve", systemImage: "bolt.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .help("Approve this action and automatically approve remaining steps in this run")
                    }

                    Button("Skip step") {
                        Task { await model.skipAgentTask(id: task.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button("Extend 1h") {
                        Task { await model.extendAgentTask(id: task.id, extraSecs: 3_600) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button("Open window") {
                        Task { await model.openAgentProfileWindow(profileId: profileId) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Spacer(minLength: 4)

                    Button("Stop") {
                        cancelTask(id: task.id)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                }
            } else {
                HStack(spacing: 8) {
                    MonoField(placeholder: "Optional instruction for the agent…", text: $operatorResumeNote)
                        .onSubmit(submitResume)

                    Button(continueLabel, action: submitResume)
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                    if isApprovalGate && gate?.kind != "approval:sensitive_read" {
                        Button {
                            options.autoApprove = true
                            Task { await model.setAgentTaskAutoApprove(id: task.id, enabled: true) }
                        } label: {
                            Label("Auto-Approve", systemImage: "bolt.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .help("Approve this step and automatically approve remaining steps in this run")
                    }

                    Button("Extend 1h") {
                        Task { await model.extendAgentTask(id: task.id, extraSecs: 3_600) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button("Open window") {
                        Task { await model.openAgentProfileWindow(profileId: profileId) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    Button("Stop") {
                        cancelTask(id: task.id)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Palette.starting.opacity(colorScheme == .light ? 0.11 : 0.13))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
        )
        .task(id: "\(task.id)-\(gate?.kind ?? "")") {
            if isAutofillGate {
                await model.refreshAutofillVault()
            }
        }
    }

    // MARK: - Focal Element 3: Adaptive Agent Prompt / Live Steer Bar

    private var calmAgentPromptBar: some View {
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let placeholders = liveTask == nil ? TaskRecipeCatalog.extractPlaceholders(from: prompt) : []

        return VStack(alignment: .leading, spacing: 0) {
            if let live = liveTask {
                // Focused Live Run Bar — replaces the dead disabled prompt box while executing
                let stepNum = max(1, mirrorFrame?.stepIndex ?? live.steps.count)
                let liveStepCap = mirrorFrame?.maxSteps ?? live.effectiveMaxSteps
                let liveNote = mirrorFrame?.activeThought
                    ?? live.steps.last?.action.thought
                    ?? live.steps.last?.outcome
                    ?? (live.isAwaitingHuman ? "Waiting for your confirmation above…" : "Working on task…")
                let sendNudge = {
                    let msg = operatorNudgeInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !msg.isEmpty else { return }
                    Task {
                        if await model.nudgeAgentTask(id: live.id, message: msg) {
                            operatorNudgeInput = ""
                        }
                    }
                }

                HStack(spacing: 8) {
                    StatusDot(
                        color: live.isAwaitingHuman ? Palette.starting : Palette.live,
                        size: 7,
                        glow: !live.isAwaitingHuman
                    )
                    Menu {
                        Button("+15 steps (to \(min(200, liveStepCap + 15)))") {
                            Task { await model.setAgentTaskMaxSteps(id: live.id, maxSteps: min(200, liveStepCap + 15)) }
                        }
                        Divider()
                        ForEach([24, 40, 75, 120, 200], id: \.self) { cap in
                            Button("\(cap == liveStepCap ? "✓ " : "")Set limit to \(cap) steps") {
                                Task { await model.setAgentTaskMaxSteps(id: live.id, maxSteps: cap) }
                            }
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Text("Step \(stepNum)/\(liveStepCap)")
                                .font(Typo.monoSmall.weight(.semibold))
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 8.5, weight: .bold))
                        }
                        .foregroundStyle(live.isAwaitingHuman ? warnInk : liveInk)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(Palette.inset))
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("Click to adjust step limit live for this run")
                    Text("·")
                        .foregroundStyle(Palette.textFaint)
                    Text(liveNote)
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 6)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(Palette.inset.opacity(0.45))

                HairlineDivider()

                HStack(spacing: 10) {
                    if !live.isAwaitingHuman {
                        TextField("Guide next step (press Return)…", text: $operatorNudgeInput)
                            .textFieldStyle(.plain)
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.text)
                            .padding(.horizontal, 10)
                            .frame(height: 32)
                            .background(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .fill(Palette.inset)
                            )
                            .onSubmit(sendNudge)

                        Button("Send", action: sendNudge)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(
                                operatorNudgeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                    ? Palette.textFaint
                                    : accentInk
                            )
                            .buttonStyle(.plain)
                            .disabled(operatorNudgeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                        if live.isTakeover {
                            Button("Let AI continue") {
                                Task { await model.handbackAgentTask(id: live.id) }
                            }
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(liveInk)
                            .buttonStyle(.plain)
                        } else if live.isPaused {
                            Button("Resume") {
                                Task { await model.resumeAgentTask(id: live.id) }
                            }
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(liveInk)
                            .buttonStyle(.plain)
                        } else {
                            Button("Take over") {
                                Task { await model.takeoverAgentTask(id: live.id) }
                            }
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(Palette.textDim)
                            .buttonStyle(.plain)
                            .help("Pause AI so you can click or type in the browser yourself")
                        }

                        Button("Open browser") {
                            Task { await model.openAgentProfileWindow(profileId: profileId) }
                        }
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                        .buttonStyle(.plain)
                    } else {
                        Text("Approve or stop the paused step above to continue.")
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.textDim)
                        Spacer(minLength: 4)
                    }

                    let isLiveAuto = live.isAutoApproveEnabled
                    Button {
                        let next = !isLiveAuto
                        options.autoApprove = next
                        Task { await model.setAgentTaskAutoApprove(id: live.id, enabled: next) }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: isLiveAuto ? "bolt.fill" : "bolt")
                                .font(.system(size: 10, weight: .bold))
                            Text(isLiveAuto ? "Auto-Approve ON" : "Auto-Approve")
                                .font(.system(size: 12, weight: .semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(isLiveAuto ? liveInk : Palette.textDim)
                        .padding(.horizontal, 10)
                        .frame(height: 30)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(isLiveAuto ? Palette.live.opacity(colorScheme == .light ? 0.14 : 0.18) : Palette.inset)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(isLiveAuto ? Palette.live.opacity(0.45) : Palette.stroke, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                    .fixedSize()
                    .help(isLiveAuto ? "Auto-Approve is active — click to pause before submits & high-stakes steps" : "Automatically approve routine, submit, payment & post steps for this run")

                    Button {
                        cancelTask(id: live.id)
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "stop.fill")
                                .font(.system(size: 9.5, weight: .bold))
                            Text("Stop")
                                .font(.system(size: 12.5, weight: .semibold))
                        }
                        .foregroundStyle(failedInk)
                        .padding(.horizontal, 12)
                        .frame(height: 30)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(Palette.failed.opacity(colorScheme == .light ? 0.12 : 0.15))
                        )
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
            } else {
                // Optional inline Start URL bar (1-click toggled)
                if showStartUrlField || !targetUrl.isEmpty {
                    HStack(spacing: 8) {
                        Image(systemName: "globe")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(accentInk)
                        TextField("Starting website (e.g. https://github.com/settings/billing)", text: $targetUrl)
                            .textFieldStyle(.plain)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.text)
                        Button {
                            targetUrl = ""
                            showStartUrlField = false
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                        .help("Clear starting website")
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 9)
                    .background(Palette.inset.opacity(0.6))

                    HairlineDivider()
                }

                // Multi-line calm prompt editor
                ZStack(alignment: .topLeading) {
                    if prompt.isEmpty {
                        Text("Ask Hollow to do something on this profile…")
                            .font(.system(size: 13.5))
                            .foregroundStyle(Palette.textFaint)
                            .padding(.horizontal, 15)
                            .padding(.top, 13)
                            .allowsHitTesting(false)
                    }
                    TextEditor(text: $prompt)
                        .font(.system(size: 13.5))
                        .foregroundStyle(Palette.text)
                        .scrollContentBackground(.hidden)
                        .focused($promptFocused)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                }
                .frame(minHeight: 54, maxHeight: 112)

                // Zero-mode inline `{placeholder}` quick-fill strip (vanishes automatically once filled)
                if !placeholders.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            Image(systemName: "pencil.and.outline")
                                .font(.system(size: 10.5, weight: .semibold))
                                .foregroundStyle(accentInk)

                            ForEach(placeholders.prefix(4), id: \.self) { name in
                                let binding = Binding<String>(
                                    get: { placeholderDrafts[name] ?? "" },
                                    set: { placeholderDrafts[name] = $0 }
                                )
                                let applyOne = {
                                    let val = placeholderDrafts[name] ?? ""
                                    let updated = TaskRecipeCatalog.replacePlaceholder(name, in: prompt, with: val)
                                    if updated != prompt {
                                        prompt = updated
                                        placeholderDrafts.removeValue(forKey: name)
                                    }
                                }
                                HStack(spacing: 5) {
                                    Text(name)
                                        .font(Typo.monoMicro.weight(.semibold))
                                        .foregroundStyle(Palette.textDim)
                                    TextField("fill…", text: binding)
                                        .textFieldStyle(.plain)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.text)
                                        .frame(width: 110)
                                        .onSubmit(applyOne)
                                    if !(placeholderDrafts[name] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                        Button("Done", action: applyOne)
                                            .font(.system(size: 11, weight: .semibold))
                                            .foregroundStyle(accentInk)
                                            .buttonStyle(.plain)
                                    }
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                                .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                            }

                            if placeholders.count > 4 {
                                Text("+\(placeholders.count - 4) more")
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textFaint)
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.bottom, 8)
                    }
                }

                // Quiet dismissible attachment micro-chips (saved logins, cards, files, checks)
                let attachedVaultLogins = model.vaultSecretChips.filter { prompt.contains("@vault:\($0.alias)") }
                let attachedVaultCards = model.autofillPresets.filter { prompt.contains($0.handle) }
                if !attachedVaultLogins.isEmpty || !attachedVaultCards.isEmpty || !model.stagedUploadFiles.isEmpty || !options.proofEntries.isEmpty || !options.credentialEntries.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(attachedVaultLogins) { secret in
                                composerAttachmentChip(
                                    icon: "key.fill",
                                    label: "Login: \(secret.alias)",
                                    tint: Palette.live,
                                    onRemove: {
                                        prompt = prompt
                                            .replacingOccurrences(of: " @vault:\(secret.alias)", with: "")
                                            .replacingOccurrences(of: "@vault:\(secret.alias)", with: "")
                                            .trimmingCharacters(in: .whitespaces)
                                    }
                                )
                            }
                            ForEach(attachedVaultCards) { preset in
                                composerAttachmentChip(
                                    icon: preset.kind == "card" ? "creditcard.fill" : "person.text.rectangle",
                                    label: preset.label,
                                    tint: Palette.accent,
                                    onRemove: {
                                        prompt = prompt
                                            .replacingOccurrences(of: " \(preset.handle)", with: "")
                                            .replacingOccurrences(of: preset.handle, with: "")
                                            .trimmingCharacters(in: .whitespaces)
                                    }
                                )
                            }
                            ForEach(model.stagedUploadFiles, id: \.self) { fileName in
                                composerAttachmentChip(
                                    icon: "paperclip",
                                    label: fileName,
                                    tint: Palette.accent,
                                    onRemove: { model.removeStagedUploadFile(name: fileName) }
                                )
                            }
                            if !options.proofEntries.isEmpty {
                                composerAttachmentChip(
                                    icon: "checkmark.seal",
                                    label: "\(options.proofEntries.count) check\(options.proofEntries.count == 1 ? "" : "s")",
                                    tint: Palette.live,
                                    onRemove: { options.proofEntries.removeAll() }
                                )
                            }
                            if !options.credentialEntries.isEmpty {
                                composerAttachmentChip(
                                    icon: "key",
                                    label: "\(options.credentialEntries.count) login\(options.credentialEntries.count == 1 ? "" : "s")",
                                    tint: Palette.starting,
                                    onRemove: { options.credentialEntries.removeAll() }
                                )
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.bottom, 6)
                    }
                }

                if let suggestion = NaturalCadenceDetector.detect(in: prompt),
                   dismissedCadencePrompt != prompt {
                    InlineCadenceSuggestionChip(
                        suggestion: suggestion,
                        onAccept: {
                            let cleanPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                            dismissedCadencePrompt = prompt
                            guard !cleanPrompt.isEmpty else { return }
                            Task {
                                switch suggestion.kind {
                                case let .schedule(_, cronish, windowSecs):
                                    _ = await model.createAgentSchedule(
                                        ScheduleSpecModel(
                                            name: String(cleanPrompt.prefix(48)),
                                            profileId: profileId,
                                            task: cleanPrompt,
                                            cronish: cronish,
                                            repeatWindowSecs: windowSecs,
                                            jitterSecs: 45,
                                            maxSteps: Int(options.maxStepsInput),
                                            headless: options.headless ? true : nil
                                        )
                                    )
                                case .watcher:
                                    let urlHint = targetUrl.trimmingCharacters(in: .whitespacesAndNewlines)
                                    await model.createStandingWatcher(
                                        name: "Watch: \(String(cleanPrompt.prefix(44)))",
                                        profileId: profileId,
                                        kind: urlHint.isEmpty ? "standing_goal" : "url_threshold",
                                        targetOrPath: urlHint,
                                        goalTemplate: cleanPrompt
                                    )
                                }
                            }
                        },
                        onDismiss: {
                            dismissedCadencePrompt = prompt
                        }
                    )
                    .padding(.horizontal, 14)
                    .padding(.bottom, 8)
                }

                // Lightweight Omni-Composer bottom bar: '+' Add + '@Profile' Scope on left; Posture + Model + Run on right
                HStack(spacing: 10) {
                    Menu {
                        Button {
                            showRecipesPopover = true
                        } label: {
                            Label("Use a Routine or Starter…", systemImage: "sparkles.rectangle.stack")
                        }

                        Menu {
                            if model.vaultSecretChips.isEmpty && model.autofillPresets.isEmpty {
                                Button("Add Saved Logins or Cards…") {
                                    model.openVaultHub(tab: .vaultLogins)
                                }
                            } else {
                                if !model.vaultSecretChips.isEmpty {
                                    Section("Saved Logins") {
                                        ForEach(model.vaultSecretChips) { secret in
                                            let site = secret.primaryOrigin.replacingOccurrences(of: "https://", with: "")
                                            Button("\(secret.alias)\(site.isEmpty ? "" : " (\(site))")") {
                                                insertVaultAlias(secret.alias)
                                            }
                                        }
                                    }
                                }
                                if !model.autofillPresets.isEmpty {
                                    Section("Saved Cards & Details") {
                                        ForEach(model.autofillPresets) { preset in
                                            let detail = preset.metadata.maskedSummary
                                                ?? preset.metadata.cardLast4.map { "•••• \($0)" }
                                                ?? preset.kind.capitalized
                                            Button("\(preset.label) — \(detail)") {
                                                insertAutofillHandle(preset.handle, label: preset.label)
                                            }
                                        }
                                    }
                                }
                                Divider()
                                Button("Manage Logins & Cards in Vault…") {
                                    model.openVaultHub(tab: .vaultLogins)
                                }
                            }
                        } label: {
                            Label("Fill Saved Login or Card", systemImage: "key.fill")
                        }

                        Button {
                            stageUploadFile()
                        } label: {
                            Label("Attach File…", systemImage: "paperclip")
                        }

                        Button {
                            showStartUrlField = true
                        } label: {
                            Label("Set Starting Website…", systemImage: "globe")
                        }

                        Divider()

                        Button {
                            let current = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                            workflowSheetTaskPrompt = current
                            recipeName = String(current.prefix(48))
                            showingSaveRecipe = true
                        } label: {
                            Label("Save Prompt as Routine…", systemImage: "bookmark")
                        }
                        .disabled(promptIsBlank)

                        Button {
                            startClickRecordingGuide()
                        } label: {
                            Label("Record My Clicks as a Routine…", systemImage: "record.circle")
                        }

                        Divider()

                        Button {
                            showProfileRulesSheet = true
                        } label: {
                            Label("Custom Rules for This Profile…", systemImage: "slider.horizontal.3")
                        }
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "plus.circle.fill")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(accentInk)
                            Text("Add")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(Palette.text)
                        }
                        .padding(.horizontal, 9)
                        .frame(height: 28)
                        .glassPillButton(cornerRadius: 7)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("Add a saved login, card, file, starting website, or routine")
                    .popover(isPresented: $showRecipesPopover, arrowEdge: .top) {
                        RoutinePickerPopover(
                            model: model,
                            profileId: profileId,
                            onSelectPrompt: { selectedPrompt in
                                prompt = selectedPrompt
                                placeholderDrafts = [:]
                                promptFocused = true
                                showRecipesPopover = false
                            },
                            onSelectStarter: { starter in
                                prompt = starter.prompt
                                placeholderDrafts = [:]
                                starter.applySettings(to: options)
                                promptFocused = true
                                showRecipesPopover = false
                            },
                            onDismiss: { showRecipesPopover = false }
                        )
                    }

                    MultiProfileScopeMenu(
                        profiles: model.profiles,
                        primaryProfileId: profileId,
                        extraProfileIds: $options.extraProfileIds
                    )

                    Spacer(minLength: 4)

                    PostureSelectorMenu(
                        options: options,
                        effectiveStepLimit: effectiveProfileStepLimit,
                        profileName: profile?.name ?? "this browser",
                        targetProfileCount: 1 + options.extraProfileIds.subtracting([profileId]).count,
                        onSelectStepLimit: { count in
                            options.maxStepsInput = count == 24 ? "" : "\(count)"
                            Task {
                                await model.setProfileDefaultMaxSteps(
                                    profileId: profileId,
                                    maxSteps: count == 24 ? nil : count
                                )
                            }
                        },
                        onOpenCustomRules: { showProfileRulesSheet = true }
                    )

                    // 1-click inline Model switcher right beside Run
                    if let ep = activeEndpoint {
                        let endpoints = model.agentConfig?.endpoints ?? []
                        Menu {
                            ForEach(endpoints) { candidate in
                                Button {
                                    Task { await model.setActiveAgentEndpoint(id: candidate.id) }
                                } label: {
                                    Text("\(candidate.id == ep.id ? "✓ " : "")\(candidate.name) · \(candidate.model)")
                                }
                            }
                            Divider()
                            Button("Connect or change AI model…") {
                                showQuickConnectModelSheet = true
                            }
                            Button("Open AI Setup…") {
                                model.openAgentsHub(tab: .setup)
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "cpu")
                                    .font(.system(size: 10.5, weight: .medium))
                                Text(shortModelLabel(ep.model))
                                    .font(Typo.monoMicro.weight(.medium))
                                    .lineLimit(1)
                            }
                            .foregroundStyle(Palette.text)
                            .padding(.horizontal, 8)
                            .frame(height: 28)
                            .glassPillButton(cornerRadius: 6)
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .fixedSize()
                        .help("Active AI model: \(ep.name) (\(ep.model))")
                    } else {
                        Button("Connect AI…") {
                            showQuickConnectModelSheet = true
                        }
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(warnInk)
                        .padding(.horizontal, 9)
                        .frame(height: 28)
                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.starting.opacity(0.12)))
                        .lineLimit(1)
                        .fixedSize()
                        .buttonStyle(.plain)
                    }

                    let targetCount = 1 + options.extraProfileIds.subtracting([profileId]).count
                    let runButtonTitle: String = {
                        if model.agentBusy.contains(profileId) { return "Starting…" }
                        if options.posture == .deepTeam {
                            return targetCount > 1 ? "Team (\(targetCount))" : "Run Team"
                        }
                        return targetCount > 1 ? "Run (\(targetCount))" : "Run"
                    }()
                    let runDisabled = !model.serverState.isRunning || promptIsBlank || isAgentRunning || activeEndpoint == nil
                    Button {
                        runTask()
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: options.posture == .deepTeam ? "person.3.sequence.fill" : "play.fill")
                                .font(.system(size: 9.5, weight: .bold))
                            Text(runButtonTitle)
                                .font(.system(size: 13, weight: .semibold))
                        }
                        .foregroundStyle(
                            runDisabled
                                ? Palette.textFaint
                                : Palette.contrastingInk(on: Palette.accent, scheme: colorScheme)
                        )
                        .padding(.horizontal, 14)
                        .frame(height: 30)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(runDisabled ? Palette.inset : Palette.accent)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(runDisabled ? Palette.stroke : Color.clear, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut(.return, modifiers: [.command])
                    .disabled(runDisabled)
                    .help(
                        placeholders.isEmpty
                            ? "Run task (⌘↩)"
                            : "Run task (⌘↩) — \(placeholders.count) blank\(placeholders.count == 1 ? "" : "s") remaining"
                    )
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 10)
                .padding(.top, 9)
                .background(Palette.inset.opacity(0.68))
                .overlay(alignment: .top) { HairlineDivider() }
            }
        }
        .glassContainer(cornerRadius: 13, isHighlighted: promptFocused)
    }

    // MARK: - Quiet Collapsible Activity Line (Full-row click, full result/error, 1-click Save as Routine & Re-run)

    private func quietActivityRow(task: AgentTaskView) -> some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let summaryText: String = {
            if task.isLive {
                let stepNum = max(1, mirrorFrame?.stepIndex ?? task.steps.count)
                let note = mirrorFrame?.activeThought
                    ?? task.steps.last?.action.thought
                    ?? task.steps.last?.outcome
                    ?? "Working on task…"
                return "Step \(stepNum) · \(note)"
            }
            if let err = task.errorMessage ?? task.error, !err.isEmpty {
                let preview = VerdictFormatter.previewLine(from: err)
                return preview.isEmpty ? err : preview
            }
            if let res = task.result, !res.isEmpty {
                let preview = VerdictFormatter.previewLine(from: res)
                return preview.isEmpty ? res : preview
            }
            return task.task
        }()
        let stepToggleLabel = showActivityDetails
            ? "Hide"
            : (task.steps.isEmpty ? "Details" : "\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")

        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                Button {
                    withAnimation(.easeOut(duration: 0.16)) {
                        showActivityDetails.toggle()
                    }
                } label: {
                    HStack(spacing: 9) {
                        if task.isLive {
                            StatusDot(color: Palette.live, size: 7, glow: true)
                        } else if task.error != nil {
                            Image(systemName: "exclamationmark.circle.fill")
                                .font(.system(size: 13))
                                .foregroundStyle(failedInk)
                        } else {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 13))
                                .foregroundStyle(liveInk)
                        }

                        Text(summaryText)
                            .font(.system(size: 13))
                            .foregroundStyle(task.error != nil ? failedInk : Palette.text)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .frame(maxWidth: .infinity, alignment: .leading)

                        if task.isHeadless {
                            PillBadge(text: "Headless", tint: Palette.accent)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                if task.isLive && task.isHeadless {
                    Button("Show Window") {
                        Task { await model.openAgentProfileWindow(profileId: profileId) }
                    }
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(accentInk)
                    .buttonStyle(.plain)
                    .help("Open or bring forward a visible browser window for this headless run")
                }

                if !task.isLive {
                    if let copyText = task.result ?? task.error, !copyText.isEmpty {
                        Button(copiedResult ? "Copied" : "Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(copyText, forType: .string)
                            copiedResult = true
                            Task {
                                try? await Task.sleep(for: .seconds(1.5))
                                copiedResult = false
                            }
                        }
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(copiedResult ? liveInk : Palette.textDim)
                        .buttonStyle(.plain)
                    }

                    Button("Run again") {
                        runTask(overridePrompt: task.task)
                    }
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(accentInk)
                    .buttonStyle(.plain)
                    .disabled(!model.serverState.isRunning || isAgentRunning || activeEndpoint == nil)
                    .help("Run this task again")

                    if task.isDone || task.isFailed {
                        Button("Save as Routine") {
                            workflowSheetTaskPrompt = task.task
                            recipeName = String(task.task.prefix(48))
                            showingSaveRecipe = true
                        }
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                        .buttonStyle(.plain)
                    }

                    Menu {
                        Button("Edit in prompt box") {
                            prompt = task.task
                            placeholderDrafts = [:]
                            promptFocused = true
                        }
                        if task.isDone || task.isFailed {
                            Button("Repeat on a schedule…") {
                                workflowSheetTaskPrompt = task.task
                                scheduleName = String(task.task.prefix(48))
                                showingSchedule = true
                            }
                            Button("Continue from here") {
                                Task { await model.continueAgentTask(id: task.id) }
                            }
                            Divider()
                        }
                        if !task.steps.isEmpty {
                            Button("View step-by-step replay…") {
                                replayTaskTarget = task
                            }
                            Divider()
                        }
                        Button("Export JSON…") {
                            AgentRunView.export(task: task, json: true)
                        }
                        Button("Export summary table…") {
                            AgentRunView.export(task: task, json: false)
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.textDim)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("More actions")
                }

                Button {
                    withAnimation(.easeOut(duration: 0.16)) {
                        showActivityDetails.toggle()
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text(stepToggleLabel)
                            .font(.system(size: 12, weight: .medium))
                        Image(systemName: showActivityDetails ? "chevron.up" : "chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                    }
                    .foregroundStyle(Palette.textDim)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)

            if task.isDone {
                PostRunPromoteBar(
                    task: task,
                    profileId: profileId,
                    model: model,
                    onOpenCustomSchedule: {
                        workflowSheetTaskPrompt = task.task
                        scheduleName = String(task.task.prefix(48))
                        showingSchedule = true
                    }
                )
                .padding(.horizontal, 14)
                .padding(.bottom, 10)
            }

            if showActivityDetails {
                HairlineDivider()

                VStack(alignment: .leading, spacing: 10) {
                    // Full readable verdict, structured tables/findings, workspace entities, and proof checks
                    if !task.isLive, let output = task.error ?? task.result, !output.isEmpty {
                        let isErr = task.error != nil
                        StructuredAgentVerdictView(
                            title: isErr ? (task.failureKindLabel ?? "Error") : "Final Verdict",
                            promptGoal: task.task,
                            rawText: output,
                            isError: isErr,
                            workspace: task.workspace,
                            proofResults: task.proofResults
                        )
                    }

                    if task.steps.isEmpty {
                        Text("Waiting for first step…")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    } else {
                        ForEach(task.steps, id: \.index) { step in
                            let expanded = expandedStepIndices.contains(step.index)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(alignment: .firstTextBaseline, spacing: 8) {
                                    Text(String(format: "#%02d", step.index))
                                        .font(Typo.monoMicro.weight(.semibold))
                                        .foregroundStyle(Palette.textFaint)
                                        .frame(width: 24, alignment: .leading)

                                    Text(step.plainTitle)
                                        .font(Typo.monoMicro.weight(.semibold))
                                        .foregroundStyle(accentInk)

                                    Text(step.outcome)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                        .lineLimit(expanded ? 4 : 1)
                                        .frame(maxWidth: .infinity, alignment: .leading)

                                    if let ms = step.durationMs ?? step.elapsedMs {
                                        Text("\(ms)ms")
                                            .font(Typo.monoMicro)
                                            .foregroundStyle(Palette.textFaint)
                                    }

                                    if step.action.thought != nil {
                                        Button {
                                            if expanded {
                                                expandedStepIndices.remove(step.index)
                                            } else {
                                                expandedStepIndices.insert(step.index)
                                            }
                                        } label: {
                                            Image(systemName: expanded ? "chevron.up" : "chevron.down")
                                                .font(.system(size: 9))
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }

                                if expanded, let thought = step.action.thought, !thought.isEmpty {
                                    Text(thought)
                                        .font(Typo.monoMicro)
                                        .foregroundStyle(Palette.textFaint)
                                        .padding(.leading, 32)
                                }
                            }
                        }
                    }

                    if let proofs = task.proofResults, !proofs.isEmpty {
                        HStack(spacing: 12) {
                            ForEach(Array(proofs.enumerated()), id: \.offset) { _, proof in
                                HStack(spacing: 4) {
                                    Image(systemName: proof.passed ? "checkmark" : "xmark")
                                        .font(.system(size: 9.5, weight: .bold))
                                        .foregroundStyle(proof.passed ? liveInk : failedInk)
                                    Text(proof.detail)
                                        .font(Typo.monoMicro)
                                        .foregroundStyle(Palette.textDim)
                                        .lineLimit(1)
                                }
                            }
                            Spacer(minLength: 4)
                            if !task.steps.isEmpty {
                                Button("Full replay") {
                                    replayTaskTarget = task
                                }
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(accentInk)
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.top, 4)
                    } else if !task.steps.isEmpty {
                        HStack {
                            Spacer()
                            Button("Full replay") {
                                replayTaskTarget = task
                            }
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(accentInk)
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
        }
        .glassContainer(cornerRadius: 10)
    }

    private func shortModelLabel(_ raw: String) -> String {
        let last = raw.split(separator: "/").last.map(String.init) ?? raw
        return last.count > 18 ? String(last.prefix(17)) + "…" : last
    }

    private func compactTokenString(_ tokens: Int) -> String {
        if tokens >= 1_000 {
            return String(format: "%.1fk tok", Double(tokens) / 1_000.0)
        }
        return "\(tokens) tok"
    }

    // MARK: - Plain-English Summaries & Helpers

    private var shortRouteLabel: String {
        if let proxy = attachedProxy {
            if let cc = proxy.expectedCountry, !cc.isEmpty {
                return "\(proxy.name) (\(cc.uppercased()))"
            }
            return proxy.name
        }
        if profile?.proxyRequired == true {
            return "Proxy required"
        }
        return "Direct connection"
    }

    private var standbyLocationTitle: String {
        if let proxy = attachedProxy {
            if let cc = proxy.expectedCountry, !cc.isEmpty {
                return "\(proxy.name) · \(cc.uppercased())"
            }
            return proxy.name
        }
        return profile?.name ?? "Isolated Browser"
    }

    private var shortDeviceLabel: String {
        guard let p = profile else { return "Default device" }
        let s = p.settings
        let os: String = {
            guard let ua = s.userAgent?.lowercased(), !ua.isEmpty else { return "This Mac" }
            if ua.contains("windows") { return "Windows 11" }
            if ua.contains("android") { return "Pixel 9" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "macOS" }
            if ua.contains("linux") || ua.contains("x11") { return "Linux" }
            return "Custom"
        }()
        if let r = s.webglRenderer, !r.isEmpty {
            if let m = r.range(of: "Apple M[^,)]+", options: .regularExpression) {
                return "\(os) · \(r[m])"
            }
            if let g = r.range(of: "(RTX|GTX) [0-9]{4}( Ti)?", options: .regularExpression) {
                return "\(os) · \(r[g])"
            }
            if r.contains("Mali") { return "\(os) · Mali" }
            if r.contains("Adreno") { return "\(os) · Adreno" }
        }
        return os
    }

    private func plainEnglishVetoReason(_ report: CoherenceReport) -> String {
        if !report.auditFindings.isEmpty {
            let titles = report.auditFindings.prefix(2).map(\.title)
            return titles.joined(separator: " · ")
        }
        let flagged = report.gates.filter { $0.status != .pass }
        if !flagged.isEmpty {
            return flagged.prefix(2).map(\.name).joined(separator: " and ") + " don't match."
        }
        return "Browser settings don't match your selected proxy."
    }

    private func launchBrowser() {
        if let onLaunchProfile {
            onLaunchProfile()
            return
        }
        Task {
            await model.launch(profileId: profileId, themed: defaultLaunchThemed)
            await model.refreshProfileAgentMirror(profileId: profileId)
        }
    }

    private func composerAttachmentChip(
        icon: String,
        label: String,
        tint: Color,
        onRemove: @escaping () -> Void
    ) -> some View {
        let ink = Palette.readableInk(for: tint, scheme: colorScheme)
        return HStack(spacing: 5) {
            Image(systemName: icon)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(ink)
            Text(label)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Button(action: onRemove) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(Palette.textFaint)
            }
            .buttonStyle(.plain)
            .help("Remove \(label)")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
    }

    private func insertVaultAlias(_ alias: String) {
        let token = "@vault:\(alias)"
        if !prompt.contains(token) {
            prompt = prompt.isEmpty ? "Sign in using \(token) " : "\(prompt) \(token)"
        }
        promptFocused = true
    }

    private func insertAutofillHandle(_ handle: String, label: String) {
        if !prompt.contains(handle) {
            prompt = prompt.isEmpty ? "Fill the form using \(handle) " : "\(prompt) \(handle)"
        }
        promptFocused = true
    }

    private func startClickRecordingGuide() {
        Task {
            if !isBrowserRunning {
                await model.launch(profileId: profileId, themed: defaultLaunchThemed)
            } else {
                await model.openAgentProfileWindow(profileId: profileId)
            }
            model.banner = Banner(
                level: .info,
                text: "Browser open — press ⌘K inside the browser window and choose “Record workflow” to capture your clicks as a Routine."
            )
        }
    }

    private func stageUploadFile() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            DispatchQueue.main.async {
                _ = self.model.stageTaskUploadFile(from: url)
            }
        }
    }

    private func decodeMirrorDataUrl(_ dataUrl: String) -> NSImage? {
        guard let commaIdx = dataUrl.firstIndex(of: ",") else { return nil }
        let b64 = String(dataUrl[dataUrl.index(after: commaIdx)...])
        guard let data = Data(base64Encoded: b64, options: .ignoreUnknownCharacters) else {
            return nil
        }
        return NSImage(data: data)
    }

    private func consumePendingPrompt() {
        guard let pending = model.pendingAgentPrompt else { return }
        prompt = pending
        model.pendingAgentPrompt = nil
    }

    private func runTask(overridePrompt: String? = nil) {
        let rawSource = overridePrompt ?? prompt
        // Apply any typed placeholder values before submitting so users never have to click "Apply" first.
        var resolved = rawSource
        if overridePrompt == nil {
            for (name, val) in placeholderDrafts {
                resolved = TaskRecipeCatalog.replacePlaceholder(name, in: resolved, with: val)
            }
        }
        let task = resolved.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty, liveTask == nil else { return }
        let targetProfileIds = [profileId] + options.extraProfileIds.subtracting([profileId]).sorted()
        let selectedPosture = options.posture
        let selectedTopology = options.teamTopology
        if overridePrompt == nil {
            prompt = ""
            placeholderDrafts = [:]
            dismissedCadencePrompt = ""
        }
        let url = targetUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let parsedSteps = Int(options.maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let maxSteps = parsedSteps.flatMap { $0 > 0 ? min($0, 200) : nil } ?? profile?.settings.defaultMaxSteps
        let creds = options.credentialEntries.filter { !$0.site.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        let realism = options.inputRealismSelection == "profile_default" ? nil : options.inputRealismSelection
        let isAuto = options.autoApprove
        let tier = (isAuto || options.closureTierSelection == "auto") ? nil : options.closureTierSelection
        let proofs = options.proofEntries
        let headlessFlag: Bool? = options.headless ? true : nil

        Task {
            if selectedPosture == .deepTeam {
                let topo = targetProfileIds.count > 1
                    ? OrchestrationTopologyChoice.parallelProfiles.rawValue
                    : selectedTopology.rawValue
                _ = await model.startMultiAgentTeamRun(
                    profileId: profileId,
                    profileIds: targetProfileIds.count > 1 ? targetProfileIds : [],
                    topology: topo,
                    goal: task,
                    url: url.isEmpty ? nil : url,
                    doneCriteria: nil,
                    executeBrowser: true,
                    headless: headlessFlag,
                    awaitBrowser: true,
                    maxIterations: 3,
                    maxSteps: maxSteps,
                    maxTokens: targetProfileIds.count > 1 ? 48_000 : 24_000
                )
            } else if targetProfileIds.count > 1 {
                let spec = AgentTaskSpec(
                    task: task,
                    url: url.isEmpty ? nil : url,
                    maxSteps: maxSteps,
                    credentials: creds,
                    closureTier: tier,
                    inputRealism: realism,
                    proofs: proofs.isEmpty ? nil : proofs,
                    requireActionApproval: !isAuto && options.closureTierSelection == "human_gate",
                    autoApprove: isAuto,
                    headless: headlessFlag
                )
                await model.startFleetBatch(
                    BatchSpecInputModel(
                        name: String(task.prefix(48)),
                        profileIds: targetProfileIds,
                        workload: BatchWorkloadInputModel(kind: "agent_task", spec: spec)
                    )
                )
            } else {
                await model.startAgentTask(
                    profileId: profileId,
                    task: task,
                    url: url.isEmpty ? nil : url,
                    maxSteps: maxSteps,
                    credentials: creds,
                    requireActionApproval: !isAuto && options.closureTierSelection == "human_gate",
                    autoApprove: isAuto,
                    targetTabId: pinnedTabId,
                    closureTier: tier,
                    inputRealism: realism,
                    proofs: proofs,
                    headless: headlessFlag
                )
                await model.refreshProfileAgentMirror(profileId: profileId)
            }
        }
    }

    private func cancelTask(id: String) {
        Task {
            await model.cancelAgentTask(id: id)
            let state = model.agentTasks.first(where: { $0.id == id })?.state
            if state != "cancelled", model.banner?.text == "Task cancelled." {
                model.banner = Banner(
                    level: .info,
                    text: state.map { "Stop requested. Status: \($0)." }
                        ?? "Stop requested."
                )
            }
        }
    }
}

// MARK: - Settings Drawer Sub-View: Memory Cloud, Proofs, Uploads & Site Trust

struct ProfileAgentInspectorView: View {
    enum SubSection: String, CaseIterable, Identifiable {
        case memory = "Memory Cloud"
        case guards = "Proofs & Files"
        var id: String { rawValue }
    }

    @Bindable var model: AppModel
    let profileId: String
    @Bindable var options: AgentMissionOptions

    @State private var section: SubSection = .memory
    @State private var didSeedMemoryEnv: Bool = false
    @State private var memAccountId: String = "local-default"
    @State private var memProvider: MemoryCloudProviderModel = .encryptedCloudFolder
    @State private var memEndpointUrl: String = "https://memory.hollowbrowser.com"
    @State private var memFolderPath: String = ""
    @State private var memApiToken: String = ""
    @State private var memPassphrase: String = ""
    @State private var memAutoRecall: Bool = true
    @State private var memAutoLearn: Bool = true
    @State private var memAutoCloudSync: Bool = true
    @State private var showNewMemoryComposer: Bool = false
    @State private var memoryKindFilter: String = "all"
    @State private var newMemKind: AgentMemoryKindModel = .operatorRule
    @State private var newMemOrigin: String = "*"
    @State private var newMemTitle: String = ""
    @State private var newMemContent: String = ""

    @State private var newProofKind: String = "url_matches"
    @State private var newProofValue: String = ""
    @State private var selectedPlaybookForParams: PlaybookSummaryView? = nil
    @State private var playbookParamValues: [String: String] = [:]

    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Picker("Section", selection: $section) {
                ForEach(SubSection.allCases) { item in
                    Text(item.rawValue).tag(item)
                }
            }
            .labelsHidden()
            .pickerStyle(.segmented)

            switch section {
            case .memory:
                memoryCloudSection
            case .guards:
                guardsAndTrustSection
            }
        }
        .onAppear {
            seedMemoryEnvDraftIfNeeded()
        }
        .onChange(of: model.agentMemoryBank?.env) { _, _ in
            seedMemoryEnvDraftIfNeeded()
        }
    }

    private var memoryCloudSection: some View {
        let bank = model.agentMemoryBank
        let stats = bank?.stats
        let env = bank?.env
        let memories = (bank?.memories ?? []).filter { item in
            memoryKindFilter == "all" || item.kind.rawValue == memoryKindFilter
        }
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("\(stats?.totalMemories ?? 0) memories · \(stats?.totalRecalls ?? 0) recalls")
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.textDim)
                Spacer()
                if let pct = stats?.estimatedSpeedupPct, pct > 0 {
                    Text("+\(Int(pct.rounded()))% faster")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                }
            }

            Picker("Storage", selection: $memProvider) {
                ForEach(MemoryCloudProviderModel.allCases, id: \.self) { p in
                    Text(p.label).tag(p)
                }
            }
            .labelsHidden()
            .pickerStyle(.segmented)

            VStack(alignment: .leading, spacing: 8) {
                Text("Account ID")
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.textDim)
                MonoField(placeholder: "e.g. berlin-ops", text: $memAccountId)

                Text("Encryption passphrase")
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.textDim)
                SecureMonoField(
                    placeholder: env?.encryptionArmed == true ? "Armed (leave blank to keep)" : "Optional cross-device key",
                    text: $memPassphrase
                )

                if memProvider == .hollowMemoryCloud {
                    Text("Cloud endpoint")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textDim)
                    MonoField(placeholder: "https://memory.hollowbrowser.com", text: $memEndpointUrl)

                    Text("API token")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textDim)
                    SecureMonoField(
                        placeholder: env?.hasApiToken == true ? "Saved (leave blank to keep)" : "Bearer token",
                        text: $memApiToken
                    )
                } else {
                    Text("Sync folder")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textDim)
                    MonoField(
                        placeholder: env?.effectiveFolderPath ?? "~/Library/Application Support/Hollow/memory-cloud",
                        text: $memFolderPath
                    )
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Toggle("Auto-recall learned shortcuts", isOn: $memAutoRecall)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.textDim)
                Toggle("Learn after each run", isOn: $memAutoLearn)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.textDim)
                Toggle("Auto-sync encrypted cloud", isOn: $memAutoCloudSync)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.textDim)
            }

            HStack(spacing: 8) {
                Button(model.agentMemoryBusy ? "Syncing…" : "Sync") {
                    Task { await model.syncAgentMemoryCloud(profileId: profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                .disabled(!model.serverState.isRunning || model.agentMemoryBusy)

                Button("Save env") {
                    let input = AgentMemoryEnvInputModel(
                        accountId: memAccountId.trimmingCharacters(in: .whitespacesAndNewlines),
                        provider: memProvider,
                        endpointUrl: memEndpointUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                        folderPath: memFolderPath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : memFolderPath,
                        autoRecall: memAutoRecall,
                        autoLearn: memAutoLearn,
                        autoCloudSync: memAutoCloudSync,
                        apiToken: memApiToken.isEmpty ? nil : memApiToken,
                        encryptionPassphrase: memPassphrase.isEmpty ? nil : memPassphrase
                    )
                    Task {
                        if await model.saveAgentMemoryEnv(input, profileId: profileId) {
                            memApiToken = ""
                            memPassphrase = ""
                        }
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .disabled(!model.serverState.isRunning || model.agentMemoryBusy || memAccountId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Spacer()

                Button(showNewMemoryComposer ? "Cancel" : "+ Teach rule") {
                    showNewMemoryComposer.toggle()
                }
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(accentInk)
                .buttonStyle(.plain)
            }

            if showNewMemoryComposer {
                VStack(alignment: .leading, spacing: 6) {
                    Picker("Kind", selection: $newMemKind) {
                        ForEach(AgentMemoryKindModel.allCases, id: \.self) { k in
                            Text(k.label).tag(k)
                        }
                    }
                    .labelsHidden()
                    MonoField(placeholder: "Origin (e.g. * or https://example.com)", text: $newMemOrigin)
                    MonoField(placeholder: "Rule title", text: $newMemTitle)
                    MonoField(placeholder: "Instruction…", text: $newMemContent)
                    Button("Save rule") {
                        let input = CreateAgentMemoryInputModel(
                            profileId: profileId,
                            origin: newMemOrigin.trimmingCharacters(in: .whitespacesAndNewlines),
                            kind: newMemKind,
                            title: newMemTitle.trimmingCharacters(in: .whitespacesAndNewlines),
                            content: newMemContent.trimmingCharacters(in: .whitespacesAndNewlines),
                            triggerKeywords: nil
                        )
                        Task {
                            if await model.createAgentMemory(input, profileId: profileId) {
                                newMemTitle = ""
                                newMemContent = ""
                                showNewMemoryComposer = false
                            }
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                    .disabled(newMemTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || newMemContent.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .padding(10)
                .background(Palette.inset)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            if !memories.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(memories) { item in
                        HStack(alignment: .top, spacing: 8) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(item.title)
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(Palette.text)
                                Text(item.content)
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer()
                            Button {
                                Task { await model.deleteAgentMemory(id: item.id, profileId: profileId) }
                            } label: {
                                Image(systemName: "trash")
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .buttonStyle(.plain)
                        }
                        .padding(8)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
            }
        }
    }

    private var guardsAndTrustSection: some View {
        let playbooks = model.savedPlaybooks
        let pendingHeals = playbooks.flatMap { pb in (pb.pendingHeals ?? []).map { (playbook: pb, heal: $0) } }
        let trustRecords = model.profileOriginTrust[profileId] ?? []

        return VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Completion checks")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(Palette.textDim)

                Picker("Check type", selection: $newProofKind) {
                    Text("URL matches").tag("url_matches")
                    Text("Title contains").tag("title_contains")
                    Text("Page contains").tag("page_text_contains")
                    Text("Selector present").tag("selector_present")
                    Text("Cookie present").tag("cookie_present")
                }
                .labelsHidden()

                HStack(spacing: 6) {
                    MonoField(placeholder: "Expected value…", text: $newProofValue)
                    Button("Add") {
                        let v = newProofValue.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !v.isEmpty else { return }
                        var spec = ProofSpecInputModel(type: newProofKind)
                        switch newProofKind {
                        case "url_matches": spec.pattern = v
                        case "title_contains", "page_text_contains": spec.substring = v
                        case "selector_present": spec.selector = v
                        case "cookie_present": spec.name = v
                        default: break
                        }
                        options.proofEntries.append(spec)
                        newProofValue = ""
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }

                ForEach(Array(options.proofEntries.enumerated()), id: \.offset) { idx, item in
                    HStack {
                        Text(item.summaryLabel)
                            .font(Typo.monoMicro)
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        Spacer()
                        Button {
                            options.proofEntries.remove(at: idx)
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 9.5))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(Palette.inset)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
            }

            HStack(spacing: 8) {
                Button {
                    stageUploadFileViaDialog()
                } label: {
                    Label("Stage file…", systemImage: "arrow.up.doc")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                Button {
                    importCredentialFile()
                } label: {
                    Label("Import creds…", systemImage: "key")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            if !model.stagedUploadFiles.isEmpty {
                Text("\(model.stagedUploadFiles.count) file(s) ready for upload")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
            }
            if !options.credentialEntries.isEmpty {
                Text("\(options.credentialEntries.count) inline credential(s) attached")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
            }

            if !pendingHeals.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Pending playbook fixes")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.textDim)
                    ForEach(pendingHeals, id: \.heal.id) { item in
                        VStack(alignment: .leading, spacing: 5) {
                            Text("\(item.playbook.name): \(item.heal.originalLocator) → \(item.heal.proposedLocator)")
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textDim)
                            HStack(spacing: 6) {
                                Button("Approve") {
                                    Task { await model.promotePlaybookHeals(playbookId: item.playbook.id, healIds: [item.heal.healId]) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                Button("Discard") {
                                    Task { await model.discardPlaybookHeals(playbookId: item.playbook.id) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                            }
                        }
                        .padding(8)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
            }

            if !trustRecords.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Trusted sites")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(Palette.textDim)
                        Spacer()
                        Button("Reset all") {
                            Task { await model.resetProfileOriginTrust(profileId: profileId, origin: nil) }
                        }
                        .font(.system(size: 11.5))
                        .foregroundStyle(Palette.textDim)
                        .buttonStyle(.plain)
                    }
                    ForEach(trustRecords.prefix(5)) { rec in
                        HStack {
                            Text(rec.origin)
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.text)
                                .lineLimit(1)
                            Spacer()
                            Text(rec.tierLabel)
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                        }
                    }
                }
            }
        }
    }

    private func seedMemoryEnvDraftIfNeeded() {
        guard !didSeedMemoryEnv, let env = model.agentMemoryBank?.env else { return }
        didSeedMemoryEnv = true
        memAccountId = env.accountId
        memProvider = env.provider
        memEndpointUrl = env.endpointUrl
        memFolderPath = env.effectiveFolderPath
        memAutoRecall = env.autoRecall
        memAutoLearn = env.autoLearn
        memAutoCloudSync = env.autoCloudSync
    }

    private func stageUploadFileViaDialog() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            DispatchQueue.main.async {
                _ = self.model.stageTaskUploadFile(from: url)
            }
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
                    self.options.credentialEntries.append(contentsOf: parsed)
                }
            } catch {
                do {
                    let text = try String(contentsOf: url, encoding: .utf8)
                    var entries: [SiteCredentialModel] = []
                    for line in text.split(whereSeparator: \.isNewline) where !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        let parts = line.split(separator: ",", omittingEmptySubsequences: false)
                        if parts.count >= 3 {
                            entries.append(SiteCredentialModel(
                                site: String(parts[0]).trimmingCharacters(in: .whitespacesAndNewlines),
                                username: String(parts[1]).trimmingCharacters(in: .whitespacesAndNewlines),
                                password: String(parts[2]).trimmingCharacters(in: .whitespacesAndNewlines)
                            ))
                        }
                    }
                    if !entries.isEmpty {
                        DispatchQueue.main.async {
                            self.options.credentialEntries.append(contentsOf: entries)
                        }
                    }
                } catch { /* silent */ }
            }
        }
    }
}

// MARK: - Unified Routine & Starter Picker Popover

private struct RoutinePickerPopover: View {
    @Bindable var model: AppModel
    let profileId: String
    let onSelectPrompt: (String) -> Void
    let onSelectStarter: (TaskRecipe) -> Void
    let onDismiss: () -> Void

    @State private var mode: PickerMode = .saved
    @Environment(\.colorScheme) private var colorScheme

    enum PickerMode: String, CaseIterable, Identifiable {
        case saved = "My Routines"
        case starters = "Starter Ideas"
        var id: String { rawValue }
    }

    private var hasSavedItems: Bool {
        !model.agentRecipes.isEmpty || !model.savedPlaybooks.isEmpty || !model.agentPromptHistory.isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Picker("Routine source", selection: $mode) {
                    ForEach(PickerMode.allCases) { item in
                        Text(item.rawValue).tag(item)
                    }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(maxWidth: 240)

                Spacer()

                Button("Manage…") {
                    onDismiss()
                    model.openAgentsHub(tab: .routines)
                }
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(Palette.readableInk(for: Palette.accent, scheme: colorScheme))
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)

            HairlineDivider()

            if mode == .starters || !hasSavedItems {
                TaskRecipePopover(
                    onApply: onSelectStarter,
                    onDismiss: onDismiss
                )
            } else {
                ScrollView(.vertical, showsIndicators: true) {
                    VStack(alignment: .leading, spacing: 12) {
                        if !model.agentRecipes.isEmpty {
                            Text("SAVED ROUTINES")
                                .font(Typo.monoMicro.weight(.semibold))
                                .foregroundStyle(Palette.textFaint)

                            ForEach(model.agentRecipes) { recipe in
                                Button {
                                    onSelectPrompt(recipe.prompt)
                                } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: "bookmark.fill")
                                            .font(.system(size: 11))
                                            .foregroundStyle(Palette.accent)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(recipe.name)
                                                .font(.system(size: 13, weight: .medium))
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                            Text(recipe.prompt)
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.textDim)
                                                .lineLimit(1)
                                        }
                                        Spacer()
                                        Text("Use")
                                            .font(.system(size: 11.5, weight: .medium))
                                            .foregroundStyle(Palette.textDim)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 8)
                                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                }
                                .buttonStyle(.plain)
                            }
                        }

                        if !model.savedPlaybooks.isEmpty {
                            Text("RECORDED ROUTINES")
                                .font(Typo.monoMicro.weight(.semibold))
                                .foregroundStyle(Palette.textFaint)

                            ForEach(model.savedPlaybooks) { pb in
                                Button {
                                    onDismiss()
                                    Task { await model.runSavedPlaybook(profileId: profileId, playbook: pb) }
                                } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: "play.circle.fill")
                                            .font(.system(size: 12))
                                            .foregroundStyle(Palette.live)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(pb.name)
                                                .font(.system(size: 13, weight: .medium))
                                                .foregroundStyle(Palette.text)
                                                .lineLimit(1)
                                            Text("\((pb.steps ?? []).count) recorded steps")
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.textDim)
                                        }
                                        Spacer()
                                        Text("Run")
                                            .font(.system(size: 11.5, weight: .semibold))
                                            .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 8)
                                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                }
                                .buttonStyle(.plain)
                            }
                        }

                        if !model.agentPromptHistory.isEmpty {
                            Text("RECENT REQUESTS")
                                .font(Typo.monoMicro.weight(.semibold))
                                .foregroundStyle(Palette.textFaint)

                            ForEach(Array(model.agentPromptHistory.prefix(6).enumerated()), id: \.offset) { _, item in
                                Button {
                                    onSelectPrompt(item)
                                } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: "clock")
                                            .font(.system(size: 11))
                                            .foregroundStyle(Palette.textFaint)
                                        Text(item)
                                            .font(.system(size: 12.5))
                                            .foregroundStyle(Palette.text)
                                            .lineLimit(1)
                                        Spacer()
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                    .padding(14)
                }
                .frame(width: 396, height: 370)
            }
        }
        .background(Palette.panel)
        .onAppear {
            if !hasSavedItems {
                mode = .starters
            }
        }
    }
}

// MARK: - Compact Per-Profile Instructions & Rules Sheet

private struct ProfileRulesSheet: View {
    @Bindable var model: AppModel
    let profileId: String
    let profileName: String
    @Bindable var options: AgentMissionOptions
    let onDismiss: () -> Void

    @State private var newRuleTitle = ""
    @State private var newRuleContent = ""
    @State private var showAdvancedSync = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Custom AI Rules · \(profileName)")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Give Hollow standing instructions for this profile (for example, “Always decline cookie banners” or “Reply in British English”).")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                Button("Done", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .keyboardShortcut(.defaultAction)
            }

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            Text("Add an instruction")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            MonoField(placeholder: "Short title (e.g. Cookie banners)", text: $newRuleTitle)
                            MonoField(placeholder: "Instruction (e.g. Always reject optional cookies)", text: $newRuleContent)
                            HStack {
                                Spacer()
                                Button("Add Instruction") {
                                    let input = CreateAgentMemoryInputModel(
                                        profileId: profileId,
                                        origin: "*",
                                        kind: .operatorRule,
                                        title: newRuleTitle.trimmingCharacters(in: .whitespacesAndNewlines),
                                        content: newRuleContent.trimmingCharacters(in: .whitespacesAndNewlines),
                                        triggerKeywords: nil
                                    )
                                    Task {
                                        if await model.createAgentMemory(input, profileId: profileId) {
                                            newRuleTitle = ""
                                            newRuleContent = ""
                                        }
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                .disabled(
                                    newRuleTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                        || newRuleContent.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                )
                            }
                        }
                    }

                    let memories = model.agentMemoryBank?.memories ?? []
                    if !memories.isEmpty {
                        Card {
                            VStack(alignment: .leading, spacing: 8) {
                                Text("Saved instructions (\(memories.count))")
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                ForEach(memories) { item in
                                    HStack(alignment: .top, spacing: 8) {
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(item.title)
                                                .font(.system(size: 12.5, weight: .medium))
                                                .foregroundStyle(Palette.text)
                                            Text(item.content)
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.textDim)
                                        }
                                        Spacer()
                                        Button {
                                            Task { await model.deleteAgentMemory(id: item.id, profileId: profileId) }
                                        } label: {
                                            Image(systemName: "trash")
                                                .font(.system(size: 11))
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                    .padding(8)
                                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                                }
                            }
                        }
                    }

                    CalmDisclosure(
                        title: "Advanced checks, step limits & memory sync",
                        detail: showAdvancedSync ? "Hide" : "Show",
                        isExpanded: $showAdvancedSync
                    ) {
                        VStack(alignment: .leading, spacing: 12) {
                            HStack(spacing: 12) {
                                FieldRow(label: "Max steps per run") {
                                    MonoField(placeholder: "24 (up to 200)", text: $options.maxStepsInput)
                                }
                                FieldRow(label: "Typing style") {
                                    Picker("Typing", selection: $options.inputRealismSelection) {
                                        Text("Default").tag("profile_default")
                                        Text("Natural human pace").tag("natural_seeded")
                                        Text("Instant").tag("instant")
                                    }
                                    .labelsHidden()
                                }
                            }

                            ProfileAgentInspectorView(
                                model: model,
                                profileId: profileId,
                                options: options
                            )
                        }
                        .padding(.top, 10)
                    }
                }
            }
        }
        .padding(20)
        .frame(width: 520, height: 520)
        .background(Palette.panel)
        .task {
            await model.loadAgentMemoryBank(profileId: profileId)
        }
    }
}
