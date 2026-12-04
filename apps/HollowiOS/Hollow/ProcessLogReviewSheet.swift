import SwiftUI
import UIKit

enum ProcessLogReviewTarget: Identifiable {
    case teamRun(OrchestrationRun)
    case watcher(ProactiveTrigger)
    case schedule(ScheduleEntry)

    var id: String {
        switch self {
        case .teamRun(let r): return "team-\(r.id)"
        case .watcher(let t): return "watcher-\(t.id)"
        case .schedule(let s): return "schedule-\(s.id)"
        }
    }
}

struct ProcessLogReviewSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let target: ProcessLogReviewTarget

    var body: some View {
        NavigationStack {
            Group {
                switch target {
                case .teamRun(let run):
                    TeamRunDetailSheet(initialRun: run)
                case .watcher(let trigger):
                    WatcherDetailSheet(initialTrigger: trigger)
                case .schedule(let schedule):
                    ScheduleDetailSheet(schedule: schedule)
                }
            }
            .navigationDestination(for: TaskRoute.self) { TaskDetailView(taskId: $0.id) }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

// MARK: - Multi-Agent Team Run Review

private struct TeamRunDetailSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let initialRun: OrchestrationRun

    enum SectionScope: String, CaseIterable, Identifiable {
        case all = "All"
        case workers = "Workers"
        case blackboard = "Blackboard"
        case result = "Arbiter & Output"
        var id: String { rawValue }
    }

    @State private var detail: OrchestrationDetail
    @State private var scope: SectionScope = .all
    @State private var copied = false
    @State private var steerNote = ""
    @State private var isSteering = false

    init(initialRun: OrchestrationRun) {
        self.initialRun = initialRun
        self._detail = State(initialValue: OrchestrationDetail(run: initialRun))
    }

    private var run: OrchestrationRun { detail.run }
    private var sortedMessages: [OrchestrationWorkerMessage] {
        detail.messages.sorted { $0.seq < $1.seq }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 8) {
                    PillBadge(text: run.state.uppercased(), tint: run.isLive || run.state == "done" ? Palette.live : Palette.starting, filled: run.isLive)
                    PillBadge(text: run.inferredTopologyLabel, tint: Palette.accent)
                    PillBadge(text: "Iter \(run.iterationsUsed)/\(run.maxIterations)", tint: Palette.accent)
                    PillBadge(text: "\(run.tokensUsed)/\(run.maxTokens) tok", tint: Palette.textSecondary)
                    Spacer()
                    Button {
                        UIPasteboard.general.string = exportSummary()
                        copied = true
                    } label: {
                        Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                    if run.isLive {
                        Button("Stop") {
                            Task { try? await store.cancelTeamRun(id: run.id) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    } else {
                        Button(role: .destructive) {
                            Task {
                                try? await store.deleteTeamRun(id: run.id)
                                dismiss()
                            }
                        } label: {
                            Image(systemName: "trash")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Goal & Live Steering")
                    Text(run.goal).font(Typo.headline).foregroundStyle(Palette.text)
                    if !run.doneCriteria.isEmpty {
                        Text(run.doneCriteria).font(Typo.small).foregroundStyle(Palette.textSecondary)
                    }
                    if let err = run.error, !err.isEmpty {
                        Text(err).font(Typo.small).foregroundStyle(Palette.failed)
                    }
                    HStack(spacing: 8) {
                        TextField("Send directive onto Shared Blackboard…", text: $steerNote)
                            .textFieldStyle(.roundedBorder)
                            .font(Typo.small)
                        Button {
                            let note = steerNote.trimmingCharacters(in: .whitespacesAndNewlines)
                            guard !note.isEmpty else { return }
                            isSteering = true
                            Task {
                                defer { isSteering = false }
                                if let updated = try? await store.steerTeamRun(id: run.id, note: note) {
                                    detail = updated
                                    steerNote = ""
                                }
                            }
                        } label: {
                            Label(isSteering ? "Sending…" : "Steer", systemImage: "paperplane.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: run.isLive, compact: true))
                        .disabled(isSteering || steerNote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
                .card(padding: 14)

                Picker("Section", selection: $scope.animation(.snappy)) {
                    ForEach(SectionScope.allCases) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)

                if scope == .all {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Plan DAG", trailing: "\(run.planDag.count)")
                        if run.planDag.isEmpty {
                            Text("No plan DAG nodes recorded.").font(Typo.small).foregroundStyle(Palette.textTertiary).card(padding: 14)
                        } else {
                            ForEach(run.planDag) { node in
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack {
                                        if let role = node.assignedRole {
                                            PillBadge(text: role.uppercased(), tint: Palette.accent)
                                        }
                                        Text(node.title).font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                                        Spacer()
                                        PillBadge(text: node.status, tint: node.status == "done" ? Palette.live : Palette.starting)
                                    }
                                    if let ev = node.evidence, !ev.isEmpty {
                                        Text(ev).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                                    }
                                }
                                .card(padding: 12)
                            }
                        }
                    }
                }

                if scope == .all || scope == .workers {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Worker Stream", trailing: "\(max(sortedMessages.count, run.artifacts.count))")
                        if sortedMessages.isEmpty && run.artifacts.isEmpty {
                            Text("Waiting for specialist worker outputs…").font(Typo.small).foregroundStyle(Palette.textTertiary).card(padding: 14)
                        } else if !sortedMessages.isEmpty {
                            ForEach(sortedMessages) { msg in
                                workerRow(seq: msg.seq, header: "\(msg.fromRole) → \(msg.toRole)", artifact: msg.artifact)
                            }
                        } else {
                            ForEach(Array(run.artifacts.enumerated()), id: \.offset) { i, art in
                                workerRow(seq: i + 1, header: "\(art.role) → coordinator", artifact: art)
                            }
                        }
                    }
                }

                if scope == .all || scope == .blackboard {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Shared Blackboard", trailing: "\(detail.blackboard.count)")
                        if detail.blackboard.isEmpty {
                            Text("No blackboard keys recorded yet.").font(Typo.small).foregroundStyle(Palette.textTertiary).card(padding: 14)
                        } else {
                            ForEach(detail.blackboard) { bb in
                                VStack(alignment: .leading, spacing: 6) {
                                    HStack {
                                        Text(bb.key).font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.text)
                                        PillBadge(text: bb.authorRole, tint: Palette.accent)
                                        PillBadge(text: "fence #\(bb.fencingToken)", tint: Palette.live)
                                        Spacer()
                                    }
                                    Text(bb.value.prettyText)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textSecondary)
                                }
                                .card(padding: 12)
                            }
                        }
                    }
                }

                if scope == .all || scope == .result {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Arbiter Resolutions", trailing: "\(run.arbiterNotes.count)")
                        if run.arbiterNotes.isEmpty {
                            Text("No blackboard conflicts required Arbiter arbitration.").font(Typo.small).foregroundStyle(Palette.textTertiary).card(padding: 14)
                        } else {
                            ForEach(Array(run.arbiterNotes.enumerated()), id: \.offset) { _, arb in
                                VStack(alignment: .leading, spacing: 6) {
                                    HStack {
                                        Text(arb.key).font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.text)
                                        PillBadge(text: arb.contendingRoles.joined(separator: " vs "), tint: Palette.starting)
                                    }
                                    Text(arb.rationale).font(Typo.small).foregroundStyle(Palette.text)
                                    if let chosen = arb.chosenValue {
                                        Text(chosen.prettyText).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                                    }
                                }
                                .card(padding: 12)
                            }
                        }

                        if let finalText = run.finalResult ?? run.finalArtifactJson, !finalText.isEmpty {
                            SectionLabel(text: "Final Output")
                            Text(finalText)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .card(padding: 14)
                        }
                    }
                }
            }
            .padding(18)
        }
        .background(HollowBackdrop())
        .navigationTitle("Team Workbench")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: run.id) {
            if let fresh = try? await store.fetchOrchestrationDetail(id: run.id) {
                detail = fresh
            }
            while !Task.isCancelled && detail.run.isLive {
                try? await Task.sleep(for: .milliseconds(1500))
                if let fresh = try? await store.fetchOrchestrationDetail(id: run.id) {
                    detail = fresh
                }
            }
        }
    }

    private func workerRow(seq: Int, header: String, artifact: OrchestrationWorkerArtifact) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                PillBadge(text: "#\(seq) \(header)", tint: Palette.accent)
                PillBadge(text: artifact.status, tint: artifact.status == "converged" || artifact.status == "completed" ? Palette.live : Palette.starting)
                Spacer()
                Text("\(Int((artifact.confidence * 100).rounded()))%")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textTertiary)
            }
            Text(artifact.summary).font(Typo.small).foregroundStyle(Palette.text)
            ForEach(Array(artifact.claims.enumerated()), id: \.offset) { _, c in
                Text(c.prettyText).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
            }
            ForEach(Array(artifact.allDispatchedBrowserTasks.enumerated()), id: \.offset) { _, item in
                NavigationLink(value: TaskRoute(id: item.taskId)) {
                    Label("Inspect Browser Task \(String(item.taskId.prefix(8)))…", systemImage: "play.rectangle")
                        .font(Typo.caption.weight(.semibold))
                        .foregroundStyle(Palette.live)
                }
            }
            ForEach(artifact.blockers, id: \.self) { b in
                Text("Blocker: \(b)").font(Typo.caption).foregroundStyle(Palette.failed)
            }
        }
        .card(padding: 12)
    }

    private func exportSummary() -> String {
        var lines = [
            "Run \(run.id) [\(run.state)]",
            "Goal: \(run.goal)",
            "Done Criteria: \(run.doneCriteria)",
            "Iterations: \(run.iterationsUsed)/\(run.maxIterations) Tokens: \(run.tokensUsed)/\(run.maxTokens)",
            "",
        ]
        for m in sortedMessages {
            lines.append("#\(m.seq) \(m.fromRole) -> \(m.toRole): \(m.artifact.summary)")
        }
        for b in detail.blackboard {
            lines.append("BB \(b.key) (#\(b.fencingToken) \(b.authorRole)): \(b.value.compactText)")
        }
        if let finalText = run.finalResult { lines.append("\nFinal:\n\(finalText)") }
        return lines.joined(separator: "\n")
    }
}

