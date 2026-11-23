//
//  ProfileAgentPane.swift
//  Hollow
//
//  Profile → Agent subnav: composer + run/cancel + live step feed + advanced
//  disclosure (target URL / site credentials) for local agent tasks.
//
//  Runs are owned by hollow-api. This pane only starts, cancels, and observes.
//  Disappearing (tab switch / navigate away) must never cancel a live task.
//

import SwiftUI
import AppKit
import UniformTypeIdentifiers

struct ProfileAgentPane: View {
    @Bindable var model: AppModel
    let profileId: String

    @State private var prompt: String = ""
    @State private var targetUrl: String = ""
    @State private var maxStepsInput: String = ""
    @State private var credentialEntries: [SiteCredentialModel] = []
    @State private var advancedExpanded = false
    @State private var copiedResult = false
    @State private var operatorResumeNote: String = ""

    private static let starterRecipes: [(title: String, prompt: String)] = [
        ("Audit fingerprint", "Open https://amiunique.org/fingerprint and summarize the reported browser platform, user agent, timezone, and WebGL renderer."),
        ("Verify egress IP", "Open https://ipinfo.io/json and report the observed IP address, country, region, and ASN."),
        ("Summarize page", "Summarize the main content and key takeaways of the active page."),
        ("Extract links", "List the top navigation and content links on the active page with their titles and URLs."),
    ]

    private var profile: Profile? {
        model.profiles.first { $0.id == profileId }
    }

    /// Live local task for this profile, if any.
    private var liveTask: AgentTaskView? {
        model.agentTasks.first { $0.profileId == profileId && $0.isLive }
    }

    /// Prefer the live task; otherwise the most recent terminal task for this profile.
    private var displayedTask: AgentTaskView? {
        if let live = liveTask { return live }
        return model.agentTasks
            .filter { $0.profileId == profileId && !$0.isLive }
            .sorted { $0.updatedAt > $1.updatedAt }
            .first
    }

    private var isRunning: Bool {
        model.agentBusy.contains(profileId) || liveTask != nil
    }

