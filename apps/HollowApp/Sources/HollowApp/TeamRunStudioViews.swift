//
//  TeamRunStudioViews.swift
//  Hollow
//
//  Studio launcher, starter templates, visual specialist pipeline strip, and seed config
//  for Multi-Agent Team Runs.
//

import SwiftUI

struct TeamRunSeedConfig: Equatable, Identifiable {
    let id = UUID()
    var goal: String
    var url: String = ""
    var doneCriteria: String = ""
    var topology: OrchestrationTopologyChoice = .hierarchicalDag
    var profileId: String? = nil
    var profileIds: [String] = []
    var executeBrowser: Bool = true
    var headlessBrowser: Bool = false
    var awaitBrowser: Bool = true
    var maxIterations: Int = 3
    var maxSteps: Int = 24
    var maxTokens: Int = 24000
}

struct TeamRunStarterTemplate: Identifiable {
    let id: String
    let title: String
    let badge: String
    let icon: String
    let seed: TeamRunSeedConfig

    static let presets: [TeamRunStarterTemplate] = [
        TeamRunStarterTemplate(
            id: "research_verify_browser",
            title: "Verify Site Claims & Pricing",
            badge: "Pipeline DAG",
            icon: "checkmark.shield",
            seed: TeamRunSeedConfig(
                goal: "Inspect the target page, extract tier pricing and refund policy claims, verify them in the live browser, and audit consistency.",
                url: "",
                doneCriteria: "Extracted tier prices and refund terms verified with live browser evidence and zero blockers.",
                topology: .hierarchicalDag,
                executeBrowser: true,
                awaitBrowser: true,
                maxIterations: 3,
                maxSteps: 24,
                maxTokens: 24000
            )
        ),
        TeamRunStarterTemplate(
            id: "parallel_matrix",
            title: "Cross-Profile Geo & Price Matrix",
            badge: "Parallel Profiles",
            icon: "rectangle.split.3x1",
            seed: TeamRunSeedConfig(
                goal: "Open the target URL across multiple browser profiles in parallel, capture observed prices, currency, and availability per profile, and synthesize a comparison matrix.",
                url: "",
                doneCriteria: "Disjoint per-profile observations recorded on blackboard and synthesized by Arbiter.",
                topology: .parallelProfiles,
                executeBrowser: true,
                awaitBrowser: true,
                maxIterations: 2,
                maxSteps: 24,
                maxTokens: 48000
            )
        ),
        TeamRunStarterTemplate(
            id: "adversarial_audit",
            title: "Adversarial Contract & Risk Audit",
            badge: "Adversarial Debate",
            icon: "scale.3d",
            seed: TeamRunSeedConfig(
                goal: "Produce two blinded independent risk & accuracy assessments, challenge shared assumptions as Devil's Advocate, and synthesize a final Arbiter verdict.",
                url: "",
                doneCriteria: "Blinded Evaluator A & B claims audited by Devil's Advocate Critic and adjudicated by Arbiter.",
                topology: .adversarialDebate,
                executeBrowser: false,
                awaitBrowser: true,
                maxIterations: 2,
                maxSteps: 24,
                maxTokens: 32000
            )
        ),
        TeamRunStarterTemplate(
            id: "fast_check",
            title: "Fast Research & Spot Check",
            badge: "Research & Verify",
            icon: "bolt.shield",
            seed: TeamRunSeedConfig(
                goal: "Rapidly gather key facts from memory/skills and target context, then verify directly against done criteria with minimal token spend.",
                url: "",
                doneCriteria: "Primary facts confirmed cleanly with low token budget.",
                topology: .researchVerify,
                executeBrowser: false,
                awaitBrowser: true,
                maxIterations: 2,
                maxSteps: 16,
                maxTokens: 12000
            )
        ),
    ]
}

// MARK: - Visual Specialist Pipeline Strip

struct TeamRunPipelineStrip: View {
    let run: OrchestrationRunModel
    var compact: Bool = false

