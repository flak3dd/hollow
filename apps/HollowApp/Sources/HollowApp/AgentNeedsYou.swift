//
//  AgentNeedsYou.swift
//  Hollow
//
//  macOS notifications, Dock badge, menu-bar extra, and unified operator
//  approval card (`AgentNeedsYouCard`) covering:
//  1. High-stakes browser commits (`MutateHigh` submit/purchase/delete/upload),
//  2. OOPIF payment & credential autofill approvals (`PendingFillApprovalViewModel`),
//  3. Journaled mid-flight harness failover confirmation (`failover_resume_confirmation`).
//

import AppKit
import SwiftUI
import UserNotifications

@MainActor
final class AgentNeedsYou {
    static let shared = AgentNeedsYou()

    private var lastNotified: Set<String> = []
    private var started = false

    func start(observing model: AppModel) {
        guard !started else { return }
        started = true
        if Bundle.main.bundleIdentifier != nil {
            UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
        }

        Task { @MainActor in
            while !Task.isCancelled {
                self.sync(with: model)
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    func sync(with model: AppModel) {
        let needing = model.agentTasks.filter { $0.isAwaitingHuman }
        let ids = Set(needing.map(\.id))

        if let app = NSApp {
            app.dockTile.badgeLabel = needing.isEmpty ? nil : "\(needing.count)"
            app.dockTile.display()
        }

        for task in needing where !lastNotified.contains(task.id) {
            postNotification(for: task)
        }
        lastNotified = ids
    }

    private func postNotification(for task: AgentTaskView) {
        guard Bundle.main.bundleIdentifier != nil else { return }
        let content = UNMutableNotificationContent()
        content.title = "Hollow needs you"
        if task.isAwaitingPlanReview {
            content.subtitle = "Review proposed Grok Build plan"
            content.body = task.task
        } else if let approval = task.pendingApproval {
            content.subtitle = approval.label
            content.body = "Confirm or skip this \(approval.risk.replacingOccurrences(of: "_", with: " ")) action."
        } else if let gate = task.humanGate {
            content.subtitle = gate.kind.replacingOccurrences(of: "_", with: " ")
            content.body = gate.reason
        } else {
            content.body = task.task
        }
        content.sound = .default
        let req = UNNotificationRequest(
            identifier: "hollow.needsyou.\(task.id)",
            content: content,
            trigger: nil
        )
        UNUserNotificationCenter.current().add(req, withCompletionHandler: nil)
    }
}

struct AgentNeedsYouMenu: View {
    @Bindable var model: AppModel

    private var needing: [AgentTaskView] {
        model.agentTasks.filter(\.isAwaitingHuman)
    }

    private var live: [AgentTaskView] {
        model.agentTasks.filter(\.isLive)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if needing.isEmpty && live.isEmpty {
                Text("No agent tasks need you.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            } else {
                if !needing.isEmpty {
                    Text("Needs you")
                        .font(Typo.small.weight(.semibold))
                    ForEach(needing) { task in
                        Button(task.pendingApproval?.label ?? task.task) {
                            model.openProfileAgent(profileId: task.profileId)
                        }
                    }
                }
                if !live.filter({ !$0.isAwaitingHuman }).isEmpty {
                    Text("Running")
                        .font(Typo.small.weight(.semibold))
                    ForEach(live.filter { !$0.isAwaitingHuman }) { task in
                        Button(task.task) {
                            model.openProfileAgent(profileId: task.profileId)
                        }
                    }
                }
            }
        }
        .padding(8)
        .frame(minWidth: 220)
    }
}

/// Unified high-contrast operator approval card for `MutateHigh` commits,
/// OOPIF payment/credential fills, and mid-flight harness failover confirmation.
struct AgentNeedsYouCard: View {
    @Bindable var model: AppModel
    let task: AgentTaskView?
    var fillApproval: PendingFillApprovalViewModel? = nil

    @Environment(\.colorScheme) private var colorScheme
    @State private var selectedFillKeys: Set<String> = []
    @State private var initializedFillId: String? = nil
    @State private var operatorNote: String = ""

    private var effectiveFill: PendingFillApprovalViewModel? {
        if let fillApproval { return fillApproval }
        guard let task else { return nil }
        return model.pendingFillApprovals.first(where: { $0.taskId == task.id })
            ?? model.pendingFillApprovals.first(where: { $0.profileId == task.profileId })
    }

    var body: some View {
        let warnInk = Palette.readableInk(for: Palette.starting, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)

        VStack(alignment: .leading, spacing: 12) {
            if let fill = effectiveFill {
                autofillApprovalSection(fill, warnInk: warnInk, failedInk: failedInk)
            } else if let task, task.isAwaitingFailoverConfirmation {
                failoverConfirmationSection(task, warnInk: warnInk, accentInk: accentInk)
            } else if let task {
                highStakesActionSection(task, warnInk: warnInk)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                .fill(Palette.starting.opacity(colorScheme == .light ? 0.09 : 0.12))
        )
        .overlay(
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.38), lineWidth: 1)
        )
        .onAppear {
            seedFillFieldsIfNeeded()
        }
        .onChange(of: effectiveFill?.id) { _, _ in
            seedFillFieldsIfNeeded()
        }
    }

    private func seedFillFieldsIfNeeded() {
        guard let fill = effectiveFill, initializedFillId != fill.id else { return }
        initializedFillId = fill.id
        selectedFillKeys = Set(fill.fields.filter(\.selectedByDefault).map(\.fieldKey))
    }

    @ViewBuilder
    private func autofillApprovalSection(
        _ fill: PendingFillApprovalViewModel,
        warnInk: Color,
        failedInk: Color
    ) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "creditcard.and.123")
                .foregroundStyle(warnInk)
            Text("ENCRYPTED AUTOFILL APPROVAL")
                .font(Typo.monoMicro.weight(.semibold))
                .foregroundStyle(warnInk)
            PillBadge(text: fill.presetLabel, tint: Palette.accent)
            if let total = fill.visibleTotal, !total.isEmpty {
                PillBadge(text: total, tint: Palette.starting)
            }
            Spacer()
        }

