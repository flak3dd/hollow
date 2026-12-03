import ActivityKit
import AppIntents
import Foundation
import UIKit

// MARK: - Live Activity shape
// Kept identical to the copy in StatusWidget/AgentActivityShared.swift: ActivityKit
// matches the two by type name and Codable shape.

nonisolated struct AgentActivityAttributes: ActivityAttributes {
    nonisolated struct ContentState: Codable, Hashable, Sendable {
        var state: String
        var stateLabel: String
        var step: Int
        var maxSteps: Int
        var needsApproval: Bool
        var approvalLabel: String?
        var updatedAt: Date
    }

    var taskId: String
    var title: String
    var profileName: String
    var colorHex: String
}

// MARK: - Pending actions (widget extension -> app)

/// Actions tapped in the widget extension (Control Center, Live Activity) when
/// the system ran the extension's copy of the intent. The app runs them the
/// next time it becomes active.
nonisolated enum PendingAgentActions {
    static let appGroup = "group.com.hollowbrowser.ios"
    static let key = "hollow.pending.actions"

    struct Action: Codable, Sendable {
        var kind: String
        var taskId: String?
        var date: Date
    }

    static func enqueue(kind: String, taskId: String?) {
        let defaults = UserDefaults(suiteName: appGroup)
        var list = (defaults?.data(forKey: key)).flatMap { try? JSONDecoder().decode([Action].self, from: $0) } ?? []
        list.append(Action(kind: kind, taskId: taskId, date: .now))
        if let data = try? JSONEncoder().encode(list.suffix(20)) { defaults?.set(data, forKey: key) }
    }

    static func drain() -> [Action] {
        let defaults = UserDefaults(suiteName: appGroup)
        let list = (defaults?.data(forKey: key)).flatMap { try? JSONDecoder().decode([Action].self, from: $0) } ?? []
        defaults?.removeObject(forKey: key)
        return list
    }
}

// MARK: - One place that runs agent commands

/// Runs approve / skip / +15 steps / pause-all from notifications, Siri,
/// Shortcuts, the Live Activity and Control Center. Uses the open workspace
/// when the app is running, otherwise the saved server address and Keychain token.
enum AgentCommands {
    enum Kind: String, Codable, Sendable {
        case approve, skip, addSteps, pauseAll
    }

    static let extraSteps = 15

    @discardableResult
    static func perform(_ kind: Kind, taskId: String?) async throws -> String {
        if let store = WorkspaceStore.current, store.hasWorkspace {
            let queuedBefore = Outbox.shared.actions.count
            func said(_ done: String) -> String {
                Outbox.shared.actions.count > queuedBefore ? "Your Mac can't be reached, so it's queued and runs when it's back." : done
            }
            switch kind {
            case .approve:
                guard let taskId else { return "No task." }
                try await store.approveTask(id: taskId)
                return said("Approved. The agent carries on.")
            case .skip:
                guard let taskId else { return "No task." }
                try await store.skipTask(id: taskId)
                return said("Skipped that step.")
            case .addSteps:
                guard let taskId else { return "No task." }
                let next = try await store.addTaskSteps(id: taskId, extra: extraSteps)
                return said("Step limit raised to \(next).")
            case .pauseAll:
                let live = store.tasks.filter(\.isLive)
                for t in live { try? await store.pauseTask(id: t.id) }
                return live.isEmpty ? "No agents are running." : said("Paused \(live.count) agent\(live.count == 1 ? "" : "s").")
            }
        }
        guard let client = savedClient() else {
            throw HollowAPIError.transport("Open Hollow and connect to your Mac first.")
        }
        switch kind {
        case .approve:
            guard let taskId else { return "No task." }
            return try await sendOrQueue(client, .approve, label: "Approve step", path: "/tasks/\(taskId)/approve", taskId: taskId,
                                         done: "Approved. The agent carries on.") { _ = try await $0.approveTask(id: taskId) }
        case .skip:
            guard let taskId else { return "No task." }
            return try await sendOrQueue(client, .skip, label: "Skip step", path: "/tasks/\(taskId)/skip", taskId: taskId,
                                         done: "Skipped that step.") { _ = try await $0.skipTask(id: taskId) }
        case .addSteps:
            guard let taskId else { return "No task." }
            let t = try await client.getTask(id: taskId)
            let next = min(200, t.maxSteps + extraSteps)
            _ = try await client.setTaskMaxSteps(id: taskId, maxSteps: next)
            return "Step limit raised to \(next)."
        case .pauseAll:
            let live = try await client.listTasks().filter(\.isLive)
            for t in live { _ = try? await client.pauseTask(id: t.id) }
            return live.isEmpty ? "No agents are running." : "Paused \(live.count) agent\(live.count == 1 ? "" : "s")."
        }
    }

