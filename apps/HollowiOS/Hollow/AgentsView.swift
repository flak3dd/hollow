import SwiftUI

struct AgentsView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var showNew = false
    @State private var scope: Scope = .all
    @State private var checkedFillFields: [String: Set<String>] = [:]
    @State private var fillError: String?
    @State private var fillNotice: String?

    enum Scope: String, CaseIterable, Identifiable {
        case all = "All", live = "Live", finished = "Finished"
        var id: String { rawValue }
    }

    private var visible: [AgentTaskView] {
        switch scope {
        case .all: store.tasks
        case .live: store.tasks.filter(\.isLive)
        case .finished: store.tasks.filter { !$0.isLive }
        }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    SampleBanner()
                    header
                    if let fillError {
                        ErrorBanner(message: fillError) { self.fillError = nil }
                    }
                    if let fillNotice {
                        HStack(spacing: 8) {
                            Image(systemName: "checkmark.shield.fill").foregroundStyle(Palette.live)
                            Text(fillNotice).font(Typo.small).foregroundStyle(Palette.text)
                        }
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.live.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    }
                    ForEach(store.pendingFillApprovals) { approval in
                        pendingFillCard(approval)
                    }
                    Picker("Scope", selection: $scope.animation(.snappy)) {
                        ForEach(Scope.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)

                    if visible.isEmpty {
                        EmptyStateView(icon: "sparkles", title: scope == .live ? "No agents running" : "No tasks yet",
                                       message: "Describe a job in plain words. The agent drives a profile's browser and reports back.")
                            .card(padding: 0)
                    } else {
                        LazyVStack(spacing: 10) {
                            ForEach(visible) { t in
                                NavigationLink(value: TaskRoute(id: t.id)) { TaskCard(task: t) }
                                    .buttonStyle(PressableStyle())
                            }
                        }
                    }
                }
                .padding(.horizontal, 18)
                .padding(.bottom, 28)
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
            }
            .background(HollowBackdrop())
            .navigationTitle("Agents")
            .refreshable { await store.refresh() }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showNew = true } label: { Label("New task", systemImage: "plus") }
                        .disabled(store.profiles.isEmpty)
                }
            }
            .navigationDestination(for: TaskRoute.self) { TaskDetailView(taskId: $0.id) }
            .navigationDestination(for: ProfileRoute.self) { ProfileDetailView(profileId: $0.id) }
            .sheet(isPresented: $showNew) { NewTaskSheet(profileId: nil) }
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            MetricTile(label: "Running", value: "\(store.liveTaskCount)", icon: "sparkles", tint: Palette.accent)
            MetricTile(
                label: "Needs you",
                value: "\(store.tasks.filter { $0.state == "awaiting_human" }.count + store.pendingFillApprovals.count)",
                icon: "hand.raised.fill",
                tint: Palette.starting
            )
            MetricTile(label: "Done", value: "\(store.tasks.filter { $0.state == "done" }.count)", icon: "checkmark", tint: Palette.live)
        }
    }

    private func selectedFieldSet(for approval: PendingFillApproval) -> Set<String> {
        if let existing = checkedFillFields[approval.id] { return existing }
        return Set(approval.fields.filter(\.selectedByDefault).map(\.fieldKey))
    }

    private func pendingFillCard(_ approval: PendingFillApproval) -> some View {
        let selected = selectedFieldSet(for: approval)
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label("ENCRYPTED FILL · NEVER SUBMITS", systemImage: approval.presetKind == "card" ? "creditcard.fill" : "person.text.rectangle.fill")
                    .font(Typo.label)
                    .foregroundStyle(Palette.starting)
                Spacer()
                if let total = approval.visibleTotal, !total.isEmpty {
                    PillBadge(text: total, tint: Palette.live, filled: true)
                }
            }
            Text(approval.presetLabel)
                .font(Typo.headline)
                .foregroundStyle(Palette.text)
            Text("\(approval.presetSummary) · \(approval.origin)")
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(2)
            fillGuardrailsView(approval.guardrails)
            fillFieldTogglesView(approval, selected: selected)
            fillButtonsView(approval, selected: selected)
        }
        .card()
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(Palette.starting.opacity(0.6), lineWidth: 1.5)
        )
    }

    @ViewBuilder
    private func fillGuardrailsView(_ guardrails: [AutofillGuardrail]) -> some View {
        if !guardrails.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(guardrails) { g in
                    let tint = g.severity == "block" ? Palette.failed : (g.severity == "warning" ? Palette.starting : Palette.live)
                    HStack(spacing: 6) {
                        Image(systemName: g.severity == "block" ? "xmark.shield.fill" : "checkmark.shield.fill")
                            .font(.caption2)
                            .foregroundStyle(tint)
                        Text(g.message).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                    }
                }
            }
        }
    }

    private func fillFieldTogglesView(_ approval: PendingFillApproval, selected: Set<String>) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(approval.fields) { field in
                Toggle(isOn: Binding(
                    get: { selected.contains(field.fieldKey) },
                    set: { on in
                        var next = selected
                        if on { next.insert(field.fieldKey) } else { next.remove(field.fieldKey) }
                        checkedFillFields[approval.id] = next
                    }
                )) {
                    HStack(spacing: 6) {
                        Text(field.label).font(Typo.small).foregroundStyle(Palette.text)
                        if let preview = field.maskedPreview, !preview.isEmpty {
                            Text(preview).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        }
                    }
                }
                .tint(Palette.accent)
            }
        }
    }

    private func fillButtonsView(_ approval: PendingFillApproval, selected: Set<String>) -> some View {
        HStack(spacing: 10) {
            Button {
                let chosen = Array(selected)
                Task {
                    do {
                        let res = try await store.approvePendingFill(approval, selectedFields: chosen)
                        fillError = nil
                        fillNotice = res.postCardClickFrozen
                            ? "Filled \(approval.presetLabel). Non-submit freeze active — review and submit on desktop."
                            : "Filled \(approval.presetLabel) (\(res.fieldsFilled.count) field(s))."
                        UINotificationFeedbackGenerator().notificationOccurred(.success)
                    } catch {
                        fillError = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
                    }
                }
            } label: {
                Label("Face ID Approve Fill", systemImage: "faceid")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, fullWidth: true))
            .disabled(approval.hardBlocked || selected.isEmpty)

            Button {
                Task {
                    do {
                        try await store.rejectPendingFill(approval)
                        fillNotice = "Declined fill for \(approval.presetLabel)."
                    } catch {
                        fillError = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
                    }
                }
            } label: {
                Text("Reject")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
        }
    }
}

