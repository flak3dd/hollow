//
//  AgentsView.swift
//  Hollow
//
//  Agents hub shell (#10 IA Consolidation): persistent Studio Summary Strip,
//  connection & token/spend telemetry, Tasks & Workspaces (with deterministic
//  Step Replay Viewer), Saved Prompts, shared helpers, and the 70-tool MCP catalog.
//  Studio panes live in:
//  - `AgentsStudios+Providers.swift`
//  - `AgentsStudios+PlaybooksVault.swift`
//  - `AgentsStudios+FleetIntegrations.swift`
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

enum AgentsStudioTab: String, CaseIterable, Hashable, Sendable {
    case providers
    case tasks
    case playbooks
    case vault
    case fleet

    var title: String {
        switch self {
        case .providers: "Providers & Cloud"
        case .tasks: "Tasks & Workspaces"
        case .playbooks: "Playbooks & Heals"
        case .vault: "Vault & Tokens"
        case .fleet: "Batches, Schedules & MCP"
        }
    }

    var icon: String {
        switch self {
        case .providers: "brain.head.profile"
        case .tasks: "bolt.horizontal.circle"
        case .playbooks: "play.square.stack"
        case .vault: "lock.shield"
        case .fleet: "square.stack.3d.up"
        }
    }
}

// MARK: - View

struct AgentsView: View {
    @Bindable var model: AppModel
    @State var studioTab: AgentsStudioTab

    init(model: AppModel, initialStudioTab: AgentsStudioTab = .providers) {
        self.model = model
        self._studioTab = State(initialValue: initialStudioTab)
    }

    @State var presets: [AgentPreset] = []
    @State var selectedPresetId: UUID?
    @State var showingDeleteConfirm = false
    @State var copiedField: String?
    @State var showQuickConnectSheet = false
    @State var replayTaskTarget: AgentTaskView? = nil

    // MARK: - Playbooks & Heals Studio State
    @State var playbookRunProfileId: String? = nil
    @State var expandedPlaybookIds: Set<String> = []
    @State var studioPlaybookParams: [String: [String: String]] = [:]

    // MARK: - Vault Studio State
    @State var vaultEditingId: String? = nil
    @State var vaultAliasInput: String = ""
    @State var vaultPrimaryOriginInput: String = "https://"
    @State var vaultAllowedOriginsCsv: String = ""
    @State var vaultAllowNonPassword: Bool = false
    @State var vaultUsernameInput: String = ""
    @State var vaultPasswordInput: String = ""
    @State var vaultTotpInput: String = ""
    @State var vaultTokenInput: String = ""

    // MARK: - Scoped Tokens Studio State
    @State var tokenNameInput: String = ""
    @State var tokenRateLimitInput: String = "120"
    @State var tokenTtlDaysInput: String = "30"
    @State var tokenCapabilities = ScopedTokenCapabilitiesModel()
    @State var tokenAllowedProfiles: Set<String> = []

    // MARK: - Fleet Batches & Schedules Studio State
    @State var batchNameInput: String = "Fleet Run"
    @State var batchSelectedProfiles: Set<String> = []
    @State var batchWorkloadKind: String = "task"
    @State var batchTaskPrompt: String = ""
    @State var batchPlaybookId: String? = nil
    @State var batchConcurrency: Int = 2
    @State var batchEnforceUniqueIp: Bool = true
    @State var batchStopOnComplete: Bool = true

    @State var scheduleNameInput: String = ""
    @State var scheduleProfileId: String? = nil
    @State var scheduleTaskInput: String = ""
    @State var scheduleMode: String = "cron"
    @State var scheduleCronInput: String = "hourly"
    @State var scheduleIntervalMinsInput: String = "60"
    @State var scheduleJitterSecsInput: String = "45"

    // MARK: - Browser Use Cloud (bu-ultra) State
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

    // MARK: - Local agent state
    @State var agentModelInput: String = ""
    @State var agentBaseUrlInput: String = ""
    @State var agentApiKeyInput: String = ""
    @State var agentEndpointNameInput: String = ""
    @State var agentTimeoutSecsInput: String = "120"
    @State var agentContextWindowInput: String = "32768"
    @State var agentStructuredOutputs: Bool = true
    @State var agentVisionEnabled: Bool = false
    @State var agentCostInputPer1m: String = ""
    @State var agentCostOutputPer1m: String = ""
    @State var editingEndpointId: String? = nil
    @State var showAgentKey: Bool = false
    @State var recipeApplyProfileId: String?
    @State var recipeCopiedHint = false
    @FocusState var agentKeyFocused: Bool
    @FocusState var buKeyFocused: Bool
    @FocusState var buTaskFocused: Bool