// MARK: - Standing Watcher Review

private struct WatcherDetailSheet: View {
    @Environment(WorkspaceStore.self) private var store
    let initialTrigger: ProactiveTrigger

    private var trigger: ProactiveTrigger {
        store.triggers.first(where: { $0.id == initialTrigger.id }) ?? initialTrigger
    }

    private var matchingLogs: [AgentActivityItem] {
        let tag = "[\(trigger.id)]"
        return store.agentActivityLogs.filter {
            $0.source == "proactive" && ($0.detail?.contains(tag) == true || $0.detail?.contains(trigger.name) == true)
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        PillBadge(text: trigger.kindLabel, tint: Palette.accent)
                        PillBadge(text: "Fired \(trigger.fireCount)×", tint: Palette.live)
                        Spacer()
                        Button {
                            Task { _ = try? await store.fireTriggerNow(id: trigger.id) }
                        } label: {
                            Label("Run Now", systemImage: "bolt.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                    }
                    Text(trigger.goalTemplate).font(Typo.body).foregroundStyle(Palette.text)
                    if let cond = trigger.conditionSummary {
                        FactRow(label: "Condition", value: cond)
                    }
                    FactRow(label: "Cooldown", value: "\(trigger.cooldownSecs)s")
                    FactRow(label: "Last Fired", value: trigger.lastFiredAt ?? "Never")
                    if let hash = trigger.lastObservedHash {
                        FactRow(label: "Baseline SHA-256", value: hash)
                    }
                }
                .card(padding: 14)

                SectionLabel(text: "Watcher Audit Log", trailing: "\(matchingLogs.count)")
                if matchingLogs.isEmpty {
                    Text("No watcher events recorded yet. Tap Run Now or wait for the next trigger.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textTertiary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .card(padding: 14)
                } else {
                    ForEach(matchingLogs) { row in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                PillBadge(text: row.action, tint: row.action.contains("blocked") || row.action.contains("error") ? Palette.failed : Palette.live)
                                Spacer()
                                Text(row.createdAt).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                            }
                            if let d = row.detail {
                                Text(d).font(Typo.small).foregroundStyle(Palette.text)
                            }
                            if let tid = row.taskId {
                                NavigationLink(value: TaskRoute(id: tid)) {
                                    Label("Inspect Browser Task →", systemImage: "play.rectangle")
                                        .font(Typo.caption.weight(.semibold))
                                        .foregroundStyle(Palette.accent)
                                }
                            }
                        }
                        .card(padding: 12)
                    }
                }
            }
            .padding(18)
        }
        .background(HollowBackdrop())
        .navigationTitle(trigger.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await store.refreshAgentActivity()
        }
    }
}

