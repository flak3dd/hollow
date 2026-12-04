//
//  LightweightAgentUX.swift
//  Hollow
//
//  Lightweight "One Intent Bar, Three Postures, Zero Modals" agent UX components:
//  - Execution Postures (Co-Pilot / Background / Deep Team)
//  - Multi-profile @scope menu & Natural-language cadence detector chip
//  - Standby quick-start strip & compact Headless live ticker strip
//  - 1-click Post-Run promotion bar (Save Routine / Repeat / Watch Page)
//  - Unified Agents Activity stream + right-side Slide-Over Run Inspector Drawer
//  - Global Floating Live Run & Approval Capsule overlay
//

import AppKit
import SwiftUI

// MARK: - Execution Postures

enum AgentExecutionPosture: String, CaseIterable, Identifiable, Sendable {
    case coPilot = "co_pilot"
    case background = "background"
    case deepTeam = "deep_team"

    var id: String { rawValue }

    var title: String {
        switch self {
        case .coPilot: "Co-Pilot"
        case .background: "Background"
        case .deepTeam: "Deep Team"
        }
    }

    var shortLabel: String {
        switch self {
        case .coPilot: "Co-Pilot"
        case .background: "Background"
        case .deepTeam: "Deep Team"
        }
    }

    var subtitle: String {
        switch self {
        case .coPilot: "Visible window · asks before sensitive submits"
        case .background: "Headless (--headless=new) · auto-approves routine steps"
        case .deepTeam: "Multi-agent Research → Operate → Verify pipeline"
        }
    }

    var icon: String {
        switch self {
        case .coPilot: "eyes"
        case .background: "bolt.fill"
        case .deepTeam: "brain.head.profile"
        }
    }

    var tint: Color {
        switch self {
        case .coPilot: Palette.accent
        case .background: Palette.live
        case .deepTeam: Palette.starting
        }
    }
}

// MARK: - Natural-Language Cadence Detector

enum CadenceSuggestionKind: Equatable, Sendable {
    case schedule(label: String, cronish: String, windowSecs: Int?)
    case watcher(label: String)
}

struct CadenceSuggestion: Equatable, Sendable {
    let kind: CadenceSuggestionKind
    let headline: String
    let primaryActionTitle: String
}

enum NaturalCadenceDetector {
    static func detect(in prompt: String) -> CadenceSuggestion? {
        let lower = " " + prompt.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() + " "
        guard lower.count > 6 else { return nil }

        if lower.contains("every hour") || lower.contains(" hourly") {
            return CadenceSuggestion(
                kind: .schedule(label: "Hourly", cronish: "hourly", windowSecs: nil),
                headline: "Detected hourly cadence — run this automatically every hour?",
                primaryActionTitle: "Schedule Hourly"
            )
        }
        if lower.contains("weekday") || lower.contains("mon-fri") || lower.contains("business day") {
            return CadenceSuggestion(
                kind: .schedule(label: "Weekdays 9:00 AM", cronish: "0 9 * * 1-5", windowSecs: nil),
                headline: "Detected weekday cadence — run every weekday at 9:00 AM?",
                primaryActionTitle: "Schedule Weekdays"
            )
        }
        if lower.contains("every morning") || lower.contains("every day") || lower.contains(" daily") {
            return CadenceSuggestion(
                kind: .schedule(label: "Daily 9:00 AM", cronish: "0 9 * * *", windowSecs: nil),
                headline: "Detected daily cadence — repeat automatically every day at 9:00 AM?",
                primaryActionTitle: "Schedule Daily"
            )
        }
        if lower.contains("watch ") || lower.contains("monitor ") || lower.contains("alert me when") || lower.contains("notify me when") {
            return CadenceSuggestion(
                kind: .watcher(label: "Standing Watcher"),
                headline: "Detected monitoring intent — save as a Standing Page Watcher?",
                primaryActionTitle: "Enable Watcher"
            )
        }
        return nil
    }
}

struct InlineCadenceSuggestionChip: View {
    @Environment(\.colorScheme) private var colorScheme
    let suggestion: CadenceSuggestion
    let onAccept: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        let ink = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let iconName: String = {
            switch suggestion.kind {
            case .schedule: "clock.badge.checkmark"
            case .watcher: "eye.fill"
            }
        }()

        HStack(spacing: 8) {
            Image(systemName: iconName)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(ink)
            Text(suggestion.headline)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Spacer(minLength: 4)
            Button(suggestion.primaryActionTitle, action: onAccept)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(Palette.contrastingInk(on: Palette.accent, scheme: colorScheme))
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(Palette.accent))
                .buttonStyle(.plain)
            Button("Just once", action: onDismiss)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Palette.textDim)
                .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(Palette.accent.opacity(colorScheme == .light ? 0.08 : 0.12))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.accent.opacity(0.28), lineWidth: 1)
        )
    }
}

// MARK: - @Profile Multi-Scope Pill

struct MultiProfileScopeMenu: View {
    @Environment(\.colorScheme) private var colorScheme
    let profiles: [Profile]
    let primaryProfileId: String
    @Binding var extraProfileIds: Set<String>
    var onSelectPrimary: ((String) -> Void)? = nil

    private var primaryName: String {
        profiles.first(where: { $0.id == primaryProfileId })?.name ?? "Profile"
    }

    private var folderNames: [String] {
        let raw = profiles.compactMap(\.folder).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        return Array(Set(raw)).sorted()
    }

