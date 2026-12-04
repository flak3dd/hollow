//
//  AgentsView.swift
//  Hollow
//
//  Simplified Agents Hub — 3 Plain-English Tabs:
//  1. Activity (Needs You approvals, Running Now, Recent Runs)
//  2. Routines (Unified saved instructions, recorded steps, multi-profile runs & schedules)
//  3. Setup (1-click AI model picker, 1-click Claude Desktop & Cursor connect, collapsed Developer API)
//

import SwiftUI
import AppKit

// MARK: - Legacy Preset Model (Read-Only Migration Compatibility)

struct AgentPreset: Identifiable, Codable, Hashable, Sendable {
    var id = UUID()
    var name: String = ""
    var provider: AgentProvider = .browserUse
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

// MARK: - 3-Tab Simplified Agents Hub

enum AgentsStudioTab: String, CaseIterable, Hashable, Sendable {
    case activity
    case routines
    case setup

    var title: String {
        switch self {
        case .activity: "Activity"
        case .routines: "Routines"
        case .setup: "Setup"
        }
    }

    var icon: String {
        switch self {
        case .activity: "bolt.horizontal.circle"
        case .routines: "sparkles.rectangle.stack"
        case .setup: "slider.horizontal.3"
        }
    }
}

/// Target Routine passed into the unified Run Routine sheet.
struct RoutineRunTarget: Identifiable, Hashable {
    enum Source: Hashable {
        case prompt(name: String, prompt: String)
        case playbook(PlaybookSummaryView)
    }

    let id: String
    let name: String
    let source: Source
}

struct AgentsView: View {
    @Bindable var model: AppModel
    @State var studioTab: AgentsStudioTab
    /// Home folder whose Claude Desktop / Cursor configs the install buttons read and write.
    var installerHome: URL? = nil
    /// Shown until the server answers; render tests use it for demo rows.
    var seededClients: [MCPClientSeen] = []

    init(
        model: AppModel,
        initialStudioTab: AgentsStudioTab = .activity,
        installerHome: URL? = nil,
        seededClients: [MCPClientSeen] = []
    ) {
        self.model = model
        self._studioTab = State(initialValue: initialStudioTab)
        self.installerHome = installerHome
        self.seededClients = seededClients
    }

    // MARK: - Shared View State
    @State var mcpSeen: [MCPClientSeen] = []
    @State var installPlan: MCPClientInstaller.Plan?
    @State var installMessage: String?
    @State var installRefresh = 0
    @State var copiedField: String?
    @State var replayTaskTarget: AgentTaskView? = nil
    @State var quickAskProfileId: String? = nil
    @State var processReviewTarget: ProcessLogReviewTarget? = nil
    @State var selectedInspectorItem: UnifiedActivityItem? = nil
    @State var unifiedFilter: UnifiedActivityFilter = .all

    // MARK: - Routines Tab State
    @State var expandedPlaybookIds: Set<String> = []
    @State var runRoutineTarget: RoutineRunTarget? = nil
    @State var showNewRoutineSheet = false
    @State var newRoutineName = ""
    @State var newRoutinePrompt = ""
    @State var showStarterIdeas = true
    @State var showRecentPrompts = false
    @State var showTeamRunSheet = false
    @State var teamRunSeed: TeamRunSeedConfig? = nil
    @State var teamRunFilter: String = "all"
    @State var showNewWatcherSheet = false
    @State var watcherNameInput = ""
    @State var watcherKindInput = "standing_goal"
    @State var watcherTargetInput = ""
    @State var watcherGoalInput = ""
    @State var watcherProfileId: String? = nil

    // MARK: - Setup Tab State
    @State var selectedSetupProviderId: String = "ollama"
    @State var agentModelInput: String = "qwen2.5-vl:7b"
    @State var agentBaseUrlInput: String = "http://127.0.0.1:11434/v1"
    @State var agentApiKeyInput: String = ""
    @State var agentEndpointNameInput: String = "Local Ollama"
    @State var agentTimeoutSecsInput: String = "120"
    @State var agentContextWindowInput: String = "32768"
    @State var agentStructuredOutputs: Bool = true
    @State var agentVisionEnabled: Bool = true
    @State var agentCostInputPer1m: String = ""
    @State var agentCostOutputPer1m: String = ""
    @State var editingEndpointId: String? = nil
    @State var showAgentKey: Bool = false
    @State var showAdvancedModelSettings: Bool = false
    @State var showAddModelForm: Bool = false
    @State var showDeveloperApiSection: Bool = false
    @State var showMcpToolCatalog: Bool = false
    @FocusState var agentKeyFocused: Bool

    // MARK: - Developer API & Browser Use Cloud State (Tucked in Developer Disclosure)
    @State var tokenNameInput: String = ""
    @State var tokenRateLimitInput: String = "120"
    @State var tokenTtlDaysInput: String = "30"
    @State var tokenCapabilities = ScopedTokenCapabilitiesModel()
    @State var tokenAllowedProfiles: Set<String> = []

    @State var buConfig = BrowserUseConfig()
    @State var buApiKeyInput: String = ""
    @State var showApiKey: Bool = false
    @State var buTaskPrompt: String = "Navigate to https://news.ycombinator.com and summarize the top 3 stories"
    @State var isBuExecuting: Bool = false
    @State var buCurrentRun: BrowserUseRun?
    @State var buStatusText: String?
    @State var buPollingTask: Task<Void, Never>?
    @State var selectedRecipeTab: Int = 0
    @State var copiedBuResult: Bool = false
    @FocusState var buKeyFocused: Bool
    @FocusState var buTaskFocused: Bool