// MARK: - Schedule Review

private struct ScheduleDetailSheet: View {
    @Environment(WorkspaceStore.self) private var store
    let schedule: ScheduleEntry
    @State private var runs: [ScheduleRunItem] = []

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel(text: "Scheduled Prompt")
                    Text(schedule.task).font(Typo.body).foregroundStyle(Palette.text)
                    FactRow(label: "Schedule", value: schedule.cronish ?? "Interval")
                }
                .card(padding: 14)

                SectionLabel(text: "Recent Fires & Refusals", trailing: "\(runs.count)")
                if runs.isEmpty {
                    Text("No fires recorded since server start.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textTertiary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .card(padding: 14)
                } else {
                    ForEach(runs) { r in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                PillBadge(text: r.state.uppercased(), tint: r.state == "started" ? Palette.live : Palette.failed)
                                Spacer()
                                Text(r.firedAt).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                            }
                            if let d = r.detail {
                                Text(d).font(Typo.small).foregroundStyle(Palette.textSecondary)
                            }
                            if let tid = r.taskId {
                                NavigationLink(value: TaskRoute(id: tid)) {
                                    Label("Inspect Browser Task →", systemImage: "play.rectangle")
                                        .font(Typo.caption.weight(.semibold))
                                        .foregroundStyle(Palette.accent)
                                }
                            }
                        }
                        .card(padding: 12)
                    }
                }
            }
            .padding(18)
        }
        .background(HollowBackdrop())
        .navigationTitle(schedule.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            runs = await store.fetchScheduleRuns(id: schedule.id)
        }
    }
}
