import SwiftUI

struct AgentsView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var hubTab: HubTab = .activity
    @State private var showNew = false
    @State private var showNewRoutine = false
    @State private var showNewSchedule = false
    @State private var showNewWatcher = false
    @State private var showTeamRun = false
    @State private var processReviewTarget: ProcessLogReviewTarget? = nil
    @State private var scope: Scope = .all
    @State private var checkedFillFields: [String: Set<String>] = [:]
    @State private var fillError: String?
    @State private var fillNotice: String?
    @State private var prefillTaskPrompt: String? = nil
    @State private var path = NavigationPath()

    enum HubTab: String, CaseIterable, Identifiable {
        case activity = "Activity"
        case routines = "Routines"
        case brain = "Brain & Team"
        var id: String { rawValue }
    }

    enum Scope: String, CaseIterable, Identifiable {
        case all = "All", live = "Live", finished = "Finished"
        var id: String { rawValue }
    }

    private var visible: [AgentTaskView] {
        switch scope {
        case .all: store.tasks
        case .live: store.tasks.filter(\.isLive)
        case .finished: store.tasks.filter { !$0.isLive }
        }
    }

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    SampleBanner()

                    Picker("Agents Hub", selection: $hubTab.animation(.snappy)) {
                        ForEach(HubTab.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)

                    if let fillError {
                        ErrorBanner(message: fillError) { self.fillError = nil }
                    }
                    if let fillNotice {
                        HStack(spacing: 8) {
                            Image(systemName: "checkmark.shield.fill").foregroundStyle(Palette.live)
                            Text(fillNotice).font(Typo.small).foregroundStyle(Palette.text)
                        }
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.live.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    }

                    switch hubTab {
                    case .activity:
                        activityTabContent
                    case .routines:
                        routinesTabContent
                    case .brain:
                        brainAndTeamTabContent
                    }
                }
                .padding(.horizontal, 18)
                .padding(.bottom, 28)
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
            }
            .background(HollowBackdrop())
            .navigationTitle("Agents")
            .refreshable { await store.refresh() }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button {
                            prefillTaskPrompt = nil
                            showNew = true
                        } label: {
                            Label("New Agent Task", systemImage: "sparkles")
                        }
                        .disabled(store.profiles.isEmpty)

                        Button {
                            showTeamRun = true
                        } label: {
                            Label("New Team Run (Multi-Agent)", systemImage: "person.3.sequence.fill")
                        }

                        Divider()

                        Button {
                            showNewRoutine = true
                        } label: {
                            Label("Save Routine Prompt", systemImage: "bookmark.fill")
                        }

                        Button {
                            showNewSchedule = true
                        } label: {
                            Label("Schedule Repeating Task", systemImage: "calendar.badge.clock")
                        }
                        .disabled(store.profiles.isEmpty)

                        Button {
                            showNewWatcher = true
                        } label: {
                            Label("Add Standing Watcher", systemImage: "bell.badge.waveform")
                        }
                        .disabled(store.profiles.isEmpty)
                    } label: {
                        Label("New", systemImage: "plus")
                    }
                }
            }
            .navigationDestination(for: TaskRoute.self) { TaskDetailView(taskId: $0.id) }
            .navigationDestination(for: ProfileRoute.self) { ProfileDetailView(profileId: $0.id) }
            .navigationDestination(for: UsageRoute.self) { _ in UsageDashboardView() }
            .onChange(of: store.openTaskRequest, initial: true) { _, request in
                guard let request else { return }
                store.openTaskRequest = nil
                hubTab = .activity
                var next = NavigationPath()
                if !request.isEmpty { next.append(TaskRoute(id: request)) }
                path = next
            }
            .sheet(isPresented: $showNew) {
                NewTaskSheet(profileId: nil, initialPrompt: prefillTaskPrompt)
            }
            .sheet(isPresented: $showNewRoutine) { NewRoutineSheet() }
            .sheet(isPresented: $showNewSchedule) { NewScheduleSheet() }
            .sheet(isPresented: $showNewWatcher) { NewWatcherSheet() }
            .sheet(isPresented: $showTeamRun) { NewTeamRunSheet() }
            .sheet(item: $processReviewTarget) { target in
                ProcessLogReviewSheet(target: target)
            }
        }
    }

    // MARK: - Tab 1: Activity

    @ViewBuilder
    private var activityTabContent: some View {
        header

        NavigationLink(value: UsageRoute()) { UsageSummaryRow() }
            .buttonStyle(PressableStyle())
            .accessibilityHint("Opens spend and token usage")

        ForEach(store.pendingFillApprovals) { approval in
            pendingFillCard(approval)
        }

        let awaitingTasks = store.tasks.filter { $0.state == "awaiting_human" }
        if !awaitingTasks.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Needs Your Approval", trailing: "\(awaitingTasks.count)")
                ForEach(awaitingTasks) { task in
                    needsYouTaskCard(task)
                }
            }
        }

        if !store.orchestrations.filter(\.isLive).isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Team Runs Active", trailing: "\(store.orchestrations.filter(\.isLive).count)")
                ForEach(store.orchestrations.filter(\.isLive)) { run in
                    orchestrationCard(run)
                }
            }
        }

        Picker("Scope", selection: $scope.animation(.snappy)) {
            ForEach(Scope.allCases) { Text($0.rawValue).tag($0) }
        }
        .pickerStyle(.segmented)

        if visible.isEmpty {
            EmptyStateView(
                icon: "sparkles",
                title: scope == .live ? "No agents running" : "No tasks yet",
                message: "Tap + to describe a job in plain English, toggle Auto-Approve on or off, and watch live progress."
            )
            .card(padding: 0)
        } else {
            LazyVStack(spacing: 10) {
                ForEach(visible) { t in
                    NavigationLink(value: TaskRoute(id: t.id)) { TaskCard(task: t) }
                        .buttonStyle(PressableStyle())
                }
            }
        }
    }

    private func needsYouTaskCard(_ task: AgentTaskView) -> some View {
        let profile = store.profile(task.profileId)
        let summary = task.pendingApproval?.label
            ?? task.humanGate?.reason
            ?? "Paused and waiting for your confirmation."
        let isSensitiveRead = task.pendingApproval?.risk == "sensitive_read"
            || task.humanGate?.kind == "approval:sensitive_read"

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "hand.raised.fill").foregroundStyle(Palette.starting)
                Text(profile?.name ?? "Profile").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                Spacer()
                PillBadge(text: "Needs You", tint: Palette.starting, filled: true)
            }
            Text(summary)
                .font(Typo.small)
                .foregroundStyle(Palette.text)
            if let url = task.pendingApproval?.url ?? task.humanGate?.observedUrl, !url.isEmpty {
                Text(url)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textTertiary)
                    .lineLimit(1)
            }
            HStack(spacing: 8) {
                Button {
                    Task {
                        do {
                            if task.pendingApproval != nil {
                                try await store.approveTask(id: task.id)
                            } else {
                                try await store.resumeTask(id: task.id, note: nil)
                            }
                            UINotificationFeedbackGenerator().notificationOccurred(.success)
                        } catch {
                            fillError = describe(error)
                        }
                    }
                } label: {
                    Label("Approve", systemImage: "checkmark")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                if !isSensitiveRead {
                    Button {
                        Task {
                            do {
                                try await store.setTaskAutoApprove(id: task.id, enabled: true)
                                fillNotice = "Auto-Approve enabled for this run."
                                UINotificationFeedbackGenerator().notificationOccurred(.success)
                            } catch {
                                fillError = describe(error)
                            }
                        }
                    } label: {
                        Label("Auto-Approve", systemImage: "bolt.fill")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                }

                if task.pendingApproval != nil {
                    Button {
                        Task {
                            do { try await store.skipTask(id: task.id) }
                            catch { fillError = describe(error) }
                        }
                    } label: {
                        Text("Skip")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
                }

                Spacer()

                NavigationLink(value: TaskRoute(id: task.id)) {
                    Text("Inspect")
                        .font(Typo.caption.weight(.semibold))
                        .foregroundStyle(Palette.accent)
                }
            }
        }
        .card(padding: 14)
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.55), lineWidth: 1.2)
        )
    }

    // MARK: - Tab 2: Routines (Saved Prompts, Playbooks, Schedules & Fleet Batches)

    @ViewBuilder
    private var routinesTabContent: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Saved Routines", trailing: "\(store.recipes.count)")
                Spacer()
                Button { showNewRoutine = true } label: {
                    Label("New Routine", systemImage: "plus")
                        .font(Typo.caption.weight(.semibold))
                }
            }
            if store.recipes.isEmpty {
                EmptyStateView(
                    icon: "bookmark",
                    title: "No saved routines yet",
                    message: "Save reusable plain-English instructions so you can launch them in one tap on any profile."
                )
                .card(padding: 0)
            } else {
                ForEach(store.recipes) { r in
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text(r.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Spacer()
                            Button {
                                prefillTaskPrompt = r.prompt
                                showNew = true
                            } label: {
                                Label("Run", systemImage: "play.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(store.profiles.isEmpty)

                            Button(role: .destructive) {
                                Task { try? await store.deleteRecipe(id: r.id) }
                            } label: {
                                Image(systemName: "trash")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                        Text(r.prompt)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textSecondary)
                            .lineLimit(3)
                    }
                    .card(padding: 14)
                }
            }
        }

        if !store.playbooks.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Recorded Playbooks", trailing: "\(store.playbooks.count)")
                ForEach(store.playbooks) { pb in
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(pb.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            if !pb.description.isEmpty {
                                Text(pb.description).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                            }
                        }
                        Spacer()
                        if let firstProf = store.profiles.first {
                            Menu {
                                ForEach(store.profiles) { p in
                                    Button("Run on \(p.name)") {
                                        Task {
                                            do {
                                                let res = try await store.runPlaybook(profileId: p.id, playbookId: pb.id)
                                                fillNotice = res.passed ? "Completed \(pb.name) on \(p.name)." : "Playbook finished with warnings."
                                            } catch {
                                                fillError = describe(error)
                                            }
                                        }
                                    }
                                }
                            } label: {
                                Label("Run", systemImage: "play.fill")
                                    .font(Typo.caption.weight(.semibold))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(Capsule().fill(Palette.accent.opacity(0.18)))
                            }
                            .accessibilityLabel("Run \(pb.name) on \(firstProf.name)")
                        }
                    }
                    .card(padding: 14)
                }
            }
        }

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Schedules", trailing: "\(store.schedules.count)")
                Spacer()
                Button { showNewSchedule = true } label: {
                    Label("Add Schedule", systemImage: "plus")
                        .font(Typo.caption.weight(.semibold))
                }
                .disabled(store.profiles.isEmpty)
            }
            if store.schedules.isEmpty {
                Text("No scheduled tasks configured.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textTertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .card(padding: 14)
            } else {
                ForEach(store.schedules) { sch in
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(sch.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("\(store.profile(sch.profileId)?.name ?? sch.profileId) · \(sch.cronish ?? "scheduled")")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textTertiary)
                            Text(sch.task)
                                .font(Typo.caption)
                                .foregroundStyle(Palette.textSecondary)
                                .lineLimit(2)
                        }
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { sch.active },
                            set: { next in Task { try? await store.toggleSchedule(id: sch.id, active: next) } }
                        ))
                        .labelsHidden()
                        .tint(Palette.live)
                        .disabled(!store.can(.toggleSchedule))
                        .accessibilityHint(store.refusalReason(.toggleSchedule) ?? "")

                        Button {
                            processReviewTarget = .schedule(sch)
                        } label: {
                            Image(systemName: "doc.text.magnifyingglass")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                        Button(role: .destructive) {
                            Task { try? await store.deleteSchedule(id: sch.id) }
                        } label: {
                            Image(systemName: "trash")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                    .card(padding: 14)
                }
            }
        }

        if !store.batches.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Multi-Profile Fleet Batches", trailing: "\(store.batches.count)")
                ForEach(store.batches) { b in
                    HStack {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(b.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("\(b.partitions.count) profile(s) · \(b.state.uppercased())")
                                .font(Typo.monoSmall)
                                .foregroundStyle(b.isLive ? Palette.live : Palette.textTertiary)
                        }
                        Spacer()
                        if b.isLive {
                            Button("Stop") {
                                Task { try? await store.cancelBatch(id: b.id) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }
                    .card(padding: 14)
                }
            }
        }
    }

    // MARK: - Tab 3: Brain & Team (3-Tier Memory, Learned Skills, Standing Watchers & Team Runs)

    @ViewBuilder
    private var brainAndTeamTabContent: some View {
        let cog = store.cognitiveOverview ?? CognitiveOverview()

        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(text: "3-Tier Cognitive Memory")
                Spacer()
                Button {
                    Task {
                        do {
                            let rep = try await store.consolidateMemory()
                            fillNotice = "Consolidated \(rep.episodesScanned) episode(s) → \(rep.semanticDistilled) fact(s), \(rep.proceduralDistilled) skill(s)."
                        } catch {
                            fillError = describe(error)
                        }
                    }
                } label: {
                    Label("Consolidate", systemImage: "moon.stars.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            }

            HStack(spacing: 10) {
                MetricTile(label: "Episodes", value: "\(cog.memoryTiers.episodicCount)", icon: "clock.arrow.circlepath", tint: Palette.accent)
                MetricTile(label: "Facts", value: "\(cog.memoryTiers.semanticCount)", icon: "brain.head.profile", tint: Palette.live)
                MetricTile(label: "Skills", value: "\(max(cog.activeSkillsCount, store.skills.count))", icon: "wand.and.stars", tint: Palette.starting)
            }
        }

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Multi-Agent Team Runs", trailing: "\(store.orchestrations.count)")
                Spacer()
                Button { showTeamRun = true } label: {
                    Label("Start Team Run", systemImage: "person.3.sequence.fill")
                        .font(Typo.caption.weight(.semibold))
                }
            }
            if store.orchestrations.isEmpty {
                Text("Coordinator delegates Researcher, Builder, Critic, and Arbiter over a shared blackboard.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textTertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .card(padding: 14)
            } else {
                ForEach(store.orchestrations) { run in
                    orchestrationCard(run)
                }
            }
        }

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Standing Watchers", trailing: "\(store.triggers.count)")
                Spacer()
                Button { showNewWatcher = true } label: {
                    Label("Add Watcher", systemImage: "plus")
                        .font(Typo.caption.weight(.semibold))
                }
                .disabled(store.profiles.isEmpty)
            }

            HStack {
                Text("Daily proactive cap: \(cog.initiativeBudget.actionsUsed) / \(cog.initiativeBudget.dailyCap) used")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textSecondary)
                Spacer()
                Stepper("", value: Binding(
                    get: { cog.initiativeBudget.dailyCap },
                    set: { next in Task { try? await store.updateDailyInitiativeCap(max(0, min(200, next))) } }
                ), in: 0...200, step: 2)
                .labelsHidden()
            }
            .card(padding: 12)

            ForEach(store.triggers) { trg in
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(trg.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text("\(trg.kind.replacingOccurrences(of: "_", with: " ")) · fired \(trg.fireCount)×")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textTertiary)
                        Text(trg.goalTemplate)
                            .font(Typo.caption)
                            .foregroundStyle(Palette.textSecondary)
                            .lineLimit(2)
                    }
                    Spacer()
                    Button {
                        Task { _ = try? await store.fireTriggerNow(id: trg.id) }
                    } label: {
                        Image(systemName: "bolt.fill")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))

                    Button {
                        processReviewTarget = .watcher(trg)
                    } label: {
                        Label("Log", systemImage: "doc.text.magnifyingglass")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                    Button(role: .destructive) {
                        Task { try? await store.deleteTrigger(id: trg.id) }
                    } label: {
                        Image(systemName: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                }
                .card(padding: 14)
            }
        }

        if !store.skills.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    SectionLabel(text: "Learned Procedural Skills", trailing: "\(store.skills.count)")
                    Spacer()
                    Button("Prune Stale") {
                        Task {
                            if let pruned = try? await store.pruneSkills() {
                                fillNotice = pruned == 0 ? "All skills are healthy." : "Pruned \(pruned) stale skill(s)."
                            }
                        }
                    }
                    .font(Typo.caption.weight(.semibold))
                    .foregroundStyle(Palette.accent)
                }
                ForEach(store.skills) { sk in
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text(sk.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                                PillBadge(text: "v\(sk.version)", tint: Palette.accent)
                            }
                            Text(sk.description).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                        }
                        Spacer()
                        Button(role: .destructive) {
                            Task { try? await store.deleteSkill(id: sk.id) }
                        } label: {
                            Image(systemName: "trash")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                    .card(padding: 14)
                }
            }
        }
    }

    private func orchestrationCard(_ run: OrchestrationRun) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                StatusDot(color: run.isLive ? Palette.live : (run.state == "done" ? Palette.live : Palette.accent), pulsing: run.isLive, size: 7)
                Text(run.state.uppercased()).font(Typo.label).foregroundStyle(run.isLive ? Palette.live : Palette.textSecondary)
                PillBadge(text: run.inferredTopologyLabel, tint: Palette.accent)
                Spacer()
                Text("Iter \(run.iterationsUsed)/\(run.maxIterations)")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textTertiary)
                Button {
                    processReviewTarget = .teamRun(run)
                } label: {
                    Label("Workbench", systemImage: "doc.text.magnifyingglass")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                if run.isLive {
                    Button("Stop") {
                        Task { try? await store.cancelTeamRun(id: run.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                } else {
                    Button(role: .destructive) {
                        Task { try? await store.deleteTeamRun(id: run.id) }
                    } label: {
                        Image(systemName: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                }
            }
            Text(run.goal).font(Typo.body.weight(.medium)).foregroundStyle(Palette.text)
            if !run.planDag.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(run.planDag) { node in
                            PillBadge(
                                text: (node.assignedRole ?? node.id).capitalized,
                                tint: node.status == "done" ? Palette.live : (node.status == "running" ? Palette.accent : Palette.textTertiary),
                                filled: node.status == "running"
                            )
                        }
                    }
                }
            }
            if let artifact = run.finalArtifactJson ?? run.finalResult, !artifact.isEmpty {
                Text(artifact)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(3)
            }
        }
        .card(padding: 14)
    }

    private var header: some View {
        HStack(spacing: 12) {
            MetricTile(label: "Running", value: "\(store.liveTaskCount)", icon: "sparkles", tint: Palette.accent)
            MetricTile(
                label: "Needs you",
                value: "\(store.tasks.filter { $0.state == "awaiting_human" }.count + store.pendingFillApprovals.count)",
                icon: "hand.raised.fill",
                tint: Palette.starting
            )
            MetricTile(label: "Done", value: "\(store.tasks.filter { $0.state == "done" }.count)", icon: "checkmark", tint: Palette.live)
        }
    }

    private func selectedFieldSet(for approval: PendingFillApproval) -> Set<String> {
        if let existing = checkedFillFields[approval.id] { return existing }
        return Set(approval.fields.filter(\.selectedByDefault).map(\.fieldKey))
    }

    private func pendingFillCard(_ approval: PendingFillApproval) -> some View {
        let selected = selectedFieldSet(for: approval)
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label("ENCRYPTED FILL · NEVER SUBMITS", systemImage: approval.presetKind == "card" ? "creditcard.fill" : "person.text.rectangle.fill")
                    .font(Typo.label)
                    .foregroundStyle(Palette.starting)
                Spacer()
                if let total = approval.visibleTotal, !total.isEmpty {
                    PillBadge(text: total, tint: Palette.live, filled: true)
                }
            }
            Text(approval.presetLabel)
                .font(Typo.headline)
                .foregroundStyle(Palette.text)
            Text("\(approval.presetSummary) · \(approval.origin)")
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(2)
            fillGuardrailsView(approval.guardrails)
            fillFieldTogglesView(approval, selected: selected)
            fillButtonsView(approval, selected: selected)
        }
        .card()
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.6), lineWidth: 1.5)
        )
    }

    @ViewBuilder
    private func fillGuardrailsView(_ guardrails: [AutofillGuardrail]) -> some View {
        if !guardrails.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(guardrails) { g in
                    let tint = g.severity == "block" ? Palette.failed : (g.severity == "warning" ? Palette.starting : Palette.live)
                    HStack(spacing: 6) {
                        Image(systemName: g.severity == "block" ? "xmark.shield.fill" : "checkmark.shield.fill")
                            .font(.caption2)
                            .foregroundStyle(tint)
                        Text(g.message).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                    }
                }
            }
        }
    }

    private func fillFieldTogglesView(_ approval: PendingFillApproval, selected: Set<String>) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(approval.fields) { field in
                Toggle(isOn: Binding(
                    get: { selected.contains(field.fieldKey) },
                    set: { on in
                        var next = selected
                        if on { next.insert(field.fieldKey) } else { next.remove(field.fieldKey) }
                        checkedFillFields[approval.id] = next
                    }
                )) {
                    HStack(spacing: 6) {
                        Text(field.label).font(Typo.small).foregroundStyle(Palette.text)
                        if let preview = field.maskedPreview, !preview.isEmpty {
                            Text(preview).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        }
                    }
                }
                .tint(Palette.accent)
            }
        }
    }

    private func fillButtonsView(_ approval: PendingFillApproval, selected: Set<String>) -> some View {
        HStack(spacing: 10) {
            Button {
                let chosen = Array(selected)
                Task {
                    do {
                        let res = try await store.approvePendingFill(approval, selectedFields: chosen)
                        fillError = nil
                        fillNotice = res.postCardClickFrozen
                            ? "Filled \(approval.presetLabel). Non-submit freeze active — review and submit on desktop."
                            : "Filled \(approval.presetLabel) (\(res.fieldsFilled.count) field(s))."
                        UINotificationFeedbackGenerator().notificationOccurred(.success)
                    } catch {
                        fillError = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
                    }
                }
            } label: {
                Label("Face ID Approve Fill", systemImage: "faceid")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, fullWidth: true))
            .disabled(approval.hardBlocked || selected.isEmpty)

            Button {
                Task {
                    do {
                        try await store.rejectPendingFill(approval)
                        fillNotice = "Declined fill for \(approval.presetLabel)."
                    } catch {
                        fillError = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
                    }
                }
            } label: {
                Text("Reject")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
        }
    }
}