    private var stageNodes: [PlanSubtaskNodeModel] {
        if !run.planDag.isEmpty {
            return run.planDag
        }
        return [
            PlanSubtaskNodeModel(id: "subtask_research", title: "Research", status: "pending", assignedRole: "researcher"),
            PlanSubtaskNodeModel(id: "subtask_build", title: "Build", status: "pending", assignedRole: "builder"),
            PlanSubtaskNodeModel(id: "subtask_operate", title: "Operate", status: "pending", assignedRole: "operator"),
            PlanSubtaskNodeModel(id: "subtask_critique", title: "Critique", status: "pending", assignedRole: "critic"),
        ]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(Array(stageNodes.enumerated()), id: \.element.id) { idx, node in
                        if idx > 0 {
                            Image(systemName: "chevron.right")
                                .font(.system(size: 9, weight: .bold))
                                .foregroundStyle(Palette.textFaint)
                        }
                        stagePill(node)
                    }
                }
            }

            HStack(spacing: 10) {
                let tokenRatio = min(1.0, Double(run.tokensUsed) / Double(max(1, run.maxTokens)))
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Palette.inset)
                        Capsule()
                            .fill(tokenRatio > 0.85 ? Palette.starting : Palette.accent)
                            .frame(width: max(4, geo.size.width * tokenRatio))
                    }
                }
                .frame(height: 5)

                Text("\(run.tokensUsed)/\(run.maxTokens) tok")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
            }
        }
    }

    private func stagePill(_ node: PlanSubtaskNodeModel) -> some View {
        let role = (node.assignedRole ?? "worker").lowercased()
        let tint = stageColor(node.status, role: role)
        return HStack(spacing: 5) {
            StatusDot(color: tint, size: compact ? 5.5 : 6.5, glow: node.status == "running")
            Text(shortStageLabel(node: node, role: role))
                .font(.system(size: compact ? 10.5 : 11.5, weight: .semibold))
                .foregroundStyle(node.status == "pending" ? Palette.textDim : Palette.text)
        }
        .padding(.horizontal, compact ? 7 : 9)
        .padding(.vertical, compact ? 3.5 : 5)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(tint.opacity(node.status == "pending" ? 0.08 : 0.16))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .stroke(tint.opacity(node.status == "running" ? 0.65 : 0.25), lineWidth: 1)
        )
    }

    private func shortStageLabel(node: PlanSubtaskNodeModel, role: String) -> String {
        if node.id.hasPrefix("subtask_operate_") {
            let suffix = node.id.replacingOccurrences(of: "subtask_operate_", with: "")
            return "Op:\(suffix.prefix(4))"
        }
        switch node.id {
        case "subtask_blinded_a": return "Eval A"
        case "subtask_blinded_b": return "Eval B"
        case "subtask_devils_advocate": return "Devil's Adv."
        case "subtask_arbiter_verdict", "subtask_arbiter_matrix": return "Arbiter"
        default: return role.capitalized
        }
    }

    private func stageColor(_ status: String, role: String) -> Color {
        switch status {
        case "done": return Palette.live
        case "running": return Palette.accent
        case "blocked", "failed": return Palette.failed
        default:
            return role == "arbiter" ? Palette.starting : Palette.textDim
        }
    }
}

// MARK: - Studio Team Run Launcher Sheet

struct TeamRunLauncherSheet: View {
    @Bindable var model: AppModel
    let initialSeed: TeamRunSeedConfig?
    let onLaunched: (OrchestrationRunModel, Bool) -> Void
    let onDismiss: () -> Void