    private var promptIsBlank: Bool {
        prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Active local endpoint from `agentConfig`, if configured.
    private var activeEndpoint: LocalEndpointView? {
        guard let cfg = model.agentConfig else { return nil }
        if let id = cfg.activeEndpointId,
           let ep = cfg.endpoints.first(where: { $0.id == id }) {
            return ep
        }
        return cfg.endpoints.first
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SectionLabel(text: "Local profile agent")

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "brain.head.profile")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(profile?.name ?? "Unknown profile")
                                .font(Typo.heading)
                                .foregroundStyle(Palette.text)
                            Text("Hollow runs tasks on this profile through its local API. This is separate from Browser Use Cloud.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    endpointChip

                    Text("The selected model provider receives the task and page observations; it may be remote. Review sensitive content before running.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    VStack(alignment: .leading, spacing: 6) {
                        Text("Task description")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        TextField("Describe what the agent should do…", text: $prompt, axis: .vertical)
                            .textFieldStyle(.plain)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .lineLimit(3...8)
                            .padding(10)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                            )
                            .accessibilityLabel("Task description")
                            .disabled(isRunning)
                    }

                    if promptIsBlank && !isRunning {
                        HStack(spacing: 6) {
                            Text("RECIPES")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 6) {
                                    ForEach(Self.starterRecipes, id: \.title) { recipe in
                                        Button(recipe.title) {
                                            prompt = recipe.prompt
                                        }
                                        .buttonStyle(SlabButtonStyle())
                                        .help(recipe.prompt)
                                    }
                                }
                            }
                        }
                    }

                    promptHistoryPicker

                    advancedDisclosure

                    HStack(spacing: 10) {
                        Button {
                            runTask()
                        } label: {
                            HStack(spacing: 6) {
                                if isRunning {
                                    ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                                } else {
                                    Image(systemName: "play.fill").font(.system(size: 10))
                                }
                                Text(isRunning ? "Task in progress…" : "Run on this profile")
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(isRunning || promptIsBlank)

                        if let task = liveTask {
                            Button {
                                cancelTask(id: task.id)
                            } label: {
                                Text("Cancel task")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            .help("Request cancellation of this task on the local API")
                        }

                        Spacer()
                    }

                    if liveTask != nil {
                        Text("The local API owns this task. Switching tabs or closing this pane won’t stop it; the agent checks for cancellation between steps. Follow the task status below.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }

            stepFeed
        }
        .onAppear {
            consumePendingPrompt()
            Task {
                await model.loadAgentConfig()
                // Reattach to any in-flight API tasks; do not cancel on leave.
                await model.syncAgentTasksFromServer()
            }
        }
        // Intentionally no onDisappear cancel — hollow-api keeps running.
        .onChange(of: model.pendingAgentPrompt) { _, pending in
            guard pending != nil else { return }
            consumePendingPrompt()
        }
    }

    // MARK: - Endpoint chip / configure banner

    @ViewBuilder
    private var endpointChip: some View {
        if let ep = activeEndpoint {
            Button {
                model.pendingOpenAgentsHub = true
            } label: {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "server.rack")
                        .foregroundStyle(Palette.accent)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Configured model · \(ep.name)")
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.text)
                        Text("\(ep.model) · \(ep.baseUrl)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(2)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "arrow.up.right.square")
                        .font(.system(size: 10))
                        .foregroundStyle(Palette.textFaint)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Open Agents hub to manage endpoints")
            .accessibilityLabel("Configured model \(ep.name), \(ep.model), \(ep.baseUrl)")
            .accessibilityHint("Open the Agents hub to manage model endpoints")
        } else {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.system(size: 11))
                    .foregroundStyle(Palette.starting)
                Text(model.serverState.isRunning ? "No model endpoint available." : "Start the server to load the model endpoint.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Button {
                    model.pendingOpenAgentsHub = true
                } label: {
                    Text("Open Agents hub")
                        .font(Typo.monoSmall)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
            }
            .padding(8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.starting.opacity(0.08))
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
            )
        }
    }

    // MARK: - Advanced (URL + credentials)

    private var advancedDisclosure: some View {
        DisclosureGroup(isExpanded: $advancedExpanded) {
            VStack(alignment: .leading, spacing: 8) {
                FieldRow(label: "Start URL") {
                    TextField("https://example.com (optional)", text: $targetUrl)
                        .textFieldStyle(.plain)
                        .font(Typo.mono)
                        .accessibilityLabel("Optional start URL")
                        .disabled(isRunning)
                }

                FieldRow(label: "Max steps") {
                    TextField("24 (max 64, optional)", text: $maxStepsInput)
                        .textFieldStyle(.plain)
                        .font(Typo.mono)
                        .accessibilityLabel("Maximum steps, optional, up to 64")
                        .frame(maxWidth: 160)
                        .disabled(isRunning)
                }

                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Credentials")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .frame(width: 80, alignment: .leading)
                        Button {
                            credentialEntries.append(SiteCredentialModel(site: "", username: "", password: ""))
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "plus.circle").font(.system(size: 10))
                                Text("Add login").font(Typo.monoSmall)
                            }
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(Palette.accent)
                        .disabled(isRunning)
                        Button {
                            importCredentialFile()
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "doc.badge.arrow.up").font(.system(size: 10))
                                Text("Import file").font(Typo.monoSmall)
                            }
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(Palette.accent)
                        .disabled(isRunning)
                    }

                    Text("Optional site logins are sent to the selected model provider on matching sites and when the page is blank. Only add credentials you trust that provider to receive.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    ForEach($credentialEntries.indices, id: \.self) { i in
                        let entry = $credentialEntries[i]
                        VStack(spacing: 4) {
                            TextField("Site (https://example.com)", text: entry.site)
                                .textFieldStyle(.plain)
                                .font(Typo.monoSmall)
                                .padding(4)
                                .background(Palette.inset)
                                .disabled(isRunning)
                            HStack(spacing: 6) {
                                TextField("Username", text: entry.username)
                                    .textFieldStyle(.plain)
                                    .font(Typo.monoSmall)
                                    .padding(4)
                                    .background(Palette.inset)
                                    .disabled(isRunning)
                                SecureField("Password", text: entry.password)
                                    .textFieldStyle(.plain)
                                    .font(Typo.monoSmall)
                                    .padding(4)
                                    .background(Palette.inset)
                                    .disabled(isRunning)
                                Button {
                                    credentialEntries.remove(at: i)
                                } label: {
                                    Image(systemName: "xmark.circle.fill")
                                        .font(.system(size: 12))
                                        .foregroundStyle(Palette.textFaint)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Remove login \(i + 1)")
                                .accessibilityHint("Removes this site credential from the task")
                                .help("Remove this login")
                                .disabled(isRunning)
                            }
                        }
                        .padding(6)
                        .background(Palette.inset.opacity(0.5))
                        .overlay(
                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                    }
                }
            }
            .padding(.top, 6)
        } label: {
            Text("Task options and site credentials")
                .font(Typo.small.weight(.medium))
                .foregroundStyle(Palette.textDim)
        }
        .tint(Palette.accent)
    }

    // MARK: - Step feed

    @ViewBuilder
    private var stepFeed: some View {
        SectionLabel(text: "Task activity")

        if let task = displayedTask {
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        Text("TASK \(task.id.prefix(12))…")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        Text(task.state.uppercased())
                            .font(Typo.monoSmall)
                            .foregroundStyle(
                                task.isDone ? Palette.live
                                    : task.isFailed ? Palette.failed
                                    : Palette.starting
                            )
                            .padding(.horizontal, 5).padding(.vertical, 1)
                            .background(
                                (task.isDone ? Palette.live
                                    : task.isFailed ? Palette.failed
                                    : Palette.starting).opacity(0.12)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 3))
                        Spacer()
                        if !task.steps.isEmpty {
                            Text("\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                        }
                    }

                    Text(task.task)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(2)
                        .textSelection(.enabled)

                    if task.isAwaitingHuman {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 6) {
                                Image(systemName: "hand.raised.fill")
                                    .font(.system(size: 11))
                                    .foregroundStyle(Palette.starting)
                                Text("PAUSED FOR OPERATOR (\(task.humanGate?.kind.uppercased() ?? "REVIEW"))")
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(Palette.starting)
                            }
                            Text(task.humanGate?.reason ?? "Complete the required verification in the profile browser window, then resume.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            TextField("Optional note for the agent (e.g. Completed 2FA)…", text: $operatorResumeNote)
                                .textFieldStyle(.plain)
                                .font(Typo.monoSmall)
                                .padding(6)
                                .background(Palette.inset)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                                        .strokeBorder(Palette.stroke, lineWidth: 1)
                                )
                            HStack(spacing: 8) {
                                Button("Resume task") {
                                    let note = operatorResumeNote
                                    operatorResumeNote = ""
                                    Task {
                                        await model.resumeAgentTask(id: task.id, operatorNote: note)
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                                Button("Cancel task") {
                                    cancelTask(id: task.id)
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            }
                        }
                        .padding(10)
                        .background(Palette.starting.opacity(0.08))
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
                        )
                    }

                    if !isRunning && !task.task.isEmpty {
                        Button("Reuse prompt") {
                            prompt = task.task
                        }
                        .buttonStyle(SlabButtonStyle())
                        .help("Copy this task’s prompt back into the composer")
                    }

                    if task.steps.isEmpty {
                        Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    } else {
                        // Keep the latest steps visible (same row pattern as AgentsView).
                        ScrollViewReader { proxy in
                            VStack(alignment: .leading, spacing: 3) {
                                ForEach(task.steps, id: \.index) { step in
                                    HStack(alignment: .top, spacing: 8) {
                                        Text("\(step.index).")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .frame(width: 20, alignment: .leading)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(step.action.action)
                                                .font(Typo.monoSmall.weight(.medium))
                                                .foregroundStyle(Palette.accent)
                                            Text(step.outcome)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textDim)
                                                .lineLimit(3)
                                                .truncationMode(.middle)
                                        }
                                    }
                                    .padding(.vertical, 3)
                                    .id(step.index)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .onChange(of: task.steps.count) { _, _ in
                                if let last = task.steps.last?.index {
                                    withAnimation {
                                        proxy.scrollTo(last, anchor: .bottom)
                                    }
                                }
                            }
                            .onAppear {
                                if let last = task.steps.last?.index {
                                    proxy.scrollTo(last, anchor: .bottom)
                                }
                            }
                        }
                    }

                    if !task.isLive, let summary = task.error ?? task.result {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(task.error != nil ? "ERROR" : "RESULT")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                                Spacer()
                                Button {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(summary, forType: .string)
                                    copiedResult = true
                                    Task {
                                        try? await Task.sleep(for: .seconds(2))
                                        copiedResult = false
                                    }
                                } label: {
                                    Label(
                                        copiedResult ? "Copied" : "Copy",
                                        systemImage: copiedResult ? "checkmark" : "doc.on.doc"
                                    )
                                    .font(Typo.monoSmall)
                                }
                                .buttonStyle(SlabButtonStyle(tint: copiedResult ? Palette.live : Palette.textDim))
                            }
                            Text(summary)
                                .font(Typo.monoSmall)
                                .foregroundStyle(task.isDone ? Palette.text : Palette.failed)
                                .padding(8)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(Palette.inset)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                                )
                                .textSelection(.enabled)
                        }
                    }
                }
            }
        } else {
            Card {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "list.bullet.rectangle")
                        .font(.system(size: 14))
                        .foregroundStyle(Palette.textFaint)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("No tasks yet")
                            .font(Typo.body.weight(.medium))
                            .foregroundStyle(Palette.textDim)
                        Text("Describe a task above and run it on this profile. Steps and results appear here as the agent works.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    // MARK: - Prompt history

    @ViewBuilder
    private var promptHistoryPicker: some View {
        let history = model.agentPromptHistory
        if !history.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    Text("RECENT PROMPTS")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                    Spacer(minLength: 0)
                    if history.count > 1 {
                        Text("\(history.count)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    Button("Clear") {
                        model.clearAgentPromptHistory()
                    }
                    .buttonStyle(.plain)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
                    .help("Clear saved task descriptions")
                    .disabled(isRunning)
                }

                VStack(spacing: 0) {
                    ForEach(Array(history.prefix(8).enumerated()), id: \.offset) { _, item in
                        Button {
                            prompt = item
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: "clock.arrow.circlepath")
                                    .font(.system(size: 10))
                                    .foregroundStyle(Palette.textFaint)
                                Text(item)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                Image(systemName: "arrow.up.left")
                                    .font(.system(size: 9))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 6)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(isRunning)
                        .help("Fill composer with this prompt")
                        .overlay(alignment: .bottom) {
                            Rectangle().fill(Palette.stroke).frame(height: 0.5)
                        }
                    }
                }
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
        }
    }

    // MARK: - Actions

    private func consumePendingPrompt() {
        guard let pending = model.pendingAgentPrompt else { return }
        prompt = pending
        model.pendingAgentPrompt = nil
    }

    private func runTask() {
        let task = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty, liveTask == nil else { return }
        let url = targetUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let parsedSteps = Int(maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let maxSteps = parsedSteps.flatMap { $0 > 0 ? min($0, 64) : nil }
        let creds = credentialEntries.filter { !$0.site.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        Task {
            await model.startAgentTask(
                profileId: profileId,
                task: task,
                url: url.isEmpty ? nil : url,
                maxSteps: maxSteps,
                credentials: creds
            )
        }
    }

    private func cancelTask(id: String) {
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
                    self.credentialEntries.append(contentsOf: parsed)
                }
            } catch {
                // Try CSV: site,username,password per line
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
                            self.credentialEntries.append(contentsOf: entries)
                        }
                    }
                } catch { /* silent */ }
            }
        }
    }
}
