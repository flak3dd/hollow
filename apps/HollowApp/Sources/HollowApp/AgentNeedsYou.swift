//
//  AgentNeedsYou.swift
//  Hollow
//
//  macOS notifications, Dock badge and a menu-bar extra when a task is
//  waiting for you. Watches AppModel.agentTasks; does not change AppModel.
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
        if let approval = task.pendingApproval {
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
