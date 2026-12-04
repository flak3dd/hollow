//
//  AgentsStudios+PlaybooksVault.swift
//  Hollow
//
//  1. Agents → Routines Tab (unifying Saved Routines, Recorded Playbooks,
//     plain-English website layout updates, Multi-Profile runs, and Schedules)
//  2. Unified Vault → Saved Logins View (`VaultLoginsView`)
//

import SwiftUI
import AppKit

// MARK: - Agents Tab 2: Unified Routines Library

extension AgentsView {
    @ViewBuilder
    var routinesTabContent: some View {
        myRoutinesSection

        if !model.agentSchedules.isEmpty {
            activeSchedulesCard
        }

        standingWatchersSection

        if !model.learnedSkills.isEmpty {
            learnedSkillsSection
        }

        starterIdeasSection

        if !model.agentPromptHistory.isEmpty {
            recentPromptsDisclosure
        }
    }

    private var standingWatchersSection: some View {
        let budget = model.cognitiveOverview?.initiativeBudget
        let cap = budget?.dailyCap ?? 15
        let used = budget?.actionsUsed ?? 0
        return VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Standing Watchers & Proactive Goals",
                trailing: model.proactiveTriggers.isEmpty ? nil : "\(model.proactiveTriggers.count)"
            )
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Image(systemName: "antenna.radiowaves.left.and.right")
                            .font(.system(size: 14))
                            .foregroundStyle(Palette.accent)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Proactive Event Subscriptions")
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundStyle(Palette.text)
                            Text("Monitor standing goals, page changes, or watched files automatically. Daily initiative cap: \(used)/\(cap) automatic runs used today.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        Spacer()

                        Menu {
                            Section("Daily Automatic Run Cap") {
                                ForEach([5, 15, 30, 50, 100], id: \.self) { limit in
                                    Button("\(cap == limit ? "✓ " : "")Max \(limit) runs/day") {
                                        Task { await model.updateDailyAutoRunCap(limit) }
                                    }
                                }
                            }
                            Divider()
                            Button("View Audit Log…") {
                                processReviewTarget = .auditStream
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Text("Cap: \(used)/\(cap) today")
                                    .font(Typo.small.weight(.medium))
                                Image(systemName: "chevron.down")
                                    .font(.system(size: 8.5, weight: .bold))
                                    .opacity(0.7)
                            }
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .slabMenuLabel(tint: Palette.textDim, compact: true)
                        .fixedSize()

                        Button {
                            watcherProfileId = model.selectedProfileId ?? model.profiles.first?.id
                            showNewWatcherSheet = true
                        } label: {
                            Label("Add Watcher…", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .disabled(!model.serverState.isRunning || model.profiles.isEmpty)
                    }

                    if !model.proactiveTriggers.isEmpty {
                        VStack(spacing: 8) {
                            ForEach(model.proactiveTriggers) { trig in
                                HStack(spacing: 10) {
                                    StatusDot(color: trig.enabled ? Palette.live : Palette.textFaint, size: 7, glow: trig.enabled)
                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 6) {
                                            Text(trig.name)
                                                .font(.system(size: 13, weight: .semibold))
                                                .foregroundStyle(Palette.text)
                                            PillBadge(text: trig.kindLabel, tint: Palette.accent)
                                            PillBadge(text: profileName(for: trig.profileId), tint: Palette.textDim)
                                            if trig.fireCount > 0 {
                                                PillBadge(text: "Ran \(trig.fireCount)×", tint: Palette.live)
                                            }
                                        }
                                        Text(trig.goalTemplate)
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    Button {
                                        Task { await model.fireStandingWatcherNow(id: trig.id) }
                                    } label: {
                                        Label("Run Now", systemImage: "bolt.fill")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                                    .disabled(!model.serverState.isRunning)

                                    Button {
                                        processReviewTarget = .watcher(trig)
                                    } label: {
                                        Label("Review Log", systemImage: "doc.text.magnifyingglass")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                                    Button {
                                        Task { await model.deleteStandingWatcher(id: trig.id) }
                                    } label: {
                                        Image(systemName: "trash")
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
        }
    }

    private var learnedSkillsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(
                    text: "Learned Skills (Procedural Library)",
                    trailing: "\(model.learnedSkills.count)"
                )
                Spacer()
                Button("Prune Stale") {
                    Task { await model.pruneStaleSkills() }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            Card {
                VStack(spacing: 8) {
                    ForEach(model.learnedSkills) { skill in
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "wand.and.stars")
                                .font(.system(size: 13))
                                .foregroundStyle(Palette.accent)
                                .padding(.top, 2)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(skill.name)
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: "v\(skill.version)", tint: Palette.accent)
                                    PillBadge(text: "\(skill.successCount) ok", tint: Palette.live)
                                    if skill.originPattern != "*" {
                                        PillBadge(text: skill.originPattern, tint: Palette.textDim)
                                    }
                                }
                                Text(skill.description)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(2)
                            }
                            Spacer()
                            Button {
                                runRoutineTarget = RoutineRunTarget(
                                    id: "skill-\(skill.id)",
                                    name: skill.name,
                                    source: .prompt(name: skill.name, prompt: skill.guidancePrompt)
                                )
                            } label: {
                                Label("Run…", systemImage: "play.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(!model.serverState.isRunning || model.profiles.isEmpty)

                            Button {
                                Task { await model.deleteLearnedSkill(id: skill.id) }
                            } label: {
                                Image(systemName: "trash")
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

    private var activeSchedulesCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "Scheduled Routines",
                trailing: "\(model.agentSchedules.count)"
            )
            Card {
                VStack(spacing: 8) {
                    ForEach(model.agentSchedules) { sc in
                        let pName = profileName(for: sc.profileId)
                        HStack(spacing: 10) {
                            StatusDot(color: sc.active ? Palette.live : Palette.textFaint, size: 7, glow: sc.active)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(sc.name)
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    PillBadge(text: pName, tint: Palette.accent)
                                    PillBadge(text: friendlyScheduleLabel(sc), tint: sc.active ? Palette.live : Palette.textDim)
                                }
                                Text(sc.spec.task)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                            }
                            Spacer()
                            Button {
                                processReviewTarget = .schedule(sc)
                            } label: {
                                Label("Review Log", systemImage: "doc.text.magnifyingglass")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                            Button(sc.active ? "Pause" : "Resume") {
                                Task { await model.toggleAgentSchedule(id: sc.id, active: !sc.active) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: sc.active ? Palette.starting : Palette.live, compact: true))

                            Button {
                                Task { await model.deleteAgentSchedule(id: sc.id) }
                            } label: {
                                Image(systemName: "trash")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                            .help("Remove schedule")
                        }
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    }
                }
            }
        }
    }

    private func friendlyScheduleLabel(_ sc: ScheduleViewModel) -> String {
        if let c = sc.spec.cronish?.trimmingCharacters(in: .whitespacesAndNewlines), !c.isEmpty {
            switch c.lowercased() {
            case "hourly", "0 * * * *": return "Every hour"
            case "daily", "0 9 * * *": return "Every day at 9:00 AM"
            case "0 9 * * 1-5": return "Weekdays at 9:00 AM"
            case "0 18 * * *": return "Every evening at 6:00 PM"
            default: return "Repeats (\(c))"
            }
        }
        if let secs = sc.spec.repeatWindowSecs, secs > 0 {
            if secs % 3600 == 0 {
                let hrs = secs / 3600
                return hrs == 1 ? "Every hour" : "Every \(hrs) hours"
            }
            let mins = max(1, secs / 60)
            return "Every \(mins) min"
        }
        return "Scheduled"
    }

    private var myRoutinesSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(
                text: "My Routines",
                trailing: routineCount > 0 ? "\(routineCount)" : nil
            )
            Card {
                if model.agentRecipes.isEmpty && model.savedPlaybooks.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 10) {
                            Image(systemName: "bookmark.circle")
                                .font(.system(size: 16))
                                .foregroundStyle(Palette.textFaint)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("No saved routines yet")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(Palette.text)
                                Text("Save any task you run often, create one from plain-English instructions, or pick a Starter Idea below.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }
                        Button {
                            newRoutineName = ""
                            newRoutinePrompt = ""
                            showNewRoutineSheet = true
                        } label: {
                            Label("Create Your First Routine", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .disabled(!model.serverState.isRunning)
                    }
                } else {
                    VStack(spacing: 10) {
                        ForEach(model.agentRecipes) { recipe in
                            instructionRoutineCard(recipe)
                        }
                        ForEach(model.savedPlaybooks) { pb in
                            recordedRoutineCard(pb)
                        }
                    }
                }
            }
        }
    }

    private func instructionRoutineCard(_ recipe: AgentRecipe) -> some View {
        let placeholders = TaskRecipeCatalog.extractPlaceholders(from: recipe.prompt)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "bookmark.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.accent)
                Text(recipe.name)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.text)
                PillBadge(text: "Instructions", tint: Palette.accent)
                if !placeholders.isEmpty {
                    PillBadge(text: "\(placeholders.count) input\(placeholders.count == 1 ? "" : "s")", tint: Palette.textDim)
                }
                Spacer()
                Button {
                    runRoutineTarget = RoutineRunTarget(
                        id: "recipe-\(recipe.id)",
                        name: recipe.name,
                        source: .prompt(name: recipe.name, prompt: recipe.prompt)
                    )
                } label: {
                    Label("Run…", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(!model.serverState.isRunning || model.profiles.isEmpty)

                Button {
                    Task { await model.deleteAgentRecipe(id: recipe.id) }
                } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .help("Delete routine")
            }

            Text(recipe.prompt)
                .font(.system(size: 12.5))
                .foregroundStyle(Palette.textDim)
                .lineLimit(2)
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
    }

    private func recordedRoutineCard(_ pb: PlaybookSummaryView) -> some View {
        let isExpanded = expandedPlaybookIds.contains(pb.id)
        let heals = pb.pendingHeals ?? []
        let params = pb.parameters ?? []
        let steps = pb.steps ?? []

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Button {
                    if isExpanded {
                        expandedPlaybookIds.remove(pb.id)
                    } else {
                        expandedPlaybookIds.insert(pb.id)
                    }
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(Palette.textFaint)
                        Text(pb.name)
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        PillBadge(text: "\(steps.count) Steps", tint: Palette.live)
                        if !params.isEmpty {
                            PillBadge(text: "\(params.count) input\(params.count == 1 ? "" : "s")", tint: Palette.textDim)
                        }
                        if !heals.isEmpty {
                            PillBadge(text: "Layout update", tint: Palette.starting)
                        }
                    }
                }
                .buttonStyle(.plain)

                Spacer(minLength: 8)

                Button {
                    runRoutineTarget = RoutineRunTarget(
                        id: "playbook-\(pb.id)",
                        name: pb.name,
                        source: .playbook(pb)
                    )
                } label: {
                    Label("Run…", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(!model.serverState.isRunning || model.profiles.isEmpty)

                Button {
                    Task { await model.deletePlaybook(id: pb.id) }
                } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .help("Delete routine")
            }

            if !pb.description.isEmpty {
                Text(pb.description)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            if !heals.isEmpty {
                HStack(spacing: 10) {
                    Image(systemName: "wand.and.stars")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.starting)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Website layout changed — Hollow found the moved button automatically")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text("Save this update so future runs use the new page layout right away.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    Spacer()
                    Button("Save Update") {
                        Task {
                            await model.promotePlaybookHeals(
                                playbookId: pb.id,
                                healIds: heals.map(\.healId)
                            )
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                    Button("Ignore") {
                        Task { await model.discardPlaybookHeals(playbookId: pb.id) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                }
                .padding(10)
                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.starting.opacity(0.10)))
            }

            if isExpanded && !steps.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(steps.enumerated()), id: \.offset) { idx, st in
                        Text("\(idx + 1). \(st.summaryLabel)")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.elevated.opacity(0.5)))
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
    }

    private var starterIdeasSection: some View {
        let featured = Array(TaskRecipeCatalog.all.prefix(6))
        return CalmDisclosure(
            title: "Starter Ideas",
            detail: showStarterIdeas ? "Hide" : "Browse ready-made examples",
            isExpanded: $showStarterIdeas
        ) {
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
                ForEach(featured) { starter in
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 6) {
                            Image(systemName: starter.family.icon)
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Palette.accent)
                            Text(starter.name)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(Palette.text)
                                .lineLimit(1)
                            Spacer()
                        }
                        Text(starter.blurb)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(2)
                        HStack(spacing: 8) {
                            Button("Run…") {
                                runRoutineTarget = RoutineRunTarget(
                                    id: "starter-\(starter.id)",
                                    name: starter.name,
                                    source: .prompt(name: starter.name, prompt: starter.prompt)
                                )
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(!model.serverState.isRunning || model.profiles.isEmpty)

                            Button("Save to My Routines") {
                                Task { await model.saveAgentRecipe(name: starter.name, prompt: starter.prompt) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            .disabled(!model.serverState.isRunning)

                            Spacer()
                        }
                    }
                    .padding(12)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.surface))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                }
            }
            .padding(.top, 8)
        }
    }

    private var recentPromptsDisclosure: some View {
        CalmDisclosure(
            title: "Recent Ad-Hoc Prompts (\(model.agentPromptHistory.count))",
            detail: showRecentPrompts ? "Hide" : "Show",
            isExpanded: $showRecentPrompts
        ) {
            Card {
                VStack(spacing: 8) {
                    ForEach(Array(model.agentPromptHistory.prefix(12).enumerated()), id: \.offset) { _, item in
                        HStack(spacing: 10) {
                            Text(item)
                                .font(.system(size: 12.5))
                                .foregroundStyle(Palette.text)
                                .lineLimit(2)
                            Spacer()
                            Button("Save as Routine") {
                                newRoutineName = String(item.prefix(48))
                                newRoutinePrompt = item
                                showNewRoutineSheet = true
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                            Button("Run…") {
                                runRoutineTarget = RoutineRunTarget(
                                    id: "history-\(item.hashValue)",
                                    name: String(item.prefix(44)),
                                    source: .prompt(name: String(item.prefix(44)), prompt: item)
                                )
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        }
                        .padding(8)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                    }

                    HStack {
                        Spacer()
                        Button("Clear Recent Prompts") {
                            model.clearAgentPromptHistory()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                }
            }
            .padding(.top, 8)
        }
    }

    var newRoutineSheetContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New Routine")
                .font(Typo.title)
                .foregroundStyle(Palette.text)
            Text("Write what Hollow should do in plain English. Tip: use {brackets} like {month} if you want Hollow to ask for a value each time you run it.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)

            FieldRow(label: "Name") {
                MonoField(placeholder: "e.g. Export Stripe payouts", text: $newRoutineName)
            }

            FieldRow(label: "Instructions") {
                TextField("e.g. Open Stripe payouts, filter to {month}, and download the CSV summary.", text: $newRoutinePrompt, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(Typo.body)
                    .foregroundStyle(Palette.text)
                    .lineLimit(3...6)
                    .padding(10)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
            }

            HStack {
                Spacer()
                Button("Cancel") { showNewRoutineSheet = false }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                    .keyboardShortcut(.cancelAction)
                Button("Save Routine") {
                    let name = newRoutineName.trimmingCharacters(in: .whitespacesAndNewlines)
                    let prompt = newRoutinePrompt.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !name.isEmpty, !prompt.isEmpty else { return }
                    Task {
                        await model.saveAgentRecipe(name: name, prompt: prompt)
                        showNewRoutineSheet = false
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .keyboardShortcut(.defaultAction)
                .disabled(
                    newRoutineName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        || newRoutinePrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                )
            }
        }
        .padding(22)
        .frame(width: 480)
        .background(Palette.panel)
    }
}

// MARK: - Unified Run Routine Sheet (1 Profile, Multi-Profile Parallel Run, or Schedule)

struct RunRoutineSheet: View {
    @Bindable var model: AppModel
    let target: RoutineRunTarget
    let defaultProfileId: String?
    let onStartedLiveRun: () -> Void
    let onDismiss: () -> Void

    @State private var selectedProfiles: Set<String> = []
    @State private var paramValues: [String: String] = [:]
    @State private var repeatChoice: String = "once"
    @State private var customMinutes: String = "60"
    @State private var stepLimitChoice: Int = 0
    @State private var requireUniqueProxyIp: Bool = true
    @State private var closeBrowsersWhenDone: Bool = true
    @State private var runHeadless: Bool = UserDefaults.standard.bool(forKey: HollowPrefs.agentHeadless)

    private var promptPlaceholders: [String] {
        if case let .prompt(_, prompt) = target.source {
            return TaskRecipeCatalog.extractPlaceholders(from: prompt)
        }
        return []
    }

    private var playbookParams: [PlaybookParameterModel] {
        if case let .playbook(pb) = target.source {
            return pb.parameters ?? []
        }
        return []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Run “\(target.name)”")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Choose which profile(s) to use and whether to run once now or repeat on a schedule.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer()
            }

            if !promptPlaceholders.isEmpty || !playbookParams.isEmpty {
                Card {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Fill in details for this run")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(Palette.text)

                        ForEach(promptPlaceholders, id: \.self) { key in
                            FieldRow(label: key) {
                                MonoField(
                                    placeholder: "Enter \(key)…",
                                    text: Binding(
                                        get: { paramValues[key] ?? "" },
                                        set: { paramValues[key] = $0 }
                                    )
                                )
                            }
                        }

                        ForEach(playbookParams, id: \.name) { param in
                            FieldRow(label: param.name) {
                                MonoField(
                                    placeholder: param.defaultValue ?? (param.description.isEmpty ? "Value" : param.description),
                                    text: Binding(
                                        get: { paramValues[param.name] ?? param.defaultValue ?? "" },
                                        set: { paramValues[param.name] = $0 }
                                    )
                                )
                            }
                        }
                    }
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Where to run")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Spacer()
                    if model.profiles.count > 1 {
                        Button(selectedProfiles.count == model.profiles.count ? "Select One" : "Select All (\(model.profiles.count))") {
                            if selectedProfiles.count == model.profiles.count {
                                if let first = defaultProfileId ?? model.profiles.first?.id {
                                    selectedProfiles = [first]
                                }
                            } else {
                                selectedProfiles = Set(model.profiles.map(\.id))
                            }
                        }
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Palette.accent)
                        .buttonStyle(.plain)
                    }
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(model.profiles) { p in
                            let selected = selectedProfiles.contains(p.id)
                            Button {
                                if selected && selectedProfiles.count > 1 {
                                    selectedProfiles.remove(p.id)
                                } else {
                                    selectedProfiles.insert(p.id)
                                }
                            } label: {
                                HStack(spacing: 6) {
                                    Circle()
                                        .fill(Color(hex: p.color) ?? Palette.accent)
                                        .frame(width: 7, height: 7)
                                    Text(p.name)
                                        .font(.system(size: 12.5, weight: selected ? .semibold : .regular))
                                    if selected {
                                        Image(systemName: "checkmark")
                                            .font(.system(size: 9.5, weight: .bold))
                                    }
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(selected ? Palette.accent.opacity(0.18) : Palette.inset)
                                .foregroundStyle(selected ? Palette.accent : Palette.textDim)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(selected ? Palette.accent : Palette.stroke, lineWidth: 1)
                                )
                                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }

                if selectedProfiles.count > 1 && repeatChoice == "once" {
                    VStack(alignment: .leading, spacing: 6) {
                        Toggle("Require a different proxy IP for each profile", isOn: $requireUniqueProxyIp)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Toggle("Close launched browsers when finished", isOn: $closeBrowsersWhenDone)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                    .padding(.top, 4)
                }
            }

            if case .prompt = target.source {
                VStack(alignment: .leading, spacing: 6) {
                    Text("When to run")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    HStack(spacing: 10) {
                        Picker("Schedule", selection: $repeatChoice) {
                            Text("Run once now").tag("once")
                            Text("Every hour").tag("hourly")
                            Text("Every day at 9:00 AM").tag("daily_9am")
                            Text("Weekdays at 9:00 AM").tag("weekdays_9am")
                            Text("Every evening at 6:00 PM").tag("daily_6pm")
                            Text("Custom interval (minutes)…").tag("interval")
                        }
                        .labelsHidden()
                        .tint(Palette.accent)

                        if repeatChoice == "interval" {
                            MonoField(placeholder: "Minutes (60)", text: $customMinutes)
                                .frame(width: 120)
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 6) {
                    Text("Step limit per browser")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Picker("Step limit", selection: $stepLimitChoice) {
                        Text("Browser default (24 steps)").tag(0)
                        ForEach([12, 24, 40, 75, 120, 200], id: \.self) { count in
                            Text("\(count) steps").tag(count)
                        }
                    }
                    .labelsHidden()
                    .tint(Palette.accent)
                    .frame(maxWidth: 240, alignment: .leading)
                }

                Toggle("Run headless in background (no visible browser window)", isOn: $runHeadless)
                    .toggleStyle(.checkbox)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            HStack {
                Spacer()
                Button("Cancel", action: onDismiss)
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                    .keyboardShortcut(.cancelAction)

                Button(primaryActionLabel) {
                    executeRun()
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .keyboardShortcut(.defaultAction)
                .disabled(selectedProfiles.isEmpty)
            }
        }
        .padding(22)
        .frame(width: 520)
        .background(Palette.panel)
        .onAppear {
            if selectedProfiles.isEmpty, let first = defaultProfileId ?? model.profiles.first?.id {
                selectedProfiles = [first]
            }
            for param in playbookParams {
                if let def = param.defaultValue, !def.isEmpty {
                    paramValues[param.name] = def
                }
            }
        }
    }

    private var primaryActionLabel: String {
        if repeatChoice != "once" {
            return selectedProfiles.count > 1 ? "Schedule on \(selectedProfiles.count) Profiles" : "Save Schedule"
        }
        if selectedProfiles.count > 1 {
            return "Run on \(selectedProfiles.count) Profiles"
        }
        return "Run Now"
    }

    private func resolvedPrompt(from raw: String) -> String {
        var out = raw
        for (k, v) in paramValues where !v.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            out = TaskRecipeCatalog.replacePlaceholder(k, in: out, with: v)
        }
        return out
    }

    private func executeRun() {
        let chosenIds = Array(selectedProfiles)
        guard !chosenIds.isEmpty else { return }

        switch target.source {
        case let .prompt(name, rawPrompt):
            let finalPrompt = resolvedPrompt(from: rawPrompt)
            let chosenMaxSteps: Int? = stepLimitChoice > 0 ? stepLimitChoice : nil
            if repeatChoice != "once" {
                let cronish: String? = {
                    switch repeatChoice {
                    case "hourly": return "hourly"
                    case "daily_9am": return "0 9 * * *"
                    case "weekdays_9am": return "0 9 * * 1-5"
                    case "daily_6pm": return "0 18 * * *"
                    default: return nil
                    }
                }()
                let mins = max(1, Int(customMinutes) ?? 60)
                let windowSecs: Int? = repeatChoice == "interval" ? mins * 60 : nil
                Task {
                    for pid in chosenIds {
                        _ = await model.createAgentSchedule(
                            ScheduleSpecModel(
                                name: name,
                                profileId: pid,
                                task: finalPrompt,
                                cronish: cronish,
                                repeatWindowSecs: windowSecs,
                                jitterSecs: 45,
                                maxSteps: chosenMaxSteps,
                                headless: runHeadless ? true : nil
                            )
                        )
                    }
                    onDismiss()
                }
            } else if chosenIds.count == 1, let pid = chosenIds.first {
                onDismiss()
                Task {
                    await model.startAgentTask(
                        profileId: pid,
                        task: finalPrompt,
                        url: nil,
                        maxSteps: chosenMaxSteps,
                        credentials: [],
                        requireActionApproval: true,
                        headless: runHeadless ? true : nil
                    )
                    model.openProfileAgent(profileId: pid)
                }
            } else {
                let spec = BatchSpecInputModel(
                    name: name,
                    profileIds: chosenIds,
                    workload: BatchWorkloadInputModel(
                        kind: "task",
                        spec: AgentTaskSpec(
                            task: finalPrompt,
                            url: nil,
                            maxSteps: chosenMaxSteps ?? 24,
                            credentials: [],
                            headless: runHeadless ? true : nil
                        )
                    ),
                    concurrency: min(4, chosenIds.count),
                    enforceUniqueEgressIp: requireUniqueProxyIp,
                    stopBrowserOnComplete: closeBrowsersWhenDone
                )
                Task {
                    await model.startFleetBatch(spec)
                    onStartedLiveRun()
                    onDismiss()
                }
            }

        case let .playbook(pb):
            if chosenIds.count == 1, let pid = chosenIds.first {
                let bound = paramValues
                onDismiss()
                Task {
                    await model.runSavedPlaybook(profileId: pid, playbook: pb, params: bound)
                    model.openProfileAgent(profileId: pid)
                }
            } else {
                let spec = BatchSpecInputModel(
                    name: pb.name,
                    profileIds: chosenIds,
                    workload: BatchWorkloadInputModel(
                        kind: "playbook",
                        playbookId: pb.id,
                        params: paramValues
                    ),
                    concurrency: min(4, chosenIds.count),
                    enforceUniqueEgressIp: requireUniqueProxyIp,
                    stopBrowserOnComplete: closeBrowsersWhenDone
                )
                Task {
                    await model.startFleetBatch(spec)
                    onStartedLiveRun()
                    onDismiss()
                }
            }
        }
    }
}

// MARK: - Unified Sidebar Vault → Saved Logins View

struct VaultLoginsView: View {
    @Bindable var model: AppModel

    @State private var editingId: String? = nil
    @State private var aliasInput: String = ""
    @State private var websiteInput: String = "https://"
    @State private var usernameInput: String = ""
    @State private var passwordInput: String = ""
    @State private var totpInput: String = ""
    @State private var apiTokenInput: String = ""
    @State private var extraWebsitesInput: String = ""
    @State private var allowCodeFields: Bool = false
    @State private var showMoreOptions: Bool = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Saved Logins")
                        .font(.system(.title2, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Save website usernames, passwords, and 2FA codes encrypted on this Mac. Hollow fills them only on the matching website and never reveals your password to AI models.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Card {
                    VStack(alignment: .leading, spacing: 12) {
                        Text(editingId == nil ? "Add a login" : "Update login")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Palette.text)

                        TwoColumnRow(spacing: 12) {
                            FieldRow(label: "Nickname") {
                                MonoField(placeholder: "e.g. github-work", text: $aliasInput)
                            }
                        } trailing: {
                            FieldRow(label: "Website") {
                                MonoField(placeholder: "https://github.com", text: $websiteInput)
                            }
                        }

                        TwoColumnRow(spacing: 12) {
                            FieldRow(label: "Username or email") {
                                MonoField(placeholder: "you@example.com", text: $usernameInput)
                            }
                        } trailing: {
                            FieldRow(label: "Password") {
                                SecureMonoField(
                                    placeholder: editingId == nil ? "Password" : "Leave blank to keep existing",
                                    text: $passwordInput
                                )
                            }
                        }

                        CalmDisclosure(
                            title: "2FA code & extra domains (optional)",
                            detail: showMoreOptions ? "Hide" : "Show",
                            isExpanded: $showMoreOptions
                        ) {
                            VStack(alignment: .leading, spacing: 10) {
                                TwoColumnRow(spacing: 12) {
                                    FieldRow(label: "2FA Secret (TOTP)") {
                                        SecureMonoField(placeholder: "Optional authenticator key", text: $totpInput)
                                    }
                                } trailing: {
                                    FieldRow(label: "API / Bearer Token") {
                                        SecureMonoField(placeholder: "Optional token", text: $apiTokenInput)
                                    }
                                }

                                FieldRow(label: "Additional sign-in domains") {
                                    MonoField(placeholder: "e.g. https://sso.example.com (comma-separated)", text: $extraWebsitesInput)
                                }

                                Toggle("Also allow filling verification / code fields", isOn: $allowCodeFields)
                                    .toggleStyle(.checkbox)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            }
                            .padding(.top, 8)
                        }

                        HStack {
                            Spacer()
                            if editingId != nil {
                                Button("Cancel") {
                                    resetForm()
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                            }
                            Button {
                                saveLogin()
                            } label: {
                                Label(editingId == nil ? "Save Login" : "Update Login", systemImage: "lock.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .disabled(
                                !model.serverState.isRunning
                                    || aliasInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                    || websiteInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                            )
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(
                        text: "Stored Logins",
                        trailing: model.vaultSecretChips.isEmpty ? nil : "\(model.vaultSecretChips.count)"
                    )
                    Card {
                        if model.vaultSecretChips.isEmpty {
                            HStack(spacing: 8) {
                                Image(systemName: "key")
                                    .font(.system(size: 13))
                                    .foregroundStyle(Palette.textFaint)
                                Text("No saved logins yet. Add one above, then pick it from the + Add menu inside any profile.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textFaint)
                            }
                        } else {
                            VStack(spacing: 8) {
                                ForEach(model.vaultSecretChips) { chip in
                                    HStack(spacing: 10) {
                                        Image(systemName: "key.fill")
                                            .font(.system(size: 12))
                                            .foregroundStyle(Palette.accent)
                                        VStack(alignment: .leading, spacing: 2) {
                                            HStack(spacing: 6) {
                                                Text(chip.alias)
                                                    .font(.system(size: 13.5, weight: .semibold))
                                                    .foregroundStyle(Palette.text)
                                                Text(chip.primaryOrigin)
                                                    .font(Typo.monoSmall)
                                                    .foregroundStyle(Palette.textDim)
                                                if chip.hasUsername == true { PillBadge(text: "Username", tint: Palette.live) }
                                                if chip.hasPassword == true { PillBadge(text: "Password", tint: Palette.live) }
                                                if chip.hasTotp == true { PillBadge(text: "2FA", tint: Palette.accent) }
                                            }
                                        }
                                        Spacer()
                                        Button("Edit") {
                                            editingId = chip.id
                                            aliasInput = chip.alias
                                            websiteInput = chip.primaryOrigin
                                            extraWebsitesInput = (chip.allowedOrigins ?? []).joined(separator: ", ")
                                            allowCodeFields = chip.allowNonPasswordInput ?? false
                                            usernameInput = ""
                                            passwordInput = ""
                                            totpInput = ""
                                            apiTokenInput = ""
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                                        Button {
                                            Task { await model.deleteVaultSecret(id: chip.id) }
                                        } label: {
                                            Image(systemName: "trash")
                                        }
                                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                                        .help("Delete login")
                                    }
                                    .padding(10)
                                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                }
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 920, alignment: .leading)
            .padding(24)
            .frame(maxWidth: .infinity, alignment: .center)
        }
        .onAppear {
            Task { await model.loadAgentsStudioData() }
        }
    }

    private func saveLogin() {
        let extra = extraWebsitesInput
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        let input = VaultSecretInputModel(
            alias: aliasInput.trimmingCharacters(in: .whitespacesAndNewlines),
            primaryOrigin: websiteInput.trimmingCharacters(in: .whitespacesAndNewlines),
            allowedOrigins: extra,
            profileId: nil,
            allowNonPasswordInput: allowCodeFields,
            username: usernameInput.isEmpty ? nil : usernameInput,
            password: passwordInput.isEmpty ? nil : passwordInput,
            totpSecret: totpInput.isEmpty ? nil : totpInput,
            apiToken: apiTokenInput.isEmpty ? nil : apiTokenInput
        )
        Task {
            if await model.saveVaultSecret(editingId: editingId, input: input) {
                resetForm()
            }
        }
    }

    private func resetForm() {
        editingId = nil
        aliasInput = ""
        websiteInput = "https://"
        extraWebsitesInput = ""
        allowCodeFields = false
        usernameInput = ""
        passwordInput = ""
        totpInput = ""
        apiTokenInput = ""
    }
}