func taskColor(_ state: String) -> Color {
    switch state {
    case "done": Palette.live
    case "failed": Palette.failed
    case "cancelled", "detached": Palette.textTertiary
    case "awaiting_human": Palette.starting
    default: Palette.accent
    }
}

struct TaskCard: View {
    @Environment(WorkspaceStore.self) private var store
    let task: AgentTaskView

    var body: some View {
        let tint = taskColor(task.state)
        let profile = store.profile(task.profileId)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                StatusDot(color: tint, pulsing: task.isLive, size: 7)
                    .id(task.state)
                Text(task.stateLabel.uppercased())
                    .font(Typo.label).tracking(1).foregroundStyle(tint)
                if task.autoApprove {
                    PillBadge(text: "AUTO-APPROVE", tint: Palette.live)
                }
                if task.headless {
                    PillBadge(text: "HEADLESS", tint: Palette.accent)
                }
                if !task.matchedSkills.isEmpty {
                    PillBadge(text: "SKILL", tint: Palette.accent)
                }
                Spacer()
                Text(WorkspaceStore.relative(task.updatedAt))
                    .font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
            }
            Text(task.task)
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.leading)
                .lineLimit(3)
            HStack(spacing: 8) {
                if let profile {
                    ProfileLamp(name: profile.name, color: profile.color, size: 18)
                    Text(profile.name).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                }
                Spacer()
                if task.isNearStepLimit {
                    Label("Near limit", systemImage: "exclamationmark.triangle.fill")
                        .font(Typo.monoSmall.weight(.semibold)).foregroundStyle(Palette.starting)
                        .labelStyle(.titleAndIcon)
                }
                Text(task.isLive ? "Step \(task.steps.count)/\(task.maxSteps)" : "\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                    .font(Typo.monoSmall).foregroundStyle(task.isNearStepLimit ? Palette.starting : Palette.textTertiary)
            }
            if task.isLive {
                ProgressView(value: min(Double(task.steps.count) / Double(max(task.maxSteps, 1)), 0.96))
                    .tint(task.isNearStepLimit ? Palette.starting : tint)
                    .animation(.smooth, value: task.steps.count)
            }
        }
        .card(padding: 14)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 2).fill(tint).frame(width: 3).padding(.vertical, 14)
        }
    }
}

