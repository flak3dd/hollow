//
//  AgentWorkflowActions.swift
//  Hollow
//
//  Task-control helpers for the Run view and ProfileAgentPane. Stored task list
//  updates go through `AppModel.replaceAgentTask`.
//

import Foundation

extension AppModel {
    func pauseAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.pauseTask(id: id) }
    }

    func takeoverAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.takeoverTask(id: id) }
    }

    func handbackAgentTask(id: String, operatorNote: String? = nil) async {
        await performTaskControl(id: id) { try await $0.handbackTask(id: id, operatorNote: operatorNote) }
    }

    func messageAgentTask(id: String, text: String) async {
        await performTaskControl(id: id) { try await $0.messageTask(id: id, text: text) }
    }

    func extendAgentTask(id: String, extraSecs: UInt64 = 3_600) async {
        await performTaskControl(id: id) { try await $0.extendTask(id: id, extraSecs: extraSecs) }
    }

    func approveAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.approveTask(id: id) }
    }

    func setAgentTaskAutoApprove(id: String, enabled: Bool = true) async {
        await performTaskControl(id: id) { try await $0.setTaskAutoApprove(id: id, enabled: enabled) }
    }

    func setAgentTaskMaxSteps(id: String, maxSteps: Int) async {
        await performTaskControl(id: id) { try await $0.setTaskMaxSteps(id: id, maxSteps: maxSteps) }
    }

    func skipAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.skipTask(id: id) }
    }

    func continueAgentTask(id: String, extraSteps: Int? = nil) async {
        await performTaskControl(id: id) { try await $0.continueTask(id: id, extraSteps: extraSteps) }
    }

    func openAgentProfileWindow(profileId: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            _ = try await api.openProfileWindow(profileId: profileId)
            banner = Banner(level: .success, text: "Opened the profile browser window.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func saveAgentRecipe(name: String, prompt: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let saved = try await api.upsertRecipe(AgentRecipeInput(name: name, prompt: prompt))
            await refreshAgentRecipes()
            banner = Banner(level: .success, text: "Saved routine “\(saved.name)”.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func deleteAgentRecipe(id: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            try await api.deleteRecipe(id: id)
            await refreshAgentRecipes()
            banner = Banner(level: .info, text: "Removed routine.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func scheduleAgentTask(
        name: String,
        profileId: String,
        task: String,
        cronish: String,
        maxSteps: Int? = nil
    ) async {
        _ = await createAgentSchedule(
            ScheduleSpecModel(
                name: name,
                profileId: profileId,
                task: task,
                cronish: cronish,
                maxSteps: maxSteps
            )
        )
    }

    func loadTaskArtifact(id: String, name: String) async -> Data? {
        guard let api = server.api else { return nil }
        return try? await api.taskArtifact(id: id, name: name)
    }

    // MARK: - Cognitive Memory, Learned Skills, Watchers & Multi-Agent Team Runs

    func consolidateAgentMemoryNow() async {
        guard let api = server.api else { return }
        consolidatingMemory = true
        defer { consolidatingMemory = false }
        do {
            let res = try await api.consolidateAgentMemory()
            cognitiveOverview = try? await api.getCognitiveOverview()
            learnedSkills = (try? await api.listAgentSkills()) ?? learnedSkills
            banner = Banner(
                level: .success,
                text: "Consolidated \(res.consolidation.episodesScanned) episode(s) into \(res.consolidation.semanticDistilled) fact(s) and \(res.consolidation.proceduralDistilled) recipe(s)."
            )
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func pruneStaleSkills() async {
        guard let api = server.api else { return }
        do {
            let pruned = try await api.pruneAgentSkills()
            learnedSkills = (try? await api.listAgentSkills()) ?? []
            cognitiveOverview = try? await api.getCognitiveOverview()
            banner = Banner(level: .info, text: pruned == 0 ? "All learned skills are healthy." : "Pruned \(pruned) stale skill(s).")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func deleteLearnedSkill(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteAgentSkill(id: id)
            learnedSkills.removeAll { $0.id == id }
            cognitiveOverview = try? await api.getCognitiveOverview()
            banner = Banner(level: .info, text: "Removed learned skill.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func createStandingWatcher(
        name: String,
        profileId: String,
        kind: String,
        targetOrPath: String,
        goalTemplate: String
    ) async {
        guard let api = server.api else { return }
        var cond: [String: String] = [:]
        let trimmedTarget = targetOrPath.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedTarget.isEmpty {
            switch kind {
            case "file_changed": cond["path"] = trimmedTarget
            case "webhook_event": cond["event"] = trimmedTarget
            default: cond["url"] = trimmedTarget
            }
        }
        do {
            let created = try await api.upsertProactiveTrigger(
                ProactiveTriggerInputModel(
                    name: name,
                    profileId: profileId,
                    kind: kind,
                    condition: cond,
                    goalTemplate: goalTemplate,
                    enabled: true,
                    cooldownSecs: 600
                )
            )
            proactiveTriggers = (try? await api.listProactiveTriggers()) ?? [created]
            cognitiveOverview = try? await api.getCognitiveOverview()
            banner = Banner(level: .success, text: "Added watcher “\(created.name)”.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func deleteStandingWatcher(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteProactiveTrigger(id: id)
            proactiveTriggers.removeAll { $0.id == id }
            cognitiveOverview = try? await api.getCognitiveOverview()
            banner = Banner(level: .info, text: "Removed watcher.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func updateDailyAutoRunCap(_ cap: Int) async {
        guard let api = server.api else { return }
        do {
            _ = try await api.setDailyInitiativeCap(max(0, min(500, cap)))
            cognitiveOverview = try? await api.getCognitiveOverview()
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    @discardableResult
    func startMultiAgentTeamRun(
        profileId: String?,
        profileIds: [String] = [],
        topology: String = OrchestrationTopologyChoice.hierarchicalDag.rawValue,
        goal: String,
        url: String?,
        doneCriteria: String?,
        executeBrowser: Bool,
        headless: Bool? = nil,
        awaitBrowser: Bool = true,
        maxIterations: Int = 3,
        maxSteps: Int? = nil,
        maxTokens: Int = 24000
    ) async -> OrchestrationRunModel? {
        guard let api = server.api else { return nil }
        do {
            let cleanUrl = url?.trimmingCharacters(in: .whitespacesAndNewlines)
            let cleanCriteria = doneCriteria?.trimmingCharacters(in: .whitespacesAndNewlines)
            let detail = try await api.startOrchestration(
                OrchestrateRequestModel(
                    profileId: profileId,
                    profileIds: profileIds.isEmpty ? nil : profileIds,
                    topology: topology,
                    goal: goal,
                    url: cleanUrl?.isEmpty == true ? nil : cleanUrl,
                    doneCriteria: cleanCriteria?.isEmpty == true ? nil : cleanCriteria,
                    maxIterations: max(1, min(maxIterations, 12)),
                    maxSteps: maxSteps.map { max(1, min($0, 200)) },
                    maxTokens: max(2048, min(maxTokens, 500_000)),
                    executeBrowser: executeBrowser,
                    headless: headless,
                    awaitBrowser: executeBrowser ? awaitBrowser : nil,
                    background: true
                )
            )
            orchestrationRuns = (try? await api.listOrchestrationRuns()) ?? [detail.run]
            banner = Banner(level: .success, text: "Started Multi-Agent Team Run.")
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(2))
                guard let self, let refreshedApi = self.server.api else { return }
                self.orchestrationRuns = (try? await refreshedApi.listOrchestrationRuns()) ?? self.orchestrationRuns
            }
            return detail.run
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
            return nil
        }
    }

    func steerMultiAgentRun(id: String, note: String) async -> OrchestrationDetailModel? {
        guard let api = server.api else { return nil }
        let trimmed = note.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        do {
            let detail = try await api.steerOrchestration(id: id, note: trimmed)
            orchestrationRuns = (try? await api.listOrchestrationRuns()) ?? orchestrationRuns
            agentActivityLogs = (try? await api.listAgentActivity(limit: 120)) ?? agentActivityLogs
            banner = Banner(level: .success, text: "Injected live directive onto Team Blackboard.")
            return detail
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
            return nil
        }
    }

    func deleteMultiAgentRun(id: String) async {
        guard let api = server.api else { return }
        do {
            try await api.deleteOrchestration(id: id)
            orchestrationRuns.removeAll { $0.id == id }
            agentActivityLogs = (try? await api.listAgentActivity(limit: 120)) ?? agentActivityLogs
            banner = Banner(level: .info, text: "Deleted Multi-Agent Team Run.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func cancelMultiAgentRun(id: String) async {
        guard let api = server.api else { return }
        do {
            _ = try await api.cancelOrchestration(id: id)
            orchestrationRuns = (try? await api.listOrchestrationRuns()) ?? orchestrationRuns
            agentActivityLogs = (try? await api.listAgentActivity(limit: 120)) ?? agentActivityLogs
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func fetchOrchestrationDetail(id: String) async -> OrchestrationDetailModel? {
        guard let api = server.api else { return nil }
        return try? await api.getOrchestrationDetail(id: id)
    }

    func fetchScheduleRuns(id: String) async -> [ScheduleRunEntryModel] {
        guard let api = server.api else { return [] }
        return (try? await api.listScheduleRuns(id: id)) ?? []
    }

    func refreshAgentActivityLogs() async {
        guard let api = server.api else { return }
        if let activity = try? await api.listAgentActivity(limit: 120) {
            agentActivityLogs = activity
        }
    }

    func fireStandingWatcherNow(id: String) async {
        guard let api = server.api else { return }
        do {
            let reply = try await api.fireProactiveTriggerNow(id: id)
            proactiveTriggers = (try? await api.listProactiveTriggers()) ?? proactiveTriggers
            cognitiveOverview = try? await api.getCognitiveOverview()
            agentActivityLogs = (try? await api.listAgentActivity(limit: 120)) ?? agentActivityLogs
            await syncAgentTasksFromServer()
            banner = Banner(
                level: reply.blockedByBudget ? .failure : .success,
                text: reply.message
            )
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    private func performTaskControl(
        id: String,
        _ work: (APIClient) async throws -> AgentTaskView
    ) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let updated = try await work(api)
            replaceAgentTask(updated)
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }
}