    var body: some View {
        let extraCount = extraProfileIds.subtracting([primaryProfileId]).count
        let isMulti = extraCount > 0
        let tintInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        Menu {
            if let onSelectPrimary, profiles.count > 1 {
                Section("Primary Profile") {
                    ForEach(profiles) { candidate in
                        Button {
                            onSelectPrimary(candidate.id)
                            extraProfileIds.remove(candidate.id)
                        } label: {
                            Text("\(candidate.id == primaryProfileId ? "✓ " : "")@\(candidate.name)")
                        }
                    }
                }
            }

            if profiles.count > 1 {
                Section("Add Extra Profiles (Parallel)") {
                    ForEach(profiles.filter { $0.id != primaryProfileId }) { candidate in
                        let isSelected = extraProfileIds.contains(candidate.id)
                        Button {
                            if isSelected {
                                extraProfileIds.remove(candidate.id)
                            } else {
                                extraProfileIds.insert(candidate.id)
                            }
                        } label: {
                            Text("\(isSelected ? "✓ " : "")+ @\(candidate.name)")
                        }
                    }
                }
            } else {
                Text("Primary: @\(primaryName)")
            }

            if !folderNames.isEmpty {
                Section("Quick-Select Folder") {
                    ForEach(folderNames, id: \.self) { folder in
                        let matching = profiles.filter { $0.folder == folder && $0.id != primaryProfileId }.map(\.id)
                        Button("Add Folder “\(folder)” (+\(matching.count))") {
                            extraProfileIds.formUnion(matching)
                        }
                    }
                }
            }

            Divider()
            if profiles.count > 1 {
                Button("Select All \(profiles.count) Profiles") {
                    extraProfileIds = Set(profiles.map(\.id).filter { $0 != primaryProfileId })
                }
            }
            if isMulti {
                Button("Reset to @\(primaryName) Only") {
                    extraProfileIds.removeAll()
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text("@\(primaryName)")
                    .font(.system(size: 12, weight: .medium))
                    .lineLimit(1)
                if isMulti {
                    Text("+\(extraCount)")
                        .font(Typo.monoMicro.weight(.bold))
                        .padding(.horizontal, 4)
                        .padding(.vertical, 1)
                        .background(Capsule().fill(Palette.accent.opacity(0.22)))
                }
            }
            .foregroundStyle(isMulti ? tintInk : Palette.text)
            .padding(.horizontal, 8)
            .frame(height: 28)
            .glassPillButton(cornerRadius: 6, tint: Palette.accent, isActive: isMulti)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(
            isMulti
                ? "Targeted \(1 + extraCount) profiles — runs in parallel automatically"
                : "Scope target to @\(primaryName), or add more profiles for parallel runs"
        )
    }
}

// MARK: - Unified 3-Posture Selector Menu (Replaces Steps / Headless / Auto-Approve Clutter)

struct PostureSelectorMenu: View {
    @Environment(\.colorScheme) private var colorScheme
    @Bindable var options: AgentMissionOptions
    let effectiveStepLimit: Int
    let profileName: String
    let targetProfileCount: Int
    let onSelectStepLimit: (Int) -> Void
    let onOpenCustomRules: () -> Void

    var body: some View {
        let posture = options.posture
        let tintInk = Palette.readableInk(for: posture.tint, scheme: colorScheme)

        Menu {
            Section("Execution Posture") {
                ForEach(AgentExecutionPosture.allCases) { candidate in
                    Button {
                        options.applyPosture(candidate)
                    } label: {
                        Text("\(posture == candidate ? "✓ " : "")\(candidate.title) — \(candidate.subtitle)")
                    }
                }
            }

            Divider()

            Menu("Step Limit (\(effectiveStepLimit) steps)") {
                ForEach([12, 24, 40, 75, 120, 200], id: \.self) { count in
                    Button {
                        onSelectStepLimit(count)
                    } label: {
                        Text("\(effectiveStepLimit == count ? "✓ " : "")\(count) steps\(count == 24 ? " (Default)" : "")")
                    }
                }
            }

            if posture == .deepTeam {
                Menu("Team Strategy: \(targetProfileCount > 1 ? "Parallel Profiles" : options.teamTopology.title)") {
                    ForEach(OrchestrationTopologyChoice.allCases) { topo in
                        Button {
                            options.teamTopology = topo
                        } label: {
                            Text("\(options.teamTopology == topo ? "✓ " : "")\(topo.title) — \(topo.roleSummary)")
                        }
                    }
                }
            }

            Menu("Fine-Tune Options") {
                Button {
                    options.headless.toggle()
                } label: {
                    Text("\(options.headless ? "✓ " : "")Headless Browser (--headless=new)")
                }
                Button {
                    options.autoApprove.toggle()
                } label: {
                    Text("\(options.autoApprove ? "✓ " : "")Auto-Approve Routine Steps")
                }
                Divider()
                Button("Custom Rules & Proofs for \(profileName)…") {
                    onOpenCustomRules()
                }
            }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: posture.icon)
                    .font(.system(size: 10.5, weight: .semibold))
                Text(posture.shortLabel)
                    .font(.system(size: 12, weight: .semibold))
                    .lineLimit(1)
                if posture == .deepTeam && options.headless {
                    Text("Headless")
                        .font(Typo.monoMicro)
                        .opacity(0.85)
                }
                Image(systemName: "chevron.down")
                    .font(.system(size: 8.5, weight: .bold))
                    .opacity(0.75)
            }
            .foregroundStyle(tintInk)
            .padding(.horizontal, 9)
            .frame(height: 28)
            .glassPillButton(cornerRadius: 6, tint: posture.tint, isActive: true)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("\(posture.title): \(posture.subtitle)")
    }
}

// MARK: - Elastic Standby Quick-Start Strip (Replaces Dead 400pt Empty Box)

struct StandbyQuickStartStrip: View {
    @Environment(\.colorScheme) private var colorScheme
    let savedRecipes: [AgentRecipe]
    let coherenceBand: CoherenceBand?
    let isServerRunning: Bool
    let isProfileBusy: Bool
    let onPickRecipePrompt: (String) -> Void
    let onPickStarter: (TaskRecipe) -> Void
    let onLaunchBrowser: () -> Void

    private var curatedStarters: [TaskRecipe] {
        let wantedIds = ["watch-price-stock", "extract-page-summary", "fill-web-form"]
        let mapped = wantedIds.compactMap { id in TaskRecipeCatalog.all.first(where: { $0.id == id }) }
        return mapped.isEmpty ? Array(TaskRecipeCatalog.all.prefix(3)) : mapped
    }

    var body: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Label("Quick Start", systemImage: "sparkles")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(Palette.textDim)

                if let coherenceBand {
                    HStack(spacing: 4) {
                        StatusDot(
                            color: coherenceBand == .ready ? Palette.live : Palette.starting,
                            size: 6
                        )
                        Text(coherenceBand == .ready ? "Route verified" : coherenceBand.label)
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(coherenceBand == .ready ? liveInk : Palette.textDim)
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2.5)
                    .background(Capsule().fill(Palette.inset))
                }

                Spacer()

                Button(action: onLaunchBrowser) {
                    HStack(spacing: 5) {
                        Image(systemName: "macwindow")
                            .font(.system(size: 10.5, weight: .medium))
                        Text(isProfileBusy ? "Launching…" : "Open Browser")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .foregroundStyle(accentInk)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4.5)
                    .glassPillButton(cornerRadius: 6)
                }
                .buttonStyle(.plain)
                .disabled(!isServerRunning || isProfileBusy)
                .help("Open a visible browser window without running an AI task")
            }

