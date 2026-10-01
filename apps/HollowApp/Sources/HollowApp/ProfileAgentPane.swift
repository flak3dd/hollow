//
//  ProfileAgentPane.swift
//  Hollow
//
//  Profile → Agent subnav: composer + run/cancel + live step feed for local
//  agent tasks. Advanced disclosure (A4) lands next.
//

import SwiftUI

struct ProfileAgentPane: View {
    @Bindable var model: AppModel
    let profileId: String

    @State private var prompt: String = ""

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
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent")

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "brain.head.profile")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(profile?.name ?? "Unknown profile")
                                .font(Typo.heading)
                                .foregroundStyle(Palette.text)
                            Text("Describe a task. Hollow drives this profile’s browser and records every step.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    endpointChip

                    TextField("Task description…", text: $prompt, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(Typo.body)
                        .foregroundStyle(Palette.text)
                        .lineLimit(3...8)
                        .padding(8)
                        .background(Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                        )
                        .disabled(isRunning)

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
                                Text(isRunning ? "Task running…" : "Run Task")
                            }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(isRunning || promptIsBlank)

                        if let task = liveTask {
                            Button {
                                cancelTask(id: task.id)
                            } label: {
                                Text("Cancel")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                        }

                        Spacer()
                    }
                }
            }

            stepFeed
        }
        .onAppear {
            Task {
                await model.loadAgentConfig()
                await model.listAgentTasks()
                model.ensureAgentTaskPolling()
            }
        }
    }

    // MARK: - Endpoint chip / configure banner

    @ViewBuilder
    private var endpointChip: some View {
        if let ep = activeEndpoint {
            HStack(spacing: 8) {
                StatusDot(color: Palette.live, size: 6)
                Text(ep.name)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.text)
                Text(ep.baseUrl)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 0)
                if !ep.model.isEmpty {
                    Text(ep.model)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
        } else {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.system(size: 11))
                    .foregroundStyle(Palette.starting)
                Text("No model endpoint configured. Open the Agents tab to add one.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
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

    // MARK: - Step feed

    @ViewBuilder
    private var stepFeed: some View {
        SectionLabel(text: "Steps")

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

                    if task.steps.isEmpty {
                        Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    } else {
                        // Keep the latest steps visible (same row pattern as AgentsView).
                        ScrollViewReader { proxy in
                            VStack(alignment: .leading, spacing: 3) {
                                ForEach(task.steps, id: \.index) { step in
                                    HStack(spacing: 6) {
                                        Text("\(step.index).")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                            .frame(width: 20, alignment: .leading)
                                        Text(step.action.action)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.accent)
                                            .frame(width: 72, alignment: .leading)
                                        Text(step.outcome)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(2)
                                            .truncationMode(.middle)
                                    }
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
                        Text("Describe a task above and hit Run. Steps will appear here as the agent works.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    // MARK: - Actions

    private func runTask() {
        let task = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty, liveTask == nil else { return }
        Task {
            await model.startAgentTask(
                profileId: profileId,
                task: task,
                url: nil,
                credentials: []
            )
        }
    }

    private func cancelTask(id: String) {
        Task { await model.cancelAgentTask(id: id) }
    }
}
