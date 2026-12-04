//
//  ProcessLogReviewSheet.swift
//  Hollow
//
//  End-to-end detailed process log review sheets for:
//  - Multi-Agent Team Runs (Plan DAG -> Worker Contracts -> Blackboard -> Arbiter -> Browser Steps -> Final Output)
//  - Standing Watchers & Proactive Goals (Condition, Hash/Cooldown, Daily Budget, Execution Audit Log + Browser Steps)
//  - Scheduled Routines (Cadence, Task Prompt, Fires/Refusals + Browser Steps)
//  - Unified Automation Audit Stream (Cross-subsystem timeline with source filter & 1-click drill-down)
//

import AppKit
import SwiftUI

enum ProcessLogReviewTarget: Identifiable {
    case teamRun(OrchestrationRunModel)
    case watcher(ProactiveTriggerModel)
    case schedule(ScheduleViewModel)
    case auditStream

    var id: String {
        switch self {
        case .teamRun(let r): return "team-\(r.id)"
        case .watcher(let t): return "watcher-\(t.id)"
        case .schedule(let s): return "schedule-\(s.id)"
        case .auditStream: return "audit-stream"
        }
    }
}

struct ProcessLogReviewSheetModifier: ViewModifier {
    @Bindable var model: AppModel
    @Binding var target: ProcessLogReviewTarget?
    var onOpenTeamRun: ((OrchestrationRunModel) -> Void)? = nil

    func body(content: Content) -> some View {
        content.sheet(item: $target) { selected in
            ProcessLogReviewSheet(
                model: model,
                target: selected,
                onSelectTarget: { next in target = next },
                onDismiss: { target = nil }
            )
            .frame(minWidth: 760, idealWidth: 860, minHeight: 620, idealHeight: 700)
        }
    }
}

private struct ReplayTaskSelection: Identifiable {
    let task: AgentTaskView
    let profileName: String
    var id: String { task.id }
}

struct ProcessLogReviewSheet: View {
    @Bindable var model: AppModel
    let target: ProcessLogReviewTarget
    var onSelectTarget: ((ProcessLogReviewTarget) -> Void)? = nil
    let onDismiss: () -> Void

    @State private var replaySelection: ReplayTaskSelection? = nil
    @State private var loadingTaskId: String? = nil

    var body: some View {
        Group {
            switch target {
            case .teamRun(let run):
                TeamRunProcessReviewView(
                    model: model,
                    initialRun: run,
                    loadingTaskId: loadingTaskId,
                    onInspectBrowserTask: { taskId, fallbackProfileId in
                        openBrowserTaskReplay(taskId: taskId, fallbackProfileId: fallbackProfileId)
                    },
                    onDismiss: onDismiss
                )
            case .watcher(let trigger):
                WatcherProcessReviewView(
                    model: model,
                    initialTrigger: trigger,
                    loadingTaskId: loadingTaskId,
                    onInspectBrowserTask: { taskId, fallbackProfileId in
                        openBrowserTaskReplay(taskId: taskId, fallbackProfileId: fallbackProfileId)
                    },
                    onDismiss: onDismiss
                )
            case .schedule(let schedule):
                ScheduleProcessReviewView(
                    model: model,
                    schedule: schedule,
                    loadingTaskId: loadingTaskId,
                    onInspectBrowserTask: { taskId, fallbackProfileId in
                        openBrowserTaskReplay(taskId: taskId, fallbackProfileId: fallbackProfileId)
                    },
                    onDismiss: onDismiss
                )
            case .auditStream:
                AuditStreamReviewView(
                    model: model,
                    loadingTaskId: loadingTaskId,
                    onInspectBrowserTask: { taskId, fallbackProfileId in
                        openBrowserTaskReplay(taskId: taskId, fallbackProfileId: fallbackProfileId)
                    },
                    onOpenTeamRun: { run in
                        onSelectTarget?(.teamRun(run))
                    },
                    onDismiss: onDismiss
                )
            }
        }
        .background(Palette.panel)
        .sheet(item: $replaySelection) { sel in
            TaskReplaySheet(task: sel.task, profileName: sel.profileName) {
                replaySelection = nil
            }
        }
    }

    private func openBrowserTaskReplay(taskId: String, fallbackProfileId: String?) {
        if let existing = model.agentTasks.first(where: { $0.id == taskId }) {
            let pName = profileDisplayName(for: existing.profileId, in: model)
            replaySelection = ReplayTaskSelection(task: existing, profileName: pName)
            return
        }
        guard let api = model.server.api else { return }
        loadingTaskId = taskId
        Task {
            defer { loadingTaskId = nil }
            if let fetched = try? await api.getTask(id: taskId) {
                let pName = profileDisplayName(for: fetched.profileId, in: model)
                replaySelection = ReplayTaskSelection(task: fetched, profileName: pName)
            } else if let fallbackProfileId {
                model.openProfileAgent(profileId: fallbackProfileId)
            }
        }
    }
}

