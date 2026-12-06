//
//  AgentsView.swift
//  Hollow
//
//  Focused 3-Tab Automation Hub powered by Grok Build + 4-Tier Fallback:
//  1. Activity (Needs You approvals, Grok Plan reviews, Live runs, Recent verdicts)
//  2. Routines (Tier-0/Tier-1 Hybrid Playbooks with Quarantined Selector Heals, Fleet Batches & Schedules)
//  3. Setup (`HarnessSettingsCard` + 1-click Claude Desktop / Cursor MCP + Developer API)
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Legacy Preset Model (Read-Only Migration Compatibility)

struct AgentPreset: Identifiable, Codable, Hashable, Sendable {
    var id = UUID()
    var name: String = ""
    var provider: AgentProvider = .claude
    var allowedProfiles: [String] = []
    var capabilities: AgentCapabilities = AgentCapabilities()
    var notes: String = ""
}

enum AgentProvider: String, Codable, Hashable, Sendable, CaseIterable {
    case grokBuild = "Grok Build"
    case claude = "Claude"
    case openai = "OpenAI"
    case cursor = "Cursor"
    case custom = "Custom"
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

// MARK: - 3-Tab Simplified Automation Hub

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

struct AgentsView: View {
    @Bindable var model: AppModel
    @State var studioTab: AgentsStudioTab
    var installerHome: URL? = nil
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

    // Shared state referenced by AgentsStudios+FleetIntegrations.swift
    @State var mcpSeen: [MCPClientSeen] = []
    @State var installPlan: MCPClientInstaller.Plan?
    @State var installMessage: String?
    @State var installRefresh = 0
    @State var copiedField: String?
    @State var showDeveloperApiSection: Bool = false
    @State var showMcpToolCatalog: Bool = false
    @State var tokenNameInput: String = ""
    @State var tokenRateLimitInput: String = "120"
    @State var tokenTtlDaysInput: String = "30"
    @State var tokenCapabilities = ScopedTokenCapabilitiesModel()
    @State var tokenAllowedProfiles: Set<String> = []

    // Activity & Routines state
    @State private var selectedInspectorItem: UnifiedActivityItem? = nil
    @State private var quickPrompt: String = ""
    @State private var selectedProfileId: String? = nil
    @State private var extraBatchProfileIds: Set<String> = []
    @State private var showNewPlaybookSheet = false
    @State private var newPlaybookName = ""
    @State private var newPlaybookGoal = ""
    @State private var showNewScheduleSheet = false
    @State private var newScheduleName = ""
    @State private var newScheduleCron = "0 9 * * *"
    @State private var newScheduleTask = ""

    @Environment(\.colorScheme) var colorScheme

    var hasConnectedModel: Bool {
        guard let cfg = model.agentConfig else { return false }
        return cfg.endpoints.contains {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        } || model.harnessStatus?.installed == true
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
        return liveTasks + liveBatches
    }

    private var pendingHealCount: Int {
        model.savedPlaybooks.reduce(0) { $0 + ($1.pendingHeals?.count ?? 0) }
    }