    var selectedPreset: Binding<AgentPreset>? {
        guard let id = selectedPresetId,
              let index = presets.firstIndex(where: { $0.id == id }) else { return nil }
        return $presets[index]
    }

    private var studioTabItems: [SubnavTabItem<AgentsStudioTab>] {
        let liveTasks = model.agentTasks.filter(\.isLive).count
        let gatedTasks = model.awaitingHumanTasks.count
        let healCount = model.savedPlaybooks.reduce(0) { $0 + ($1.pendingHeals?.count ?? 0) }
        return [
            SubnavTabItem(tab: .providers, title: AgentsStudioTab.providers.title, icon: AgentsStudioTab.providers.icon),
            SubnavTabItem(
                tab: .tasks,
                title: AgentsStudioTab.tasks.title,
                icon: AgentsStudioTab.tasks.icon,
                badge: gatedTasks > 0
                    ? "\(gatedTasks) REVIEW"
                    : (liveTasks > 0 ? "\(liveTasks) LIVE" : (model.agentTasks.isEmpty ? nil : "\(model.agentTasks.count)")),
                badgeTint: gatedTasks > 0 ? Palette.starting : (liveTasks > 0 ? Palette.live : Palette.textDim)
            ),
            SubnavTabItem(
                tab: .playbooks,
                title: AgentsStudioTab.playbooks.title,
                icon: AgentsStudioTab.playbooks.icon,
                badge: healCount > 0 ? "\(healCount) HEAL" : (model.savedPlaybooks.isEmpty ? nil : "\(model.savedPlaybooks.count)"),
                badgeTint: healCount > 0 ? Palette.starting : Palette.accent
            ),
            SubnavTabItem(
                tab: .vault,
                title: AgentsStudioTab.vault.title,
                icon: AgentsStudioTab.vault.icon,
                badge: model.vaultSecretChips.isEmpty ? nil : "\(model.vaultSecretChips.count)",
                badgeTint: Palette.accent
            ),
            SubnavTabItem(
                tab: .fleet,
                title: AgentsStudioTab.fleet.title,
                icon: AgentsStudioTab.fleet.icon,
                badge: model.fleetBatches.contains(where: \.isLive) ? "RUNNING" : nil,
                badgeTint: Palette.live
            ),
        ]
    }