@MainActor
private func profileDisplayName(for profileId: String?, in model: AppModel) -> String {
    guard let profileId, !profileId.isEmpty else { return "Unbound" }
    return model.profiles.first(where: { $0.id == profileId })?.name
        ?? (String(profileId.prefix(8)) + "…")
}

private func copyTextToPasteboard(_ text: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
}

// MARK: - 1. Multi-Agent Team Run Process Log Review

struct TeamRunProcessReviewView: View {
    @Bindable var model: AppModel
    let initialRun: OrchestrationRunModel
    let loadingTaskId: String?
    let onInspectBrowserTask: (String, String?) -> Void
    let onDismiss: () -> Void

    enum SectionFilter: String, CaseIterable, Identifiable {
        case all = "Complete Process"
        case dag = "Plan DAG"
        case workers = "Worker Stream"
        case blackboard = "Blackboard"
        case arbiter = "Arbiter & Output"
        var id: String { rawValue }
    }

    @State private var detail: OrchestrationDetailModel
    @State private var filter: SectionFilter = .all
    @State private var isRefreshing = false
    @State private var copiedFullLog = false
    @State private var steerInput = ""
    @State private var isSteering = false
    @State private var savedAsRoutine = false

    init(
        model: AppModel,
        initialRun: OrchestrationRunModel,
        loadingTaskId: String?,
        onInspectBrowserTask: @escaping (String, String?) -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.model = model
        self.initialRun = initialRun
        self.loadingTaskId = loadingTaskId
        self.onInspectBrowserTask = onInspectBrowserTask
        self.onDismiss = onDismiss
        self._detail = State(initialValue: OrchestrationDetailModel(run: initialRun))
    }

    private var run: OrchestrationRunModel { detail.run }
    private var sortedMessages: [OrchestrationWorkerMessageModel] {
        detail.messages.sorted { $0.seq < $1.seq }
    }

    private var dispatchedBrowserTasks: [(taskId: String, profileId: String?)] {
        var seen = Set<String>()
        var out: [(taskId: String, profileId: String?)] = []
        for msg in sortedMessages {
            for item in msg.artifact.allDispatchedBrowserTasks where seen.insert(item.taskId).inserted {
                out.append(item)
            }
        }
        for item in run.allDispatchedBrowserTasks where seen.insert(item.taskId).inserted {
            out.append(item)
        }
        let pid = run.profileId
        for entry in model.agentActivityLogs where entry.source == "orchestrator"
            && entry.action == "orchestration_browser_dispatched"
            && (entry.profileId == pid || pid == nil)
            && entry.createdAt >= run.createdAt
        {
            if let tid = entry.taskId, !tid.isEmpty, seen.insert(tid).inserted {
                out.append((tid, entry.profileId))
            }
        }
        return out
    }

    private var runAuditRows: [AgentActivityLogEntryModel] {
        let tag = "[\(run.id)]"
        return model.agentActivityLogs.filter { entry in
            entry.source == "orchestrator" && (entry.detail?.contains(tag) == true)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            headerBar
            HairlineDivider()
            filterBar
            HairlineDivider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    goalAndCriteriaCard

                    if filter == .all && !detail.run.isLive {
                        finalResultSection
                    }

                    if filter == .all || filter == .dag {
                        planDagSection
                    }
                    if filter == .all || filter == .workers {
                        workerStreamSection
                    }
                    if filter == .all || filter == .blackboard {
                        blackboardSection
                    }
                    if filter == .all || filter == .arbiter {
                        arbiterSection
                        if filter == .arbiter || detail.run.isLive {
                            finalResultSection
                        }
                        auditEventsSection
                    }
                }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .task(id: run.id) {
            await refreshDetail()
            while !Task.isCancelled && detail.run.isLive {
                try? await Task.sleep(for: .milliseconds(1500))
                await refreshDetail()
            }
        }
    }