    @Environment(\.colorScheme) var colorScheme

    var hasConnectedModel: Bool {
        guard let cfg = model.agentConfig else { return false }
        return cfg.endpoints.contains {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    private var waitingApprovalCount: Int {
        let gatedTaskIds = Set(model.awaitingHumanTasks.map(\.id))
        let extraFillApprovals = model.pendingFillApprovals.filter { fill in
            guard let tid = fill.taskId else { return true }
            return !gatedTaskIds.contains(tid)
        }.count
        return gatedTaskIds.count + extraFillApprovals
    }

    private var liveRunCount: Int {
        let liveTasks = model.agentTasks.filter { $0.isLive && !$0.isAwaitingHuman }.count
        let liveBatches = model.fleetBatches.filter(\.isLive).count
        let liveSwarms = model.orchestrationRuns.filter(\.isLive).count
        return liveTasks + liveBatches + liveSwarms
    }

    var routineCount: Int {
        model.agentRecipes.count + model.savedPlaybooks.count + model.learnedSkills.count
    }

    private var pendingLayoutUpdateCount: Int {
        model.savedPlaybooks.reduce(0) { $0 + ($1.pendingHeals?.count ?? 0) }
    }

    private var studioTabItems: [SubnavTabItem<AgentsStudioTab>] {
        let activityBadge: String? = {
            if waitingApprovalCount > 0 { return "\(waitingApprovalCount) Needs You" }
            if liveRunCount > 0 { return "\(liveRunCount) Live" }
            return nil
        }()
        let activityTint: Color = waitingApprovalCount > 0 ? Palette.starting : Palette.live

        let routinesBadge: String? = {
            if pendingLayoutUpdateCount > 0 { return "\(pendingLayoutUpdateCount) Update" }
            if routineCount > 0 { return "\(routineCount)" }
            return nil
        }()
        let routinesTint: Color = pendingLayoutUpdateCount > 0 ? Palette.starting : Palette.accent

        let anyDesktopConnected = (mcpSeen.isEmpty ? seededClients : mcpSeen).contains(where: \.connected)
        let setupReady = hasConnectedModel || anyDesktopConnected
        return [
            SubnavTabItem(
                tab: .activity,
                title: AgentsStudioTab.activity.title,
                icon: AgentsStudioTab.activity.icon,
                badge: activityBadge,
                badgeTint: activityTint
            ),
            SubnavTabItem(
                tab: .routines,
                title: AgentsStudioTab.routines.title,
                icon: AgentsStudioTab.routines.icon,
                badge: routinesBadge,
                badgeTint: routinesTint
            ),
            SubnavTabItem(
                tab: .setup,
                title: AgentsStudioTab.setup.title,
                icon: AgentsStudioTab.setup.icon,
                badge: setupReady ? "Ready" : "Set up",
                badgeTint: setupReady ? Palette.live : Palette.starting
            ),
        ]
    }

    var body: some View {
        VStack(spacing: 0) {
            unifiedHubTopBar
            HairlineDivider()

            HStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        switch studioTab {
                        case .activity:
                            activityTabContent
                        case .routines:
                            routinesTabContent
                        case .setup:
                            setupTabContent
                        }
                    }
                    .frame(maxWidth: 960, alignment: .leading)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(24)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                if studioTab == .activity, let inspected = selectedInspectorItem {
                    Rectangle()
                        .fill(Palette.stroke)
                        .frame(width: 1)

                    UnifiedRunInspectorDrawer(
                        model: model,
                        item: inspected,
                        onSelectItem: { next in selectedInspectorItem = next },
                        onOpenFullReview: { sheetTarget in processReviewTarget = sheetTarget },
                        onClose: {
                            withAnimation(.easeOut(duration: 0.16)) {
                                selectedInspectorItem = nil
                            }
                        }
                    )
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
        }
        .background(Palette.base)
        .onAppear {
            if !model.agentRecipes.isEmpty || !model.savedPlaybooks.isEmpty {
                showStarterIdeas = false
            }
            if let requested = model.pendingAgentsStudioTab {
                studioTab = requested
                model.pendingAgentsStudioTab = nil
            }
            loadBuConfig()
            loadAgentConfig()
            if quickAskProfileId == nil {
                quickAskProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
            Task {
                await model.syncAgentTasksFromServer()
                await model.loadAgentsStudioData()
            }
        }
        .onChange(of: model.pendingAgentsStudioTab) { _, requested in
            guard let requested else { return }
            studioTab = requested
            model.pendingAgentsStudioTab = nil
        }
        .onDisappear {
            if isBuExecuting {
                buStatusText = "Monitoring paused while away from this screen."
                isBuExecuting = false
            }
            buPollingTask?.cancel()
            buPollingTask = nil
        }
        .sheet(item: $replayTaskTarget) { target in
            let pName = model.profiles.first(where: { $0.id == target.profileId })?.name ?? "Profile"
            TaskReplaySheet(
                task: target,
                profileName: pName,
                onDismiss: { replayTaskTarget = nil }
            )
        }
        .sheet(item: $runRoutineTarget) { target in
            RunRoutineSheet(
                model: model,
                target: target,
                defaultProfileId: model.selectedProfileId ?? model.profiles.first?.id,
                onStartedLiveRun: {
                    studioTab = .activity
                },
                onDismiss: { runRoutineTarget = nil }
            )
        }
        .sheet(isPresented: $showNewRoutineSheet) {
            newRoutineSheetContent
        }
        .sheet(isPresented: $showTeamRunSheet) {
            TeamRunLauncherSheet(
                model: model,
                initialSeed: teamRunSeed,
                onLaunched: { startedRun, openAfter in
                    showTeamRunSheet = false
                    teamRunSeed = nil
                    if openAfter {
                        processReviewTarget = .teamRun(startedRun)
                    }
                },
                onDismiss: {
                    showTeamRunSheet = false
                    teamRunSeed = nil
                }
            )
        }
        .sheet(isPresented: $showNewWatcherSheet) {
            newWatcherSheetContent
        }
        .modifier(ProcessLogReviewSheetModifier(model: model, target: $processReviewTarget))
        .sheet(item: Binding(
            get: { installPlan.map { IdentifiedPlan(plan: $0) } },
            set: { installPlan = $0?.plan }
        )) { item in
            installConfirmSheet(item.plan)
        }
        .task {
            while !Task.isCancelled {
                if let list = try? await model.server.api?.mcpClients() {
                    mcpSeen = list.clients
                }
                try? await Task.sleep(for: .seconds(30))
            }
        }
    }

    // MARK: - Single Unified 56pt Hub Top Bar

    private var unifiedHubTopBar: some View {
        HStack(spacing: 16) {
            Text("Agents")
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Palette.text)

            HStack(spacing: 2) {
                ForEach(Array(studioTabItems.enumerated()), id: \.offset) { _, item in
                    let selected = studioTab == item.tab
                    Button {
                        studioTab = item.tab
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: item.icon ?? "circle")
                                .font(.system(size: 11, weight: selected ? .semibold : .regular))
                                .foregroundStyle(selected ? Palette.accent : Palette.textFaint)
                            Text(item.title)
                                .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? Palette.text : Palette.textDim)
                            if let badge = item.badge {
                                Text(badge)
                                    .font(Typo.monoMicro.weight(.semibold))
                                    .monospacedDigit()
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1.5)
                                    .background(item.badgeTint.opacity(0.16))
                                    .foregroundStyle(Palette.readableInk(for: item.badgeTint, scheme: colorScheme))
                                    .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(
                                    selected
                                        ? AnyShapeStyle(
                                            LinearGradient(
                                                colors: [Palette.glassCardTop, Palette.glassCardBottom],
                                                startPoint: .top,
                                                endPoint: .bottom
                                            )
                                        )
                                        : AnyShapeStyle(Color.clear)
                                )
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .strokeBorder(selected ? Palette.strokeStrong : Color.clear, lineWidth: 1)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(3)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(Palette.inset)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )

            Color.clear
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
                .modifier(TitlebarDragModifier())

            switch studioTab {
            case .activity:
                if model.serverState.isRunning {
                    HStack(spacing: 8) {
                        Button {
                            teamRunSeed = TeamRunSeedConfig(
                                goal: "",
                                profileId: model.selectedProfileId ?? model.profiles.first?.id,
                                profileIds: Array(model.profiles.prefix(2).map(\.id))
                            )
                            showTeamRunSheet = true
                        } label: {
                            Label("Team Run…", systemImage: "person.3.sequence")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))

                        Button {
                            processReviewTarget = .auditStream
                        } label: {
                            Label("Audit Log", systemImage: "list.bullet.rectangle")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                        Button {
                            Task {
                                await model.syncAgentTasksFromServer()
                                await model.loadAgentsStudioData()
                            }
                        } label: {
                            Label("Refresh", systemImage: "arrow.clockwise")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                }
            case .routines:
                Button {
                    newRoutineName = ""
                    newRoutinePrompt = ""
                    showNewRoutineSheet = true
                } label: {
                    Label("New Routine", systemImage: "plus")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(!model.serverState.isRunning)
            case .setup:
                if hasConnectedModel {
                    Button {
                        Task { await model.checkAgentConfigHealth() }
                    } label: {
                        Label(model.checkingAgentHealth ? "Testing…" : "Test Connection", systemImage: "checkmark.circle")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                    .disabled(!model.serverState.isRunning || model.checkingAgentHealth)
                }
            }
        }
        .padding(.horizontal, 28)
        .frame(height: 56)
        .background(Palette.base)
    }

    // MARK: - Clean Plain-English Header (Retained for helper reference if needed)

    private var agentsHeader: some View {
        unifiedHubTopBar
    }

    private var headerSubtitle: String {
        switch studioTab {
        case .activity:
            "Approve paused steps, watch live browser tasks, and review recent runs across all profiles."
        case .routines:
            "Save instructions or recorded browser steps once, then run them on one profile, many profiles, or a schedule."
        case .setup:
            "Connect an AI model in one click, or let Claude Desktop and Cursor drive your Hollow profiles."
        }
    }

    // MARK: - Tab 1: Activity (Needs You + Running Now + Recent Runs)

    @ViewBuilder
    var activityTabContent: some View {
        if !model.serverState.isRunning {
            Card {
                HStack(spacing: 10) {
                    Image(systemName: "power.circle")
                        .font(.system(size: 16))
                        .foregroundStyle(Palette.textDim)
                    Text("Hollow's local background engine is stopped. Start it from Settings → Server to run AI tasks.")
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                    Spacer()
                }
            }
        } else if !hasConnectedModel && (mcpSeen.isEmpty && seededClients.isEmpty) {
            Card {
                HStack(spacing: 12) {
                    Image(systemName: "sparkles")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.accent)
                        .frame(width: 34, height: 34)
                        .background(Palette.accent.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                    VStack(alignment: .leading, spacing: 2) {
                        Text("Connect an AI model to get started")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("Choose Claude, OpenAI, OpenRouter, or a free local model on your Mac in Setup.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    Spacer()
                    Button {
                        studioTab = .setup
                    } label: {
                        Label("Set up AI →", systemImage: "arrow.right")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                }
            }
        }

        if !model.awaitingHumanTasks.isEmpty || !standaloneFillApprovals.isEmpty {
            needsYourApprovalSection
        }

        UnifiedActivityFeedView(
            model: model,
            filter: $unifiedFilter,
            selectedItem: $selectedInspectorItem,
            onLaunchTeamSheet: { seed in
                teamRunSeed = seed ?? TeamRunSeedConfig(
                    goal: "",
                    profileId: model.selectedProfileId ?? model.profiles.first?.id,
                    profileIds: Array(model.profiles.prefix(2).map(\.id))
                )
                showTeamRunSheet = true
            }
        )
    }

    private var standaloneFillApprovals: [PendingFillApprovalViewModel] {
        let gatedTaskIds = Set(model.awaitingHumanTasks.map(\.id))
        return model.pendingFillApprovals.filter { fill in
            guard let tid = fill.taskId else { return true }
            return !gatedTaskIds.contains(tid)
        }
    }

    private var runningTasks: [AgentTaskView] {
        model.agentTasks
            .filter { $0.isLive && !$0.isAwaitingHuman }
            .sorted { $0.updatedAt > $1.updatedAt }
    }

    private var liveBatches: [BatchViewModel] {
        model.fleetBatches.filter(\.isLive)
    }

    private var finishedTasks: [AgentTaskView] {
        model.agentTasks
            .filter { !$0.isLive }
            .sorted { $0.updatedAt > $1.updatedAt }
    }

    private var needsYourApprovalSection: some View {
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)
        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Needs Your Approval",
                trailing: "\(waitingApprovalCount)"
            )

            VStack(spacing: 10) {
                ForEach(model.awaitingHumanTasks) { task in
                    let pName = profileName(for: task.profileId)
                    let matchingFill = model.pendingFillApprovals.first(where: { $0.taskId == task.id })
                    let reason = task.pendingApproval?.label
                        ?? task.humanGate?.reason
                        ?? "Paused and waiting for your confirmation before continuing."

                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "hand.raised.fill")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(warnInk)
                                .padding(.top, 2)

                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 8) {
                                    Text(pName)
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: "Waiting for you", tint: Palette.starting)
                                    Text("Step \(max(1, task.steps.count))/\(task.effectiveMaxSteps)")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                }
                                Text(reason)
                                    .font(.system(size: 13))
                                    .foregroundStyle(Palette.text)
                                    .fixedSize(horizontal: false, vertical: true)
                                Text(task.task)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                            }
                            Spacer()
                        }

                        HStack(spacing: 8) {
                            if let fill = matchingFill, !fill.hardBlocked {
                                Button("Approve Fill") {
                                    let keys = fill.fields.filter(\.selectedByDefault).map(\.fieldKey)
                                    Task { _ = await model.approvePendingFill(fill, selectedFields: keys) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                            } else if task.pendingApproval != nil {
                                Button("Approve & Continue") {
                                    Task { await model.approveAgentTask(id: task.id) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                                if task.pendingApproval?.risk != "sensitive_read" {
                                    Button {
                                        Task { await model.setAgentTaskAutoApprove(id: task.id, enabled: true) }
                                    } label: {
                                        Label("Auto-Approve", systemImage: "bolt.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                }
                            } else {
                                Button("Continue") {
                                    Task { await model.resumeAgentTask(id: task.id) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                                if task.humanGate?.kind != "approval:sensitive_read" {
                                    Button {
                                        Task { await model.setAgentTaskAutoApprove(id: task.id, enabled: true) }
                                    } label: {
                                        Label("Auto-Approve", systemImage: "bolt.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                }
                            }

                            Button("Open Profile") {
                                model.openProfileAgent(profileId: task.profileId)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                            if task.isHeadless {
                                Button("Show Window") {
                                    Task { await model.openAgentProfileWindow(profileId: task.profileId) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }

                            Spacer()

                            Button("Stop") {
                                Task { await model.cancelAgentTask(id: task.id) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }
                    .padding(14)
                    .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Palette.starting.opacity(0.10)))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
                    )
                }

                ForEach(standaloneFillApprovals) { fill in
                    let pName = fill.profileId.map { profileName(for: $0) } ?? "Profile"
                    HStack(spacing: 12) {
                        Image(systemName: "creditcard.and.123")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(warnInk)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(pName) · Fill \(fill.presetLabel)")
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Text("\(fill.presetSummary) on \(fill.origin)")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        Spacer()
                        if !fill.hardBlocked {
                            Button("Approve Fill") {
                                let keys = fill.fields.filter(\.selectedByDefault).map(\.fieldKey)
                                Task { _ = await model.approvePendingFill(fill, selectedFields: keys) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                        }
                        Button("Decline") {
                            Task { await model.rejectPendingFill(fill) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                    .padding(14)
                    .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Palette.starting.opacity(0.10)))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
                    )
                }
            }
        }
    }

    private var runningNowSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Running Now", trailing: "\(liveRunCount)")
            Card {
                VStack(spacing: 10) {
                    ForEach(runningTasks) { task in
                        let pName = profileName(for: task.profileId)
                        let latestNote = task.steps.last?.action.thought
                            ?? task.steps.last?.outcome
                            ?? "Working on task…"
                        HStack(spacing: 10) {
                            StatusDot(color: Palette.live, size: 7, glow: true)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(pName)
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    Text("· Step \(max(1, task.steps.count))/\(task.effectiveMaxSteps)")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                                    if let skills = task.matchedSkills, !skills.isEmpty {
                                        PillBadge(text: "Skill", tint: Palette.accent)
                                    }
                                    if task.isHeadless {
                                        PillBadge(text: "Headless", tint: Palette.accent)
                                    }
                                }
                                Text(latestNote)
                                    .font(.system(size: 12.5))
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                                if let ledger = task.ledger, ledger.hasEntries {
                                    Text(ledgerSummaryLine(ledger))
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textFaint)
                                        .lineLimit(1)
                                }
                            }
                            Spacer()
                            Menu {
                                Button("+15 steps (to \(min(200, task.effectiveMaxSteps + 15)))") {
                                    Task {
                                        await model.setAgentTaskMaxSteps(
                                            id: task.id,
                                            maxSteps: min(200, task.effectiveMaxSteps + 15)
                                        )
                                    }
                                }
                                Divider()
                                ForEach([24, 40, 75, 120, 200], id: \.self) { cap in
                                    Button("\(cap == task.effectiveMaxSteps ? "✓ " : "")\(cap) steps") {
                                        Task { await model.setAgentTaskMaxSteps(id: task.id, maxSteps: cap) }
                                    }
                                }
                            } label: {
                                Text("Steps: \(task.effectiveMaxSteps)")
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(Palette.textDim)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 5)
                                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel))
                                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                            }
                            .menuStyle(.borderlessButton)
                            .fixedSize()

                            Button {
                                Task {
                                    await model.setAgentTaskAutoApprove(
                                        id: task.id,
                                        enabled: !task.isAutoApproveEnabled
                                    )
                                }
                            } label: {
                                Label(
                                    task.isAutoApproveEnabled ? "Auto-Approve ON" : "Auto-Approve",
                                    systemImage: task.isAutoApproveEnabled ? "bolt.fill" : "bolt"
                                )
                            }
                            .buttonStyle(
                                SlabButtonStyle(
                                    tint: task.isAutoApproveEnabled ? Palette.live : Palette.textDim,
                                    filled: task.isAutoApproveEnabled,
                                    compact: true
                                )
                            )

                            Button("Open Profile") {
                                model.openProfileAgent(profileId: task.profileId)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                            if task.isHeadless {
                                Button("Show Window") {
                                    Task { await model.openAgentProfileWindow(profileId: task.profileId) }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }

                            Button("Take Over") {
                                Task {
                                    await model.takeoverAgentTask(id: task.id)
                                    model.openProfileAgent(profileId: task.profileId)
                                }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))

                            Button("Stop") {
                                Task { await model.cancelAgentTask(id: task.id) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    }

                    ForEach(liveBatches) { batch in
                        HStack(spacing: 10) {
                            StatusDot(color: Palette.live, size: 7, glow: true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(batch.name)
                                    .font(.system(size: 13.5, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Text("Running across \(batch.partitions.count) profiles · \(batch.succeededCount) completed")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer()
                            Button("Stop All") {
                                Task { await model.cancelFleetBatch(id: batch.id) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    }
                }
            }
        }
    }

    private var recentRunsSection: some View {
        let completedBatches = model.fleetBatches.filter { !$0.isLive }
        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Recent Runs",
                trailing: finishedTasks.isEmpty ? nil : "\(finishedTasks.count)"
            )
            Card {
                if finishedTasks.isEmpty && completedBatches.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack(spacing: 10) {
                            Image(systemName: "sparkles.rectangle.stack")
                                .font(.system(size: 15))
                                .foregroundStyle(Palette.textFaint)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("No runs yet")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(Palette.text)
                                Text("Open any profile from the sidebar and type what you want Hollow to do in plain English.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }

                        if !model.profiles.isEmpty {
                            HStack(spacing: 8) {
                                Picker("Profile", selection: $quickAskProfileId) {
                                    ForEach(model.profiles) { p in
                                        Text(p.name).tag(String?.some(p.id))
                                    }
                                }
                                .labelsHidden()
                                .frame(maxWidth: 220)

                                Button {
                                    if let pid = quickAskProfileId ?? model.profiles.first?.id {
                                        model.openProfileAgent(profileId: pid)
                                    }
                                } label: {
                                    Label("Ask in Profile →", systemImage: "arrow.right")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))

                                Button {
                                    studioTab = .routines
                                } label: {
                                    Text("Browse Starter Ideas")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                        }
                    }
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(finishedTasks.prefix(25).enumerated()), id: \.element.id) { idx, task in
                            recentTaskRow(task, isLast: idx == min(finishedTasks.count, 25) - 1 && completedBatches.isEmpty)
                        }
                        ForEach(Array(completedBatches.prefix(10).enumerated()), id: \.element.id) { idx, batch in
                            HStack(spacing: 10) {
                                Image(systemName: batch.failedCount == 0 ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                                    .font(.system(size: 13))
                                    .foregroundStyle(batch.failedCount == 0 ? Palette.live : Palette.failed)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(batch.name) · Multi-profile run")
                                        .font(.system(size: 13, weight: .medium))
                                        .foregroundStyle(Palette.text)
                                    Text("\(batch.succeededCount) of \(batch.partitions.count) profiles succeeded")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                }
                                Spacer()
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .overlay(alignment: .bottom) {
                                if idx < min(completedBatches.count, 10) - 1 {
                                    Rectangle().fill(Palette.stroke).frame(height: 0.5)
                                }
                            }
                        }
                    }
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
        }
    }

    private func recentTaskRow(_ task: AgentTaskView, isLast: Bool) -> some View {
        let pName = profileName(for: task.profileId)
        let isErr = task.isFailed || (task.error != nil && !(task.error ?? "").isEmpty)
        let outcome = task.errorMessage ?? task.error ?? task.result ?? task.task
        let stepCount = task.steps.count

        return HStack(spacing: 10) {
            Button {
                model.openProfileAgent(profileId: task.profileId, prompt: task.task)
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: isErr ? "exclamationmark.circle.fill" : "checkmark.circle.fill")
                        .font(.system(size: 13))
                        .foregroundStyle(isErr ? Palette.failed : Palette.live)

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(pName)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(Palette.text)
                                .lineLimit(1)
                            if stepCount > 0 {
                                Text("· \(stepCount) step\(stepCount == 1 ? "" : "s")")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            if task.isHeadless {
                                PillBadge(text: "Headless", tint: Palette.textDim)
                            }
                        }
                        Text(task.task)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        if outcome != task.task {
                            Text(outcome)
                                .font(Typo.small)
                                .foregroundStyle(isErr ? Palette.failed : Palette.textDim)
                                .lineLimit(1)
                        }
                        if let ledger = task.ledger, ledger.hasEntries {
                            Text(ledgerSummaryLine(ledger))
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 8)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if !task.steps.isEmpty {
                Button("Steps") {
                    replayTaskTarget = task
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            if isErr && !task.steps.isEmpty {
                Button("Resume") {
                    Task { await model.continueAgentTask(id: task.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                .help("Resume from durable task ledger & DAG checkpoint")
            }

            Button("Save as Routine") {
                newRoutineName = String(task.task.prefix(48))
                newRoutinePrompt = task.task
                showNewRoutineSheet = true
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

            Button("Run Again") {
                runRoutineTarget = RoutineRunTarget(
                    id: "rerun-\(task.id)",
                    name: String(task.task.prefix(44)),
                    source: .prompt(name: String(task.task.prefix(44)), prompt: task.task)
                )
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .overlay(alignment: .bottom) {
            if !isLast {
                Rectangle().fill(Palette.stroke).frame(height: 0.5)
            }
        }
    }

    func profileName(for profileId: String) -> String {
        model.profiles.first(where: { $0.id == profileId })?.name
            ?? (String(profileId.prefix(8)) + "…")
    }

    private func ledgerSummaryLine(_ ledger: TaskLedgerModel) -> String {
        var parts: [String] = []
        if !ledger.done.isEmpty {
            parts.append("Done: \(ledger.done.count)")
        }
        if let nextItem = ledger.next.first {
            parts.append("Next: \(nextItem)")
        }
        if !ledger.blocked.isEmpty {
            parts.append("Blocked: \(ledger.blocked.count)")
        }
        return parts.joined(separator: " · ")
    }

    private var filteredTeamRuns: [OrchestrationRunModel] {
        switch teamRunFilter {
        case "live": return model.orchestrationRuns.filter(\.isLive)
        case "done": return model.orchestrationRuns.filter { $0.state == "done" }
        case "attention": return model.orchestrationRuns.filter { !$0.isLive && $0.state != "done" }
        default: return model.orchestrationRuns
        }
    }

    private var multiAgentRunsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                SectionLabel(
                    text: "Multi-Agent Team Runs",
                    trailing: model.orchestrationRuns.isEmpty ? nil : "\(model.orchestrationRuns.count)"
                )
                if model.orchestrationRuns.count > 1 {
                    ForEach([("all", "All"), ("live", "Live"), ("done", "Converged"), ("attention", "Other")], id: \.0) { key, title in
                        let sel = teamRunFilter == key
                        Button(title) { teamRunFilter = key }
                            .buttonStyle(SlabButtonStyle(tint: sel ? Palette.accent : Palette.textDim, filled: sel, compact: true))
                    }
                }
                Spacer()
                if model.serverState.isRunning && !model.orchestrationRuns.isEmpty {
                    Button {
                        teamRunSeed = TeamRunSeedConfig(
                            goal: "",
                            profileId: model.selectedProfileId ?? model.profiles.first?.id,
                            profileIds: Array(model.profiles.prefix(2).map(\.id))
                        )
                        showTeamRunSheet = true
                    } label: {
                        Label("New Team Run…", systemImage: "plus")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
            }
            Card {
                if model.orchestrationRuns.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 10) {
                            Image(systemName: "person.3.sequence")
                                .font(.system(size: 14))
                                .foregroundStyle(Palette.accent)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Launch a Specialized Multi-Agent Team")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(Palette.text)
                                Text("Choose Pipeline DAG, Parallel Multi-Profile fan-out, Adversarial Debate, or Research & Verify over a lease-fenced blackboard.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer()
                            Button {
                                teamRunSeed = TeamRunSeedConfig(
                                    goal: "",
                                    profileId: model.selectedProfileId ?? model.profiles.first?.id,
                                    profileIds: Array(model.profiles.prefix(2).map(\.id))
                                )
                                showTeamRunSheet = true
                            } label: {
                                Label("Team Studio…", systemImage: "plus")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(!model.serverState.isRunning)
                        }
                        if model.serverState.isRunning {
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 8) {
                                    ForEach(TeamRunStarterTemplate.presets) { preset in
                                        Button {
                                            var seeded = preset.seed
                                            seeded.profileId = model.selectedProfileId ?? model.profiles.first?.id
                                            seeded.profileIds = Array(model.profiles.prefix(2).map(\.id))
                                            teamRunSeed = seeded
                                            showTeamRunSheet = true
                                        } label: {
                                            Label(preset.title, systemImage: preset.icon)
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                    }
                                }
                            }
                        }
                    }
                } else {
                    VStack(spacing: 10) {
                        ForEach(filteredTeamRuns.prefix(8)) { run in
                            teamRunRowCard(run)
                        }
                    }
                }
            }
        }
    }

    private func teamRunRowCard(_ run: OrchestrationRunModel) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                Button {
                    processReviewTarget = .teamRun(run)
                } label: {
                    HStack(alignment: .top, spacing: 10) {
                        StatusDot(
                            color: run.isLive ? Palette.live : (run.state == "done" ? Palette.live : Palette.starting),
                            size: 7,
                            glow: run.isLive
                        )
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                Text(run.goal)
                                    .font(.system(size: 13.5, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                    .lineLimit(1)
                                PillBadge(
                                    text: run.isLive ? "Running" : (run.state == "done" ? "Converged" : run.state.replacingOccurrences(of: "_", with: " ")),
                                    tint: run.isLive || run.state == "done" ? Palette.live : Palette.starting
                                )
                                PillBadge(
                                    text: run.inferredTopology.title,
                                    tint: Palette.accent
                                )
                                PillBadge(
                                    text: "Iter \(run.iterationsUsed)/\(run.maxIterations)",
                                    tint: Palette.textDim
                                )
                                if !run.arbiterNotes.isEmpty {
                                    PillBadge(
                                        text: "\(run.arbiterNotes.count) Arbiter",
                                        tint: Palette.starting
                                    )
                                }
                            }
                            if let summary = run.finalResult ?? run.artifacts.last?.summary {
                                Text(summary.components(separatedBy: "\n").first ?? summary)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(2)
                            }
                        }
                        Spacer(minLength: 4)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Button {
                    processReviewTarget = .teamRun(run)
                } label: {
                    Label("Workbench", systemImage: "slider.horizontal.below.square.and.square.filled")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: run.isLive, compact: true))

                Button {
                    teamRunSeed = TeamRunSeedConfig(
                        goal: run.goal,
                        doneCriteria: run.doneCriteria,
                        topology: run.inferredTopology,
                        profileId: run.profileId ?? model.selectedProfileId ?? model.profiles.first?.id,
                        profileIds: Array(model.profiles.prefix(2).map(\.id)),
                        executeBrowser: !run.allDispatchedBrowserTasks.isEmpty,
                        maxIterations: run.maxIterations,
                        maxTokens: run.maxTokens
                    )
                    showTeamRunSheet = true
                } label: {
                    Label("Re-run", systemImage: "arrow.counterclockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .disabled(!model.serverState.isRunning)

                if run.isLive {
                    Button("Stop") {
                        Task { await model.cancelMultiAgentRun(id: run.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                } else {
                    Button {
                        Task { await model.deleteMultiAgentRun(id: run.id) }
                    } label: {
                        Image(systemName: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    .help("Delete team run")
                }
            }

            TeamRunPipelineStrip(run: run, compact: true)
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
    }

    private var automationAuditSummarySection: some View {
        let relevant = model.agentActivityLogs.filter {
            ["orchestrator", "proactive", "schedule"].contains($0.source)
        }
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(
                    text: "Automation & Process Audit Log",
                    trailing: relevant.isEmpty ? nil : "\(relevant.count)"
                )
                Spacer()
                Button {
                    processReviewTarget = .auditStream
                } label: {
                    Label("Inspect Full Audit Log…", systemImage: "doc.text.magnifyingglass")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
            Card {
                if relevant.isEmpty {
                    Text("Structured events for Multi-Agent Team Runs, Standing Watchers, and Schedules appear here automatically.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 6) {
                        ForEach(relevant.prefix(6)) { ev in
                            HStack(spacing: 8) {
                                PillBadge(text: ev.source, tint: ev.source == "orchestrator" ? Palette.accent : (ev.source == "proactive" ? Palette.live : Palette.starting))
                                Text(ev.action)
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(Palette.text)
                                Text(ev.detail ?? "")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                                Spacer()
                                Text(ev.createdAt)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .padding(8)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }



    var newWatcherSheetContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New Standing Watcher")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(Palette.text)
            Text("Run a goal automatically when a watched file changes, a page crosses a condition, an event arrives, or on a standing check — capped by your daily auto-run limit.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Name")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    TextField("e.g. Restock Monitor", text: $watcherNameInput)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 6) {
                    Text("Trigger Type")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    Picker("Trigger", selection: $watcherKindInput) {
                        Text("Standing Goal").tag("standing_goal")
                        Text("Page Monitor").tag("url_threshold")
                        Text("Watched File").tag("file_changed")
                        Text("Event / Webhook").tag("webhook_event")
                    }
                    .labelsHidden()
                }
            }

            if !model.profiles.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Browser Profile")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    Picker("Profile", selection: $watcherProfileId) {
                        ForEach(model.profiles) { p in
                            Text(p.name).tag(String?.some(p.id))
                        }
                    }
                    .labelsHidden()
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text(watcherKindInput == "file_changed" ? "File Path to Watch" : (watcherKindInput == "webhook_event" ? "Event Name" : "Target URL (optional)"))
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                TextField(watcherKindInput == "file_changed" ? "/Users/you/Downloads/leads.csv" : "https://example.com", text: $watcherTargetInput)
                    .textFieldStyle(.roundedBorder)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("What Hollow Should Do")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                TextField("e.g. Check whether stock returned and summarize availability", text: $watcherGoalInput)
                    .textFieldStyle(.roundedBorder)
            }

            HStack {
                Button("Cancel") {
                    showNewWatcherSheet = false
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                Spacer()
                Button("Save Watcher") {
                    guard let pid = watcherProfileId ?? model.profiles.first?.id else { return }
                    let name = watcherNameInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    let kind = watcherKindInput
                    let target = watcherTargetInput
                    let goal = watcherGoalInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    showNewWatcherSheet = false
                    watcherNameInput = ""
                    watcherGoalInput = ""
                    Task {
                        await model.createStandingWatcher(
                            name: name,
                            profileId: pid,
                            kind: kind,
                            targetOrPath: target,
                            goalTemplate: goal
                        )
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(
                    watcherNameInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || watcherGoalInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || model.profiles.isEmpty
                )
            }
        }
        .padding(20)
        .frame(width: 500)
        .background(Palette.surface)
    }

    // MARK: - Shared Formatting & Persistence Helpers

    func capToggle(_ label: String, isOn: Binding<Bool>) -> some View {
        Toggle(label, isOn: isOn)
            .toggleStyle(.switch)
            .font(Typo.body)
            .foregroundStyle(Palette.textDim)
            .controlSize(.small)
    }

    func row(_ label: String, _ value: String, tint: Color = Palette.textDim) -> some View {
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

    func configSnippet(title: String, subtitle: String, content: String, id: String) -> some View {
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

    func escapedStringLiteral(_ value: String) -> String {
        value
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "\r", with: "\\r")
            .replacingOccurrences(of: "\n", with: "\\n")
    }

    func shellSingleQuoted(_ value: String) -> String {
        "'\(value.replacingOccurrences(of: "'", with: "'\\''"))'"
    }

    var buConfigURL: URL {
        model.server.dataRoot.appending(path: "browser-use-config.json")
    }

    func ensureDataRoot() {
        try? FileManager.default.createDirectory(
            at: model.server.dataRoot,
            withIntermediateDirectories: true
        )
    }

    func loadBuConfig() {
        let isIsolatedTempRoot = model.server.dataRoot.standardizedFileURL.path
            .hasPrefix(FileManager.default.temporaryDirectory.standardizedFileURL.path)
        var loaded = BrowserUseConfig()
        var migratedLegacyPlaintext = false
        if let data = try? Data(contentsOf: buConfigURL),
           let decoded = try? JSONDecoder().decode(BrowserUseConfig.self, from: data) {
            loaded = decoded
            if !isIsolatedTempRoot, !decoded.apiKey.isEmpty {
                if BrowserUseKeychain.save(decoded.apiKey) {
                    migratedLegacyPlaintext = true
                }
            }
        }
        if !isIsolatedTempRoot, let keychainKey = BrowserUseKeychain.load(), !keychainKey.isEmpty {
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

    func saveBuConfig() {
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

    // MARK: - 70-Tool MCP Catalog (Verified by WireContractTests)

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
        ("list_proxies", "List configured proxies"),
        ("get_proxy", "Read one proxy's config"),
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
        ("test_proxy", "Run a multi-stage live proxy probe"),
        ("profile_coherence_audit", "Run the 4-Pillar, 10-Gate Coherence Audit"),
        ("profile_coherence_fix", "Auto-repair profile coherence & hygiene settings"),
        ("profile_coherence_history", "List persisted coherence audit history"),
        ("profile_purge_waf_cookies", "Purge stale WAF clearance cookies selectively"),
        ("inspect_cookies", "Grade a cookie jar (A–D) before import"),
        ("set_profile_lifecycle", "Update profile lifecycle state or cooldown"),
    ]
}
