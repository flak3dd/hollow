//
//  AgentWorkflowActions.swift
//  Hollow
//
//  Task-control, Plan Mode approval, Playbook routine creation, and Schedule helpers
//  for ProfileAgentDrawer, AgentRunView, and AgentsView.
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

    func approvePlanAndResumeTask(id: String, editedSteps: [String]?, operatorNote: String? = nil) async {
        let cleaned = editedSteps?
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        await performTaskControl(id: id) {
            try await $0.resumeTask(
                id: id,
                operatorNote: operatorNote,
                editedPlanSteps: (cleaned?.isEmpty == false) ? cleaned : nil
            )
        }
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

    /// Saves a natural-language goal as a Hybrid Playbook (`agent_step`) so it is
    /// exported into Grok Build's read-only `skills/<slug>/SKILL.md` workspace mount.
    func savePlaybookFromPrompt(name: String, prompt: String, description: String = "") async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let created = try await api.createPlaybook(
                PlaybookCreateInputModel(
                    name: name,
                    description: description.isEmpty ? "Saved prompt routine" : description,
                    steps: [PlaybookStepModel(step: "agent_step", goal: prompt)]
                )
            )
            if let playbooks = try? await api.listPlaybooks() {
                updateSavedPlaybooks(playbooks)
            }
            banner = Banner(level: .success, text: "Saved playbook “\(created.name)”.")
        } catch {
            banner = Banner(level: .failure, text: error.localizedDescription)
        }
    }

    /// Compiles a completed task's recorded browser trace into a 0-token Playbook (`POST /tasks/{id}/compile-playbook`),
    /// falling back to `savePlaybookFromPrompt` when the task only exists in archived history.
    func compileTaskToPlaybook(taskId: String, name: String, fallbackPrompt: String) async {
        guard let api = server.api else {
            banner = Banner(level: .failure, text: "hollow-api is not connected — start the server from the Server tab.")
            return
        }
        do {
            let compiled = try await api.compileTaskPlaybook(taskId: taskId, name: name)
            if let playbooks = try? await api.listPlaybooks() {
                updateSavedPlaybooks(playbooks)
            }
            let stepCount = compiled.steps?.count ?? 0
            banner = Banner(level: .success, text: "Compiled trace playbook “\(compiled.name)” (\(stepCount) step(s)).")
        } catch {
            await savePlaybookFromPrompt(name: name, prompt: fallbackPrompt)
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