struct TaskDetailView: View {
    @Environment(WorkspaceStore.self) private var store
    let taskId: String
    @State private var note = ""
    @State private var steerText = ""
    @State private var showViewport = false
    @State private var working = false
    @State private var error: String?

    var body: some View {
        Group {
            if let task = store.tasks.first(where: { $0.id == taskId }) {
                content(task)
            } else {
                EmptyStateView(icon: "questionmark.circle", title: "Task not found", message: "It may have been cleared on the server.")
            }
        }
        .background(HollowBackdrop())
        .navigationTitle("Task")
        .navigationBarTitleDisplayMode(.inline)
        .task { await store.reloadTask(id: taskId) }
    }

    private func content(_ task: AgentTaskView) -> some View {
        let tint = taskColor(task.state)
        let isSensitiveRead = task.pendingApproval?.risk == "sensitive_read"
            || task.humanGate?.kind == "approval:sensitive_read"

        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SampleBanner()
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 6) {
                        StatusDot(color: tint, pulsing: task.isLive).id(task.state)
                        Text(task.stateLabel.uppercased()).font(Typo.label).tracking(1.2).foregroundStyle(tint)
                        if task.autoApprove {
                            PillBadge(text: "AUTO-APPROVE ON", tint: Palette.live, filled: true)
                        }
                        if task.headless {
                            PillBadge(text: "HEADLESS", tint: Palette.accent, filled: true)
                        }
                        Spacer()
                        Text(task.id).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary).lineLimit(1)
                    }
                    Text(task.task).font(Typo.headline).foregroundStyle(Palette.text)
                    if let p = store.profile(task.profileId) {
                        NavigationLink(value: ProfileRoute(id: p.id)) {
                            HStack(spacing: 8) {
                                ProfileLamp(name: p.name, color: p.color, live: store.isLive(p.id), size: 22)
                                Text(p.name).font(Typo.small.weight(.medium)).foregroundStyle(Palette.textSecondary)
                                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.textTertiary)
                            }
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityHint("Opens the profile")
                    }
                    FactRow(label: "Started", value: WorkspaceStore.relative(task.createdAt))
                    FactRow(label: "Step Limit", value: "\(task.steps.count) / \(task.maxSteps) steps")
                    if let usage = task.usage, usage.totalTokens > 0 {
                        FactRow(label: "Tokens", value: "\(usage.totalTokens)")
                    }
                }
                .card()

                if let error { ErrorBanner(message: error) { self.error = nil } }

                if let result = task.result {
                    outcome(title: "Result", text: result, icon: "checkmark.seal.fill", tint: Palette.live)
                }
                if let err = task.errorMessage ?? task.error {
                    outcome(title: "Error", text: err, icon: "xmark.octagon.fill", tint: Palette.failed)
                }

                if task.isNearStepLimit {
                    stepLimitWarning(task)
                }

                // Live Auto-Approve & Co-Pilot Steer Bar
                if task.isLive {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            SectionLabel(text: "Live Controls")
                            Spacer()
                            Menu {
                                Button("+15 Steps (to \(min(200, task.maxSteps + 15)))") {
                                    act { try await store.setTaskMaxSteps(id: task.id, maxSteps: min(200, task.maxSteps + 15)) }
                                }
                                Divider()
                                ForEach([24, 40, 75, 120, 200], id: \.self) { cap in
                                    Button("\(cap == task.maxSteps ? "✓ " : "")Set to \(cap) steps") {
                                        act { try await store.setTaskMaxSteps(id: task.id, maxSteps: cap) }
                                    }
                                }
                            } label: {
                                Label("Steps: \(task.maxSteps)", systemImage: "number.circle")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
                            .disabled(working)

                            Button {
                                act { try await store.setTaskAutoApprove(id: task.id, enabled: !task.autoApprove) }
                            } label: {
                                Label(
                                    task.autoApprove ? "Auto-Approve ON" : "Auto-Approve",
                                    systemImage: task.autoApprove ? "bolt.fill" : "bolt"
                                )
                            }
                            .buttonStyle(
                                SlabButtonStyle(
                                    tint: task.autoApprove ? Palette.live : Palette.accent,
                                    filled: task.autoApprove,
                                    compact: true
                                )
                            )
                            .disabled(working)
                        }

                        if !task.canResume {
                            HStack(spacing: 8) {
                                TextField("Send mid-run instruction to Mac agent…", text: $steerText)
                                    .font(Typo.small)
                                    .padding(10)
                                    .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                                Button {
                                    let msg = steerText
                                    steerText = ""
                                    act { try await store.nudgeTask(id: task.id, message: msg) }
                                } label: {
                                    Label("Steer", systemImage: "paperplane.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                                .disabled(working || steerText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            }
                        }

                        HStack(spacing: 8) {
                            if task.isTakeover {
                                Button {
                                    act { try await store.handbackTask(id: task.id) }
                                } label: {
                                    Label("Hand Back to AI", systemImage: "play.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                            } else if task.isPaused {
                                Button {
                                    act { try await store.resumeTask(id: task.id, note: nil) }
                                } label: {
                                    Label("Resume", systemImage: "play.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                            } else if !task.canResume {
                                Button {
                                    act { try await store.pauseTask(id: task.id) }
                                } label: {
                                    Label("Pause", systemImage: "pause.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))

                                Button {
                                    act { try await store.takeoverTask(id: task.id) }
                                } label: {
                                    Label("Take Over", systemImage: "hand.raised.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                            }

                            if store.isLive(task.profileId) {
                                Button {
                                    showViewport = true
                                } label: {
                                    Label("Mac Screen", systemImage: "macwindow")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                        }
                    }
                    .card()
                }

                if task.canResume {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            SectionLabel(text: task.pendingApproval != nil ? "Confirmation Required" : "Your Turn")
                            Spacer()
                            Button {
                                act { try await store.extendTask(id: task.id, extraSecs: 3600) }
                            } label: {
                                Text("+1h")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary, compact: true))
                        }

                        if let approval = task.pendingApproval {
                            Text(approval.label)
                                .font(Typo.body.weight(.semibold))
                                .foregroundStyle(Palette.text)
                            Text(approval.url)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textTertiary)
                        } else if let gate = task.humanGate {
                            Text(gate.reason)
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                        } else {
                            Text("The agent paused for a person. Review on your Mac (or tap Mac Screen), then resume.")
                                .font(Typo.small).foregroundStyle(Palette.textSecondary)
                        }

                        if task.pendingApproval == nil {
                            TextField("Note for the agent (optional)", text: $note, axis: .vertical)
                                .font(Typo.body)
                                .padding(12)
                                .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        }

                        HStack(spacing: 8) {
                            if task.pendingApproval != nil {
                                Button {
                                    act { try await store.approveTask(id: task.id) }
                                } label: {
                                    Label("Approve", systemImage: "checkmark")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, fullWidth: true))

                                if !isSensitiveRead {
                                    Button {
                                        act { try await store.setTaskAutoApprove(id: task.id, enabled: true) }
                                    } label: {
                                        Label("Auto-Approve", systemImage: "bolt.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, fullWidth: true))
                                }

                                Button {
                                    act { try await store.skipTask(id: task.id) }
                                } label: {
                                    Text("Skip")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary))
                            } else {
                                Button {
                                    act { try await store.resumeTask(id: task.id, note: note.isEmpty ? nil : note) }
                                } label: {
                                    Label("Resume", systemImage: "play.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, fullWidth: true))

                                if !isSensitiveRead {
                                    Button {
                                        act { try await store.setTaskAutoApprove(id: task.id, enabled: true) }
                                    } label: {
                                        Label("Auto-Approve", systemImage: "bolt.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, fullWidth: true))
                                }
                            }
                        }
                    }
                    .card()
                }

                // Task Ledger & Plan Subtask DAG (`Pillar 2` & `Pillar 7`)
                if let ledger = task.ledger, ledger.hasEntries {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Task Ledger")
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(ledger.done, id: \.self) { item in
                                HStack(spacing: 6) {
                                    Image(systemName: "checkmark.circle.fill").font(.caption).foregroundStyle(Palette.live)
                                    Text(item).font(Typo.small).foregroundStyle(Palette.text)
                                }
                            }
                            ForEach(ledger.next, id: \.self) { item in
                                HStack(spacing: 6) {
                                    Image(systemName: "arrow.right.circle").font(.caption).foregroundStyle(Palette.accent)
                                    Text(item).font(Typo.small).foregroundStyle(Palette.textSecondary)
                                }
                            }
                            ForEach(ledger.blocked, id: \.self) { item in
                                HStack(spacing: 6) {
                                    Image(systemName: "exclamationmark.triangle.fill").font(.caption).foregroundStyle(Palette.starting)
                                    Text(item).font(Typo.small).foregroundStyle(Palette.starting)
                                }
                            }
                        }
                        .card(padding: 14)
                    }
                }

                if !task.planDag.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Live Plan", trailing: "\(task.planDag.count)")
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(task.planDag) { node in
                                HStack(spacing: 8) {
                                    Image(systemName: node.status == "done" ? "checkmark.circle.fill" : (node.status == "in_progress" ? "bolt.circle.fill" : "circle"))
                                        .font(.caption)
                                        .foregroundStyle(node.status == "done" ? Palette.live : (node.status == "in_progress" ? Palette.accent : Palette.textTertiary))
                                    Text(node.title).font(Typo.small).foregroundStyle(Palette.text)
                                    Spacer()
                                }
                            }
                        }
                        .card(padding: 14)
                    }
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Steps", trailing: "\(task.steps.count)")
                    if task.steps.isEmpty {
                        Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                            .font(Typo.small).foregroundStyle(Palette.textTertiary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .card()
                    } else {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(task.steps, id: \.index) { step in
                                StepRow(step: step, isLast: step.index == task.steps.last?.index, live: task.isLive)
                            }
                        }
                        .card(padding: 14)
                    }
                }

                if task.isLive {
                    Button(role: .destructive) { act { try await store.cancelTask(id: task.id) } } label: {
                        Label("Cancel task", systemImage: "stop.circle")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, fullWidth: true))
                    .disabled(working)
                } else {
                    Button {
                        act { _ = try await store.continueTask(id: task.id, extraSteps: 10) }
                    } label: {
                        Label("Continue (+10 steps from checkpoint)", systemImage: "arrow.clockwise.circle")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, fullWidth: true))
                    .disabled(working)
                }
            }
            .padding(.horizontal, 18)
            .padding(.bottom, 28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .sheet(isPresented: $showViewport) {
            ViewportPreviewSheet(
                profileId: task.profileId,
                profileName: store.profile(task.profileId)?.name ?? "Profile"
            )
        }
    }

    private func outcome(title: String, text: String, icon: String, tint: Color) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon).foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 4) {
                Text(title.uppercased()).font(Typo.label).tracking(1).foregroundStyle(tint)
                Text(text).font(Typo.body).foregroundStyle(Palette.text).textSelection(.enabled)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(tint.opacity(0.3)))
    }

    private func stepLimitWarning(_ task: AgentTaskView) -> some View {
        let remaining = max(task.maxSteps - task.steps.count, 0)
        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.starting)
                VStack(alignment: .leading, spacing: 4) {
                    Text("CLOSE TO THE STEP LIMIT").font(Typo.label).tracking(1).foregroundStyle(Palette.starting)
                    Text(remaining == 0
                         ? "The agent has used all \(task.maxSteps) steps and will stop."
                         : "Step \(task.steps.count) of \(task.maxSteps). The agent stops after \(remaining) more step\(remaining == 1 ? "" : "s").")
                        .font(Typo.body).foregroundStyle(Palette.text)
                }
                Spacer(minLength: 0)
            }
            Button {
                act { try await store.addTaskSteps(id: task.id, extra: AgentCommands.extraSteps) }
            } label: {
                Label("+\(AgentCommands.extraSteps) steps (to \(min(200, task.maxSteps + AgentCommands.extraSteps)))", systemImage: "plus.circle.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true, fullWidth: true))
            .disabled(working || task.maxSteps >= 200)
        }
        .padding(14)
        .background(Palette.starting.opacity(0.08), in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.starting.opacity(0.4)))
        .transition(.opacity.combined(with: .move(edge: .top)))
    }

    private func act(_ op: @escaping () async throws -> Void) {
        working = true
        Task {
            do { try await op(); UINotificationFeedbackGenerator().notificationOccurred(.success) }
            catch { self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription }
            working = false
        }
    }
}

