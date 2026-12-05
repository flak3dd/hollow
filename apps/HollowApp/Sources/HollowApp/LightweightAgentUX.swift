//
//  LightweightAgentUX.swift
//  Hollow
//
//  Focused lightweight UX primitives shared across ProfileAgentDrawer, ContentView, and AgentsView:
//  - `AgentExecutionPosture` (Co-Pilot vs Background)
//  - `NaturalCadenceDetector` & `InlineCadenceSuggestionChip`
//  - `MultiProfileScopeMenu` (`@Profile` parallel batch scope)
//  - `HeadlessLiveTickerStrip`
//  - `UnifiedRunInspectorDrawer` & `AgentLiveCapsuleOverlay`
//

import AppKit
import SwiftUI

// MARK: - Execution Postures

enum AgentExecutionPosture: String, CaseIterable, Identifiable, Sendable {
    case coPilot = "co_pilot"
    case background = "background"

    var id: String { rawValue }

    var title: String {
        switch self {
        case .coPilot: "Co-Pilot"
        case .background: "Background"
        }
    }

    var shortLabel: String { title }

    var subtitle: String {
        switch self {
        case .coPilot: "Visible window · asks before sensitive submits"
        case .background: "Headless (--headless=new) · auto-approves routine steps"
        }
    }

    var icon: String {
        switch self {
        case .coPilot: "eyes"
        case .background: "bolt.fill"
        }
    }

    var tint: Color {
        switch self {
        case .coPilot: Palette.accent
        case .background: Palette.live
        }
    }
}

// MARK: - Natural-Language Cadence Detector

enum CadenceSuggestionKind: Equatable, Sendable {
    case schedule(label: String, cronish: String, windowSecs: Int?)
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
                headline: "Detected hourly cadence — schedule this every hour?",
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
                headline: "Detected daily cadence — repeat every day at 9:00 AM?",
                primaryActionTitle: "Schedule Daily"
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

        HStack(spacing: 8) {
            Image(systemName: "clock.badge.checkmark")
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
                Section("Add Extra Profiles (Parallel Batch)") {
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
                Divider()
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
    }
}

// MARK: - Headless Live Ticker Strip

struct HeadlessLiveTickerStrip: View {
    let task: AgentTaskView
    let mirrorFrame: AgentMirrorFrameModel?
    @Binding var steerInput: String
    let onExpandViewport: () -> Void
    let onShowWindow: () -> Void
    let onSteer: (String) -> Void
    let onStop: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                StatusDot(color: Palette.live, size: 7, glow: true)
                Text("Headless Run")
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.text)
                if let badge = task.harnessTierBadgeLabel {
                    PillBadge(text: badge, tint: Palette.accent)
                }
                Text("Step \(task.steps.count)/\(task.effectiveMaxSteps)")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                Spacer()
                Button("Preview", action: onExpandViewport)
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                Button("Window", action: onShowWindow)
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                Button("Stop", action: onStop)
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }

            HStack(spacing: 8) {
                MonoField(placeholder: "Send live steer instruction…", text: $steerInput)
                Button("Send") {
                    let msg = steerInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !msg.isEmpty else { return }
                    steerInput = ""
                    onSteer(msg)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                .disabled(steerInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                .strokeBorder(Palette.live.opacity(0.32), lineWidth: 1)
        )
    }
}

// MARK: - Unified Activity Stream Item & Inspector Drawer

enum UnifiedActivityFilter: String, CaseIterable, Identifiable, Sendable {
    case all = "All"
    case live = "Live"
    case needsYou = "Needs You"

    var id: String { rawValue }
}

enum UnifiedActivityItem: Identifiable, Equatable {
    case task(AgentTaskView)
    case batch(BatchViewModel)
    case schedule(ScheduleViewModel)

    var id: String {
        switch self {
        case .task(let t): "task:\(t.id)"
        case .batch(let b): "batch:\(b.id)"
        case .schedule(let s): "schedule:\(s.id)"
        }
    }

    static func == (lhs: UnifiedActivityItem, rhs: UnifiedActivityItem) -> Bool {
        lhs.id == rhs.id
    }
}

struct UnifiedRunInspectorDrawer: View {
    @Bindable var model: AppModel
    let item: UnifiedActivityItem
    let onSelectItem: (UnifiedActivityItem) -> Void
    let onClose: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Run Inspector")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Spacer()
                Button {
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .foregroundStyle(Palette.textDim)
                }
                .buttonStyle(.plain)
            }

            ScrollView {
                switch item {
                case .task(let task):
                    AgentRunView(model: model, profileId: task.profileId, task: task)
                case .batch(let batch):
                    VStack(alignment: .leading, spacing: 10) {
                        Text(batch.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text("\(batch.succeededCount) succeeded · \(batch.failedCount) failed · \(batch.partitions.count) profiles")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                        ForEach(batch.partitions, id: \.profileId) { part in
                            HStack {
                                Text(model.profiles.first(where: { $0.id == part.profileId })?.name ?? part.profileId)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.text)
                                Spacer()
                                PillBadge(text: part.state.uppercased(), tint: part.state == "done" ? Palette.live : Palette.accent)
                            }
                            .padding(8)
                            .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
                        }
                    }
                case .schedule(let schedule):
                    VStack(alignment: .leading, spacing: 10) {
                        Text(schedule.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text(schedule.nextRunSummary).font(Typo.monoSmall).foregroundStyle(Palette.textDim)
                        Text(schedule.spec.task).font(Typo.small).foregroundStyle(Palette.text)
                    }
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.panel)
    }
}

// MARK: - Global Floating Live Run & Approval Capsule

struct AgentLiveCapsuleOverlay: View {
    @Bindable var model: AppModel
    let currentNav: NavItem?
    let onOpenAgents: () -> Void
    let onOpenProfile: (String) -> Void

    @Environment(\.colorScheme) private var colorScheme

    private var waitingTask: AgentTaskView? {
        model.awaitingHumanTasks.first
    }

    private var runningTask: AgentTaskView? {
        model.agentTasks.first { $0.isLive && !$0.isAwaitingHuman }
    }

    var body: some View {
        let shouldHide: Bool = {
            if case .agents? = currentNav { return true }
            if let task = waitingTask ?? runningTask, case let .profile(pid)? = currentNav, pid == task.profileId {
                return true
            }
            return false
        }()

        if !shouldHide, let focusTask = waitingTask ?? runningTask {
            VStack {
                Spacer()
                HStack(spacing: 10) {
                    StatusDot(
                        color: focusTask.isAwaitingHuman ? Palette.starting : Palette.live,
                        size: 7,
                        glow: true
                    )
                    Text(focusTask.isAwaitingHuman ? "Needs You:" : "Running:")
                        .font(Typo.small.weight(.semibold))
                        .foregroundStyle(
                            Palette.readableInk(
                                for: focusTask.isAwaitingHuman ? Palette.starting : Palette.live,
                                scheme: colorScheme
                            )
                        )
                    Text(focusTask.pendingApproval?.label ?? focusTask.task)
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    Button("Open") {
                        onOpenProfile(focusTask.profileId)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    Button("Activity", action: onOpenAgents)
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 9)
                .background(Capsule().fill(Palette.elevated))
                .overlay(Capsule().strokeBorder(Palette.strokeStrong, lineWidth: 1))
                .padding(.bottom, 16)
            }
        }
    }
}