    static func statusSummary() async throws -> String {
        let tasks: [AgentTaskView]
        if let store = WorkspaceStore.current, store.hasWorkspace {
            if store.mode == .live { await store.poll() }
            tasks = store.tasks
        } else if let client = savedClient() {
            tasks = try await client.listTasks()
        } else {
            throw HollowAPIError.transport("Hollow isn't connected to a Mac yet.")
        }
        let live = tasks.filter(\.isLive)
        let waiting = live.filter { $0.state == "awaiting_human" }.count
        guard !live.isEmpty else { return "No agents are running right now." }
        var line = "\(live.count) agent\(live.count == 1 ? " is" : "s are") running"
        if waiting > 0 { line += ", and \(waiting) \(waiting == 1 ? "needs" : "need") your approval" }
        return line + "."
    }

    static func startRoutine(prompt: String, profileId: String?) async throws -> String {
        let spec = AgentTaskSpec(task: prompt, url: nil, maxSteps: nil, idempotencyKey: UUID().uuidString)
        if let store = WorkspaceStore.current, store.hasWorkspace {
            guard let pid = profileId ?? store.profiles.first?.id else { return "Add a profile in Hollow first." }
            do {
                try await store.startTask(profileId: pid, spec: spec)
            } catch is ActionQueuedError {
                return "Your Mac can't be reached, so the routine is queued and starts when it's back."
            }
            return "Started on \(store.profile(pid)?.name ?? "your profile")."
        }
        guard let client = savedClient() else { throw HollowAPIError.transport("Open Hollow and connect to your Mac first.") }
        guard let pid = profileId ?? IntentCache.load().profiles.first?.id else { return "Add a profile in Hollow first." }
        _ = try await client.startTask(profileId: pid, spec: spec)
        return "Started."
    }

    /// Runs actions the widget extension queued while the app was closed.
    static func drainPending() async {
        let actions = PendingAgentActions.drain().filter { $0.date > .now.addingTimeInterval(-600) }
        for a in actions {
            guard let kind = Kind(rawValue: a.kind) else { continue }
            _ = try? await perform(kind, taskId: a.taskId)
        }
    }

    /// Without an open workspace: try now, and queue the action in the shared
    /// outbox when the Mac can't be reached.
    private static func sendOrQueue(_ client: APIClient, _ kind: OutboxAction.Kind, label: String, path: String, taskId: String?,
                                    done: String, _ op: (APIClient) async throws -> Void) async throws -> String {
        let key = UUID()
        do {
            try await op(client.keyed(key.uuidString))
            return done
        } catch let error as HollowAPIError where error.isRetryable {
            let scope = UserDefaults.standard.string(forKey: "hollow.server.url") ?? ""
            Outbox.shared.enqueue(OutboxAction(
                id: key, kind: kind, scope: scope, host: client.baseURL.host() ?? "Mac", profileId: nil, taskId: taskId,
                method: "POST", path: path, body: nil, label: label, createdAt: .now, state: .queued))
            return "Your Mac can't be reached, so it's queued and runs when it's back."
        }
    }

    private static func savedClient() -> APIClient? {
        guard UserDefaults.standard.string(forKey: "hollow.mode") == WorkspaceMode.live.rawValue,
              let url = WorkspaceStore.normalize(UserDefaults.standard.string(forKey: "hollow.server.url") ?? ""),
              let token = Keychain.read(), !token.isEmpty else { return nil }
        return APIClient(baseURL: url, token: token)
    }
}

// MARK: - Live Activity manager

/// Mirrors running agent tasks onto the Lock Screen and Dynamic Island. New
/// activities can only start while Hollow is open; updates and endings keep
/// flowing while it runs in the background.
final class LiveActivities {
    static let shared = LiveActivities()
    static let enabledKey = "hollow.liveActivity.enabled"

    private var lastContent: [String: AgentActivityAttributes.ContentState] = [:]
    private var requested: Set<String> = []

    var isEnabled: Bool { UserDefaults.standard.object(forKey: Self.enabledKey) as? Bool ?? true }