extension AgentTaskView {
    /// Live and at 80% or more of its step limit.
    var isNearStepLimit: Bool {
        isLive && maxSteps > 0 && Double(steps.count) >= Double(maxSteps) * 0.8
    }
}

struct StepRow: View {
    let step: AgentStep
    let isLast: Bool
    let live: Bool

    private var icon: String {
        switch step.action.action {
        case "navigate": "arrow.up.forward.square"
        case "click": "cursorarrow.click"
        case "type", "fill", "stage_fills": "keyboard"
        case "scroll": "arrow.up.and.down"
        case "snapshot", "read": "viewfinder"
        case "extract": "text.viewfinder"
        case "pause", "ask_human", "request_human": "hand.raised"
        case "request_autofill": "creditcard"
        case "evaluate": "function"
        default: "circle.fill"
        }
    }

    private var detail: String? {
        step.label ?? step.action.url ?? step.action.reference ?? step.action.value ?? step.action.reason ?? step.action.thought
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(spacing: 0) {
                Image(systemName: icon)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(isLast && live ? Palette.accent : Palette.textSecondary)
                    .frame(width: 28, height: 28)
                    .background(Circle().fill(isLast && live ? Palette.accent.opacity(0.16) : Palette.elevated))
                if !isLast {
                    Rectangle().fill(Palette.stroke).frame(width: 1.5).frame(maxHeight: .infinity)
                }
            }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(step.action.action).font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.text)
                    Spacer()
                    Text("#\(step.index + 1)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                }
                if let detail { Text(detail).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary).lineLimit(2) }
                Text(step.outcome).font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
            .padding(.bottom, isLast ? 0 : 16)
        }
        .transition(.opacity.combined(with: .move(edge: .bottom)))
    }
}