    @State private var goal: String = ""
    @State private var url: String = ""
    @State private var doneCriteria: String = ""
    @State private var topology: OrchestrationTopologyChoice = .hierarchicalDag
    @State private var selectedProfileId: String? = nil
    @State private var selectedProfileIds: Set<String> = []
    @State private var executeBrowser: Bool = true
    @State private var headlessBrowser: Bool = UserDefaults.standard.bool(forKey: HollowPrefs.agentHeadless)
    @State private var awaitBrowser: Bool = true
    @State private var maxIterations: Int = 3
    @State private var maxSteps: Int = 24
    @State private var maxTokens: Int = 24000
    @State private var openWorkbenchOnStart: Bool = true
    @State private var isSubmitting: Bool = false

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            sheetHeader
            HairlineDivider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    templatesSection
                    topologySection
                    goalSection
                    profileTargetSection
                    executionBudgetSection
                }
                .padding(20)
            }

            HairlineDivider()
            sheetFooter
        }
        .frame(minWidth: 640, idealWidth: 680, minHeight: 560, idealHeight: 650)
        .background(Palette.surface)
        .onAppear { applyInitialSeed() }
    }

    private var sheetHeader: some View {
        HStack(spacing: 12) {
            Image(systemName: "person.3.sequence.fill")
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Palette.accent)
            VStack(alignment: .leading, spacing: 2) {
                Text("Launch Multi-Agent Team Studio")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text("Select an orchestration topology, bind browser profiles, and set an economic token budget.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
            Spacer()
            Button("Close", action: onDismiss)
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private var templatesSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Quick-Start Templates")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(TeamRunStarterTemplate.presets) { preset in
                        Button {
                            applySeed(preset.seed)
                        } label: {
                            HStack(spacing: 7) {
                                Image(systemName: preset.icon)
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(Palette.accent)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(preset.title)
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(Palette.text)
                                    Text(preset.badge)
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(Palette.textDim)
                                }
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .stroke(Palette.stroke, lineWidth: 1)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private var topologySection: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Orchestration Topology")
            LazyVGrid(columns: columns, spacing: 10) {
                ForEach(OrchestrationTopologyChoice.allCases) { item in
                    let isSelected = topology == item
                    Button {
                        topology = item
                        if item == .parallelProfiles && selectedProfileIds.isEmpty {
                            selectedProfileIds = Set(model.profiles.prefix(2).map(\.id))
                        }
                    } label: {
                        VStack(alignment: .leading, spacing: 5) {
                            HStack(spacing: 6) {
                                Image(systemName: item.icon)
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                                Text(item.title)
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                Spacer()
                                if isSelected {
                                    Image(systemName: "checkmark.circle.fill")
                                        .foregroundStyle(Palette.accent)
                                }
                            }
                            Text(item.subtitle)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .multilineTextAlignment(.leading)
                                .lineLimit(2)
                            Text(item.roleSummary)
                                .font(Typo.monoSmall)
                                .foregroundStyle(isSelected ? Palette.accent : Palette.textFaint)
                                .lineLimit(1)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .fill(isSelected ? Palette.accent.opacity(0.11) : Palette.inset)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .stroke(isSelected ? Palette.accent.opacity(0.7) : Palette.stroke, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var goalSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Mission Goal & Done Criteria")
            VStack(alignment: .leading, spacing: 4) {
                Text("Goal")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                TextField("e.g. Compare Pro vs Enterprise pricing and verify refund terms", text: $goal, axis: .vertical)
                    .lineLimit(2...4)
                    .textFieldStyle(.roundedBorder)
            }
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Starting URL (optional)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    TextField("https://example.com", text: $url)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("Done Criteria (optional)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    TextField("Verified claims on blackboard with zero blockers", text: $doneCriteria)
                        .textFieldStyle(.roundedBorder)
                }
            }
        }
    }

    @ViewBuilder
    private var profileTargetSection: some View {
        if !model.profiles.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    SectionLabel(
                        text: topology == .parallelProfiles ? "Parallel Profile Targets (Disjoint Partitions)" : "Browser Profile Target",
                        trailing: topology == .parallelProfiles ? "\(selectedProfileIds.count) selected" : nil
                    )
                    Spacer()
                    if topology == .parallelProfiles {
                        Button("Select All") {
                            selectedProfileIds = Set(model.profiles.map(\.id))
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                    }
                }

                if topology == .parallelProfiles {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(model.profiles) { p in
                                let picked = selectedProfileIds.contains(p.id)
                                Button {
                                    if picked {
                                        selectedProfileIds.remove(p.id)
                                    } else {
                                        selectedProfileIds.insert(p.id)
                                    }
                                } label: {
                                    HStack(spacing: 6) {
                                        Image(systemName: picked ? "checkmark.square.fill" : "square")
                                            .foregroundStyle(picked ? Palette.accent : Palette.textDim)
                                        Text(p.name)
                                            .font(.system(size: 12.5, weight: picked ? .semibold : .regular))
                                            .foregroundStyle(Palette.text)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(picked ? Palette.accent.opacity(0.14) : Palette.inset))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                                            .stroke(picked ? Palette.accent.opacity(0.6) : Palette.stroke, lineWidth: 1)
                                    )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                } else {
                    Picker("Profile", selection: $selectedProfileId) {
                        Text("Reasoning only (no profile)").tag(String?.none)
                        ForEach(model.profiles) { p in
                            Text(p.name).tag(String?.some(p.id))
                        }
                    }
                    .pickerStyle(.menu)
                }
            }
        }
    }

    private var executionBudgetSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Execution & Economic Budgets")
            Toggle("Execute live browser Operator actions on bound profile(s)", isOn: $executeBrowser)
                .font(Typo.small)
                .foregroundStyle(Palette.text)

            if executeBrowser {
                Toggle("Await live browser completion before Critic & Arbiter review", isOn: $awaitBrowser)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                Toggle("Run browser Operator headlessly in background", isOn: $headlessBrowser)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            Toggle("Open Live Team Workbench immediately after launch", isOn: $openWorkbenchOnStart)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)

            HStack(spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Specialist rounds")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    Picker("Rounds", selection: $maxIterations) {
                        ForEach([1, 2, 3, 5, 8, 12], id: \.self) { n in
                            Text("\(n) round\(n == 1 ? "" : "s")").tag(n)
                        }
                    }
                    .labelsHidden()
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("Token budget")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                    HStack(spacing: 6) {
                        ForEach([12000, 24000, 48000, 96000], id: \.self) { tok in
                            let sel = maxTokens == tok
                            Button("\(tok / 1000)k") {
                                maxTokens = tok
                            }
                            .buttonStyle(SlabButtonStyle(tint: sel ? Palette.accent : Palette.textDim, filled: sel, compact: true))
                        }
                    }
                }

                if executeBrowser {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Step limit")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Picker("Steps", selection: $maxSteps) {
                            ForEach([12, 24, 40, 75, 120, 200], id: \.self) { n in
                                Text("\(n) steps").tag(n)
                            }
                        }
                        .labelsHidden()
                    }
                }
            }
        }
    }

    private var sheetFooter: some View {
        HStack {
            Text(topology.roleSummary)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textFaint)
            Spacer()
            Button("Cancel", action: onDismiss)
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
            Button {
                launchRun()
            } label: {
                Label(isSubmitting ? "Launching…" : "Launch Team Run", systemImage: "play.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            .disabled(isSubmitting || goal.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private func applyInitialSeed() {
        if let initialSeed {
            applySeed(initialSeed)
        } else {
            selectedProfileId = model.selectedProfileId ?? model.profiles.first?.id
            selectedProfileIds = Set(model.profiles.prefix(2).map(\.id))
        }
    }

    private func applySeed(_ seed: TeamRunSeedConfig) {
        goal = seed.goal
        url = seed.url
        doneCriteria = seed.doneCriteria
        topology = seed.topology
        executeBrowser = seed.executeBrowser
        headlessBrowser = seed.headlessBrowser
        awaitBrowser = seed.awaitBrowser
        maxIterations = seed.maxIterations
        maxSteps = seed.maxSteps
        maxTokens = seed.maxTokens
        if let pid = seed.profileId {
            selectedProfileId = pid
        } else if selectedProfileId == nil {
            selectedProfileId = model.selectedProfileId ?? model.profiles.first?.id
        }
        if !seed.profileIds.isEmpty {
            selectedProfileIds = Set(seed.profileIds)
        } else if selectedProfileIds.isEmpty {
            selectedProfileIds = Set(model.profiles.prefix(2).map(\.id))
        }
    }

    private func launchRun() {
        let trimmedGoal = goal.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedGoal.isEmpty else { return }
        let trimmedUrl = url.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedCriteria = doneCriteria.trimmingCharacters(in: .whitespacesAndNewlines)
        let multiIds = topology == .parallelProfiles ? Array(selectedProfileIds).sorted() : []
        let primaryPid = topology == .parallelProfiles ? multiIds.first : selectedProfileId
        let openAfter = openWorkbenchOnStart
        isSubmitting = true
        Task {
            defer { isSubmitting = false }
            if let started = await model.startMultiAgentTeamRun(
                profileId: primaryPid,
                profileIds: multiIds,
                topology: topology.rawValue,
                goal: trimmedGoal,
                url: trimmedUrl.isEmpty ? nil : trimmedUrl,
                doneCriteria: trimmedCriteria.isEmpty ? nil : trimmedCriteria,
                executeBrowser: executeBrowser,
                headless: (executeBrowser && headlessBrowser) ? true : nil,
                awaitBrowser: awaitBrowser,
                maxIterations: maxIterations,
                maxSteps: executeBrowser ? maxSteps : nil,
                maxTokens: maxTokens
            ) {
                onLaunched(started, openAfter)
            }
        }
    }
}