func taskColor(_ state: String) -> Color {
    switch state {
    case "done": Palette.live
    case "failed": Palette.failed
    case "cancelled", "detached": Palette.textTertiary
    case "awaiting_human": Palette.starting
    default: Palette.accent
    }
}

struct TaskCard: View {
    @Environment(WorkspaceStore.self) private var store
    let task: AgentTaskView

    var body: some View {
        let tint = taskColor(task.state)
        let profile = store.profile(task.profileId)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                StatusDot(color: tint, pulsing: task.isLive, size: 7)
                    .id(task.state)
                Text(task.stateLabel.uppercased())
                    .font(Typo.label).tracking(1).foregroundStyle(tint)
                Spacer()
                Text(WorkspaceStore.relative(task.updatedAt))
                    .font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
            }
            Text(task.task)
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.leading)
                .lineLimit(3)
            HStack(spacing: 8) {
                if let profile {
                    ProfileLamp(name: profile.name, color: profile.color, size: 18)
                    Text(profile.name).font(Typo.caption).foregroundStyle(Palette.textSecondary)
                }
                Spacer()
                Text("\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                    .font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
            }
            if task.isLive {
                ProgressView(value: min(Double(task.steps.count) / 6.0, 0.95))
                    .tint(tint)
                    .animation(.smooth, value: task.steps.count)
            }
        }
        .card(padding: 14)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 2).fill(tint).frame(width: 3).padding(.vertical, 14)
        }
    }
}

struct TaskDetailView: View {
    @Environment(WorkspaceStore.self) private var store
    let taskId: String
    @State private var note = ""
    @State private var steerText = ""
    @State private var showViewport = false
    @State private var working = false
    @State private var error: String?

    var body: some View {
        Group {
            if let task = store.tasks.first(where: { $0.id == taskId }) {
                content(task)
            } else {
                EmptyStateView(icon: "questionmark.circle", title: "Task not found", message: "It may have been cleared on the server.")
            }
        }
        .background(HollowBackdrop())
        .navigationTitle("Task")
        .navigationBarTitleDisplayMode(.inline)
        .task { await store.reloadTask(id: taskId) }
    }