/// Agent pane inside a profile: composer plus this profile's tasks.
struct ProfileAgentPane: View {
    @Environment(WorkspaceStore.self) private var store
    let profileId: String
    @State private var showNew = false

    var body: some View {
        let tasks = store.tasks(for: profileId)
        let currentCap = store.profile(profileId)?.settings.defaultMaxSteps ?? 24
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 10) {
                Button { showNew = true } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "sparkles")
                            .font(.body.weight(.semibold))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 40, height: 40)
                            .background(Palette.accent.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Let an agent use this profile").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("Default step limit: \(currentCap) steps · Tap to start a task.").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                        }
                        Spacer()
                        Image(systemName: "plus.circle.fill").font(.title3).foregroundStyle(Palette.accent)
                    }
                    .card(padding: 14)
                }
                .buttonStyle(PressableStyle())
            }

            HStack {
                Text("Browser step limit")
                    .font(Typo.caption.weight(.medium))
                    .foregroundStyle(Palette.textSecondary)
                Spacer()
                Menu {
                    ForEach([12, 24, 40, 75, 120, 200], id: \.self) { count in
                        Button("\(count == currentCap ? "✓ " : "")\(count) steps\(count == 24 ? " (Default)" : "")") {
                            Task { try? await store.setProfileDefaultMaxSteps(id: profileId, maxSteps: count == 24 ? nil : count) }
                        }
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "number.circle")
                        Text("\(currentCap) steps")
                    }
                    .font(Typo.monoSmall.weight(.semibold))
                    .foregroundStyle(Palette.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(Capsule().fill(Palette.accent.opacity(0.14)))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
            }

            SectionLabel(text: "Tasks", trailing: "\(tasks.count)")
            if tasks.isEmpty {
                Text("No tasks for this profile yet.")
                    .font(Typo.small).foregroundStyle(Palette.textTertiary)
            } else {
                ForEach(tasks) { t in
                    NavigationLink(value: TaskRoute(id: t.id)) { TaskCard(task: t) }
                        .buttonStyle(PressableStyle())
                }
            }
        }
        .sheet(isPresented: $showNew) { NewTaskSheet(profileId: profileId) }
    }
}