        Text("Approve injecting \(fill.presetSummary) into \(fill.origin). Raw values stay inside Hollow's redaction shield and never enter model prompts.")
            .font(Typo.small)
            .foregroundStyle(Palette.text)
            .fixedSize(horizontal: false, vertical: true)

        if !fill.fields.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(fill.fields) { field in
                    Toggle(
                        isOn: Binding(
                            get: { selectedFillKeys.contains(field.fieldKey) },
                            set: { enabled in
                                if enabled {
                                    selectedFillKeys.insert(field.fieldKey)
                                } else if !field.required {
                                    selectedFillKeys.remove(field.fieldKey)
                                }
                            }
                        )
                    ) {
                        HStack(spacing: 6) {
                            Text(field.label)
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.text)
                            if let masked = field.maskedPreview, !masked.isEmpty {
                                Text(masked)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                            }
                        }
                    }
                    .toggleStyle(.checkbox)
                }
            }
        }

        ForEach(fill.guardrails) { rail in
            Text("• \(rail.message)")
                .font(Typo.monoSmall)
                .foregroundStyle(rail.severity == "error" ? failedInk : Palette.textDim)
        }

        HStack(spacing: 8) {
            Button {
                let chosen = Array(selectedFillKeys).sorted()
                Task { _ = await model.approvePendingFill(fill, selectedFields: chosen) }
            } label: {
                Label("Approve Fill", systemImage: "checkmark.shield.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
            .disabled(fill.hardBlocked || selectedFillKeys.isEmpty)

            Button("Reject") {
                Task { await model.rejectPendingFill(fill) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }
    }

    @ViewBuilder
    private func failoverConfirmationSection(
        _ task: AgentTaskView,
        warnInk: Color,
        accentInk: Color
    ) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "arrow.triangle.2.circlepath.circle.fill")
                .foregroundStyle(warnInk)
            Text("HARNESS FAILOVER SAFETY GATE")
                .font(Typo.monoMicro.weight(.semibold))
                .foregroundStyle(warnInk)
            if let badge = task.harnessTierBadgeLabel {
                PillBadge(text: badge, tint: Palette.accent)
            }
            Spacer()
        }

        Text("The primary harness exited after a high-stakes browser step. Hollow rotated the session lease so the old child cannot act; confirm the page state before resuming on the fallback tier so nothing is submitted twice.")
            .font(Typo.small)
            .foregroundStyle(Palette.text)
            .fixedSize(horizontal: false, vertical: true)

        if let reason = task.humanGate?.reason, !reason.isEmpty {
            Text(reason)
                .font(Typo.monoSmall)
                .foregroundStyle(accentInk)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.inset))
        }

        HStack(spacing: 8) {
            Button {
                Task { await model.approveAgentTask(id: task.id) }
            } label: {
                Label("Confirm & Resume Fallback", systemImage: "play.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

            Button("Open Browser Window") {
                Task { await model.openAgentProfileWindow(profileId: task.profileId) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

            Button("Cancel Task") {
                Task { await model.cancelAgentTask(id: task.id) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }
    }

    @ViewBuilder
    private func highStakesActionSection(_ task: AgentTaskView, warnInk: Color) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "hand.raised.fill")
                .foregroundStyle(warnInk)
            Text("HIGH-STAKES ACTION NEEDS CONFIRMATION")
                .font(Typo.monoMicro.weight(.semibold))
                .foregroundStyle(warnInk)
            if let risk = task.pendingApproval?.risk, !risk.isEmpty {
                PillBadge(text: risk.replacingOccurrences(of: "_", with: " ").uppercased(), tint: Palette.starting)
            }
            Spacer()
        }

        Text(task.pendingApproval?.label ?? task.humanGate?.reason ?? task.summary)
            .font(Typo.body.weight(.medium))
            .foregroundStyle(Palette.text)
            .fixedSize(horizontal: false, vertical: true)

        if let url = task.pendingApproval?.url ?? task.humanGate?.observedUrl, !url.isEmpty {
            Text(url)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
                .truncationMode(.middle)
        }

        HStack(spacing: 8) {
            MonoField(placeholder: "Optional guidance note before continuing…", text: $operatorNote)
            Button {
                let note = operatorNote.trimmingCharacters(in: .whitespacesAndNewlines)
                operatorNote = ""
                Task {
                    if note.isEmpty {
                        await model.approveAgentTask(id: task.id)
                    } else {
                        await model.approvePlanAndResumeTask(id: task.id, editedSteps: nil, operatorNote: note)
                    }
                }
            } label: {
                Label("Approve", systemImage: "checkmark.circle.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

            Button("Skip Step") {
                Task { await model.skipAgentTask(id: task.id) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

            Button("Stop") {
                Task { await model.cancelAgentTask(id: task.id) }
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
        }
    }
}