            HStack(spacing: 10) {
                ForEach(savedRecipes.prefix(2)) { recipe in
                    starterTile(
                        icon: "bookmark.fill",
                        tint: Palette.accent,
                        title: recipe.name,
                        subtitle: recipe.prompt,
                        action: { onPickRecipePrompt(recipe.prompt) }
                    )
                }

                let remaining = max(1, 3 - min(2, savedRecipes.count))
                ForEach(curatedStarters.prefix(remaining)) { starter in
                    starterTile(
                        icon: starter.family.icon,
                        tint: Palette.live,
                        title: starter.name,
                        subtitle: starter.blurb,
                        action: { onPickStarter(starter) }
                    )
                }
            }
        }
        .padding(14)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Palette.inset.opacity(0.68))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
    }

    private func starterTile(
        icon: String,
        tint: Color,
        title: String,
        subtitle: String,
        action: @escaping () -> Void
    ) -> some View {
        let iconInk = Palette.readableInk(for: tint, scheme: colorScheme)
        return Button(action: action) {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Image(systemName: icon)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(iconInk)
                    Text(title)
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                }
                Text(subtitle)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(10)
            .glassContainer(cornerRadius: 9)
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Compact Headless Live Ticker Strip

struct HeadlessLiveTickerStrip: View {
    @Environment(\.colorScheme) private var colorScheme
    let task: AgentTaskView
    let mirrorFrame: AgentMirrorFrameModel?
    @Binding var steerInput: String
    let onExpandViewport: () -> Void
    let onShowWindow: () -> Void
    let onSteer: (String) -> Void
    let onStop: () -> Void

    private var previewImage: NSImage? {
        guard let dataUrl = mirrorFrame?.frameDataUrl ?? task.liveScreenshot,
              let commaIdx = dataUrl.firstIndex(of: ",") else { return nil }
        let b64 = String(dataUrl[dataUrl.index(after: commaIdx)...])
        guard let data = Data(base64Encoded: b64, options: .ignoreUnknownCharacters) else { return nil }
        return NSImage(data: data)
    }

    private var tickerText: String {
        mirrorFrame?.activeThought
            ?? task.steps.last?.action.thought
            ?? task.steps.last?.outcome
            ?? "Running invisibly in background…"
    }

    var body: some View {
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let stepNum = max(1, mirrorFrame?.stepIndex ?? task.steps.count)

        HStack(spacing: 12) {
            Button(action: onExpandViewport) {
                ZStack {
                    if let nsImg = previewImage {
                        Image(nsImage: nsImg)
                            .resizable()
                            .aspectRatio(contentMode: .fill)
                    } else {
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(Palette.inset)
                        Image(systemName: "eye.slash")
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(accentInk)
                    }
                }
                .frame(width: 82, height: 50)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .help("Click to expand full live preview")

            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    StatusDot(color: Palette.live, size: 7, glow: true)
                    Text("Headless · Step \(stepNum)/\(task.effectiveMaxSteps)")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    if let frame = mirrorFrame, !frame.url.isEmpty, let parsed = URL(string: frame.url)?.host {
                        Text(parsed)
                            .font(Typo.monoMicro)
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
                    }
                }
                Text(tickerText)
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            HStack(spacing: 6) {
                TextField("Steer…", text: $steerInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .frame(width: 140)
                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                    .onSubmit {
                        let msg = steerInput.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !msg.isEmpty else { return }
                        steerInput = ""
                        onSteer(msg)
                    }

                Button(action: onExpandViewport) {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.system(size: 11, weight: .semibold))
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                .help("Expand live preview canvas")

                Button("Show Window", action: onShowWindow)
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                Button(action: onStop) {
                    Image(systemName: "stop.fill")
                        .font(.system(size: 10.5))
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                .help("Stop running task")
            }
        }
        .padding(12)
        .glassContainer(cornerRadius: 12, strokeColor: Palette.accent.opacity(0.42))
    }
}

// MARK: - 1-Click Post-Run Promotion Bar

struct PostRunPromoteBar: View {
    @Environment(\.colorScheme) private var colorScheme
    let task: AgentTaskView
    let profileId: String
    @Bindable var model: AppModel
    var onOpenCustomSchedule: (() -> Void)? = nil

    @State private var savedRoutine = false
    @State private var scheduledLabel: String? = nil
    @State private var createdWatcher = false

    var body: some View {
        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        HStack(spacing: 8) {
            Text("Promote:")
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Palette.textFaint)

            Button {
                guard !savedRoutine else { return }
                let title = String(task.task.prefix(48))
                Task {
                    await model.saveAgentRecipe(name: title, prompt: task.task)
                    savedRoutine = true
                }
            } label: {
                Label(savedRoutine ? "Saved Routine ✓" : "Save Routine", systemImage: "arrow.2.circlepath")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(savedRoutine ? liveInk : accentInk)
            }
            .buttonStyle(.plain)
            .disabled(savedRoutine)

            Text("·").foregroundStyle(Palette.textFaint)

            Menu {
                Button("Every hour") { createQuickSchedule(label: "Hourly", cronish: "hourly") }
                Button("Every day at 9:00 AM") { createQuickSchedule(label: "Daily 9am", cronish: "0 9 * * *") }
                Button("Weekdays at 9:00 AM") { createQuickSchedule(label: "Weekdays 9am", cronish: "0 9 * * 1-5") }
                if let onOpenCustomSchedule {
                    Divider()
                    Button("Custom Schedule…", action: onOpenCustomSchedule)
                }
            } label: {
                Label(scheduledLabel.map { "Scheduled (\($0)) ✓" } ?? "Repeat ▾", systemImage: "clock")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(scheduledLabel != nil ? liveInk : accentInk)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()

            Text("·").foregroundStyle(Palette.textFaint)

            Button {
                guard !createdWatcher else { return }
                let shortName = String(task.task.prefix(44))
                let inferredUrl = task.steps.reversed().compactMap { $0.action.url }.first ?? ""
                Task {
                    await model.createStandingWatcher(
                        name: "Watch: \(shortName)",
                        profileId: profileId,
                        kind: inferredUrl.isEmpty ? "standing_goal" : "url_threshold",
                        targetOrPath: inferredUrl,
                        goalTemplate: task.task
                    )
                    createdWatcher = true
                }
            } label: {
                Label(createdWatcher ? "Watcher Active ✓" : "Watch Page", systemImage: "eye")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(createdWatcher ? liveInk : accentInk)
            }
            .buttonStyle(.plain)
            .disabled(createdWatcher)

            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.panel))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
    }

    private func createQuickSchedule(label: String, cronish: String) {
        let name = String(task.task.prefix(48))
        Task {
            let ok = await model.createAgentSchedule(
                ScheduleSpecModel(
                    name: name,
                    profileId: profileId,
                    task: task.task,
                    cronish: cronish,
                    repeatWindowSecs: nil,
                    jitterSecs: 45,
                    maxSteps: task.maxSteps,
                    headless: task.isHeadless ? true : nil
                )
            )
            if ok {
                scheduledLabel = label
            }
        }
    }
}

// MARK: - Unified Activity Feed (Slice B)

enum UnifiedActivityFilter: String, CaseIterable, Identifiable {
    case all = "All"
    case needsYou = "Needs You"
    case live = "Live"
    case team = "Team Runs"
    case automated = "Scheduled & Watchers"

    var id: String { rawValue }
}

enum UnifiedActivityItem: Identifiable, Equatable {
    case task(AgentTaskView)
    case batch(BatchViewModel)
    case teamRun(OrchestrationRunModel)
    case watcher(ProactiveTriggerModel)
    case schedule(ScheduleViewModel)

    var id: String {
        switch self {
        case .task(let t): return "task:\(t.id)"
        case .batch(let b): return "batch:\(b.id)"
        case .teamRun(let r): return "team:\(r.id)"
        case .watcher(let w): return "watcher:\(w.id)"
        case .schedule(let s): return "schedule:\(s.id)"
        }
    }

    var sortTimestamp: String {
        switch self {
        case .task(let t): return t.updatedAt
        case .batch(let b): return b.updatedAt
        case .teamRun(let r): return r.updatedAt
        case .watcher(let w): return w.lastFiredAt ?? w.updatedAt ?? w.createdAt ?? ""
        case .schedule(let s): return s.updatedAt
        }
    }

    var statusSignature: String {
        switch self {
        case .task(let t): return "\(t.state)|\(t.steps.count)|\(t.control ?? "")"
        case .batch(let b): return "\(b.state)|\(b.succeededCount)|\(b.failedCount)"
        case .teamRun(let r): return "\(r.state)|\(r.iterationsUsed)|\(r.planDag.map(\.status).joined(separator: ","))"
        case .watcher(let w): return "\(w.enabled)|\(w.fireCount)|\(w.lastFiredAt ?? "")"
        case .schedule(let s): return "\(s.active)|\(s.updatedAt)"
        }
    }

    var isLive: Bool {
        switch self {
        case .task(let t): return t.isLive
        case .batch(let b): return b.isLive
        case .teamRun(let r): return r.isLive
        case .watcher, .schedule: return false
        }
    }

    var isNeedsYou: Bool {
        switch self {
        case .task(let t): return t.isAwaitingHuman
        default: return false
        }
    }

    var isTeamOrBatch: Bool {
        switch self {
        case .teamRun, .batch: return true
        default: return false
        }
    }

    var isAutomated: Bool {
        switch self {
        case .watcher, .schedule: return true
        default: return false
        }
    }

    var searchText: String {
        switch self {
        case .task(let t): return "\(t.task) \(t.result ?? "") \(t.error ?? "") \(t.profileId)".lowercased()
        case .batch(let b): return "\(b.name) \(b.state)".lowercased()
        case .teamRun(let r): return "\(r.goal) \(r.finalResult ?? "") \(r.inferredTopology.title)".lowercased()
        case .watcher(let w): return "\(w.name) \(w.goalTemplate) \(w.kindLabel)".lowercased()
        case .schedule(let s): return "\(s.name) \(s.spec.task) \(s.cadenceLabel)".lowercased()
        }
    }

    static func == (lhs: UnifiedActivityItem, rhs: UnifiedActivityItem) -> Bool {
        lhs.id == rhs.id && lhs.sortTimestamp == rhs.sortTimestamp && lhs.statusSignature == rhs.statusSignature
    }
}

struct UnifiedActivityFeedView: View {
    @Environment(\.colorScheme) private var colorScheme
    @Bindable var model: AppModel
    @Binding var filter: UnifiedActivityFilter
    @Binding var selectedItem: UnifiedActivityItem?
    let onLaunchTeamSheet: (TeamRunSeedConfig?) -> Void

    @State private var searchText: String = ""
    @State private var quickPrompt: String = ""
    @State private var primaryProfileId: String = ""
    @State private var extraProfileIds: Set<String> = []
    @State private var quickOptions = AgentMissionOptions()

    private var allItems: [UnifiedActivityItem] {
        var items: [UnifiedActivityItem] = []
        items.append(contentsOf: model.agentTasks.map { .task($0) })
        items.append(contentsOf: model.fleetBatches.map { .batch($0) })
        items.append(contentsOf: model.orchestrationRuns.map { .teamRun($0) })
        items.append(contentsOf: model.proactiveTriggers.map { .watcher($0) })
        items.append(contentsOf: model.agentSchedules.map { .schedule($0) })
        return items.sorted { lhs, rhs in
            if lhs.isNeedsYou != rhs.isNeedsYou { return lhs.isNeedsYou }
            if lhs.isLive != rhs.isLive { return lhs.isLive }
            return lhs.sortTimestamp > rhs.sortTimestamp
        }
    }

    private var filteredItems: [UnifiedActivityItem] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return allItems.filter { item in
            let matchesFilter: Bool = {
                switch filter {
                case .all: return true
                case .needsYou: return item.isNeedsYou
                case .live: return item.isLive
                case .team: return item.isTeamOrBatch
                case .automated: return item.isAutomated
                }
            }()
            guard matchesFilter else { return false }
            if q.isEmpty { return true }
            return item.searchText.contains(q)
        }
    }

    private var effectiveProfileId: String {
        if !primaryProfileId.isEmpty, model.profiles.contains(where: { $0.id == primaryProfileId }) {
            return primaryProfileId
        }
        return model.selectedProfileId ?? model.profiles.first?.id ?? ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if !model.profiles.isEmpty && model.serverState.isRunning {
                inlineQuickAskBar
            }

            HStack(spacing: 8) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(UnifiedActivityFilter.allCases) { f in
                            filterChip(f)
                        }
                    }
                }
                Spacer(minLength: 8)
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(Palette.textFaint)
                    TextField("Filter activity…", text: $searchText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .frame(width: 150)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
            }

            if filteredItems.isEmpty {
                Card {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(allItems.isEmpty ? "No agent activity yet" : "Nothing matches “\(filter.rawValue)”")
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text(
                            allItems.isEmpty
                                ? "Ask an agent above, launch a multi-agent team, or run a Routine from any profile."
                                : "Try switching filters or clearing the search box."
                        )
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else {
                VStack(spacing: 6) {
                    ForEach(filteredItems.prefix(40)) { item in
                        unifiedRow(item)
                    }
                }
            }
        }
        .onAppear {
            if primaryProfileId.isEmpty {
                primaryProfileId = model.selectedProfileId ?? model.profiles.first?.id ?? ""
            }
        }
    }

    private var inlineQuickAskBar: some View {
        let canSend = !quickPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !effectiveProfileId.isEmpty
        return HStack(spacing: 8) {
            MultiProfileScopeMenu(
                profiles: model.profiles,
                primaryProfileId: effectiveProfileId,
                extraProfileIds: $extraProfileIds,
                onSelectPrimary: { chosenId in
                    primaryProfileId = chosenId
                }
            )

            TextField("Ask an agent or describe a team goal…", text: $quickPrompt)
                .textFieldStyle(.plain)
                .font(.system(size: 13))
                .foregroundStyle(Palette.text)
                .onSubmit { dispatchQuickAsk() }

            PostureSelectorMenu(
                options: quickOptions,
                effectiveStepLimit: Int(quickOptions.maxStepsInput) ?? 24,
                profileName: model.profiles.first(where: { $0.id == effectiveProfileId })?.name ?? "Profile",
                targetProfileCount: 1 + extraProfileIds.subtracting([effectiveProfileId]).count,
                onSelectStepLimit: { count in
                    quickOptions.maxStepsInput = count == 24 ? "" : "\(count)"
                },
                onOpenCustomRules: {
                    if !effectiveProfileId.isEmpty {
                        model.openProfileAgent(profileId: effectiveProfileId)
                    }
                }
            )

            Button {
                dispatchQuickAsk()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "play.fill")
                        .font(.system(size: 9, weight: .bold))
                    Text(quickOptions.posture == .deepTeam ? "Run Team" : "Run")
                        .font(.system(size: 12.5, weight: .semibold))
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            .disabled(!canSend)

            Button {
                let targetIds = [effectiveProfileId] + extraProfileIds.subtracting([effectiveProfileId]).sorted()
                onLaunchTeamSheet(
                    TeamRunSeedConfig(
                        goal: quickPrompt,
                        profileId: effectiveProfileId,
                        profileIds: targetIds.filter { !$0.isEmpty }
                    )
                )
            } label: {
                Image(systemName: "slider.horizontal.3")
                    .font(.system(size: 11.5, weight: .medium))
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            .help("Open full Team Run configuration")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .glassContainer(cornerRadius: 10)
    }

    private func filterChip(_ f: UnifiedActivityFilter) -> some View {
        let active = filter == f
        let count: Int = {
            switch f {
            case .all: return allItems.count
            case .needsYou: return allItems.filter(\.isNeedsYou).count
            case .live: return allItems.filter(\.isLive).count
            case .team: return allItems.filter(\.isTeamOrBatch).count
            case .automated: return allItems.filter(\.isAutomated).count
            }
        }()
        let tint: Color = f == .needsYou ? Palette.starting : (f == .live ? Palette.live : Palette.accent)
        let ink = active ? Palette.readableInk(for: tint, scheme: colorScheme) : Palette.textDim

        return Button {
            filter = f
        } label: {
            HStack(spacing: 5) {
                Text(f.rawValue)
                    .font(.system(size: 12, weight: active ? .semibold : .medium))
                if count > 0 {
                    Text("\(count)")
                        .font(Typo.monoMicro.weight(.semibold))
                        .opacity(active ? 0.95 : 0.75)
                }
            }
            .foregroundStyle(ink)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background {
                ZStack {
                    Capsule().fill(.ultraThinMaterial)
                    if active {
                        Capsule().fill(tint.opacity(colorScheme == .light ? 0.18 : 0.24))
                    } else {
                        Capsule().fill(
                            LinearGradient(
                                colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    }
                }
            }
            .overlay(
                Capsule()
                    .strokeBorder(active ? tint.opacity(0.48) : Palette.strokeStrong, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    private func unifiedRow(_ item: UnifiedActivityItem) -> some View {
        let isSelected = selectedItem?.id == item.id
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return Button {
            withAnimation(.easeOut(duration: 0.16)) {
                selectedItem = isSelected ? nil : item
            }
        } label: {
            HStack(spacing: 11) {
                rowLeadingIndicator(for: item)

                VStack(alignment: .leading, spacing: 3) {
                    rowHeadline(for: item)
                    rowSubtitle(for: item)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                rowTrailingControls(for: item)

                Image(systemName: isSelected ? "chevron.right.circle.fill" : "chevron.right")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(isSelected ? accentInk : Palette.textFaint)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .glassContainer(
                cornerRadius: 9,
                isHighlighted: isSelected,
                strokeColor: item.isNeedsYou ? Palette.starting.opacity(0.50) : nil
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private func rowLeadingIndicator(for item: UnifiedActivityItem) -> some View {
        switch item {
        case .task(let t):
            if t.isAwaitingHuman {
                StatusDot(color: Palette.starting, size: 8, glow: true)
            } else if t.isLive {
                StatusDot(color: Palette.live, size: 8, glow: true)
            } else if t.isFailed || !(t.error ?? "").isEmpty {
                Image(systemName: "exclamationmark.circle.fill")
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.failed)
            } else {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.live)
            }
        case .teamRun(let r):
            Image(systemName: r.inferredTopology.icon)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(r.isLive ? Palette.live : (r.state == "failed" ? Palette.failed : Palette.accent))
                .frame(width: 16)
        case .batch(let b):
            Image(systemName: "rectangle.split.3x1")
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(b.isLive ? Palette.live : Palette.accent)
                .frame(width: 16)
        case .watcher(let w):
            Image(systemName: "eye.fill")
                .font(.system(size: 12.5))
                .foregroundStyle(w.enabled ? Palette.accent : Palette.textFaint)
                .frame(width: 16)
        case .schedule(let s):
            Image(systemName: "clock.fill")
                .font(.system(size: 12.5))
                .foregroundStyle(s.active ? Palette.accent : Palette.textFaint)
                .frame(width: 16)
        }
    }

    @ViewBuilder
    private func rowHeadline(for item: UnifiedActivityItem) -> some View {
        switch item {
        case .task(let t):
            let pName = profileName(for: t.profileId)
            HStack(spacing: 6) {
                Text(pName)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.text)
                if t.isAwaitingHuman {
                    PillBadge(text: "Needs You", tint: Palette.starting)
                } else if t.isLive {
                    Text("· Step \(max(1, t.steps.count))/\(t.effectiveMaxSteps)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                } else if !t.steps.isEmpty {
                    Text("· \(t.steps.count) steps")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
                if t.isHeadless {
                    PillBadge(text: "Headless", tint: Palette.accent)
                }
            }
        case .teamRun(let r):
            HStack(spacing: 6) {
                PillBadge(text: r.inferredTopology.title, tint: Palette.accent)
                segmentedDots(statuses: r.planDag.map(\.status))
                PillBadge(
                    text: r.state.replacingOccurrences(of: "_", with: " ").capitalized,
                    tint: r.isLive ? Palette.live : (r.state == "failed" ? Palette.failed : Palette.accent)
                )
            }
        case .batch(let b):
            HStack(spacing: 6) {
                PillBadge(text: "Multi-Profile (\(b.partitions.count))", tint: Palette.accent)
                segmentedDots(statuses: b.partitions.map(\.state))
                Text("\(b.succeededCount)/\(b.partitions.count) ok")
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textDim)
            }
        case .watcher(let w):
            HStack(spacing: 6) {
                Text(w.name)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.text)
                PillBadge(text: w.kindLabel, tint: Palette.accent)
                PillBadge(text: w.enabled ? "Watching" : "Paused", tint: w.enabled ? Palette.live : Palette.textFaint)
            }
        case .schedule(let s):
            let pName = profileName(for: s.profileId)
            HStack(spacing: 6) {
                Text(s.name)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.text)
                PillBadge(text: s.cadenceLabel, tint: Palette.accent)
                Text("· \(pName)")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
    }

    @ViewBuilder
    private func rowSubtitle(for item: UnifiedActivityItem) -> some View {
        switch item {
        case .task(let t):
            let subtitle: String = {
                if t.isLive {
                    return "\(t.task) — \(t.steps.last?.action.thought ?? t.summary)"
                }
                let preview = VerdictFormatter.previewLine(from: t.error ?? t.result)
                return preview.isEmpty ? t.summary : preview
            }()
            Text(subtitle)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        case .teamRun(let r):
            let preview = VerdictFormatter.previewLine(from: r.finalResult)
            Text(preview.isEmpty ? r.goal : preview)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        case .batch(let b):
            Text(b.name)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        case .watcher(let w):
            Text("\(w.conditionSummary ?? w.goalTemplate) · \(w.fireCount) fires")
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        case .schedule(let s):
            Text(s.spec.task)
                .font(.system(size: 12))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
        }
    }

    @ViewBuilder
    private func rowTrailingControls(for item: UnifiedActivityItem) -> some View {
        switch item {
        case .task(let t):
            if t.isAwaitingHuman {
                Button("Approve") {
                    Task {
                        if t.pendingApproval != nil {
                            await model.approveAgentTask(id: t.id)
                        } else {
                            await model.resumeAgentTask(id: t.id)
                        }
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
            } else if t.isLive && t.isHeadless {
                Button("Show Window") {
                    Task { await model.openAgentProfileWindow(profileId: t.profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
        case .teamRun(let r):
            if r.isLive {
                Button("Stop") {
                    Task { await model.cancelMultiAgentRun(id: r.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        case .batch(let b):
            if b.isLive {
                Button("Stop") {
                    Task { await model.cancelFleetBatch(id: b.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        case .watcher(let w):
            Button("Fire Now") {
                Task { await model.fireStandingWatcherNow(id: w.id) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
        case .schedule(let s):
            Button(s.active ? "Pause" : "Resume") {
                Task { await model.toggleAgentSchedule(id: s.id, active: !s.active) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
        }
    }

    private func segmentedDots(statuses: [String]) -> some View {
        HStack(spacing: 3) {
            ForEach(Array(statuses.prefix(8).enumerated()), id: \.offset) { _, st in
                let c: Color = {
                    switch st.lowercased() {
                    case "done", "succeeded", "completed": return Palette.live
                    case "running", "active": return Palette.accent
                    case "failed", "cancelled", "error": return Palette.failed
                    default: return Palette.textFaint.opacity(0.45)
                    }
                }()
                Circle()
                    .fill(c)
                    .frame(width: 6, height: 6)
            }
        }
    }

    private func profileName(for id: String) -> String {
        model.profiles.first(where: { $0.id == id })?.name ?? String(id.prefix(8))
    }

    private func dispatchQuickAsk() {
        let taskText = quickPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !taskText.isEmpty, !effectiveProfileId.isEmpty else { return }
        quickPrompt = ""
        let targetIds = [effectiveProfileId] + extraProfileIds.subtracting([effectiveProfileId]).sorted()
        let parsedSteps = Int(quickOptions.maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let maxSteps = parsedSteps.flatMap { $0 > 0 ? min($0, 200) : nil }

        Task {
            if quickOptions.posture == .deepTeam {
                let topo = targetIds.count > 1
                    ? OrchestrationTopologyChoice.parallelProfiles.rawValue
                    : quickOptions.teamTopology.rawValue
                if let started = await model.startMultiAgentTeamRun(
                    profileId: effectiveProfileId,
                    profileIds: targetIds.count > 1 ? targetIds : [],
                    topology: topo,
                    goal: taskText,
                    url: nil,
                    doneCriteria: nil,
                    executeBrowser: true,
                    headless: quickOptions.headless ? true : nil,
                    awaitBrowser: true,
                    maxIterations: 3,
                    maxSteps: maxSteps,
                    maxTokens: targetIds.count > 1 ? 48_000 : 24_000
                ) {
                    selectedItem = .teamRun(started)
                }
            } else if targetIds.count > 1 {
                let spec = AgentTaskSpec(
                    task: taskText,
                    url: nil,
                    maxSteps: maxSteps,
                    credentials: [],
                    autoApprove: quickOptions.autoApprove,
                    headless: quickOptions.headless ? true : nil
                )
                await model.startFleetBatch(
                    BatchSpecInputModel(
                        name: String(taskText.prefix(48)),
                        profileIds: targetIds,
                        workload: BatchWorkloadInputModel(kind: "agent_task", spec: spec)
                    )
                )
            } else {
                await model.startAgentTask(
                    profileId: effectiveProfileId,
                    task: taskText,
                    url: nil,
                    maxSteps: maxSteps,
                    credentials: [],
                    requireActionApproval: !quickOptions.autoApprove,
                    autoApprove: quickOptions.autoApprove,
                    headless: quickOptions.headless ? true : nil
                )
            }
        }
    }
}

// MARK: - Unified Slide-Over Run Inspector Drawer (Zero Modal Stacking)

struct UnifiedRunInspectorDrawer: View {
    @Environment(\.colorScheme) private var colorScheme
    @Bindable var model: AppModel
    let item: UnifiedActivityItem
    let onSelectItem: (UnifiedActivityItem) -> Void
    let onOpenFullReview: (ProcessLogReviewTarget) -> Void
    let onClose: () -> Void

    @State private var steerInput: String = ""
    @State private var teamDetail: OrchestrationDetailModel? = nil
    @State private var scheduleRuns: [ScheduleRunEntryModel] = []
    @State private var expandedSteps: Set<Int> = []
    @State private var showDeveloperTrace: Bool = false
    @State private var loadingChildTaskId: String? = nil

    var body: some View {
        VStack(spacing: 0) {
            drawerHeader
            HairlineDivider()

            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 14) {
                    switch item {
                    case .task(let task):
                        taskInspectorBody(liveOrLatestTask(task))
                    case .teamRun(let run):
                        teamRunInspectorBody(latestTeamRun(run))
                    case .batch(let batch):
                        batchInspectorBody(batch)
                    case .watcher(let watcher):
                        watcherInspectorBody(watcher)
                    case .schedule(let schedule):
                        scheduleInspectorBody(schedule)
                    }
                }
                .padding(16)
            }
        }
        .frame(width: 420)
        .frame(maxHeight: .infinity)
        .background {
            ZStack {
                Rectangle().fill(.ultraThinMaterial)
                Rectangle().fill(Palette.panel)
            }
        }
        .task(id: item.id) {
            teamDetail = nil
            scheduleRuns = []
            expandedSteps = []
            switch item {
            case .teamRun(let r):
                teamDetail = await model.fetchOrchestrationDetail(id: r.id)
            case .schedule(let s):
                scheduleRuns = await model.fetchScheduleRuns(id: s.id)
            default:
                break
            }
        }
    }

    private var drawerHeader: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(headerTitle)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Text(headerSubtitle)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
            }
            Spacer()

            if let sheetTarget = fullSheetTarget {
                Button("Full Sheet") {
                    onOpenFullReview(sheetTarget)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }

            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(Palette.textDim)
                    .frame(width: 24, height: 24)
                    .background(Circle().fill(Palette.inset))
            }
            .buttonStyle(.plain)
            .help("Close inspector")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var headerTitle: String {
        switch item {
        case .task(let t): return profileName(t.profileId)
        case .teamRun(let r): return r.inferredTopology.title
        case .batch(let b): return b.name
        case .watcher(let w): return w.name
        case .schedule(let s): return s.name
        }
    }

    private var headerSubtitle: String {
        switch item {
        case .task(let t): return "Task · \(t.state.replacingOccurrences(of: "_", with: " "))"
        case .teamRun(let r): return "Team Run · Iteration \(r.iterationsUsed)/\(r.maxIterations)"
        case .batch(let b): return "Multi-Profile · \(b.succeededCount)/\(b.partitions.count) complete"
        case .watcher(let w): return "\(w.kindLabel) · \(w.fireCount) triggers"
        case .schedule(let s): return "\(s.cadenceLabel) · \(s.active ? "Active" : "Paused")"
        }
    }

    private var fullSheetTarget: ProcessLogReviewTarget? {
        switch item {
        case .teamRun(let r): return .teamRun(r)
        case .watcher(let w): return .watcher(w)
        case .schedule(let s): return .schedule(s)
        case .task, .batch: return nil
        }
    }

    // MARK: Task Inspector Body

    @ViewBuilder
    private func taskInspectorBody(_ task: AgentTaskView) -> some View {
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        Text(task.task)
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)

        HStack(spacing: 8) {
            if task.isAwaitingHuman {
                Button("Approve & Continue") {
                    Task {
                        if task.pendingApproval != nil {
                            await model.approveAgentTask(id: task.id)
                        } else {
                            await model.resumeAgentTask(id: task.id)
                        }
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
            }
            if task.isHeadless || task.isLive {
                Button("Show Window") {
                    Task { await model.openAgentProfileWindow(profileId: task.profileId) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
            if task.isLive {
                Button("Stop") {
                    Task { await model.cancelAgentTask(id: task.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            } else {
                Button("Open in Profile") {
                    model.openProfileAgent(profileId: task.profileId, prompt: task.task)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
        }

        if task.isLive {
            HStack(spacing: 8) {
                TextField("Send live instruction / steer…", text: $steerInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(8)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                    .onSubmit { steerTask(task.id) }
                Button("Steer") { steerTask(task.id) }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
            }
        }

        if let output = task.error ?? task.result, !output.isEmpty {
            let isErr = task.error != nil
            StructuredAgentVerdictView(
                title: isErr ? (task.failureKindLabel ?? "Error") : "Final Verdict",
                rawText: output,
                isError: isErr,
                workspace: task.workspace,
                proofResults: task.proofResults,
                compact: true
            )
        }

        if task.isDone {
            PostRunPromoteBar(task: task, profileId: task.profileId, model: model)
        }

        if !task.steps.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Steps (\(task.steps.count))")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.textDim)

                ForEach(Array(task.steps.enumerated()), id: \.offset) { idx, step in
                    let isExpanded = expandedSteps.contains(idx)
                    VStack(alignment: .leading, spacing: 6) {
                        Button {
                            if isExpanded { expandedSteps.remove(idx) } else { expandedSteps.insert(idx) }
                        } label: {
                            HStack(spacing: 8) {
                                Text("\(idx + 1)")
                                    .font(Typo.monoMicro.weight(.bold))
                                    .foregroundStyle(Palette.textFaint)
                                    .frame(width: 20, alignment: .trailing)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(step.action.thought ?? step.plainTitle)
                                        .font(.system(size: 12, weight: .medium))
                                        .foregroundStyle(Palette.text)
                                        .lineLimit(isExpanded ? 4 : 1)
                                    Text(step.outcome)
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                        .lineLimit(isExpanded ? 4 : 1)
                                }
                                Spacer()
                                if step.screenshotDataUrl != nil {
                                    Image(systemName: "photo")
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(accentInk)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)

                        if isExpanded, let dataUrl = step.screenshotDataUrl {
                            DataUrlImageView(dataUrl: dataUrl, maxHeight: 180)
                        }
                    }
                    .padding(8)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                }
            }
        }
    }

    // MARK: Team Run Inspector Body

    @ViewBuilder
    private func teamRunInspectorBody(_ run: OrchestrationRunModel) -> some View {
        let effectiveRun = teamDetail?.run ?? run

        Text(effectiveRun.goal)
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)

        TeamRunPipelineStrip(run: effectiveRun, compact: true)

        if effectiveRun.isLive {
            HStack(spacing: 8) {
                TextField("Inject directive onto Team Blackboard…", text: $steerInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(8)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                    .onSubmit { steerTeam(effectiveRun.id) }
                Button("Steer") { steerTeam(effectiveRun.id) }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                Button("Stop") {
                    Task { await model.cancelMultiAgentRun(id: effectiveRun.id) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        } else {
            HStack(spacing: 8) {
                Button("Delete Run") {
                    Task {
                        await model.deleteMultiAgentRun(id: effectiveRun.id)
                        onClose()
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        }

        if let verdict = effectiveRun.finalResult ?? effectiveRun.error, !verdict.isEmpty {
            StructuredAgentVerdictView(
                title: effectiveRun.error != nil ? "Error / Partial Findings" : "Final Verdict",
                rawText: verdict,
                isError: effectiveRun.error != nil,
                compact: true
            )
        }

        let browserTasks = effectiveRun.allDispatchedBrowserTasks
        if !browserTasks.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Dispatched Browser Runs (\(browserTasks.count))")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.textDim)
                ForEach(browserTasks, id: \.taskId) { item in
                    Button {
                        drillIntoTask(taskId: item.taskId, fallbackProfileId: item.profileId)
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "safari")
                                .foregroundStyle(Palette.accent)
                            Text(profileName(item.profileId ?? ""))
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(Palette.text)
                            Spacer()
                            if loadingChildTaskId == item.taskId {
                                ProgressView().controlSize(.small)
                            } else {
                                Text("Inspect Steps →")
                                    .font(.system(size: 11.5, weight: .medium))
                                    .foregroundStyle(Palette.readableInk(for: Palette.accent, scheme: colorScheme))
                            }
                        }
                        .padding(8)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                    }
                    .buttonStyle(.plain)
                }
            }
        }

        DisclosureGroup("Developer Trace & Blackboard", isExpanded: $showDeveloperTrace) {
            VStack(alignment: .leading, spacing: 8) {
                let blackboard = teamDetail?.blackboard ?? []
                if !effectiveRun.arbiterNotes.isEmpty {
                    ForEach(Array(effectiveRun.arbiterNotes.enumerated()), id: \.offset) { _, note in
                        VStack(alignment: .leading, spacing: 2) {
                            HStack {
                                Text("Arbiter · \(note.key)")
                                    .font(Typo.monoMicro.weight(.bold))
                                    .foregroundStyle(Palette.starting)
                                Spacer()
                                Text(note.contendingRoles.joined(separator: " vs "))
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Text(note.rationale)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        .padding(8)
                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                    }
                }
                if blackboard.isEmpty && effectiveRun.arbiterNotes.isEmpty && effectiveRun.artifacts.isEmpty {
                    Text("No blackboard facts recorded yet.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                } else {
                    ForEach(blackboard) { entry in
                        VStack(alignment: .leading, spacing: 2) {
                            HStack {
                                Text(entry.key)
                                    .font(Typo.monoMicro.weight(.bold))
                                    .foregroundStyle(Palette.accent)
                                Spacer()
                                Text("\(entry.authorRole) · fence #\(entry.fencingToken)")
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Text(entry.value.prettyText)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                                .textSelection(.enabled)
                        }
                        .padding(8)
                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                    }
                }
                if !model.agentActivityLogs.isEmpty {
                    let matchingLogs = model.agentActivityLogs.prefix(6)
                    ForEach(matchingLogs) { row in
                        HStack(spacing: 6) {
                            Text(row.source)
                                .font(Typo.monoMicro.weight(.semibold))
                                .foregroundStyle(Palette.accent)
                            Text(row.action)
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.text)
                            Spacer()
                            if let d = row.detail {
                                Text(d)
                                    .font(Typo.monoMicro)
                                    .foregroundStyle(Palette.textFaint)
                                    .lineLimit(1)
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(Palette.inset))
                    }
                }
            }
            .padding(.top, 6)
        }
        .font(.system(size: 12, weight: .semibold))
        .foregroundStyle(Palette.textDim)
    }

    // MARK: Batch / Watcher / Schedule Inspector Bodies

    @ViewBuilder
    private func batchInspectorBody(_ batch: BatchViewModel) -> some View {
        Text("Running across \(batch.partitions.count) profiles · \(batch.succeededCount) succeeded · \(batch.failedCount) failed")
            .font(.system(size: 12.5))
            .foregroundStyle(Palette.textDim)

        ForEach(batch.partitions, id: \.profileId) { part in
            HStack(spacing: 8) {
                StatusDot(
                    color: part.state == "succeeded" ? Palette.live : (part.state == "failed" ? Palette.failed : Palette.accent),
                    size: 7
                )
                VStack(alignment: .leading, spacing: 2) {
                    Text(profileName(part.profileId))
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text(part.error ?? part.state)
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(2)
                }
                Spacer()
                if let tid = part.taskId {
                    Button("Inspect") {
                        drillIntoTask(taskId: tid, fallbackProfileId: part.profileId)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
            }
            .padding(9)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
        }
    }

    @ViewBuilder
    private func watcherInspectorBody(_ watcher: ProactiveTriggerModel) -> some View {
        Text(watcher.goalTemplate)
            .font(.system(size: 13))
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)

        if let cond = watcher.conditionSummary {
            Text(cond)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
        }

        HStack(spacing: 8) {
            Button("Fire Now") {
                Task { await model.fireStandingWatcherNow(id: watcher.id) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))

            Button("Delete") {
                Task {
                    await model.deleteStandingWatcher(id: watcher.id)
                    onClose()
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }
    }

    @ViewBuilder
    private func scheduleInspectorBody(_ schedule: ScheduleViewModel) -> some View {
        Text(schedule.spec.task)
            .font(.system(size: 13))
            .foregroundStyle(Palette.text)
            .textSelection(.enabled)

        HStack(spacing: 8) {
            Button(schedule.active ? "Pause Schedule" : "Resume Schedule") {
                Task { await model.toggleAgentSchedule(id: schedule.id, active: !schedule.active) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

            Button("Delete") {
                Task {
                    await model.deleteAgentSchedule(id: schedule.id)
                    onClose()
                }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }

        if !scheduleRuns.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Recent Fires (\(scheduleRuns.count))")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.textDim)
                ForEach(scheduleRuns.prefix(10)) { run in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(run.state)
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(Palette.text)
                            Text(run.firedAt)
                                .font(Typo.monoMicro)
                                .foregroundStyle(Palette.textFaint)
                        }
                        Spacer()
                        if let tid = run.taskId {
                            Button("Inspect") {
                                drillIntoTask(taskId: tid, fallbackProfileId: schedule.profileId)
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        }
                    }
                    .padding(8)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                }
            }
        }
    }

    private func liveOrLatestTask(_ fallback: AgentTaskView) -> AgentTaskView {
        model.agentTasks.first(where: { $0.id == fallback.id }) ?? fallback
    }

    private func latestTeamRun(_ fallback: OrchestrationRunModel) -> OrchestrationRunModel {
        model.orchestrationRuns.first(where: { $0.id == fallback.id }) ?? fallback
    }

    private func profileName(_ profileId: String) -> String {
        model.profiles.first(where: { $0.id == profileId })?.name ?? String(profileId.prefix(8))
    }

    private func steerTask(_ taskId: String) {
        let msg = steerInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !msg.isEmpty else { return }
        steerInput = ""
        Task { _ = await model.nudgeAgentTask(id: taskId, message: msg) }
    }

    private func steerTeam(_ runId: String) {
        let msg = steerInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !msg.isEmpty else { return }
        steerInput = ""
        Task {
            if let detail = await model.steerMultiAgentRun(id: runId, note: msg) {
                teamDetail = detail
            }
        }
    }

    private func drillIntoTask(taskId: String, fallbackProfileId: String?) {
        if let existing = model.agentTasks.first(where: { $0.id == taskId }) {
            onSelectItem(.task(existing))
            return
        }
        guard let api = model.server.api else { return }
        loadingChildTaskId = taskId
        Task {
            defer { loadingChildTaskId = nil }
            if let fetched = try? await api.getTask(id: taskId) {
                onSelectItem(.task(fetched))
            } else if let fallbackProfileId {
                model.openProfileAgent(profileId: fallbackProfileId)
            }
        }
    }
}

// MARK: - Global Floating Live Capsule Overlay (Slice B)

struct AgentLiveCapsuleOverlay: View {
    @Environment(\.colorScheme) private var colorScheme
    @Bindable var model: AppModel
    let currentNav: NavItem?
    let onOpenAgents: () -> Void
    let onOpenProfile: (String) -> Void

    private var awaitingTasks: [AgentTaskView] { model.awaitingHumanTasks }
    private var liveBackgroundTasks: [AgentTaskView] { model.agentTasks.filter { $0.isLive && !$0.isAwaitingHuman } }
    private var liveTeams: [OrchestrationRunModel] { model.orchestrationRuns.filter(\.isLive) }
    private var liveBatches: [BatchViewModel] { model.fleetBatches.filter(\.isLive) }

    private var shouldDisplay: Bool {
        guard model.serverState.isRunning else { return false }
        let total = awaitingTasks.count + model.pendingFillApprovals.count
            + liveBackgroundTasks.count + liveTeams.count + liveBatches.count
        guard total > 0 else { return false }

        if currentNav == .agents { return false }

        if case let .profile(pid) = currentNav {
            let activeOtherProfileTask = awaitingTasks.contains { $0.profileId != pid }
                || liveBackgroundTasks.contains { $0.profileId != pid }
                || model.pendingFillApprovals.contains { $0.profileId != pid }
            if !activeOtherProfileTask && liveTeams.isEmpty && liveBatches.isEmpty {
                return false
            }
        }
        return true
    }

    var body: some View {
        if shouldDisplay {
            capsuleBody
                .padding(.trailing, 22)
                .padding(.bottom, 20)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }

    @ViewBuilder
    private var capsuleBody: some View {
        if let urgentTask = awaitingTasks.first {
            let pName = model.profiles.first(where: { $0.id == urgentTask.profileId })?.name ?? "Profile"
            let reason = urgentTask.pendingApproval?.label ?? urgentTask.humanGate?.reason ?? "Needs your approval"
            HStack(spacing: 10) {
                StatusDot(color: Palette.starting, size: 8, glow: true)
                Button {
                    onOpenProfile(urgentTask.profileId)
                } label: {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Needs You · \(pName)")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text(reason)
                            .font(.system(size: 11))
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(.plain)

                Button("Approve") {
                    Task {
                        if urgentTask.pendingApproval != nil {
                            await model.approveAgentTask(id: urgentTask.id)
                        } else {
                            await model.resumeAgentTask(id: urgentTask.id)
                        }
                    }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                if urgentTask.isHeadless {
                    Button("Window") {
                        Task { await model.openAgentProfileWindow(profileId: urgentTask.profileId) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .frame(maxWidth: 420)
            .background {
                ZStack {
                    Capsule().fill(.ultraThinMaterial)
                    Capsule().fill(
                        LinearGradient(
                            colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay(Capsule().strokeBorder(Palette.starting.opacity(0.65), lineWidth: 1.5))
            .shadow(color: Palette.glassShadow, radius: 14, y: 6)
        } else if let urgentFill = model.pendingFillApprovals.first, !urgentFill.hardBlocked {
            HStack(spacing: 10) {
                StatusDot(color: Palette.starting, size: 8, glow: true)
                Text("Fill \(urgentFill.presetLabel) → \(urgentFill.origin)")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Button("Approve Fill") {
                    let keys = urgentFill.fields.filter(\.selectedByDefault).map(\.fieldKey)
                    Task { _ = await model.approvePendingFill(urgentFill, selectedFields: keys) }
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background {
                ZStack {
                    Capsule().fill(.ultraThinMaterial)
                    Capsule().fill(
                        LinearGradient(
                            colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay(Capsule().strokeBorder(Palette.starting.opacity(0.65), lineWidth: 1.5))
            .shadow(color: Palette.glassShadow, radius: 14, y: 6)
        } else {
            let liveCount = liveBackgroundTasks.count + liveTeams.count + liveBatches.count
            let ticker: String = {
                if let t = liveBackgroundTasks.first {
                    let pName = model.profiles.first(where: { $0.id == t.profileId })?.name ?? "Agent"
                    return "\(pName) · Step \(max(1, t.steps.count))"
                }
                if let r = liveTeams.first {
                    return "\(r.inferredTopology.title) · Iter \(r.iterationsUsed)/\(r.maxIterations)"
                }
                if let b = liveBatches.first {
                    return "\(b.name) · \(b.succeededCount)/\(b.partitions.count)"
                }
                return "Agents working"
            }()

            HStack(spacing: 10) {
                StatusDot(color: Palette.live, size: 8, glow: true)
                Button(action: onOpenAgents) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("\(liveCount) running")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Text(ticker)
                            .font(.system(size: 11))
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(.plain)

                if liveBackgroundTasks.count == 1, let singleTask = liveBackgroundTasks.first, singleTask.isHeadless {
                    Button("Show Window") {
                        Task { await model.openAgentProfileWindow(profileId: singleTask.profileId) }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                } else {
                    Button("Activity →", action: onOpenAgents)
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background {
                ZStack {
                    Capsule().fill(.ultraThinMaterial)
                    Capsule().fill(
                        LinearGradient(
                            colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay(Capsule().strokeBorder(Palette.live.opacity(0.50), lineWidth: 1.25))
            .shadow(color: Palette.glassShadow, radius: 14, y: 6)
        }
    }
}
