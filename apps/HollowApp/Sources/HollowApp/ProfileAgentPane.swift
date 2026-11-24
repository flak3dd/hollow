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
    @State private var revealedCredentialIndices: Set<Int> = []
    @State private var advancedExpanded = false
    @State private var copiedResult = false
    @State private var operatorResumeNote: String = ""
    @FocusState private var promptFocused: Bool

    private static let starterRecipes: [(title: String, icon: String, prompt: String)] = [
        (
            "Audit fingerprint",
            "shield.lefthalf.filled",
            "Open https://amiunique.org/fingerprint and summarize the reported browser platform, user agent, timezone, and WebGL renderer."
        ),
        (
            "Verify egress IP",
            "network",
            "Open https://ipinfo.io/json and report the observed IP address, country, region, and ASN."
        ),
        (
            "Summarize page",
            "doc.text",
            "Summarize the main content and key takeaways of the active page."
        ),
        (
            "Extract links",
            "link",
            "List the top navigation and content links on the active page with their titles and URLs."
        ),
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

    private var hasConfiguredOptions: Bool {
        !targetUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !credentialEntries.isEmpty
    }

    /// Configured saved endpoints that have both a base URL and model.
    private var configuredEndpoints: [LocalEndpointView] {
        (model.agentConfig?.endpoints ?? []).filter {
            !$0.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !$0.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    /// Active local endpoint from `agentConfig`, if configured.
    private var activeEndpoint: LocalEndpointView? {
        guard let cfg = model.agentConfig else { return nil }
        if let id = cfg.activeEndpointId,
           let ep = configuredEndpoints.first(where: { $0.id == id }) {
            return ep
        }
        return configuredEndpoints.first
    }

    private var paneStatusBadge: (text: String, tint: Color) {
        if liveTask?.isAwaitingHuman == true {
            return ("PAUSED", Palette.starting)
        }
        if isRunning {
            return ("RUNNING", Palette.live)
        }
        if activeEndpoint != nil {
            return ("READY", Palette.accent)
        }
        return ("NO MODEL", Palette.starting)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SectionLabel(text: "Local profile agent")

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    composerHeader

                    endpointChip

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    promptComposer

                    if !isRunning {
                        starterRecipesBar
                    }

                    promptHistoryPicker

                    advancedDisclosure

                    actionBar

                    if liveTask != nil {
                        HStack(alignment: .top, spacing: 7) {
                            Image(systemName: "info.circle")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.textFaint)
                                .padding(.top, 1)
                            Text("The local API owns this task. Switching tabs or closing this pane won’t stop it; the agent checks for cancellation between steps.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .fixedSize(horizontal: false, vertical: true)
                        }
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

    // MARK: - Composer header

    private var composerHeader: some View {
        let status = paneStatusBadge
        return HStack(alignment: .center, spacing: 12) {
            Image(systemName: "brain.head.profile")
                .font(.system(.title3, weight: .medium))
                .foregroundStyle(Palette.accent)
                .frame(width: 34, height: 34)
                .background(Palette.accent.opacity(0.12))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(profile?.name ?? "Unknown profile")
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    PillBadge(text: status.text, tint: status.tint)
                }
                Text("Hollow runs tasks on this profile through its local API. Separate from Browser Use Cloud.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Spacer(minLength: 0)
        }
    }

    // MARK: - Prompt composer & recipes

    private var promptComposer: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 8) {
                Text("TASK DESCRIPTION")
                    .font(Typo.monoSmall)
                    .tracking(0.6)
                    .foregroundStyle(Palette.textFaint)
                Spacer(minLength: 8)
                if !promptIsBlank && !isRunning {
                    Text("⌘↩ to run")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                    Button {
                        prompt = ""
                    } label: {
                        Label("Clear", systemImage: "xmark")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .accessibilityLabel("Clear task description")
                    .help("Clear the task prompt")
                }
            }

            TextField("Describe what the agent should do…", text: $prompt, axis: .vertical)
                .textFieldStyle(.plain)
                .focused($promptFocused)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
                .lineLimit(3...8)
                .padding(.horizontal, 11)
                .padding(.vertical, 9)
                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(promptFocused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                )
                .accessibilityLabel("Task description")
                .disabled(isRunning)

            Text("The selected model provider receives the task and page observations; it may be remote. Review sensitive content before running.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var starterRecipesBar: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("QUICK RECIPES")
                .font(Typo.monoSmall)
                .tracking(0.6)
                .foregroundStyle(Palette.textFaint)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 7) {
                    ForEach(Self.starterRecipes, id: \.title) { recipe in
                        Button {
                            prompt = recipe.prompt
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: recipe.icon)
                                    .font(.system(.footnote, weight: .semibold))
                                    .foregroundStyle(Palette.accent)
                                Text(recipe.title)
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        .help(recipe.prompt)
                    }
                }
            }
        }
    }

    private var actionBar: some View {
        HStack(spacing: 10) {
            Button {
                runTask()
            } label: {
                HStack(spacing: 6) {
                    if isRunning {
                        ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                    } else {
                        Image(systemName: "play.fill").font(.system(.footnote))
                    }
                    Text(isRunning ? "Task in progress…" : "Run on this profile")
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(isRunning || promptIsBlank)

            if let task = liveTask {
                Button {
                    cancelTask(id: task.id)
                } label: {
                    Label("Cancel task", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .help("Request cancellation of this task on the local API")
            }

            if !isRunning && hasConfiguredOptions {
                Button {
                    resetTaskOptions()
                } label: {
                    Label("Reset options", systemImage: "arrow.counterclockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                .help("Clear start URL, step limit, and site logins")
            }

            Spacer(minLength: 0)
        }
        .padding(.top, 2)
    }

    // MARK: - Endpoint chip / inline swapper / configure banner

    @ViewBuilder
    private var endpointChip: some View {
        if let ep = activeEndpoint {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .center, spacing: 10) {
                    Menu {
                        Section("Saved LLM endpoints") {
                            ForEach(configuredEndpoints) { candidate in
                                let isCurrent = candidate.id == ep.id
                                Button {
                                    guard !isCurrent else { return }
                                    Task { await model.setActiveAgentEndpoint(id: candidate.id) }
                                } label: {
                                    let keyTag = candidate.hasApiKey ? " · Key ready" : ""
                                    let labelText = "\(candidate.name) — \(candidate.model) (\(candidate.baseUrl))\(keyTag)"
                                    if isCurrent {
                                        Label(labelText, systemImage: "checkmark")
                                    } else {
                                        Text(labelText)
                                    }
                                }
                            }
                        }
                        Divider()
                        Button {
                            model.pendingOpenAgentsHub = true
                        } label: {
                            Label("Manage or add endpoints…", systemImage: "slider.horizontal.3")
                        }
                    } label: {
                        HStack(alignment: .center, spacing: 10) {
                            StatusDot(color: Palette.live, size: 7, glow: isRunning)

                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(ep.name)
                                        .font(Typo.small.weight(.semibold))
                                        .foregroundStyle(Palette.text)
                                        .lineLimit(1)
                                    PillBadge(text: ep.model, tint: Palette.accent)
                                    if ep.hasApiKey {
                                        PillBadge(text: "KEY", tint: Palette.live)
                                    }
                                    if let health = model.agentConfigHealth {
                                        PillBadge(
                                            text: health.reachable
                                                ? "OK · \(health.latencyMs) ms"
                                                : (health.statusCode.map { "HTTP \($0)" } ?? "OFFLINE"),
                                            tint: health.reachable ? Palette.live : Palette.failed
                                        )
                                    }
                                }
                                HStack(spacing: 5) {
                                    Text(ep.baseUrl)
                                        .font(Typo.monoSmall)
                                        .foregroundStyle(Palette.textDim)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                    if configuredEndpoints.count > 1 {
                                        Text("· \(configuredEndpoints.count) saved")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.accent)
                                    }
                                }
                            }
                            Spacer(minLength: 4)
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(.caption2, weight: .semibold))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .contentShape(Rectangle())
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .disabled(!model.serverState.isRunning)
                    .help(configuredEndpoints.count > 1
                          ? "Swap to another saved LLM endpoint (with its stored API key)"
                          : "Open Agents hub to add alternate LLM endpoints")
                    .accessibilityLabel("Active model \(ep.name), \(ep.model), \(ep.baseUrl)")
                    .accessibilityHint("Select another saved LLM endpoint or manage endpoints")

                    Button {
                        Task { await model.checkAgentConfigHealth() }
                    } label: {
                        HStack(spacing: 5) {
                            if model.checkingAgentHealth {
                                ProgressView().scaleEffect(0.5).frame(width: 10, height: 10)
                            } else {
                                Image(systemName: "antenna.radiowaves.left.and.right")
                                    .font(.system(.footnote))
                            }
                            Text(model.checkingAgentHealth ? "Testing" : "Test")
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                    .disabled(!model.serverState.isRunning || model.checkingAgentHealth)
                    .help("Probe the active model endpoint for reachability and valid JSON")

                    Button {
                        model.pendingOpenAgentsHub = true
                    } label: {
                        HStack(spacing: 4) {
                            Text("Configure")
                            Image(systemName: "arrow.up.right")
                                .font(.system(.caption2, weight: .semibold))
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .help("Open Agents hub to manage endpoints")
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 9)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                if let health = model.agentConfigHealth, !health.reachable, let err = health.error {
                    HStack(alignment: .top, spacing: 7) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(.subheadline))
                            .foregroundStyle(Palette.failed)
                            .padding(.top, 1)
                        Text(err)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.failed)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Palette.failed.opacity(0.08))
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
            }
        } else {
            HStack(spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(.callout))
                    .foregroundStyle(Palette.starting)
                Text(model.serverState.isRunning ? "No model endpoint configured." : "Start the server to load the model endpoint.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Button {
                    model.pendingOpenAgentsHub = true
                } label: {
                    Label("Open Agents hub", systemImage: "slider.horizontal.3")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.starting.opacity(0.08))
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
    }

    // MARK: - Advanced (URL + credentials)

    private var advancedDisclosure: some View {
        DisclosureGroup(isExpanded: $advancedExpanded) {
            VStack(alignment: .leading, spacing: 12) {
                // Start URL + Max steps side by side
                HStack(alignment: .top, spacing: 12) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("START URL")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        MonoField(placeholder: "https://example.com (optional)", text: $targetUrl)
                            .accessibilityLabel("Optional start URL")
                            .disabled(isRunning)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)

                    VStack(alignment: .leading, spacing: 5) {
                        Text("MAX STEPS")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        MonoField(placeholder: "24 (max 64)", text: $maxStepsInput)
                            .accessibilityLabel("Maximum steps, optional, up to 64")
                            .disabled(isRunning)
                    }
                    .frame(width: 160, alignment: .leading)
                }

                Rectangle().fill(Palette.stroke).frame(height: 1)

                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        Text("SITE CREDENTIALS")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)
                        if !credentialEntries.isEmpty {
                            PillBadge(text: "\(credentialEntries.count)", tint: Palette.accent)
                        }
                        Spacer(minLength: 8)
                        Button {
                            credentialEntries.append(SiteCredentialModel(site: "", username: "", password: ""))
                        } label: {
                            Label("Add login", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        .disabled(isRunning)

                        Button {
                            importCredentialFile()
                        } label: {
                            Label("Import file", systemImage: "square.and.arrow.down")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        .help("Import site logins from a JSON or CSV file")
                        .disabled(isRunning)
                    }

                    Text("Optional site logins are sent to the selected model provider on matching sites and when the page is blank. Only add credentials you trust that provider to receive.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                        .fixedSize(horizontal: false, vertical: true)

                    if !credentialEntries.isEmpty {
                        VStack(spacing: 8) {
                            ForEach($credentialEntries.indices, id: \.self) { i in
                                credentialCard(index: i, entry: $credentialEntries[i])
                            }
                        }
                    }
                }
            }
            .padding(.top, 10)
        } label: {
            HStack(spacing: 8) {
                Image(systemName: "slider.horizontal.3")
                    .font(.system(.subheadline, weight: .semibold))
                    .foregroundStyle(Palette.accent)
                Text("Task options & site credentials")
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.text)
                if !targetUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    PillBadge(text: "URL", tint: Palette.accent)
                }
                if let steps = Int(maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines)), steps > 0 {
                    PillBadge(text: "\(min(steps, 64)) STEPS", tint: Palette.textDim)
                }
                if !credentialEntries.isEmpty {
                    PillBadge(
                        text: "\(credentialEntries.count) LOGIN\(credentialEntries.count == 1 ? "" : "S")",
                        tint: Palette.starting
                    )
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .tint(Palette.accent)
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .background(Palette.elevated.opacity(0.35))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func credentialCard(index: Int, entry: Binding<SiteCredentialModel>) -> some View {
        let isPasswordVisible = revealedCredentialIndices.contains(index)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("LOGIN #\(index + 1)")
                    .font(Typo.monoSmall)
                    .tracking(0.5)
                    .foregroundStyle(Palette.textFaint)
                Spacer(minLength: 8)
                Button {
                    revealedCredentialIndices = Set(
                        revealedCredentialIndices.compactMap { existing in
                            if existing == index { return nil }
                            return existing > index ? existing - 1 : existing
                        }
                    )
                    credentialEntries.remove(at: index)
                } label: {
                    Label("Remove", systemImage: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .accessibilityLabel("Remove login \(index + 1)")
                .accessibilityHint("Removes this site credential from the task")
                .help("Remove this login")
                .disabled(isRunning)
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("Site URL")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                MonoField(placeholder: "https://example.com", text: entry.site)
                    .disabled(isRunning)
            }

            HStack(alignment: .top, spacing: 10) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Username")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    MonoField(placeholder: "Username or email", text: entry.username)
                        .disabled(isRunning)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                VStack(alignment: .leading, spacing: 4) {
                    Text("Password")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    HStack(spacing: 6) {
                        if isPasswordVisible {
                            TextField("Password", text: entry.password)
                                .textFieldStyle(.plain)
                                .font(Typo.mono)
                                .foregroundStyle(Palette.text)
                        } else {
                            SecureField("Password", text: entry.password)
                                .textFieldStyle(.plain)
                                .font(Typo.mono)
                                .foregroundStyle(Palette.text)
                        }
                        Button {
                            if isPasswordVisible {
                                revealedCredentialIndices.remove(index)
                            } else {
                                revealedCredentialIndices.insert(index)
                            }
                        } label: {
                            Image(systemName: isPasswordVisible ? "eye.slash" : "eye")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(isPasswordVisible ? "Hide password for login \(index + 1)" : "Show password for login \(index + 1)")
                        .help(isPasswordVisible ? "Hide password" : "Show password")
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
                    .disabled(isRunning)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(10)
        .background(Palette.inset.opacity(0.65))
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
    }

    // MARK: - Step feed

    @ViewBuilder
    private var stepFeed: some View {
        SectionLabel(
            text: "Task activity",
            trailing: displayedTask.flatMap { $0.steps.isEmpty ? nil : "\($0.steps.count) step\($0.steps.count == 1 ? "" : "s")" }
        )

        if let task = displayedTask {
            let statusColor: Color = task.isDone ? Palette.live
                : task.isFailed ? Palette.failed
                : Palette.starting

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        StatusDot(color: statusColor, size: 7, glow: task.isLive)
                        Text("TASK \(task.id.prefix(12))…")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        PillBadge(text: task.state.uppercased(), tint: statusColor)
                        Spacer(minLength: 8)
                        if !isRunning && !task.task.isEmpty {
                            Button {
                                prompt = task.task
                            } label: {
                                Label("Reuse prompt", systemImage: "arrow.uturn.left")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            .help("Copy this task’s prompt back into the composer")
                        }
                    }

                    Text(task.task)
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                        .lineLimit(3)
                        .textSelection(.enabled)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))

                    if task.isAwaitingHuman {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 6) {
                                Image(systemName: "hand.raised.fill")
                                    .font(.system(.subheadline))
                                    .foregroundStyle(Palette.starting)
                                Text("PAUSED FOR OPERATOR (\(task.humanGate?.kind.uppercased() ?? "REVIEW"))")
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(Palette.starting)
                            }
                            Text(task.humanGate?.reason ?? "Complete the required verification in the profile browser window, then resume.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.text)
                                .fixedSize(horizontal: false, vertical: true)
                            MonoField(
                                placeholder: "Optional note for the agent (e.g. Completed 2FA)…",
                                text: $operatorResumeNote
                            )
                            HStack(spacing: 8) {
                                Button {
                                    let note = operatorResumeNote
                                    operatorResumeNote = ""
                                    Task {
                                        await model.resumeAgentTask(id: task.id, operatorNote: note)
                                    }
                                } label: {
                                    Label("Resume task", systemImage: "play.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))

                                Button {
                                    cancelTask(id: task.id)
                                } label: {
                                    Label("Cancel task", systemImage: "stop.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            }
                        }
                        .padding(11)
                        .background(Palette.starting.opacity(0.08))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(Palette.starting.opacity(0.35), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    if task.steps.isEmpty {
                        HStack(spacing: 8) {
                            if task.isLive {
                                ProgressView().scaleEffect(0.6).frame(width: 12, height: 12)
                            } else {
                                Image(systemName: "ellipsis.circle")
                                    .font(.system(.callout))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                        }
                        .padding(.vertical, 2)
                    } else {
                        // Keep the latest steps visible (same row pattern as AgentsView).
                        ScrollViewReader { proxy in
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(Array(task.steps.enumerated()), id: \.element.index) { offset, step in
                                    HStack(alignment: .top, spacing: 10) {
                                        Text(String(format: "%02d", step.index))
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .frame(width: 22, alignment: .trailing)
                                            .padding(.top, 2)
                                        VStack(alignment: .leading, spacing: 3) {
                                            PillBadge(text: step.action.action, tint: Palette.accent)
                                            Text(step.outcome)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textDim)
                                                .lineLimit(3)
                                                .truncationMode(.middle)
                                                .fixedSize(horizontal: false, vertical: true)
                                        }
                                        Spacer(minLength: 0)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                                    .overlay(alignment: .bottom) {
                                        if offset < task.steps.count - 1 {
                                            Rectangle().fill(Palette.stroke).frame(height: 0.5)
                                        }
                                    }
                                    .id(step.index)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Palette.inset)
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .strokeBorder(Palette.stroke, lineWidth: 1)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                            .onChange(of: task.steps.count) { _, _ in
                                if let last = task.steps.last?.index {
                                    withAnimation {
                                        proxy.scrollTo(last, anchor: .bottom)
                                    }
                                }
                            }
                            .onAppear {
                                if task.isLive, let last = task.steps.last?.index {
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
                                    .tracking(0.6)
                                    .foregroundStyle(task.error != nil ? Palette.failed : Palette.textFaint)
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
                                }
                                .buttonStyle(SlabButtonStyle(tint: copiedResult ? Palette.live : Palette.textDim, compact: true))
                            }
                            Text(summary)
                                .font(Typo.monoSmall)
                                .foregroundStyle(task.isDone ? Palette.text : Palette.failed)
                                .padding(10)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(task.error != nil ? Palette.failed.opacity(0.08) : Palette.inset)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(
                                            task.error != nil ? Palette.failed.opacity(0.32) : Palette.strokeStrong,
                                            lineWidth: 1
                                        )
                                )
                                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                .textSelection(.enabled)
                        }
                    }
                }
            }
        } else {
            Card {
                HStack(alignment: .center, spacing: 12) {
                    Image(systemName: "list.bullet.rectangle")
                        .font(.system(.title3))
                        .foregroundStyle(Palette.textFaint)
                        .frame(width: 32, height: 32)
                        .background(Palette.elevated.opacity(0.7))
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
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
                        .tracking(0.6)
                        .foregroundStyle(Palette.textFaint)
                    if history.count > 1 {
                        PillBadge(text: "\(history.count)", tint: Palette.textDim)
                    }
                    Spacer(minLength: 0)
                    Button {
                        model.clearAgentPromptHistory()
                    } label: {
                        Label("Clear", systemImage: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .help("Clear saved task descriptions")
                    .disabled(isRunning)
                }

                VStack(spacing: 0) {
                    let recent = Array(history.prefix(8))
                    ForEach(Array(recent.enumerated()), id: \.offset) { offset, item in
                        Button {
                            prompt = item
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: "clock.arrow.circlepath")
                                    .font(.system(.footnote))
                                    .foregroundStyle(Palette.textFaint)
                                Text(item)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                Image(systemName: "arrow.up.left")
                                    .font(.system(.caption2))
                                    .foregroundStyle(Palette.textFaint)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(isRunning)
                        .help("Fill composer with this prompt")
                        .overlay(alignment: .bottom) {
                            if offset < recent.count - 1 {
                                Rectangle().fill(Palette.stroke).frame(height: 0.5)
                            }
                        }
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

    // MARK: - Actions

    private func consumePendingPrompt() {
        guard let pending = model.pendingAgentPrompt else { return }
        prompt = pending
        model.pendingAgentPrompt = nil
    }

    private func resetTaskOptions() {
        targetUrl = ""
        maxStepsInput = ""
        credentialEntries = []
        revealedCredentialIndices = []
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