    func sync(tasks: [AgentTaskView], profileName: (String) -> (name: String, color: String)) {
        let activities = Activity<AgentActivityAttributes>.activities
        guard isEnabled, ActivityAuthorizationInfo().areActivitiesEnabled else {
            if !activities.isEmpty { endAll() }
            return
        }
        for activity in activities {
            let id = activity.attributes.taskId
            guard let task = tasks.first(where: { $0.id == id }) else {
                lastContent[id] = nil
                Task { await activity.end(nil, dismissalPolicy: .immediate) }
                continue
            }
            let content = Self.content(for: task)
            if task.isLive {
                guard lastContent[id] != content else { continue }
                lastContent[id] = content
                Task { await activity.update(ActivityContent(state: content, staleDate: nil)) }
            } else {
                lastContent[id] = nil
                Task {
                    await activity.end(ActivityContent(state: content, staleDate: nil),
                                       dismissalPolicy: .after(.now.addingTimeInterval(15 * 60)))
                }
            }
        }

        // Start one for each new live task (newest three), only while the app is in front.
        guard UIApplication.shared.applicationState == .active else { return }
        let running = Set(Activity<AgentActivityAttributes>.activities.map(\.attributes.taskId))
        for task in tasks.filter(\.isLive).prefix(3) where !running.contains(task.id) && !requested.contains(task.id) {
            requested.insert(task.id)
            let profile = profileName(task.profileId)
            let attributes = AgentActivityAttributes(taskId: task.id, title: task.task,
                                                     profileName: profile.name, colorHex: profile.color)
            let content = Self.content(for: task)
            lastContent[task.id] = content
            _ = try? Activity.request(attributes: attributes, content: ActivityContent(state: content, staleDate: nil), pushType: nil)
        }
    }

    func endAll() {
        lastContent = [:]
        for activity in Activity<AgentActivityAttributes>.activities {
            Task { await activity.end(nil, dismissalPolicy: .immediate) }
        }
    }

    static func content(for task: AgentTaskView) -> AgentActivityAttributes.ContentState {
        AgentActivityAttributes.ContentState(
            state: task.state,
            stateLabel: task.stateLabel,
            step: task.steps.count,
            maxSteps: task.maxSteps,
            needsApproval: task.state == "awaiting_human",
            approvalLabel: task.pendingApproval?.label ?? task.humanGate?.reason,
            updatedAt: WorkspaceStore.date(task.updatedAt) ?? .now
        )
    }
}

// MARK: - Live Activity buttons (app copies run the action)

nonisolated struct ApproveTaskIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Approve agent step"
    static let isDiscoverable = false

    @Parameter(title: "Task") var taskId: String

    init() {}
    init(taskId: String) { self.taskId = taskId }

    func perform() async throws -> some IntentResult {
        let id = taskId
        _ = try await AgentCommands.perform(.approve, taskId: id)
        return .result()
    }
}

nonisolated struct AddStepsIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Give the agent 15 more steps"
    static let isDiscoverable = false

    @Parameter(title: "Task") var taskId: String

    init() {}
    init(taskId: String) { self.taskId = taskId }

    func perform() async throws -> some IntentResult {
        let id = taskId
        _ = try await AgentCommands.perform(.addSteps, taskId: id)
        return .result()
    }
}

/// Control Center button. The extension's copy opens the app and queues the
/// action; this copy runs it when the system hands it to the app.
nonisolated struct PauseAgentsControlIntent: AppIntent {
    static let title: LocalizedStringResource = "Pause agents"
    static let isDiscoverable = false
    static let openAppWhenRun: Bool = true

    func perform() async throws -> some IntentResult {
        _ = try await AgentCommands.perform(.pauseAll, taskId: nil)
        return .result()
    }
}

// MARK: - Short background grace period

/// Asks iOS for the usual ~30 seconds after Hollow leaves the screen, so an
/// agent that is about to need you can still raise an alert.
enum BackgroundGrace {
    private static var taskId: UIBackgroundTaskIdentifier = .invalid

    static func begin() {
        guard taskId == .invalid else { return }
        taskId = UIApplication.shared.beginBackgroundTask(withName: "hollow.agents") { end() }
    }

    static func end() {
        guard taskId != .invalid else { return }
        UIApplication.shared.endBackgroundTask(taskId)
        taskId = .invalid
    }
}