    var body: some View {
        VStack(spacing: 0) {
            SubnavTabBar(items: studioTabItems, selection: $studioTab)

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    headline

                    studioSummaryStrip

                    connectionCard

                    switch studioTab {
                    case .providers:
                        localAgentCard
                        browserUseUltraCard
                        presetsSection
                    case .tasks:
                        taskHistorySection
                        promptHistorySection
                    case .playbooks:
                        playbooksStudioSection
                    case .vault:
                        vaultStudioSection
                        scopedTokensSection
                    case .fleet:
                        fleetBatchesSection
                        schedulesSection
                        mcpConfigCard
                        httpConfigCard
                    }
                }
                .frame(maxWidth: 1040, alignment: .leading)
                .frame(maxWidth: .infinity, alignment: .center)
                .padding(18)
            }
        }
        .onAppear {
            loadPresets()
            loadBuConfig()
            loadAgentConfig()
            if recipeApplyProfileId == nil {
                recipeApplyProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
            if playbookRunProfileId == nil {
                playbookRunProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
            if scheduleProfileId == nil {
                scheduleProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
            Task {
                await model.syncAgentTasksFromServer()
                await model.loadAgentsStudioData()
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
        .sheet(isPresented: $showQuickConnectSheet) {
            QuickConnectModelSheet(
                model: model,
                onConnected: { applyAgentConfigToForm() },
                onDismiss: {
                    showQuickConnectSheet = false
                    applyAgentConfigToForm()
                }
            )
        }
        .sheet(item: $replayTaskTarget) { target in
            let pName = model.profiles.first(where: { $0.id == target.profileId })?.name ?? "Profile"
            TaskReplaySheet(
                task: target,
                profileName: pName,
                onDismiss: { replayTaskTarget = nil }
            )
        }
    }

    // MARK: - Headline & Persistent Studio Summary Strip (#10)

    private var headline: some View {
        HStack(spacing: 12) {
            Image(systemName: "brain.head.profile")
                .font(.system(size: 22))
                .foregroundStyle(Palette.accent)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text("Agents Studio")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    if model.isAgentSSEConnected {
                        PillBadge(text: "SSE STREAM LIVE", tint: Palette.live)
                    }
                }
                Text("Manage local & cloud model providers, inspect live tasks & replays, curate playbooks, seal Vault handles, and orchestrate fleet runs.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
            if model.serverState.isRunning {
                Button {
                    showQuickConnectSheet = true
                } label: {
                    Label("Quick Connect Model…", systemImage: "bolt.horizontal.circle.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            }
        }
    }

    private var studioSummaryStrip: some View {
        let activeModel = (model.agentConfig?.model.isEmpty == false) ? (model.agentConfig?.model ?? "Unset") : "Unconfigured"
        let liveCount = model.agentTasks.filter(\.isLive).count
        let healCount = model.savedPlaybooks.reduce(0) { $0 + ($1.pendingHeals?.count ?? 0) }
        let activeSchedules = model.agentSchedules.filter(\.active).count
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                summaryChip(
                    tab: .providers,
                    icon: "cpu",
                    label: "MODEL",
                    value: activeModel,
                    tint: activeModel == "Unconfigured" ? Palette.starting : Palette.accent
                )
                summaryChip(
                    tab: .tasks,
                    icon: "bolt.horizontal.circle",
                    label: "TASKS",
                    value: liveCount > 0 ? "\(liveCount) live · \(model.agentTasks.count) total" : "\(model.agentTasks.count) recorded",
                    tint: liveCount > 0 ? Palette.live : Palette.textDim
                )
                summaryChip(
                    tab: .playbooks,
                    icon: "play.square.stack",
                    label: "PLAYBOOKS",
                    value: healCount > 0 ? "\(model.savedPlaybooks.count) · \(healCount) heal" : "\(model.savedPlaybooks.count) saved",
                    tint: healCount > 0 ? Palette.starting : Palette.accent
                )
                summaryChip(
                    tab: .vault,
                    icon: "lock.shield",
                    label: "VAULT",
                    value: "\(model.vaultSecretChips.count) secrets · \(model.scopedTokens.count) tokens",
                    tint: Palette.accent
                )
                summaryChip(
                    tab: .fleet,
                    icon: "calendar.badge.clock",
                    label: "FLEET",
                    value: "\(model.fleetBatches.count) batches · \(activeSchedules) active sched",
                    tint: Palette.textDim
                )
            }
        }
    }

    private func summaryChip(
        tab: AgentsStudioTab,
        icon: String,
        label: String,
        value: String,
        tint: Color
    ) -> some View {
        let isSelected = studioTab == tab
        return Button {
            studioTab = tab
        } label: {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(tint)
                Text(label)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
                Text(value)
                    .font(Typo.monoSmall.weight(.semibold))
                    .foregroundStyle(Palette.text)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(isSelected ? Palette.accent.opacity(0.14) : Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(isSelected ? Palette.accent.opacity(0.55) : Palette.stroke, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    // MARK: - Connection & Budget Telemetry (#6)

    private var connectionCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Local connection & token telemetry")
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
                            value: model.isAgentSSEConnected ? "Online · SSE" : "Online",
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
                            value: "\(Self.mcpTools.count) tools",
                            detail: "hollow-mcp stdio",
                            tint: Palette.accent
                        )
                        let totalTok = model.agentBudget?.totalTokens ?? 0
                        let estUsd = model.agentBudget?.estimatedCostUsd ?? 0.0
                        MetricTile(
                            icon: "gauge.with.dots.needle.33percent",
                            label: "Session Usage",
                            value: totalTok > 0 ? "\(totalTok) tok" : "0 tok",
                            detail: estUsd > 0 ? String(format: "$%.4f est. spend", estUsd) : "$0.00 local / idle",
                            tint: Palette.live
                        )
                    }
                    if let b = model.agentBudget {
                        HStack(spacing: 8) {
                            PillBadge(
                                text: "TASKS \(b.activeTasks)/\(b.maxConcurrentTasks)",
                                tint: b.activeTasks > 0 ? Palette.live : Palette.textDim
                            )
                            PillBadge(
                                text: "SESSIONS \(b.openSessions)/\(b.maxConcurrentSessions)",
                                tint: b.openSessions > 0 ? Palette.accent : Palette.textDim
                            )
                            PillBadge(
                                text: "BATCH \(b.batchConcurrency)/\(b.batchConcurrencyMax)",
                                tint: Palette.textDim
                            )
                            if let doneCnt = b.completedTasks, let failCnt = b.failedTasks, (doneCnt + failCnt) > 0 {
                                PillBadge(
                                    text: "\(doneCnt) DONE · \(failCnt) FAILED",
                                    tint: failCnt > 0 ? Palette.starting : Palette.live
                                )
                            }
                            Spacer(minLength: 8)
                            Button {
                                Task { await model.loadAgentsStudioData() }
                            } label: {
                                Label("Refresh studio", systemImage: "arrow.clockwise")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        }
                        .padding(.top, 4)
                    }
                } else {
                    HStack(spacing: 10) {
                        Image(systemName: "exclamationmark.circle")
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.textFaint)
                        Text("Server not running. Start it to use local agent connections and settings.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    // MARK: - Task history & Workspaces (all profiles)

    var taskHistorySection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Local task history & step replay",
                trailing: model.agentTasks.isEmpty ? nil : "\(model.agentTasks.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Tasks across profiles stream live over SSE. Click Replay on any task to scrub step-by-step decisions, timings, ghost-diffs, and captured viewport frames.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if model.agentTasks.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "tray")
                                .font(.system(size: 12))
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
                            if let fk = task.failureKindLabel {
                                PillBadge(text: fk, tint: Palette.failed)
                            }
                            if let u = task.usage, u.totalTokens > 0 {
                                PillBadge(text: "\(u.totalTokens) TOK", tint: Palette.accent)
                            }
                            if let ws = task.workspace, !ws.milestones.isEmpty {
                                PillBadge(
                                    text: "\(ws.doneCount)/\(ws.milestones.count) MILESTONES",
                                    tint: Palette.accent
                                )
                            }
                            if let ws = task.workspace, !ws.entities.isEmpty {
                                PillBadge(
                                    text: "\(ws.entities.count) FACTS",
                                    tint: Palette.live
                                )
                            }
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
                        .font(.system(size: 9, weight: .semibold))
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

            if !task.steps.isEmpty {
                Button {
                    replayTaskTarget = task
                } label: {
                    Label("Replay", systemImage: "play.rectangle.on.rectangle")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .help("Scrub recorded steps and screenshots in Replay Viewer")
            }

            if task.isLive && !task.isAwaitingHuman {
                Button {
                    Task {
                        await model.yieldAgentTask(
                            id: task.id,
                            reason: "Operator took over from Agents Studio"
                        )
                    }
                } label: {
                    Label("Take Over", systemImage: "hand.raised.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                .help("Yield browser control to you without cancelling the task")
            }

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

    var promptHistorySection: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(
                text: "Saved Prompts",
                trailing: model.agentPromptHistory.isEmpty ? nil : "\(model.agentPromptHistory.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Task descriptions you have started. Pick one to open Profile → Agent with the composer filled. Survives relaunch.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    if model.agentPromptHistory.isEmpty {
                        HStack(spacing: 8) {
                            Image(systemName: "text.badge.plus")
                                .font(.system(size: 12))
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
                    .font(.system(size: 11))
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
                    .font(.system(size: 9, weight: .semibold))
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

    // MARK: - Shared Helpers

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

    // MARK: - Persistence

    private var presetsURL: URL {
        model.server.dataRoot.appending(path: "agent-presets.json")
    }

    var buConfigURL: URL {
        model.server.dataRoot.appending(path: "browser-use-config.json")
    }

    func loadPresets() {
        if let data = try? Data(contentsOf: presetsURL),
           let decoded = try? JSONDecoder().decode([AgentPreset].self, from: data) {
            presets = decoded
        } else {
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

    func ensureDataRoot() {
        try? FileManager.default.createDirectory(
            at: model.server.dataRoot,
            withIntermediateDirectories: true
        )
    }

    func savePresets() {
        ensureDataRoot()
        guard let data = try? JSONEncoder().encode(presets) else { return }
        try? data.write(to: presetsURL, options: .atomic)
    }

    func loadBuConfig() {
        var loaded = BrowserUseConfig()
        var migratedLegacyPlaintext = false
        if let data = try? Data(contentsOf: buConfigURL),
           let decoded = try? JSONDecoder().decode(BrowserUseConfig.self, from: data) {
            loaded = decoded
            if !decoded.apiKey.isEmpty {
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