    private func content(_ task: AgentTaskView) -> some View {
        let tint = taskColor(task.state)
        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SampleBanner()
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 6) {
                        StatusDot(color: tint, pulsing: task.isLive).id(task.state)
                        Text(task.stateLabel.uppercased()).font(Typo.label).tracking(1.2).foregroundStyle(tint)
                        Spacer()
                        Text(task.id).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary).lineLimit(1)
                    }
                    Text(task.task).font(Typo.headline).foregroundStyle(Palette.text)
                    if let p = store.profile(task.profileId) {
                        NavigationLink(value: ProfileRoute(id: p.id)) {
                            HStack(spacing: 8) {
                                ProfileLamp(name: p.name, color: p.color, live: store.isLive(p.id), size: 22)
                                Text(p.name).font(Typo.small.weight(.medium)).foregroundStyle(Palette.textSecondary)
                                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.textTertiary)
                            }
                        }
                        .buttonStyle(.plain)
                    }
                    FactRow(label: "Started", value: WorkspaceStore.relative(task.createdAt))
                }
                .card()

                if let error { ErrorBanner(message: error) { self.error = nil } }

                if let result = task.result {
                    outcome(title: "Result", text: result, icon: "checkmark.seal.fill", tint: Palette.live)
                }
                if let err = task.error {
                    outcome(title: "Error", text: err, icon: "xmark.octagon.fill", tint: Palette.failed)
                }

                if task.isLive && !task.canResume {
                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Live Co-Pilot Steer")
                        HStack(spacing: 8) {
                            TextField("Send mid-run instruction to Mac agent…", text: $steerText)
                                .font(Typo.small)
                                .padding(10)
                                .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                            Button {
                                let msg = steerText
                                steerText = ""
                                act { try await store.nudgeTask(id: task.id, message: msg) }
                            } label: {
                                Label("Steer", systemImage: "paperplane.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            .disabled(working || steerText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                        HStack(spacing: 8) {
                            Button {
                                act { try await store.yieldTask(id: task.id) }
                            } label: {
                                Label("Pause & Take Over", systemImage: "hand.raised.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting, compact: true))
                            .disabled(working)

                            if store.isLive(task.profileId) {
                                Button {
                                    showViewport = true
                                } label: {
                                    Label("View Mac Screen", systemImage: "macwindow")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                        }
                    }
                    .card()
                }

                if task.canResume {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            SectionLabel(text: "Your turn")
                            Spacer()
                            if store.isLive(task.profileId) {
                                Button {
                                    showViewport = true
                                } label: {
                                    Label("Mac Screen", systemImage: "macwindow")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                        }
                        Text("The agent paused for a person. Review on your Mac (or tap Mac Screen), then resume.")
                            .font(Typo.small).foregroundStyle(Palette.textSecondary)
                        TextField("Note for the agent (optional)", text: $note, axis: .vertical)
                            .font(Typo.body)
                            .padding(12)
                            .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        Button { act { try await store.resumeTask(id: task.id, note: note.isEmpty ? nil : note) } } label: {
                            Label("Resume", systemImage: "play.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true, fullWidth: true))
                    }
                    .card()
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Steps", trailing: "\(task.steps.count)")
                    if task.steps.isEmpty {
                        Text(task.isLive ? "Waiting for the first step…" : "No steps recorded.")
                            .font(Typo.small).foregroundStyle(Palette.textTertiary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .card()
                    } else {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(task.steps, id: \.index) { step in
                                StepRow(step: step, isLast: step.index == task.steps.last?.index, live: task.isLive)
                            }
                        }
                        .card(padding: 14)
                    }
                }

                if task.isLive {
                    Button(role: .destructive) { act { try await store.cancelTask(id: task.id) } } label: {
                        Label("Cancel task", systemImage: "stop.circle")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed, fullWidth: true))
                    .disabled(working)
                }
            }
            .padding(.horizontal, 18)
            .padding(.bottom, 28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .sheet(isPresented: $showViewport) {
            ViewportPreviewSheet(
                profileId: task.profileId,
                profileName: store.profile(task.profileId)?.name ?? "Profile"
            )
        }
    }

    private func outcome(title: String, text: String, icon: String, tint: Color) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon).foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 4) {
                Text(title.uppercased()).font(Typo.label).tracking(1).foregroundStyle(tint)
                Text(text).font(Typo.body).foregroundStyle(Palette.text).textSelection(.enabled)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(tint.opacity(0.3)))
    }

    private func act(_ op: @escaping () async throws -> Void) {
        working = true
        Task {
            do { try await op(); UINotificationFeedbackGenerator().notificationOccurred(.success) }
            catch { self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription }
            working = false
        }
    }
}

struct StepRow: View {
    let step: AgentStep
    let isLast: Bool
    let live: Bool

    private var icon: String {
        switch step.action.action {
        case "navigate": "arrow.up.forward.square"
        case "click": "cursorarrow.click"
        case "type", "fill": "keyboard"
        case "scroll": "arrow.up.and.down"
        case "snapshot": "viewfinder"
        case "extract": "text.viewfinder"
        case "pause", "ask_human": "hand.raised"
        case "evaluate": "function"
        default: "circle.fill"
        }
    }

    private var detail: String? {
        step.action.url ?? step.action.reference ?? step.action.value ?? step.action.reason ?? step.action.thought
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(spacing: 0) {
                Image(systemName: icon)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(isLast && live ? Palette.accent : Palette.textSecondary)
                    .frame(width: 28, height: 28)
                    .background(Circle().fill(isLast && live ? Palette.accent.opacity(0.16) : Palette.elevated))
                if !isLast {
                    Rectangle().fill(Palette.stroke).frame(width: 1.5).frame(maxHeight: .infinity)
                }
            }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(step.action.action).font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.text)
                    Spacer()
                    Text("#\(step.index + 1)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                }
                if let detail { Text(detail).font(Typo.monoSmall).foregroundStyle(Palette.textSecondary).lineLimit(2) }
                Text(step.outcome).font(Typo.caption).foregroundStyle(Palette.textTertiary)
            }
            .padding(.bottom, isLast ? 0 : 16)
        }
        .transition(.opacity.combined(with: .move(edge: .bottom)))
    }
}