    private var headerBar: some View {
        HStack(alignment: .center, spacing: 12) {
            Image(systemName: "person.3.sequence.fill")
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Palette.accent)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text("Multi-Agent Workbench")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    PillBadge(
                        text: stateLabel(run.state),
                        tint: stateTint(run.state)
                    )
                    PillBadge(
                        text: run.inferredTopology.title,
                        tint: Palette.accent
                    )
                    if let pid = run.profileId {
                        PillBadge(text: profileDisplayName(for: pid, in: model), tint: Palette.accent)
                    }
                }
                Text("Run ID \(run.id) · Created \(run.createdAt)")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                    .textSelection(.enabled)
            }

            Spacer()

            Button {
                Task { await refreshDetail() }
            } label: {
                Label(isRefreshing ? "Refreshing…" : "Refresh", systemImage: "arrow.clockwise")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            .disabled(isRefreshing)

            Button {
                copyTextToPasteboard(buildAuditExportText())
                copiedFullLog = true
                Task {
                    try? await Task.sleep(for: .seconds(2))
                    copiedFullLog = false
                }
            } label: {
                Label(copiedFullLog ? "Copied" : "Copy Full Log", systemImage: copiedFullLog ? "checkmark" : "doc.on.doc")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

            if run.isLive {
                Button("Stop Run") {
                    Task {
                        await model.cancelMultiAgentRun(id: run.id)
                        await refreshDetail()
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            } else {
                Button {
                    Task {
                        await model.deleteMultiAgentRun(id: run.id)
                        onDismiss()
                    }
                } label: {
                    Label("Delete", systemImage: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }

            Button("Close", action: onDismiss)
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private var filterBar: some View {
        HStack(spacing: 8) {
            ForEach(SectionFilter.allCases) { tab in
                let selected = filter == tab
                Button {
                    filter = tab
                } label: {
                    Text(tab.rawValue)
                        .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                        .foregroundStyle(selected ? Palette.text : Palette.textDim)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(selected ? Palette.raised : Color.clear)
                        )
                }
                .buttonStyle(.plain)
            }

            Spacer()

            HStack(spacing: 10) {
                Text("Iter \(run.iterationsUsed)/\(run.maxIterations)")
                Text("Tokens \(run.tokensUsed)/\(run.maxTokens)")
                Text("\(detail.blackboard.count) Blackboard")
                Text("\(run.arbiterNotes.count) Arbiter")
            }
            .font(Typo.monoSmall)
            .foregroundStyle(Palette.textDim)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .background(Palette.inset)
    }

    private var goalAndCriteriaCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    SectionLabel(text: "Goal, Stage Pipeline & Live Steering")
                    Spacer()
                }

                Text(run.goal)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .textSelection(.enabled)

                TeamRunPipelineStrip(run: run, compact: false)

                if !dispatchedBrowserTasks.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(Array(dispatchedBrowserTasks.enumerated()), id: \.offset) { _, item in
                                let pLabel = profileDisplayName(for: item.profileId ?? run.profileId, in: model)
                                Button {
                                    onInspectBrowserTask(item.taskId, item.profileId ?? run.profileId)
                                } label: {
                                    Label(
                                        loadingTaskId == item.taskId
                                            ? "Loading \(pLabel)…"
                                            : "Inspect \(pLabel) Steps →",
                                        systemImage: "play.rectangle.on.rectangle"
                                    )
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                .disabled(loadingTaskId == item.taskId)
                            }
                        }
                    }
                }

                HStack(spacing: 8) {
                    TextField(
                        run.isLive
                            ? "Steer live team run (writes high-priority operator directive onto Shared Blackboard)…"
                            : "Append operator directive note onto Shared Blackboard…",
                        text: $steerInput
                    )
                    .textFieldStyle(.roundedBorder)
                    Button {
                        let note = steerInput.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !note.isEmpty else { return }
                        isSteering = true
                        Task {
                            defer { isSteering = false }
                            if let updated = await model.steerMultiAgentRun(id: run.id, note: note) {
                                detail = updated
                                steerInput = ""
                            }
                        }
                    } label: {
                        Label(isSteering ? "Sending…" : "Send Steer", systemImage: "paperplane.fill")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: run.isLive, compact: true))
                    .disabled(isSteering || steerInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("DONE CRITERIA")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                    Text(run.doneCriteria)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .textSelection(.enabled)
                }

                if let err = run.error, !err.isEmpty {
                    HStack(spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(Palette.failed)
                        Text(err)
                            .font(Typo.small)
                            .foregroundStyle(Palette.failed)
                            .textSelection(.enabled)
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.failed.opacity(0.12)))
                }
            }
        }
    }

    private var planDagSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Execution Plan DAG", trailing: "\(run.planDag.count)")
            Card {
                if run.planDag.isEmpty {
                    Text("No plan DAG nodes recorded yet.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 8) {
                        ForEach(run.planDag) { node in
                            HStack(alignment: .top, spacing: 10) {
                                StatusDot(
                                    color: dagColor(node.status),
                                    size: 7,
                                    glow: node.status == "running"
                                )
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        if let role = node.assignedRole, !role.isEmpty {
                                            PillBadge(text: role.uppercased(), tint: roleTint(role))
                                        }
                                        Text(node.title)
                                            .font(.system(size: 13, weight: .semibold))
                                            .foregroundStyle(Palette.text)
                                        PillBadge(text: node.status.replacingOccurrences(of: "_", with: " "), tint: dagColor(node.status))
                                        if let deps = node.dependsOn, !deps.isEmpty {
                                            Text("after \(deps.joined(separator: ", "))")
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                    }
                                    if let ev = node.evidence, !ev.isEmpty {
                                        Text(ev)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                            .textSelection(.enabled)
                                    }
                                }
                                Spacer()
                            }
                            .padding(10)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }

    private var workerStreamSection: some View {
        let messages = sortedMessages
        let countLabel = messages.isEmpty ? "\(run.artifacts.count)" : "\(messages.count)"
        return VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Chronological Specialist Worker Stream", trailing: countLabel)
            Card {
                if messages.isEmpty && run.artifacts.isEmpty {
                    Text(run.isLive ? "Waiting for specialist worker outputs…" : "No worker artifacts recorded.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else if !messages.isEmpty {
                    VStack(spacing: 10) {
                        ForEach(messages) { msg in
                            workerArtifactRow(
                                seq: msg.seq,
                                title: "\(msg.fromRole.capitalized) → \(msg.toRole.capitalized)",
                                timestamp: msg.createdAt,
                                artifact: msg.artifact
                            )
                        }
                    }
                } else {
                    VStack(spacing: 10) {
                        ForEach(Array(run.artifacts.enumerated()), id: \.offset) { idx, artifact in
                            workerArtifactRow(
                                seq: idx + 1,
                                title: "\(artifact.role.capitalized) → Coordinator",
                                timestamp: nil,
                                artifact: artifact
                            )
                        }
                    }
                }
            }
        }
    }

    private func workerArtifactRow(
        seq: Int,
        title: String,
        timestamp: String?,
        artifact: OrchestrationWorkerArtifactModel
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                PillBadge(text: "#\(seq)", tint: Palette.textDim)
                PillBadge(text: title, tint: roleTint(artifact.role))
                PillBadge(text: artifact.subtaskId, tint: Palette.accent)
                PillBadge(
                    text: artifact.status,
                    tint: artifact.status == "converged" || artifact.status == "completed" ? Palette.live : Palette.starting
                )
                PillBadge(text: "\(Int((artifact.confidence * 100).rounded()))% conf", tint: Palette.accent)
                Spacer()
                if let timestamp {
                    Text(timestamp)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                }
            }

            Text(artifact.summary)
                .font(.system(size: 13))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)

            if !artifact.claims.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text("CLAIMS (\(artifact.claims.count))")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                    ForEach(Array(artifact.claims.enumerated()), id: \.offset) { _, claim in
                        Text(claim.prettyText)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .textSelection(.enabled)
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel))
                    }
                }
            }

            if let browserTaskId = artifact.dispatchedBrowserTaskId {
                Button {
                    onInspectBrowserTask(browserTaskId, run.profileId)
                } label: {
                    Label(
                        loadingTaskId == browserTaskId ? "Loading Browser Steps…" : "Inspect Live Browser Task \(String(browserTaskId.prefix(8)))…",
                        systemImage: "play.rectangle"
                    )
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                .disabled(loadingTaskId == browserTaskId)
            }

            if !artifact.proposedActions.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text("PROPOSED ACTIONS (\(artifact.proposedActions.count))")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                    ForEach(Array(artifact.proposedActions.enumerated()), id: \.offset) { _, act in
                        Text(act.compactText)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .textSelection(.enabled)
                    }
                }
            }

            if !artifact.evidenceUrls.isEmpty {
                Text("Evidence URLs: \(artifact.evidenceUrls.joined(separator: ", "))")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.accent)
                    .textSelection(.enabled)
            }

            if !artifact.blockers.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    Text("BLOCKERS")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.failed)
                    ForEach(artifact.blockers, id: \.self) { b in
                        Text("• \(b)")
                            .font(Typo.small)
                            .foregroundStyle(Palette.failed)
                            .textSelection(.enabled)
                    }
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
    }

    private var blackboardSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Shared Lease-Fenced Blackboard", trailing: "\(detail.blackboard.count)")
            Card {
                if detail.blackboard.isEmpty {
                    Text("No blackboard keys written yet.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 8) {
                        ForEach(detail.blackboard) { entry in
                            VStack(alignment: .leading, spacing: 6) {
                                HStack(spacing: 8) {
                                    Text(entry.key)
                                        .font(Typo.mono.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: entry.authorRole, tint: roleTint(entry.authorRole))
                                    PillBadge(text: "fence #\(entry.fencingToken)", tint: Palette.accent)
                                    PillBadge(text: "\(Int((entry.confidence * 100).rounded()))%", tint: Palette.live)
                                    Spacer()
                                    Text(entry.updatedAt)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                }
                                Text(entry.value.prettyText)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .textSelection(.enabled)
                                    .padding(8)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel))
                            }
                            .padding(10)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }

    private var arbiterSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Arbiter Conflict Resolutions", trailing: "\(run.arbiterNotes.count)")
            Card {
                if run.arbiterNotes.isEmpty {
                    Text("No cross-role blackboard conflicts required Arbiter resolution.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 8) {
                        ForEach(Array(run.arbiterNotes.enumerated()), id: \.offset) { _, note in
                            VStack(alignment: .leading, spacing: 6) {
                                HStack(spacing: 8) {
                                    Text(note.key)
                                        .font(Typo.mono.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: note.contendingRoles.joined(separator: " vs "), tint: Palette.starting)
                                    Spacer()
                                    Text(note.resolvedAt)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                }
                                Text(note.rationale)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.text)
                                    .textSelection(.enabled)
                                if let chosen = note.chosenValue {
                                    Text("Chosen value:\n\(chosen.prettyText)")
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                        .textSelection(.enabled)
                                        .padding(8)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.panel))
                                }
                            }
                            .padding(10)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }

    private var finalResultSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                SectionLabel(text: "Final Synthesized Output")
                Spacer()
                Button {
                    let routineName = String(run.goal.prefix(48))
                    let promptText = """
                    Goal: \(run.goal)
                    Done Criteria: \(run.doneCriteria)
                    \(run.finalResult ?? "")
                    """.trimmingCharacters(in: .whitespacesAndNewlines)
                    savedAsRoutine = true
                    Task {
                        await model.saveAgentRecipe(name: routineName, prompt: promptText)
                    }
                } label: {
                    Label(savedAsRoutine ? "Saved to Routines" : "Save as Routine", systemImage: savedAsRoutine ? "checkmark" : "bookmark.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                .disabled(savedAsRoutine)
            }
            if let finalText = run.finalResult ?? run.error, !finalText.isEmpty {
                StructuredAgentVerdictView(
                    title: run.error != nil ? "Error / Partial Findings" : "Final Synthesized Verdict",
                    promptGoal: run.goal,
                    rawText: finalText,
                    isError: run.error != nil
                )
            } else {
                Card {
                    Text(run.isLive ? "Run in progress…" : "No final summary emitted.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }
        }
    }

    @ViewBuilder
    private var auditEventsSection: some View {
        if !runAuditRows.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionLabel(text: "Orchestrator Audit Events", trailing: "\(runAuditRows.count)")
                Card {
                    VStack(spacing: 6) {
                        ForEach(runAuditRows) { ev in
                            HStack(spacing: 8) {
                                PillBadge(text: ev.action, tint: Palette.accent)
                                Text(ev.detail ?? "")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(2)
                                Spacer()
                                Text(ev.createdAt)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                            }
                        }
                    }
                }
            }
        }
    }

    private func refreshDetail() async {
        isRefreshing = true
        defer { isRefreshing = false }
        if let fetched = await model.fetchOrchestrationDetail(id: run.id) {
            detail = fetched
        }
        await model.refreshAgentActivityLogs()
    }

    private func buildAuditExportText() -> String {
        var lines: [String] = []
        lines.append("# Hollow Multi-Agent Process Log")
        lines.append("Run ID: \(run.id)")
        lines.append("State: \(run.state)")
        lines.append("Iterations: \(run.iterationsUsed)/\(run.maxIterations)")
        lines.append("Tokens: \(run.tokensUsed)/\(run.maxTokens)")
        if let pid = run.profileId {
            lines.append("Profile: \(profileDisplayName(for: pid, in: model)) (\(pid))")
        }
        lines.append("Goal: \(run.goal)")
        lines.append("Done Criteria: \(run.doneCriteria)")
        lines.append("Created: \(run.createdAt)")
        lines.append("Updated: \(run.updatedAt)")
        lines.append("")
        lines.append("## Plan DAG")
        for n in run.planDag {
            lines.append("- [\(n.status)] \(n.assignedRole ?? "worker") (\(n.id)): \(n.title)")
            if let ev = n.evidence { lines.append("  Evidence: \(ev)") }
        }
        lines.append("")
        lines.append("## Specialist Worker Stream")
        for m in sortedMessages {
            lines.append("### #\(m.seq) \(m.fromRole) -> \(m.toRole) [\(m.artifact.status), conf=\(m.artifact.confidence)] (\(m.createdAt))")
            lines.append("Summary: \(m.artifact.summary)")
            for c in m.artifact.claims { lines.append("Claim: \(c.prettyText)") }
            for b in m.artifact.blockers { lines.append("Blocker: \(b)") }
        }
        lines.append("")
        lines.append("## Shared Blackboard")
        for bb in detail.blackboard {
            lines.append("- \(bb.key) [author=\(bb.authorRole), fence=#\(bb.fencingToken), conf=\(bb.confidence)]: \(bb.value.compactText)")
        }
        lines.append("")
        lines.append("## Arbiter Resolutions")
        for arb in run.arbiterNotes {
            lines.append("- \(arb.key) (\(arb.contendingRoles.joined(separator: " vs "))): \(arb.rationale)")
            if let chosen = arb.chosenValue { lines.append("  Chosen: \(chosen.compactText)") }
        }
        if let finalText = run.finalResult {
            lines.append("")
            lines.append("## Final Output")
            lines.append(finalText)
        }
        return lines.joined(separator: "\n")
    }

    private func stateLabel(_ state: String) -> String {
        switch state {
        case "running": return "Running"
        case "done": return "Converged"
        case "completed_max_iterations": return "Max Rounds"
        case "budget_exhausted": return "Budget Cap"
        default: return state.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    private func stateTint(_ state: String) -> Color {
        switch state {
        case "running", "done": return Palette.live
        case "cancelled", "budget_exhausted": return Palette.failed
        default: return Palette.starting
        }
    }

    private func dagColor(_ status: String) -> Color {
        switch status {
        case "done": return Palette.live
        case "blocked", "failed": return Palette.failed
        case "running": return Palette.accent
        default: return Palette.textFaint
        }
    }

    private func roleTint(_ role: String) -> Color {
        switch role.lowercased() {
        case "researcher": return Palette.accent
        case "builder": return Palette.live
        case "operator": return Palette.starting
        case "critic", "arbiter": return Palette.failed
        default: return Palette.textDim
        }
    }
}

// MARK: - 2. Standing Watcher Process Log Review

struct WatcherProcessReviewView: View {
    @Bindable var model: AppModel
    let initialTrigger: ProactiveTriggerModel
    let loadingTaskId: String?
    let onInspectBrowserTask: (String, String?) -> Void
    let onDismiss: () -> Void

    @State private var isRefreshing = false
    @State private var copiedLog = false

    private var trigger: ProactiveTriggerModel {
        model.proactiveTriggers.first(where: { $0.id == initialTrigger.id }) ?? initialTrigger
    }

    private var matchingLogs: [AgentActivityLogEntryModel] {
        let idTag = "[\(trigger.id)]"
        return model.agentActivityLogs.filter { entry in
            guard entry.source == "proactive" else { return false }
            if entry.detail?.contains(idTag) == true { return true }
            return entry.profileId == trigger.profileId && entry.detail?.contains(trigger.name) == true
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "antenna.radiowaves.left.and.right")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(trigger.name)
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                        PillBadge(text: trigger.kindLabel, tint: Palette.accent)
                        PillBadge(
                            text: trigger.enabled ? "Enabled" : "Paused",
                            tint: trigger.enabled ? Palette.live : Palette.textDim
                        )
                    }
                    Text("Watcher ID \(trigger.id) · Profile \(profileDisplayName(for: trigger.profileId, in: model))")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
                Button {
                    Task { await model.fireStandingWatcherNow(id: trigger.id) }
                } label: {
                    Label("Run Watcher Now", systemImage: "bolt.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                .disabled(!model.serverState.isRunning)

                Button {
                    Task { await refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .disabled(isRefreshing)

                Button {
                    copyTextToPasteboard(buildExport())
                    copiedLog = true
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        copiedLog = false
                    }
                } label: {
                    Label(copiedLog ? "Copied" : "Copy Log", systemImage: copiedLog ? "checkmark" : "doc.on.doc")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                Button("Close", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)

            HairlineDivider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    watcherStateCard
                    watcherTimelineSection
                }
                .padding(20)
            }
        }
        .task {
            await refresh()
        }
    }

    private var watcherStateCard: some View {
        let budget = model.cognitiveOverview?.initiativeBudget
        return Card {
            VStack(alignment: .leading, spacing: 10) {
                SectionLabel(text: "Watcher Definition & Runtime State")
                Text(trigger.goalTemplate)
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundStyle(Palette.text)
                    .textSelection(.enabled)

                VStack(alignment: .leading, spacing: 5) {
                    if let cond = trigger.conditionSummary {
                        metadataRow("Condition", cond)
                    }
                    metadataRow("Cooldown", "\(trigger.cooldownSecs)s")
                    metadataRow("Fired Count", "\(trigger.fireCount)×")
                    metadataRow("Last Fired", trigger.lastFiredAt ?? "Never fired yet")
                    if let hash = trigger.lastObservedHash {
                        metadataRow("Baseline SHA-256", hash)
                    }
                    if let budget {
                        metadataRow("Daily Initiative Cap", "\(budget.actionsUsed) / \(budget.dailyCap) used (\(budget.blockedCount) blocked today)")
                    }
                }
            }
        }
    }

    private var watcherTimelineSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Watcher Execution & Audit Log", trailing: "\(matchingLogs.count)")
            Card {
                if matchingLogs.isEmpty {
                    Text("No watcher events recorded yet. Watched-file checks seed their baseline hash on the first 30s heartbeat and fire when the file changes or when triggered with Run Watcher Now.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    VStack(spacing: 8) {
                        ForEach(matchingLogs) { entry in
                            let spawnedTask = entry.taskId.flatMap { tid in model.agentTasks.first(where: { $0.id == tid }) }
                            VStack(alignment: .leading, spacing: 6) {
                                HStack(spacing: 8) {
                                    PillBadge(text: entry.action, tint: actionTint(entry.action))
                                    if let spawnedTask {
                                        PillBadge(
                                            text: "\(spawnedTask.state.uppercased()) · \(spawnedTask.steps.count) steps",
                                            tint: spawnedTask.isDone ? Palette.live : (spawnedTask.isFailed ? Palette.failed : Palette.starting)
                                        )
                                    }
                                    Spacer()
                                    Text(entry.createdAt)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textFaint)
                                }
                                if let detail = entry.detail {
                                    Text(detail)
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.text)
                                        .textSelection(.enabled)
                                }
                                if let result = spawnedTask?.result ?? spawnedTask?.error, !result.isEmpty {
                                    Text(result)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(spawnedTask?.isFailed == true ? Palette.failed : Palette.textDim)
                                        .lineLimit(3)
                                        .textSelection(.enabled)
                                }
                                if let tid = entry.taskId {
                                    Button {
                                        onInspectBrowserTask(tid, trigger.profileId)
                                    } label: {
                                        Label(
                                            loadingTaskId == tid ? "Loading Steps…" : "Inspect Browser Steps →",
                                            systemImage: "play.rectangle"
                                        )
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                    .disabled(loadingTaskId == tid)
                                }
                            }
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
            }
        }
    }

    private func metadataRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(label)
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 140, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
        }
    }

    private func actionTint(_ action: String) -> Color {
        if action.contains("blocked") || action.contains("error") { return Palette.failed }
        if action.contains("fired") { return Palette.live }
        return Palette.accent
    }

    private func refresh() async {
        isRefreshing = true
        defer { isRefreshing = false }
        await model.refreshAgentActivityLogs()
        await model.syncAgentTasksFromServer()
        if let api = model.server.api, let fresh = try? await api.listProactiveTriggers() {
            model.proactiveTriggers = fresh
        }
    }

    private func buildExport() -> String {
        var out: [String] = [
            "# Standing Watcher Process Log",
            "ID: \(trigger.id)",
            "Name: \(trigger.name)",
            "Kind: \(trigger.kind)",
            "Condition: \(trigger.conditionSummary ?? "none")",
            "Goal: \(trigger.goalTemplate)",
            "Fire Count: \(trigger.fireCount)",
            "Last Fired: \(trigger.lastFiredAt ?? "never")",
            "Last Hash: \(trigger.lastObservedHash ?? "none")",
            "",
            "## Events",
        ]
        for row in matchingLogs {
            out.append("- [\(row.createdAt)] \(row.action): \(row.detail ?? "") (task=\(row.taskId ?? "none"))")
        }
        return out.joined(separator: "\n")
    }
}

