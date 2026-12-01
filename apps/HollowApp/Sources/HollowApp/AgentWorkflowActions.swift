//
//  AgentWorkflowActions.swift
//  Hollow
//
//  Task-control helpers for the Run view. Stored task list updates go through
//  `AppModel.replaceAgentTask` so this file can live beside the heavily
//  edited AppModel without rewriting it.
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

    func skipAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.skipTask(id: id) }
    }

    func continueAgentTask(id: String) async {
        await performTaskControl(id: id) { try await $0.continueTask(id: id) }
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
            banner = Banner(level: .success, text: "Saved recipe “\(saved.name)”.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func scheduleAgentTask(name: String, profileId: String, task: String, cronish: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let saved = try await api.createSchedule(
                AgentScheduleInput(name: name, profileId: profileId, task: task, cronish: cronish)
            )
            banner = Banner(level: .success, text: "Scheduled “\(saved.name ?? name)”.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    func loadTaskArtifact(id: String, name: String) async -> Data? {
        guard let api = server.api else { return nil }
        return try? await api.taskArtifact(id: id, name: name)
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