/// Agent pane inside a profile: composer plus this profile's tasks.
struct ProfileAgentPane: View {
    @Environment(WorkspaceStore.self) private var store
    let profileId: String
    @State private var showNew = false

    var body: some View {
        let tasks = store.tasks(for: profileId)
        VStack(alignment: .leading, spacing: 14) {
            Button { showNew = true } label: {
                HStack(spacing: 12) {
                    Image(systemName: "sparkles")
                        .font(.body.weight(.semibold))
                        .foregroundStyle(Palette.accent)
                        .frame(width: 40, height: 40)
                        .background(Palette.accent.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Let an agent use this profile").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text("Describe the job in plain words.").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                    }
                    Spacer()
                    Image(systemName: "plus.circle.fill").font(.title3).foregroundStyle(Palette.accent)
                }
                .card(padding: 14)
            }
            .buttonStyle(PressableStyle())

            SectionLabel(text: "Tasks", trailing: "\(tasks.count)")
            if tasks.isEmpty {
                Text("No tasks for this profile yet.")
                    .font(Typo.small).foregroundStyle(Palette.textTertiary)
            } else {
                ForEach(tasks) { t in
                    NavigationLink(value: TaskRoute(id: t.id)) { TaskCard(task: t) }
                        .buttonStyle(PressableStyle())
                }
            }
        }
        .sheet(isPresented: $showNew) { NewTaskSheet(profileId: profileId) }
    }
}

struct NewTaskSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profileId: String?

    @State private var selectedProfile: String = ""
    @State private var task = ""
    @State private var url = ""
    @State private var maxSteps = 25
    @State private var working = false
    @State private var error: String?
    @FocusState private var focused: Bool

    private let examples = [
        "Open news.ycombinator.com and list the top five stories.",
        "Check example.com/pricing and summarise the plans.",
        "Search for 'standing desk' and note the three cheapest results.",
    ]

    var body: some View {
        NavigationStack {
            Form {
                if store.isSample {
                    Section { SampleBanner() }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                Section("Profile") {
                    Picker("Profile", selection: $selectedProfile) {
                        ForEach(store.profiles) { p in Text(p.name).tag(p.id) }
                    }
                }
                Section {
                    TextField("What should the agent do?", text: $task, axis: .vertical)
                        .lineLimit(4...8)
                        .focused($focused)
                } header: {
                    Text("Task")
                } footer: {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(examples, id: \.self) { ex in
                                Button { task = ex } label: {
                                    Text(ex).font(Typo.caption).lineLimit(1)
                                        .padding(.horizontal, 10).padding(.vertical, 6)
                                        .background(Capsule().fill(Palette.raised))
                                        .overlay(Capsule().strokeBorder(Palette.stroke))
                                }
                                .buttonStyle(.plain)
                                .foregroundStyle(Palette.textSecondary)
                            }
                        }
                        .padding(.top, 6)
                    }
                }
                Section("Options") {
                    TextField("Start URL (optional)", text: $url)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .font(Typo.mono)
                    Stepper("Max steps: \(maxSteps)", value: $maxSteps, in: 5...100, step: 5)
                }
                if let error {
                    Section { ErrorBanner(message: error) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("New agent task")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working { ProgressView() } else {
                        Button("Start") { start() }
                            .fontWeight(.semibold)
                            .disabled(task.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || selectedProfile.isEmpty)
                    }
                }
            }
            .onAppear {
                selectedProfile = profileId ?? store.profiles.first?.id ?? ""
                focused = true
            }
        }
        .presentationDetents([.large])
    }

    private func start() {
        working = true
        error = nil
        let trimmedURL = url.trimmingCharacters(in: .whitespaces)
        let spec = AgentTaskSpec(task: task.trimmingCharacters(in: .whitespacesAndNewlines), url: trimmedURL.isEmpty ? nil : trimmedURL,
                                 maxSteps: maxSteps, credentials: [], idempotencyKey: UUID().uuidString)
        Task {
            do {
                try await store.startTask(profileId: selectedProfile, spec: spec)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
            } catch {
                self.error = (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
            }
            working = false
        }
    }
}