// MARK: - 3. Scheduled Routine Process Log Review

struct ScheduleProcessReviewView: View {
    @Bindable var model: AppModel
    let schedule: ScheduleViewModel
    let loadingTaskId: String?
    let onInspectBrowserTask: (String, String?) -> Void
    let onDismiss: () -> Void

    @State private var runs: [ScheduleRunEntryModel] = []
    @State private var isLoading = false

    private var activityRows: [AgentActivityLogEntryModel] {
        let tag = "[\(schedule.id)]"
        return model.agentActivityLogs.filter {
            $0.source == "schedule" && ($0.detail?.contains(tag) == true || $0.detail?.contains(schedule.name) == true)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "calendar.badge.clock")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(schedule.name)
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                        PillBadge(
                            text: schedule.active ? "Active" : "Paused",
                            tint: schedule.active ? Palette.live : Palette.starting
                        )
                        PillBadge(text: profileDisplayName(for: schedule.profileId, in: model), tint: Palette.accent)
                    }
                    Text("Schedule ID \(schedule.id)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
                Button {
                    Task { await reload() }
                } label: {
                    Label(isLoading ? "Loading…" : "Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .disabled(isLoading)

                Button("Close", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)

            HairlineDivider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    Card {
                        VStack(alignment: .leading, spacing: 6) {
                            SectionLabel(text: "Scheduled Prompt")
                            Text(schedule.spec.task)
                                .font(.system(size: 13.5))
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                        }
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Schedule Fires & Refusals", trailing: "\(runs.count)")
                        Card {
                            if runs.isEmpty {
                                Text("No fires recorded since server start.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            } else {
                                VStack(spacing: 8) {
                                    ForEach(runs) { r in
                                        HStack(spacing: 10) {
                                            PillBadge(
                                                text: r.state.uppercased(),
                                                tint: r.state == "started" ? Palette.live : Palette.failed
                                            )
                                            VStack(alignment: .leading, spacing: 2) {
                                                Text(r.detail ?? (r.taskId.map { "Task \($0)" } ?? "Scheduled tick"))
                                                    .font(Typo.small)
                                                    .foregroundStyle(Palette.text)
                                                    .textSelection(.enabled)
                                                Text(r.firedAt)
                                                    .font(Typo.monoSmall)
                                                    .foregroundStyle(Palette.textFaint)
                                            }
                                            Spacer()
                                            if let tid = r.taskId {
                                                Button {
                                                    onInspectBrowserTask(tid, schedule.profileId)
                                                } label: {
                                                    Label(
                                                        loadingTaskId == tid ? "Loading…" : "Inspect Browser Steps →",
                                                        systemImage: "play.rectangle"
                                                    )
                                                }
                                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                                .disabled(loadingTaskId == tid)
                                            }
                                        }
                                        .padding(10)
                                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                    }
                                }
                            }
                        }
                    }

                    if !activityRows.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            SectionLabel(text: "Persistent Schedule Audit Log", trailing: "\(activityRows.count)")
                            Card {
                                VStack(spacing: 6) {
                                    ForEach(activityRows) { row in
                                        HStack(spacing: 8) {
                                            PillBadge(text: row.action, tint: row.action.contains("refused") ? Palette.failed : Palette.live)
                                            Text(row.detail ?? "")
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.textDim)
                                            Spacer()
                                            Text(row.createdAt)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                .padding(20)
            }
        }
        .task {
            await reload()
        }
    }

    private func reload() async {
        isLoading = true
        defer { isLoading = false }
        runs = await model.fetchScheduleRuns(id: schedule.id)
        await model.refreshAgentActivityLogs()
    }
}

// MARK: - 4. Unified Automation Audit Stream

struct AuditStreamReviewView: View {
    @Bindable var model: AppModel
    let loadingTaskId: String?
    let onInspectBrowserTask: (String, String?) -> Void
    let onOpenTeamRun: (OrchestrationRunModel) -> Void
    let onDismiss: () -> Void

    enum SourceFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case orchestrator = "Team Runs"
        case proactive = "Watchers"
        case schedule = "Schedules"
        case other = "Browser / Other"
        var id: String { rawValue }
    }

    @State private var sourceFilter: SourceFilter = .all
    @State private var query = ""

    private var filteredEntries: [AgentActivityLogEntryModel] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return model.agentActivityLogs.filter { entry in
            let matchesSource: Bool = {
                switch sourceFilter {
                case .all: return true
                case .orchestrator: return entry.source == "orchestrator"
                case .proactive: return entry.source == "proactive"
                case .schedule: return entry.source == "schedule"
                case .other: return !["orchestrator", "proactive", "schedule"].contains(entry.source)
                }
            }()
            guard matchesSource else { return false }
            guard !q.isEmpty else { return true }
            return entry.action.lowercased().contains(q)
                || entry.source.lowercased().contains(q)
                || (entry.detail?.lowercased().contains(q) == true)
                || (entry.taskId?.lowercased().contains(q) == true)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "list.bullet.rectangle.portrait")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Automation Process Audit Stream")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("\(filteredEntries.count) events across Multi-Agent Team Runs, Watchers, and Schedules")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
                Button {
                    Task { await model.refreshAgentActivityLogs() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                Button("Close", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)

            HairlineDivider()

            HStack(spacing: 10) {
                ForEach(SourceFilter.allCases) { f in
                    let selected = sourceFilter == f
                    Button {
                        sourceFilter = f
                    } label: {
                        Text(f.rawValue)
                            .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                            .foregroundStyle(selected ? Palette.text : Palette.textDim)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(selected ? Palette.raised : Color.clear))
                    }
                    .buttonStyle(.plain)
                }
                Spacer()
                SearchField(placeholder: "Filter events…", text: $query)
                    .frame(maxWidth: 220)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 10)
            .background(Palette.inset)

            HairlineDivider()

            ScrollView {
                VStack(spacing: 8) {
                    if filteredEntries.isEmpty {
                        EmptyState(
                            icon: "doc.text.magnifyingglass",
                            title: "No audit events",
                            message: "Run a Multi-Agent Team Run, Watcher, or Schedule to capture process logs here."
                        )
                    } else {
                        ForEach(filteredEntries) { entry in
                            HStack(alignment: .top, spacing: 10) {
                                PillBadge(text: entry.source, tint: sourceTint(entry.source))
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        Text(entry.action)
                                            .font(Typo.monoSmall.weight(.semibold))
                                            .foregroundStyle(Palette.text)
                                        if let pid = entry.profileId {
                                            PillBadge(text: profileDisplayName(for: pid, in: model), tint: Palette.textDim)
                                        }
                                        Spacer()
                                        Text(entry.createdAt)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    if let detail = entry.detail {
                                        Text(detail)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                            .textSelection(.enabled)
                                    }
                                    HStack(spacing: 8) {
                                        if let tid = entry.taskId {
                                            Button {
                                                onInspectBrowserTask(tid, entry.profileId)
                                            } label: {
                                                Label(loadingTaskId == tid ? "Loading…" : "Inspect Browser Steps →", systemImage: "play.rectangle")
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                                        }
                                        if entry.source == "orchestrator", let matchedRun = matchedTeamRun(for: entry) {
                                            Button("Open Team Log →") {
                                                onOpenTeamRun(matchedRun)
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                                        }
                                    }
                                }
                            }
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                        }
                    }
                }
                .padding(20)
            }
        }
        .task {
            await model.refreshAgentActivityLogs()
        }
    }

    private func matchedTeamRun(for entry: AgentActivityLogEntryModel) -> OrchestrationRunModel? {
        guard let detail = entry.detail else { return nil }
        return model.orchestrationRuns.first { detail.contains("[\($0.id)]") }
    }

    private func sourceTint(_ source: String) -> Color {
        switch source {
        case "orchestrator": return Palette.accent
        case "proactive": return Palette.live
        case "schedule": return Palette.starting
        default: return Palette.textDim
        }
    }
}