struct NewTaskSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profileId: String?
    var initialPrompt: String? = nil

    @State private var selectedProfile: String = ""
    @State private var task = ""
    @State private var url = ""
    @State private var maxSteps = 25
    @AppStorage("hollow.ios.autoApprove") private var autoApprove = false
    @AppStorage("hollow.ios.headless") private var headless = false
    @State private var working = false
    @State private var error: String?
    @FocusState private var focused: Bool

    private let examples = [
        "Open news.ycombinator.com and list the top five stories.",
        "Check example.com/pricing and summarise the plans.",
        "Open ipinfo.io/json and confirm the exit IP country matches this profile.",
    ]

    var body: some View {
        NavigationStack {
            Form {
                if store.isSample {
                    Section { SampleBanner() }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                Section("Profile") {
                    Picker("Profile", selection: $selectedProfile) {
                        ForEach(store.profiles) { p in Text(p.name).tag(p.id) }
                    }
                    .onChange(of: selectedProfile) { _, nextId in
                        maxSteps = store.profile(nextId)?.settings.defaultMaxSteps ?? 24
                    }
                }
                Section {
                    TextField("What should the agent do?", text: $task, axis: .vertical)
                        .lineLimit(4...8)
                        .focused($focused)
                } header: {
                    Text("Task")
                } footer: {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(store.recipes) { r in
                                Button { task = r.prompt } label: {
                                    Label(r.name, systemImage: "bookmark.fill")
                                        .font(Typo.caption).lineLimit(1)
                                        .padding(.horizontal, 10).padding(.vertical, 6)
                                        .background(Capsule().fill(Palette.accent.opacity(0.14)))
                                }
                                .buttonStyle(.plain)
                                .foregroundStyle(Palette.accent)
                            }
                            ForEach(examples, id: \.self) { ex in
                                Button { task = ex } label: {
                                    Text(ex).font(Typo.caption).lineLimit(1)
                                        .padding(.horizontal, 10).padding(.vertical, 6)
                                        .background(Capsule().fill(Palette.raised))
                                        .overlay(Capsule().strokeBorder(Palette.stroke))
                                }
                                .buttonStyle(.plain)
                                .foregroundStyle(Palette.textSecondary)
                            }
                        }
                        .padding(.top, 6)
                    }
                }
                Section {
                    Toggle(isOn: $autoApprove) {
                        Label("Auto-Approve steps", systemImage: autoApprove ? "bolt.fill" : "hand.raised")
                    }
                    .tint(Palette.live)

                    Toggle(isOn: $headless) {
                        Label("Run headless", systemImage: headless ? "eye.slash.fill" : "macwindow")
                    }
                    .tint(Palette.accent)

                    TextField("Start URL (optional)", text: $url)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .font(Typo.mono)
                    Stepper("Max steps: \(maxSteps)", value: $maxSteps, in: 5...200, step: 5)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach([12, 24, 40, 75, 120, 200], id: \.self) { preset in
                                Button { maxSteps = preset } label: {
                                    Text("\(preset) steps")
                                        .font(Typo.monoSmall.weight(maxSteps == preset ? .semibold : .regular))
                                        .foregroundStyle(maxSteps == preset ? Palette.accent : Palette.textSecondary)
                                        .padding(.horizontal, 11)
                                        .padding(.vertical, 7)
                                        .background(Capsule().fill(maxSteps == preset ? Palette.accent.opacity(0.18) : Palette.raised))
                                        .frame(minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                    if let suggestion = store.suggestedMaxSteps(profileId: selectedProfile) {
                        Button {
                            withAnimation(.snappy) { maxSteps = suggestion.steps }
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: maxSteps == suggestion.steps ? "checkmark.circle.fill" : "wand.and.stars")
                                    .foregroundStyle(Palette.live)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text("Suggested: \(suggestion.steps) steps")
                                        .font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                                    Text("Based on \(suggestion.runs) finished runs on this profile")
                                        .font(Typo.caption).foregroundStyle(Palette.textSecondary)
                                }
                                Spacer()
                                if maxSteps != suggestion.steps {
                                    Text("Use").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.accent)
                                }
                            }
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                } header: {
                    Text("Execution")
                } footer: {
                    Text(autoApprove
                         ? "Auto-Approve is ON: clicks, logins, and form submissions run unattended (encrypted cards and cookie reads remain protected)."
                         : "Pauses for your OK before submitting forms, payments, or posts.")
                }
                if let error {
                    Section { ErrorBanner(message: error) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                if !store.can(.startTask) {
                    Section { ScopeLockNote(kind: .startTask) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("New agent task")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working { ProgressView() } else {
                        Button("Start") { start() }
                            .fontWeight(.semibold)
                            .disabled(task.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || selectedProfile.isEmpty || !store.can(.startTask))
                    }
                }
            }
            .onAppear {
                let pid = profileId ?? store.profiles.first?.id ?? ""
                selectedProfile = pid
                maxSteps = store.profile(pid)?.settings.defaultMaxSteps ?? 24
                if let initialPrompt, task.isEmpty {
                    task = initialPrompt
                }
                focused = true
            }
        }
        .presentationDetents([.large])
    }

    private func start() {
        working = true
        error = nil
        let trimmedURL = url.trimmingCharacters(in: .whitespaces)
        let spec = AgentTaskSpec(
            task: task.trimmingCharacters(in: .whitespacesAndNewlines),
            url: trimmedURL.isEmpty ? nil : trimmedURL,
            maxSteps: maxSteps,
            credentials: [],
            idempotencyKey: UUID().uuidString,
            requireActionApproval: false,
            autoApprove: autoApprove,
            closureTier: autoApprove ? "auto" : nil,
            headless: headless ? true : nil
        )
        Task {
            do {
                try await store.startTask(profileId: selectedProfile, spec: spec)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
                if AgentAlerts.shared.isEnabled { _ = await AgentAlerts.shared.requestPermissionIfNeeded() }
            } catch is ActionQueuedError {
                // Queued for when the Mac is back; the toast says so.
                UINotificationFeedbackGenerator().notificationOccurred(.warning)
                dismiss()
            } catch {
                self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
            }
            working = false
        }
    }
}

// MARK: - Supporting Creation Sheets (Routines, Schedules, Watchers, Team Runs)

private struct NewRoutineSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var prompt = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Routine") {
                    TextField("Name (e.g. Morning Inbox Check)", text: $name)
                    TextField("Instructions in plain English…", text: $prompt, axis: .vertical)
                        .lineLimit(4...8)
                }
                if let error { Section { ErrorBanner(message: error) } }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Save Routine")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        Task {
                            do {
                                try await store.saveRecipe(
                                    name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                                    prompt: prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                                )
                                dismiss()
                            } catch { self.error = describe(error) }
                        }
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || prompt.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }
}

