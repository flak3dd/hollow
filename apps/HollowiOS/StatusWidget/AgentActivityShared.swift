import ActivityKit
import AppIntents
import Foundation

// Kept identical to the copies in Hollow/AgentActivity.swift.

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
}

// The app's copies of these intents run the action. When the system runs the
// extension's copy instead, it queues the action for the app's next launch.

nonisolated struct ApproveTaskIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Approve agent step"
    static let isDiscoverable = false

    @Parameter(title: "Task") var taskId: String

    init() {}
    init(taskId: String) { self.taskId = taskId }

    func perform() async throws -> some IntentResult {
        PendingAgentActions.enqueue(kind: "approve", taskId: taskId)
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
        PendingAgentActions.enqueue(kind: "addSteps", taskId: taskId)
        return .result()
    }
}

nonisolated struct PauseAgentsControlIntent: AppIntent {
    static let title: LocalizedStringResource = "Pause agents"
    static let isDiscoverable = false
    static let openAppWhenRun: Bool = true

    func perform() async throws -> some IntentResult {
        PendingAgentActions.enqueue(kind: "pauseAll", taskId: nil)
        return .result()
    }
}