    private var studioTabItems: [SubnavTabItem<AgentsStudioTab>] {
        let activityBadge: String? = {
            if waitingApprovalCount > 0 { return "\(waitingApprovalCount) Needs You" }
            if liveRunCount > 0 { return "\(liveRunCount) Live" }
            return nil
        }()
        let routinesCount = model.savedPlaybooks.count + model.agentSchedules.count
        let routinesBadge: String? = pendingHealCount > 0
            ? "\(pendingHealCount) Heal"
            : (routinesCount > 0 ? "\(routinesCount)" : nil)
        let anyDesktopConnected = (mcpSeen.isEmpty ? seededClients : mcpSeen).contains(where: \.connected)
        let setupReady = hasConnectedModel || anyDesktopConnected

        return [
            SubnavTabItem(
                tab: .activity,
                title: AgentsStudioTab.activity.title,
                icon: AgentsStudioTab.activity.icon,
                badge: activityBadge,
                badgeTint: waitingApprovalCount > 0 ? Palette.starting : Palette.live
            ),
            SubnavTabItem(
                tab: .routines,
                title: AgentsStudioTab.routines.title,
                icon: AgentsStudioTab.routines.icon,
                badge: routinesBadge,
                badgeTint: pendingHealCount > 0 ? Palette.starting : Palette.accent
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
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Automation")
                                .font(.system(.title2, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Text("Sandboxed Grok Build ACP sessions with 4-tier fallback, Plan Mode review, and zero-token playbook replay.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        Spacer()
                        if let status = model.harnessStatus {
                            PillBadge(
                                text: status.badgeText,
                                tint: (status.installed && status.verified) ? Palette.live : Palette.accent
                            )
                        }
                    }

                    SubnavTabBar(items: studioTabItems, selection: $studioTab)
                }
                .padding(.horizontal, 24)
                .padding(.top, 18)
                .padding(.bottom, 12)

                Rectangle().fill(Palette.stroke).frame(height: 1)

                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        switch studioTab {
                        case .activity:
                            activityTabContent
                        case .routines:
                            routinesTabContent
                        case .setup:
                            setupTabContent
                        }
                    }
                    .frame(maxWidth: 920, alignment: .leading)
                    .padding(24)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }

            if let item = selectedInspectorItem {
                Rectangle().fill(Palette.stroke).frame(width: 1)
                UnifiedRunInspectorDrawer(
                    model: model,
                    item: item,
                    onSelectItem: { selectedInspectorItem = $0 },
                    onClose: { selectedInspectorItem = nil }
                )
                .frame(width: 400)
            }
        }
        .sheet(item: $installPlan) { plan in
            installConfirmSheet(plan)
        }
        .sheet(isPresented: $showNewPlaybookSheet) {
            newPlaybookSheet
        }
        .sheet(isPresented: $showNewScheduleSheet) {
            newScheduleSheet
        }
        .onAppear {
            if let requested = model.pendingAgentsStudioTab {
                studioTab = requested
                model.pendingAgentsStudioTab = nil
            }
            if selectedProfileId == nil {
                selectedProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
        }
        .onChange(of: model.pendingAgentsStudioTab) { _, requested in
            if let requested {
                studioTab = requested
                model.pendingAgentsStudioTab = nil
            }
        }
        .task {
            await model.loadAgentsStudioData()
            if let api = model.server.api, let seen = try? await api.mcpClients().clients {
                mcpSeen = seen
            }
        }
    }

    // MARK: - Tab 1: Activity

    @ViewBuilder
    private var activityTabContent: some View {
        quickDispatchCard

        ForEach(model.awaitingHumanTasks) { task in
            if task.isAwaitingPlanReview {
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
            } else {
                AgentNeedsYouCard(model: model, task: task)
            }
        }

        let standaloneFills = model.pendingFillApprovals.filter { fill in
            guard let tid = fill.taskId else { return true }
            return !model.awaitingHumanTasks.contains(where: { $0.id == tid })
        }
        ForEach(standaloneFills) { fill in
            AgentNeedsYouCard(model: model, task: nil, fillApproval: fill)
        }

        if !model.fleetBatches.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Multi-Profile Fleet Batches", trailing: "\(model.fleetBatches.count)")
                Card {
                    VStack(spacing: 8) {
                        ForEach(model.fleetBatches.prefix(6)) { batch in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(batch.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                                    Text("\(batch.succeededCount)/\(batch.partitions.count) completed · \(batch.failedCount) failed")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                }
                                Spacer()
                                PillBadge(text: batch.state.uppercased(), tint: batch.isLive ? Palette.live : Palette.accent)
                                if batch.isLive {
                                    Button("Cancel") {
                                        Task { await model.cancelFleetBatch(id: batch.id) }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                Button("Inspect") {
                                    selectedInspectorItem = .batch(batch)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                            .padding(8)
                            .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }

        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Tasks & Verdicts",
                trailing: model.agentTasks.isEmpty ? nil : "\(model.agentTasks.count)"
            )
            if model.agentTasks.isEmpty {
                Card {
                    Text("No tasks run yet. Enter a goal above or open any profile to launch a Grok Build session.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            } else {
                ForEach(model.agentTasks.prefix(12)) { task in
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 8) {
                                StatusDot(
                                    color: task.isLive ? Palette.live : (task.isFailed ? Palette.failed : Palette.accent),
                                    size: 7,
                                    glow: task.isLive
                                )
                                Text(model.profiles.first(where: { $0.id == task.profileId })?.name ?? task.profileId)
                                    .font(Typo.small.weight(.semibold))
                                    .foregroundStyle(Palette.text)
                                if let tier = task.harnessTierBadgeLabel {
                                    PillBadge(text: tier, tint: Palette.accent)
                                }
                                PillBadge(
                                    text: task.state.uppercased(),
                                    tint: task.isLive ? Palette.live : (task.isFailed ? Palette.failed : Palette.textDim)
                                )
                                Spacer()
                                Button("Inspect") {
                                    selectedInspectorItem = .task(task)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }

                            if let res = task.result, !res.isEmpty {
                                StructuredAgentVerdictView(
                                    title: "Verdict",
                                    promptGoal: task.task,
                                    rawText: res,
                                    isError: false,
                                    workspace: task.workspace,
                                    proofResults: task.proofResults,
                                    steps: task.steps,
                                    activeHarnessTier: task.activeHarnessTier,
                                    compact: true
                                )
                            } else {
                                Text(task.summary)
                                    .font(Typo.small)
                                    .foregroundStyle(task.isFailed ? Palette.readableInk(for: Palette.failed, scheme: colorScheme) : Palette.textDim)
                                    .lineLimit(2)
                            }
                        }
                    }
                }
            }
        }
    }

    private var quickDispatchCard: some View {
        let primaryId = selectedProfileId ?? model.profiles.first?.id ?? ""
        return Card {
            VStack(alignment: .leading, spacing: 10) {
                TextField("Dispatch a browser task across one or more profiles…", text: $quickPrompt, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)
                    .lineLimit(2...4)

                HStack(spacing: 8) {
                    if !model.profiles.isEmpty {
                        MultiProfileScopeMenu(
                            profiles: model.profiles,
                            primaryProfileId: primaryId,
                            extraProfileIds: $extraBatchProfileIds,
                            onSelectPrimary: { selectedProfileId = $0 }
                        )
                    }
                    Spacer()
                    Button {
                        let goal = quickPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !goal.isEmpty, !primaryId.isEmpty else { return }
                        quickPrompt = ""
                        let extras = extraBatchProfileIds.subtracting([primaryId])
                        if extras.isEmpty {
                            Task {
                                await model.startAgentTask(
                                    profileId: primaryId,
                                    task: goal,
                                    url: nil,
                                    credentials: []
                                )
                            }
                        } else {
                            let allIds = [primaryId] + Array(extras).sorted()
                            Task {
                                await model.startFleetBatch(
                                    BatchSpecInputModel(
                                        name: String(goal.prefix(48)),
                                        profileIds: allIds,
                                        workload: BatchWorkloadInputModel(
                                            kind: "agent_task",
                                            spec: AgentTaskSpec(task: goal, url: nil, maxSteps: 24, credentials: [])
                                        )
                                    )
                                )
                            }
                        }
                    } label: {
                        Label("Run", systemImage: "arrow.up.circle.fill")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .disabled(!model.serverState.isRunning || quickPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || model.profiles.isEmpty)
                }
            }
        }
    }

    // MARK: - Tab 2: Routines (Hybrid Playbooks + Schedules)

    @ViewBuilder
    private var routinesTabContent: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(
                    text: "Hybrid Playbooks & Read-Only Grok Skills",
                    trailing: "\(model.savedPlaybooks.count)"
                )
                Spacer()
                Button("+ New Playbook") {
                    showNewPlaybookSheet = true
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(!model.serverState.isRunning)
            }

            Card {
                if model.savedPlaybooks.isEmpty {
                    Text("No playbooks saved yet. Recorded traces execute in 0 tokens (Tier 0) and mount read-only (0444) into Grok Build's skills directory.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 10) {
                        ForEach(model.savedPlaybooks) { pb in
                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(pb.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                                            PillBadge(text: "v\(pb.version) · \((pb.steps ?? []).count) steps", tint: Palette.accent)
                                            if let heals = pb.pendingHeals, !heals.isEmpty {
                                                PillBadge(text: "\(heals.count) Quarantined Heal", tint: Palette.starting)
                                            }
                                        }
                                        if !pb.description.isEmpty {
                                            Text(pb.description).font(Typo.small).foregroundStyle(Palette.textDim)
                                        }
                                    }
                                    Spacer()
                                    if let heals = pb.pendingHeals, !heals.isEmpty {
                                        Button("Promote Heals") {
                                            Task { await model.promotePlaybookHeals(playbookId: pb.id) }
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                        Button("Discard") {
                                            Task { await model.discardPlaybookHeals(playbookId: pb.id) }
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                                    }
                                    if let pid = selectedProfileId ?? model.profiles.first?.id {
                                        Button("Run") {
                                            Task { await model.runSavedPlaybook(profileId: pid, playbook: pb) }
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                    }
                                    Button {
                                        Task { await model.deletePlaybook(id: pb.id) }
                                    } label: {
                                        Image(systemName: "trash")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                            }
                            .padding(10)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Recurring Schedules", trailing: "\(model.agentSchedules.count)")
                Spacer()
                Button("+ New Schedule") {
                    showNewScheduleSheet = true
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .disabled(!model.serverState.isRunning || model.profiles.isEmpty)
            }

            Card {
                if model.agentSchedules.isEmpty {
                    Text("No recurring schedules configured.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 8) {
                        ForEach(model.agentSchedules) { sch in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(sch.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                                    Text("\(sch.nextRunSummary) · \(sch.spec.task)")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                        .lineLimit(1)
                                }
                                Spacer()
                                Toggle("", isOn: Binding(
                                    get: { sch.active },
                                    set: { next in Task { await model.toggleAgentSchedule(id: sch.id, active: next) } }
                                ))
                                .labelsHidden()
                                .toggleStyle(.switch)
                                Button {
                                    Task { await model.deleteAgentSchedule(id: sch.id) }
                                } label: {
                                    Image(systemName: "trash")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                            }
                            .padding(8)
                            .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }

    // MARK: - Tab 3: Setup

    @ViewBuilder
    private var setupTabContent: some View {
        HarnessSettingsCard(model: model, includeBYOMProviderCard: true)

        desktopAppsCard

        CalmDisclosure(
            title: "Developer API & Scoped Tokens",
            detail: showDeveloperApiSection ? "Hide" : "Show",
            isExpanded: $showDeveloperApiSection
        ) {
            VStack(alignment: .leading, spacing: 16) {
                apiAccessKeysCard
                httpConfigCard
                manualMcpSnippetsCard
            }
            .padding(.top, 10)
        }
    }

    // MARK: - Sheets

    private var newPlaybookSheet: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("New Hybrid Playbook").font(Typo.title).foregroundStyle(Palette.text)
            MonoField(placeholder: "Playbook name (e.g. Monthly Statement Export)", text: $newPlaybookName)
            MonoField(placeholder: "Goal instruction…", text: $newPlaybookGoal)
            HStack {
                Spacer()
                Button("Cancel") { showNewPlaybookSheet = false }
                    .buttonStyle(SlabButtonStyle())
                Button("Save Playbook") {
                    let name = newPlaybookName.trimmingCharacters(in: .whitespacesAndNewlines)
                    let goal = newPlaybookGoal.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !name.isEmpty, !goal.isEmpty else { return }
                    showNewPlaybookSheet = false
                    newPlaybookName = ""
                    newPlaybookGoal = ""
                    Task { await model.savePlaybookFromPrompt(name: name, prompt: goal) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(Palette.panel)
    }

    private var newScheduleSheet: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("New Recurring Schedule").font(Typo.title).foregroundStyle(Palette.text)
            MonoField(placeholder: "Schedule name", text: $newScheduleName)
            MonoField(placeholder: "Cron expression (e.g. 0 9 * * * or hourly)", text: $newScheduleCron)
            MonoField(placeholder: "Task instruction…", text: $newScheduleTask)
            HStack {
                Spacer()
                Button("Cancel") { showNewScheduleSheet = false }
                    .buttonStyle(SlabButtonStyle())
                Button("Save Schedule") {
                    guard let pid = selectedProfileId ?? model.profiles.first?.id else { return }
                    let name = newScheduleName.trimmingCharacters(in: .whitespacesAndNewlines)
                    let cron = newScheduleCron.trimmingCharacters(in: .whitespacesAndNewlines)
                    let task = newScheduleTask.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !name.isEmpty, !cron.isEmpty, !task.isEmpty else { return }
                    showNewScheduleSheet = false
                    newScheduleName = ""
                    newScheduleTask = ""
                    Task { await model.scheduleAgentTask(name: name, profileId: pid, task: task, cronish: cron) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(Palette.panel)
    }

    // MARK: - Shared Formatting Helpers (Used by AgentsStudios+FleetIntegrations.swift)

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
                    Text(title).font(Typo.heading).foregroundStyle(Palette.text)
                    Text(subtitle).font(Typo.monoSmall).foregroundStyle(Palette.textFaint)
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

    func shellSingleQuoted(_ value: String) -> String {
        "'\(value.replacingOccurrences(of: "'", with: "'\\''"))'"
    }

    // MARK: - 76-Tool Operator MCP Catalog (Verified by WireContractTests)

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
        ("session_downloads", "List a session's downloads with sizes and SHA-256"),
        ("compile_task_playbook", "Compile a finished task's trace into a zero-token playbook"),
        ("profile_agent_notes", "Read or update a profile's persistent agent notes"),
        ("list_card_transactions", "List metadata-only card attempt records (G8–G10)"),
        ("record_card_transaction", "Record a card checkout outcome and update velocity gates"),
        ("reset_card_cooldown", "Clear a card preset's attempt-velocity cooldown"),
    ]
}

// MARK: - Origin-Pinned Website Logins Vault View (Used by Sidebar Vault Hub)

struct VaultLoginsView: View {
    @Bindable var model: AppModel
    @State private var aliasInput = ""
    @State private var originInput = ""
    @State private var usernameInput = ""
    @State private var passwordInput = ""
    @State private var csvDuplicateMode: VaultCsvDuplicateMode = .skip
    @State private var isImportingCsv = false
    @State private var lastCsvResult: VaultSecretsCsvImportResultModel? = nil

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Saved Website Logins")
                        .font(.system(.title2, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Origin-pinned credentials referenced via @vault:<alias>. Plaintext passwords never enter Grok Build prompts, configs, or logs.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }

                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Add Origin-Pinned Login").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        HStack(spacing: 10) {
                            MonoField(placeholder: "Alias (e.g. corp_portal)", text: $aliasInput)
                            MonoField(placeholder: "Primary origin (https://portal.example.com)", text: $originInput)
                        }
                        HStack(spacing: 10) {
                            MonoField(placeholder: "Username / email", text: $usernameInput)
                            SecureField("Password", text: $passwordInput)
                                .textFieldStyle(.roundedBorder)
                                .font(Typo.monoSmall)
                        }
                        HStack {
                            Spacer()
                            Button {
                                let input = VaultSecretInputModel(
                                    alias: aliasInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                    primaryOrigin: originInput.trimmingCharacters(in: .whitespacesAndNewlines),
                                    username: usernameInput.isEmpty ? nil : usernameInput,
                                    password: passwordInput.isEmpty ? nil : passwordInput
                                )
                                Task {
                                    if await model.saveVaultSecret(editingId: nil, input: input) {
                                        aliasInput = ""
                                        originInput = ""
                                        usernameInput = ""
                                        passwordInput = ""
                                    }
                                }
                            } label: {
                                Label("Save Login", systemImage: "lock.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(
                                !model.serverState.isRunning
                                    || aliasInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                    || originInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                            )
                        }
                    }
                }

                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .center, spacing: 10) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Bulk Import Logins (CSV)")
                                    .font(Typo.body.weight(.semibold))
                                    .foregroundStyle(Palette.text)
                                Text("Download the CSV template, add multiple logins, and upload to encrypt locally with XChaCha20-Poly1305.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                            Spacer()
                            Picker("Duplicates", selection: $csvDuplicateMode) {
                                ForEach(VaultCsvDuplicateMode.allCases) { mode in
                                    Text(mode.label).tag(mode)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 195)
                        }

                        HStack(spacing: 10) {
                            Button {
                                Task { await downloadCsvTemplate() }
                            } label: {
                                Label("Download Template…", systemImage: "arrow.down.doc")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                            Button {
                                Task { await pickAndUploadCsv() }
                            } label: {
                                Label(isImportingCsv ? "Importing…" : "Upload CSV…", systemImage: "square.and.arrow.up")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(isImportingCsv || !model.serverState.isRunning)

                            Spacer()
                        }

                        if let summary = lastCsvResult {
                            VaultCsvImportSummaryBox(
                                totalRows: summary.totalRows,
                                createdCount: summary.created.count,
                                updatedCount: summary.updated.count,
                                skipped: summary.skipped,
                                errors: summary.errors,
                                onDismiss: { lastCsvResult = nil }
                            )
                        }
                    }
                }

                SectionLabel(text: "Stored Handles", trailing: "\(model.vaultSecretChips.count)")
                Card {
                    if model.vaultSecretChips.isEmpty {
                        Text("No saved logins yet.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    } else {
                        VStack(spacing: 8) {
                            ForEach(model.vaultSecretChips) { secret in
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text("@vault:\(secret.alias)")
                                            .font(Typo.mono.weight(.semibold))
                                            .foregroundStyle(Palette.text)
                                        Text(secret.primaryOrigin)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                    }
                                    Spacer()
                                    Button {
                                        Task { await model.deleteVaultSecret(id: secret.id) }
                                    } label: {
                                        Image(systemName: "trash")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                }
                                .padding(8)
                                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 920, alignment: .leading)
            .padding(24)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @MainActor
    private func downloadCsvTemplate() async {
        let data = await model.vaultLoginsTemplateCsvData()
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        panel.title = "Save Vault Logins CSV Template"
        panel.nameFieldStringValue = "hollow-vault-logins-template.csv"
        panel.allowedContentTypes = [.commaSeparatedText, .plainText]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try data.write(to: url, options: .atomic)
            model.banner = Banner(level: .success, text: "Saved CSV template to \(url.lastPathComponent).")
        } catch {
            model.banner = Banner(level: .failure, text: "Could not save CSV template: \(error.localizedDescription)")
        }
    }

    @MainActor
    private func pickAndUploadCsv() async {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = [.commaSeparatedText, .plainText]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard let csv = try? String(contentsOf: url, encoding: .utf8) else {
            model.banner = Banner(level: .failure, text: "Could not read \(url.lastPathComponent) as UTF-8 CSV.")
            return
        }
        isImportingCsv = true
        defer { isImportingCsv = false }
        lastCsvResult = await model.importVaultSecretsCsv(csv: csv, duplicateMode: csvDuplicateMode)
    }
}

struct VaultCsvImportSummaryBox: View {
    let totalRows: Int
    let createdCount: Int
    let updatedCount: Int
    let skipped: [VaultCsvRowIssueModel]
    let errors: [VaultCsvRowIssueModel]
    var onDismiss: () -> Void
    /// Per-kind tally for mixed imports, e.g. `2 cards, 1 personal details`.
    /// Empty for single-kind flows such as saved logins.
    var kindBreakdown: String? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text("Imported \(totalRows) row(s): \(createdCount) created · \(updatedCount) updated · \(skipped.count) skipped · \(errors.count) failed")
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(errors.isEmpty ? Palette.live : Palette.startingInk)
                Spacer()
                Button("Dismiss", action: onDismiss)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .buttonStyle(.plain)
            }
            if let kindBreakdown {
                Text(kindBreakdown)
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
            }
            ForEach(errors.prefix(4)) { err in
                let prefix = err.alias.map { "@vault:\($0) · " } ?? ""
                Text("Line \(err.line): \(prefix)\(err.message)")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.failed)
            }
            if errors.count > 4 {
                Text("…and \(errors.count - 4) more error(s).")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
    }
}