private struct NewScheduleSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var selectedProfile = ""
    @State private var cronish = "0 9 * * *"
    @State private var maxSteps = 24
    @State private var task = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Schedule") {
                    TextField("Schedule name", text: $name)
                    Picker("Profile", selection: $selectedProfile) {
                        ForEach(store.profiles) { p in Text(p.name).tag(p.id) }
                    }
                    TextField("Cron / cadence (e.g. 0 9 * * *)", text: $cronish).font(Typo.mono)
                    Stepper("Step limit: \(maxSteps) steps", value: $maxSteps, in: 5...200, step: 5)
                    TextField("Task instructions…", text: $task, axis: .vertical).lineLimit(3...6)
                }
                if let error { Section { ErrorBanner(message: error) } }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("New Schedule")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        Task {
                            do {
                                try await store.createSchedule(
                                    name: name.trimmingCharacters(in: .whitespaces),
                                    profileId: selectedProfile,
                                    task: task.trimmingCharacters(in: .whitespacesAndNewlines),
                                    cronish: cronish.trimmingCharacters(in: .whitespaces),
                                    maxSteps: maxSteps
                                )
                                dismiss()
                            } catch { self.error = describe(error) }
                        }
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || task.trimmingCharacters(in: .whitespaces).isEmpty || selectedProfile.isEmpty)
                }
            }
            .onAppear { selectedProfile = store.profiles.first?.id ?? "" }
        }
    }
}

