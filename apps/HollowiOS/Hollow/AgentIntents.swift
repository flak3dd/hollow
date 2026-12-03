import AppIntents
import Foundation

// MARK: - Cached names for Siri and Shortcuts

/// Routines and profiles saved in the App Group so Shortcuts can list them
/// even when Hollow is not running.
nonisolated enum IntentCache {
    static let appGroup = "group.com.hollowbrowser.ios"
    static let key = "hollow.intents.cache"

    struct Item: Codable, Sendable {
        var id: String
        var name: String
        var prompt: String?
    }

    struct Snapshot: Codable, Sendable {
        var routines: [Item] = []
        var profiles: [Item] = []
    }

    static func load() -> Snapshot {
        guard let data = UserDefaults(suiteName: appGroup)?.data(forKey: key),
              let snap = try? JSONDecoder().decode(Snapshot.self, from: data) else { return Snapshot() }
        return snap
    }

    static func save(routines: [Item]? = nil, profiles: [Item]? = nil) {
        var snap = load()
        if let routines { snap.routines = routines }
        if let profiles { snap.profiles = profiles }
        if let data = try? JSONEncoder().encode(snap) {
            UserDefaults(suiteName: appGroup)?.set(data, forKey: key)
        }
    }
}

// MARK: - Entities

nonisolated struct RoutineEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Routine"
    static let defaultQuery = RoutineQuery()

    var id: String
    var name: String
    var prompt: String

    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

nonisolated struct RoutineQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [RoutineEntity] {
        all().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [RoutineEntity] { all() }

    private func all() -> [RoutineEntity] {
        IntentCache.load().routines.map { RoutineEntity(id: $0.id, name: $0.name, prompt: $0.prompt ?? $0.name) }
    }
}

nonisolated struct ProfileEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Profile"
    static let defaultQuery = ProfileQuery()

    var id: String
    var name: String

    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

nonisolated struct ProfileQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [ProfileEntity] {
        all().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [ProfileEntity] { all() }

    private func all() -> [ProfileEntity] {
        IntentCache.load().profiles.map { ProfileEntity(id: $0.id, name: $0.name) }
    }
}

// MARK: - Intents

nonisolated struct PauseAllAgentsIntent: AppIntent {
    static let title: LocalizedStringResource = "Pause all agents"
    static let description = IntentDescription("Pauses every agent running on your Hollow Mac.")

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let line = try await AgentCommands.perform(.pauseAll, taskId: nil)
        return .result(dialog: "\(line)")
    }
}

nonisolated struct AgentStatusIntent: AppIntent {
    static let title: LocalizedStringResource = "Check my agents"
    static let description = IntentDescription("Tells you how many Hollow agents are running and whether any need you.")

    func perform() async throws -> some IntentResult & ProvidesDialog & ReturnsValue<String> {
        let line = try await AgentCommands.statusSummary()
        return .result(value: line, dialog: "\(line)")
    }
}

nonisolated struct RunRoutineIntent: AppIntent {
    static let title: LocalizedStringResource = "Run a Hollow routine"
    static let description = IntentDescription("Starts one of your saved routines on your Hollow Mac.")

    @Parameter(title: "Routine") var routine: RoutineEntity
    @Parameter(title: "Profile") var profile: ProfileEntity?

    static var parameterSummary: some ParameterSummary {
        Summary("Run \(\.$routine) on \(\.$profile)")
    }

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let prompt = routine.prompt
        let name = routine.name
        let pid = profile?.id
        let line = try await AgentCommands.startRoutine(prompt: prompt, profileId: pid)
        return .result(dialog: "\(name): \(line)")
    }
}

nonisolated struct HollowShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: AgentStatusIntent(),
            phrases: ["Check my agents in \(.applicationName)", "How are my \(.applicationName) agents"],
            shortTitle: "Agent Status",
            systemImageName: "sparkles"
        )
        AppShortcut(
            intent: PauseAllAgentsIntent(),
            phrases: ["Pause all agents in \(.applicationName)", "Pause my \(.applicationName) agents"],
            shortTitle: "Pause Agents",
            systemImageName: "pause.circle"
        )
        AppShortcut(
            intent: RunRoutineIntent(),
            phrases: ["Run \(\.$routine) in \(.applicationName)", "Start a \(.applicationName) routine"],
            shortTitle: "Run Routine",
            systemImageName: "bookmark"
        )
    }
}
