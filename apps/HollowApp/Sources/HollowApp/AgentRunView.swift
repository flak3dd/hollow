//
//  AgentRunView.swift
//  Hollow
//
//  The live Run view for a profile agent task: result pinned on top,
//  plain-language steps, recorded reasoning, a live thumbnail, and
//  Pause / Take over / Hand back / Open window / Tell the agent /
//  approve, export, run again, save as recipe, schedule.
//
//  Text shown here comes from the API, which scrubs secrets; thumbnails
//  are not captured while a credential field has a value.
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct AgentRunView: View {
    @Bindable var model: AppModel
    let profileId: String
    let task: AgentTaskView

    @State private var liveImage: NSImage?
    @State private var stepImages: [String: NSImage] = [:]
    @State private var resumeNote = ""
    @State private var recipeName = ""
    @State private var showingSaveRecipe = false
    @State private var showingSchedule = false
    @State private var scheduleName = ""
    @State private var scheduleCron = "0 9 * * *"
    @State private var scheduleMaxSteps: Int = 24
    @State private var copied = false

    private var matchingFillApproval: PendingFillApprovalViewModel? {
        model.pendingFillApprovals.first(where: { $0.taskId == task.id })
            ?? model.pendingFillApprovals.first(where: { $0.profileId == profileId })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            header
            if let result = pinnedResult {
                pinnedCard(title: result.title, body: result.body, failed: result.failed)
            }
            if task.isAwaitingHuman {
                needsYouCard
            }
            if task.isLive || liveImage != nil {
                thumbnail
            }
            controls
            stepsList
            if !task.isLive {
                resultActions
            }
        }
        .task(id: "\(task.id)-\(task.liveScreenshot ?? "")-\(task.updatedAt)") {
            if task.humanGate?.kind == "autofill_approval" {
                await model.refreshAutofillVault()
            }
            await loadImages()
        }
    }

    private var phaseLabel: String {
        if task.isAwaitingHuman { return "Needs you" }
        if task.isTakeover { return "You have taken over" }
        if task.isPaused { return "Paused" }
        if let phase = task.phase, !phase.isEmpty {
            return phase.replacingOccurrences(of: "_", with: " ").capitalized
        }
        return task.state.replacingOccurrences(of: "_", with: " ").capitalized
    }

    private var pinnedResult: (title: String, body: String, failed: Bool)? {
        if let err = task.errorMessage ?? task.error, !err.isEmpty {
            return ("Didn’t finish", err, true)
        }
        if let result = task.result, !result.isEmpty {
            return ("Result", result, false)
        }
        return nil
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(phaseLabel)
                .font(Typo.small.weight(.semibold))
                .foregroundStyle(task.isAwaitingHuman || task.isFailed ? Palette.startingInk : Palette.text)
            Text("Step \(task.steps.count)/\(task.effectiveMaxSteps)")
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
            if let usage = task.usage, usage.totalTokens > 0 {
                Text("\(usage.totalTokens) tokens")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
            }
            Spacer()
            Text(task.task)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .lineLimit(2)
        }
    }

    private func pinnedCard(title: String, body: String, failed: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(Typo.small.weight(.semibold))
                .foregroundStyle(failed ? Palette.failedInk : Palette.text)
            Text(body)
                .font(Typo.small)
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let cls = task.errorClass, failed {
                recoveryHint(for: cls)
            }
        }
        .padding(11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(failed ? Palette.failed.opacity(0.08) : Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(failed ? Palette.failed.opacity(0.32) : Palette.strokeStrong, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    @ViewBuilder
    private func recoveryHint(for cls: String) -> some View {
        let hint: String? = switch cls {
        case "model_offline": "Check the model endpoint in Agents, then run again."
        case "timeout": "Give the agent more time, or extend the lease and resume."
        case "step_limit": "Continue the run with a higher step budget."
        case "browser_closed": "Open the browser window and run again."
        case "challenge": "Complete the check in the profile window, then resume."
        case "proxy_auth": "Update the proxy password for this profile, then run again."
        default: nil
        }
        if let hint {
            Text(hint)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    private var needsYouCard: some View {
        let isAutofillGate = task.humanGate?.kind == "autofill_approval"
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: isAutofillGate ? "creditcard.and.123" : "hand.raised.fill")
                    .foregroundStyle(Palette.startingInk)
                Text(isAutofillGate
                     ? "Autofill approval required"
                     : (task.pendingApproval != nil ? "Waiting for your confirmation" : "Paused for you"))
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.startingInk)
            }
            if let approval = task.pendingApproval {
                Text(approval.label)
                    .font(Typo.small)
                    .fixedSize(horizontal: false, vertical: true)
                Text(approval.url)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
                    .textSelection(.enabled)
                    .lineLimit(2)
            } else if let gate = task.humanGate {
                Text(gate.reason)
                    .font(Typo.small)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if isAutofillGate {
                if let fill = matchingFillApproval {
                    HStack(spacing: 8) {
                        Text("\(fill.presetLabel) · \(fill.presetSummary)")
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.text)
                        Text(fill.origin)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                HStack(spacing: 8) {
                    if let fill = matchingFillApproval, !fill.hardBlocked {
                        Button("Approve Fill") {
                            let keys = fill.fields.filter(\.selectedByDefault).map(\.fieldKey)
                            Task { _ = await model.approvePendingFill(fill, selectedFields: keys) }
                        }
                        .keyboardShortcut(.defaultAction)

                        Button("Decline Fill") {
                            Task { await model.rejectPendingFill(fill) }
                        }
                    }
                    Button("Open Autofill Vault…") {
                        model.pendingOpenPreferences = true
                    }
                    Button("Extend 1 hour") {
                        Task { await model.extendAgentTask(id: task.id, extraSecs: 3_600) }
                    }
                    Button("Open browser window") {
                        Task { await model.openAgentProfileWindow(profileId: profileId) }
                    }
                }
            } else {
                TextField("Note for the agent (optional)", text: $resumeNote)
                    .textFieldStyle(.roundedBorder)
                HStack(spacing: 8) {
                    if task.pendingApproval != nil {
                        Button("Approve") {
                            Task { await model.approveAgentTask(id: task.id) }
                        }
                        .keyboardShortcut(.defaultAction)
                        if task.pendingApproval?.risk != "sensitive_read" {
                            Button("Auto-Approve") {
                                Task { await model.setAgentTaskAutoApprove(id: task.id, enabled: true) }
                            }
                        }
                        Button("Skip this step") {
                            Task { await model.skipAgentTask(id: task.id) }
                        }
                    } else {
                        Button("Resume") {
                            let note = resumeNote.trimmingCharacters(in: .whitespacesAndNewlines)
                            Task {
                                await model.resumeAgentTask(
                                    id: task.id,
                                    operatorNote: note.isEmpty ? nil : note
                                )
                            }
                        }
                        .keyboardShortcut(.defaultAction)
                    }
                    Button("Extend 1 hour") {
                        Task { await model.extendAgentTask(id: task.id, extraSecs: 3_600) }
                    }
                    Button("Open browser window") {
                        Task { await model.openAgentProfileWindow(profileId: profileId) }
                    }
                }
            }
        }
        .padding(11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.starting.opacity(0.08))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    @ViewBuilder
    private var thumbnail: some View {
        if let liveImage {
            Image(nsImage: liveImage)
                .resizable()
                .scaledToFit()
                .frame(maxHeight: 180)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )
                .accessibilityLabel("Live page thumbnail")
        }
    }

    private var controls: some View {
        HStack(spacing: 8) {
            if task.isLive {
                if task.isTakeover {
                    Button("Hand back") {
                        Task { await model.handbackAgentTask(id: task.id) }
                    }
                } else if task.isPaused {
                    Button("Resume") {
                        Task { await model.resumeAgentTask(id: task.id) }
                    }
                } else if !task.isAwaitingHuman {
                    Button("Pause") {
                        Task { await model.pauseAgentTask(id: task.id) }
                    }
                    Button("Take over") {
                        Task { await model.takeoverAgentTask(id: task.id) }
                    }
                }
                Button(task.isAutoApproveEnabled ? "Auto-Approve ON" : "Auto-Approve") {
                    Task {
                        await model.setAgentTaskAutoApprove(
                            id: task.id,
                            enabled: !task.isAutoApproveEnabled
                        )
                    }
                }
                Menu("Steps: \(task.effectiveMaxSteps)") {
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
                        Button("\(cap == task.effectiveMaxSteps ? "✓ " : "")Set to \(cap) steps") {
                            Task { await model.setAgentTaskMaxSteps(id: task.id, maxSteps: cap) }
                        }
                    }
                }
                Button("Tell the agent") {
                    AgentAskPanel.present(taskId: task.id, model: model)
                }
                Button("Open window") {
                    Task { await model.openAgentProfileWindow(profileId: profileId) }
                }
                Button("Cancel", role: .destructive) {
                    Task { await model.cancelAgentTask(id: task.id) }
                }
            }
        }
    }

    private var stepsList: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Steps")
            if task.steps.isEmpty {
                Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
            }
            ForEach(task.steps, id: \.index) { step in
                VStack(alignment: .leading, spacing: 4) {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(step.index).")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        Text(step.plainTitle)
                            .font(Typo.small.weight(.medium))
                        if let ms = step.elapsedMs ?? step.durationMs {
                            Text("\(ms) ms")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }
                    if let thought = step.action.thought, !thought.isEmpty {
                        Text(thought)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    if !step.outcome.isEmpty {
                        Text(step.outcome)
                            .font(Typo.small)
                            .foregroundStyle(Palette.text)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let name = step.screenshot, let img = stepImages[name] {
                        Image(nsImage: img)
                            .resizable()
                            .scaledToFit()
                            .frame(maxHeight: 96)
                            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    } else if let dataUrl = step.screenshotDataUrl,
                              let commaIdx = dataUrl.firstIndex(of: ","),
                              let rawData = Data(base64Encoded: String(dataUrl[dataUrl.index(after: commaIdx)...])),
                              let img = NSImage(data: rawData) {
                        Image(nsImage: img)
                            .resizable()
                            .scaledToFit()
                            .frame(maxHeight: 96)
                            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
                .padding(.vertical, 4)
            }
        }
    }

    private var resultActions: some View {
        HStack(spacing: 8) {
            Button(copied ? "Copied" : "Copy result") {
                let text = Self.exportText(for: task, json: false)
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
                copied = true
            }
            Button("Export JSON…") { Self.export(task: task, json: true) }
            Button("Export table…") { Self.export(task: task, json: false) }
            if task.isDone || task.isFailed {
                Button("Run again") {
                    Task {
                        await model.startAgentTask(
                            profileId: profileId,
                            task: task.task,
                            url: nil,
                            credentials: []
                        )
                    }
                }
                Button("Continue") {
                    Task { await model.continueAgentTask(id: task.id) }
                }
                Button("Save as playbook…") {
                    recipeName = String(task.task.prefix(48))
                    showingSaveRecipe = true
                }
                Button("Schedule…") {
                    scheduleName = String(task.task.prefix(48))
                    showingSchedule = true
                }
            }
        }
        .sheet(isPresented: $showingSaveRecipe) {
            VStack(alignment: .leading, spacing: 10) {
                Text("Save as playbook").font(Typo.small.weight(.semibold))
                TextField("Name", text: $recipeName)
                    .textFieldStyle(.roundedBorder)
                HStack {
                    Spacer()
                    Button("Cancel") { showingSaveRecipe = false }
                    Button("Save") {
                        let name = recipeName.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !name.isEmpty else { return }
                        Task {
                            await model.compileTaskToPlaybook(
                                taskId: task.id,
                                name: name,
                                fallbackPrompt: task.task
                            )
                            showingSaveRecipe = false
                        }
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(16)
            .frame(width: 360)
        }
        .sheet(isPresented: $showingSchedule) {
            VStack(alignment: .leading, spacing: 10) {
                Text("Schedule this task").font(Typo.small.weight(.semibold))
                TextField("Name", text: $scheduleName)
                    .textFieldStyle(.roundedBorder)
                TextField("Cron (five fields, or hourly / daily)", text: $scheduleCron)
                    .textFieldStyle(.roundedBorder)
                Picker("Step limit", selection: $scheduleMaxSteps) {
                    ForEach([12, 24, 40, 75, 120, 200], id: \.self) { count in
                        Text("\(count) steps").tag(count)
                    }
                }
                Text("Uses the same prompt on this profile. Nothing is auto-submitted, purchased or posted.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Cancel") { showingSchedule = false }
                    Button("Schedule") {
                        let name = scheduleName.trimmingCharacters(in: .whitespacesAndNewlines)
                        let cron = scheduleCron.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !name.isEmpty, !cron.isEmpty else { return }
                        Task {
                            await model.scheduleAgentTask(
                                name: name,
                                profileId: profileId,
                                task: task.task,
                                cronish: cron,
                                maxSteps: scheduleMaxSteps
                            )
                            showingSchedule = false
                        }
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(16)
            .frame(width: 400)
        }
    }

    nonisolated static func exportText(for task: AgentTaskView, json: Bool) -> String {
        if json {
            let steps = task.steps.map { step -> [String: Any] in
                var d: [String: Any] = [
                    "index": step.index,
                    "label": step.plainTitle,
                    "outcome": step.outcome,
                ]
                if let thought = step.action.thought { d["reasoning"] = thought }
                if let ms = step.elapsedMs ?? step.durationMs { d["elapsed_ms"] = ms }
                return d
            }
            let obj: [String: Any] = [
                "id": task.id,
                "task": task.task,
                "state": task.state,
                "result": task.result as Any,
                "error": (task.errorMessage ?? task.error) as Any,
                "steps": steps,
            ]
            if let data = try? JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys]),
               let text = String(data: data, encoding: .utf8) {
                return text
            }
        }
        var lines = ["# \(task.task)", "State: \(task.state)"]
        if let result = task.result { lines.append("Result: \(result)") }
        if let err = task.errorMessage ?? task.error { lines.append("Error: \(err)") }
        lines.append("index\tlabel\treasoning\toutcome\telapsed_ms")
        for step in task.steps {
            let thought = (step.action.thought ?? "").replacingOccurrences(of: "\t", with: " ")
            let outcome = step.outcome.replacingOccurrences(of: "\t", with: " ")
            let ms = (step.elapsedMs ?? step.durationMs).map(String.init) ?? ""
            lines.append("\(step.index)\t\(step.plainTitle)\t\(thought)\t\(outcome)\t\(ms)")
        }
        return lines.joined(separator: "\n")
    }

    @MainActor
    static func export(task: AgentTaskView, json: Bool) {
        let text = exportText(for: task, json: json)
        let panel = NSSavePanel()
        panel.allowedContentTypes = [json ? .json : .plainText]
        panel.nameFieldStringValue = json ? "hollow-task-\(task.id.prefix(8)).json" : "hollow-task-\(task.id.prefix(8)).tsv"
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            try? text.write(to: url, atomically: true, encoding: .utf8)
        }
    }

    private func loadImages() async {
        if let name = task.liveScreenshot,
           let data = await model.loadTaskArtifact(id: task.id, name: name),
           let image = NSImage(data: data) {
            liveImage = image
        }
        var next: [String: NSImage] = [:]
        for step in task.steps {
            guard let name = step.screenshot else { continue }
            if let data = await model.loadTaskArtifact(id: task.id, name: name),
               let image = NSImage(data: data) {
                next[name] = image
            }
        }
        stepImages = next
    }
}