private struct NewWatcherSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var selectedProfile = ""
    @State private var kind = "standing_goal"
    @State private var target = ""
    @State private var goal = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Standing Watcher") {
                    TextField("Watcher name", text: $name)
                    Picker("Profile", selection: $selectedProfile) {
                        ForEach(store.profiles) { p in Text(p.name).tag(p.id) }
                    }
                    Picker("Trigger kind", selection: $kind) {
                        Text("Standing Goal").tag("standing_goal")
                        Text("URL Changed").tag("url_changed")
                        Text("Webhook Event").tag("webhook_event")
                    }
                    TextField("Target URL or event name (optional)", text: $target).font(Typo.mono)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    TextField("What should Hollow check or do?", text: $goal, axis: .vertical).lineLimit(3...6)
                }
                if let error { Section { ErrorBanner(message: error) } }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Add Watcher")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        Task {
                            do {
                                try await store.createTrigger(
                                    name: name.trimmingCharacters(in: .whitespaces),
                                    profileId: selectedProfile,
                                    kind: kind,
                                    target: target,
                                    goalTemplate: goal.trimmingCharacters(in: .whitespacesAndNewlines)
                                )
                                dismiss()
                            } catch { self.error = describe(error) }
                        }
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || goal.trimmingCharacters(in: .whitespaces).isEmpty || selectedProfile.isEmpty)
                }
            }
            .onAppear { selectedProfile = store.profiles.first?.id ?? "" }
        }
    }
}

private struct NewTeamRunSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var topology = "hierarchical_dag"
    @State private var selectedProfile = ""
    @State private var selectedProfiles: Set<String> = []
    @State private var goal = ""
    @State private var url = ""
    @State private var doneCriteria = ""
    @State private var executeBrowser = true
    @AppStorage("hollow.ios.headless") private var headlessBrowser = false
    @State private var maxIterations = 3
    @State private var maxSteps = 24
    @State private var maxTokens = 24000
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Quick Templates") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            templateChip("Price & Policy Verify", topo: "hierarchical_dag", browser: true, tokens: 24000, goal: "Verify pricing tiers and refund terms in the live browser with cited evidence.")
                            templateChip("Multi-Profile Matrix", topo: "parallel_profiles", browser: true, tokens: 48000, goal: "Compare page pricing and availability across selected profiles and synthesize a matrix.")
                            templateChip("Adversarial Debate", topo: "adversarial_debate", browser: false, tokens: 32000, goal: "Run blinded dual assessments plus Devil's Advocate Critic and Arbiter synthesis.")
                            templateChip("Fast Spot Check", topo: "research_verify", browser: false, tokens: 12000, goal: "Rapidly research key claims and verify against done criteria.")
                        }
                        .padding(.vertical, 2)
                    }
                }

                Section("Topology & Target Profiles") {
                    Picker("Topology", selection: $topology) {
                        Text("Pipeline DAG").tag("hierarchical_dag")
                        Text("Parallel Profiles").tag("parallel_profiles")
                        Text("Adversarial Debate").tag("adversarial_debate")
                        Text("Research & Verify").tag("research_verify")
                    }

                    if !store.profiles.isEmpty {
                        if topology == "parallel_profiles" {
                            ForEach(store.profiles) { p in
                                let picked = selectedProfiles.contains(p.id)
                                Button {
                                    if picked { selectedProfiles.remove(p.id) } else { selectedProfiles.insert(p.id) }
                                } label: {
                                    HStack {
                                        Image(systemName: picked ? "checkmark.circle.fill" : "circle")
                                            .foregroundStyle(picked ? Palette.accent : Palette.textTertiary)
                                        Text(p.name).foregroundStyle(Palette.text)
                                        Spacer()
                                    }
                                }
                                .buttonStyle(.plain)
                            }
                        } else {
                            Picker("Profile", selection: $selectedProfile) {
                                ForEach(store.profiles) { p in Text(p.name).tag(p.id) }
                            }
                        }
                    }
                }

                Section("Multi-Agent Goal & Budgets") {
                    TextField("Goal for specialist team…", text: $goal, axis: .vertical)
                        .lineLimit(3...6)
                    TextField("Starting URL (optional)", text: $url).font(Typo.mono)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    TextField("Done criteria (optional)", text: $doneCriteria)
                    Toggle("Execute & await live browser actions", isOn: $executeBrowser)
                        .tint(Palette.live)
                    Stepper("Specialist rounds: \(maxIterations)", value: $maxIterations, in: 1...12)
                    Picker("Token budget", selection: $maxTokens) {
                        Text("12k tokens").tag(12000)
                        Text("24k tokens").tag(24000)
                        Text("48k tokens").tag(48000)
                        Text("96k tokens").tag(96000)
                    }
                    if executeBrowser {
                        Toggle(isOn: $headlessBrowser) {
                            Label("Run browser headless", systemImage: headlessBrowser ? "eye.slash.fill" : "macwindow")
                        }
                        .tint(Palette.accent)
                        Stepper("Browser step limit: \(maxSteps)", value: $maxSteps, in: 5...200, step: 5)
                    }
                }
                if let error { Section { ErrorBanner(message: error) } }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Start Team Run")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Launch") {
                        Task {
                            do {
                                let multi = topology == "parallel_profiles" ? Array(selectedProfiles).sorted() : []
                                let primary = topology == "parallel_profiles" ? multi.first : (selectedProfile.isEmpty ? nil : selectedProfile)
                                try await store.startTeamRun(
                                    profileId: primary,
                                    profileIds: multi,
                                    topology: topology,
                                    goal: goal.trimmingCharacters(in: .whitespacesAndNewlines),
                                    url: url.trimmingCharacters(in: .whitespaces),
                                    doneCriteria: doneCriteria.trimmingCharacters(in: .whitespaces),
                                    executeBrowser: executeBrowser,
                                    headless: (executeBrowser && headlessBrowser) ? true : nil,
                                    awaitBrowser: true,
                                    maxIterations: maxIterations,
                                    maxSteps: executeBrowser ? maxSteps : nil,
                                    maxTokens: maxTokens
                                )
                                dismiss()
                            } catch { self.error = describe(error) }
                        }
                    }
                    .disabled(goal.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .onAppear {
                selectedProfile = store.profiles.first?.id ?? ""
                selectedProfiles = Set(store.profiles.prefix(2).map(\.id))
            }
        }
    }

    private func templateChip(_ label: String, topo: String, browser: Bool, tokens: Int, goal presetGoal: String) -> some View {
        Button(label) {
            topology = topo
            executeBrowser = browser
            maxTokens = tokens
            goal = presetGoal
        }
        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
    }
}
