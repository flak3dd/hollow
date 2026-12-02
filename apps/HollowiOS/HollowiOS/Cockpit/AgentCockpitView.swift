//
//  AgentCockpitView.swift
//  HollowiOS
//
//  Tab 2: Real-time Agent Cockpit with Face ID-gated `human_gate` approvals,
//  Live Steer prompt injection, Task Receipts, Fleet Batches, and remote
//  Viewport Takeover.
//

import HollowKit
import SwiftUI

struct AgentCockpitView: View {
    @Bindable var store: HollowAppStore
    @State private var selectedProfileId: String = ""
    @State private var promptText: String = ""
    @State private var targetUrl: String = ""
    @State private var closureTier: String = "human_gate"
    @State private var steerInputs: [String: String] = [:]
    @State private var gateNote: String = ""
    @State private var viewportProfile: HollowProfile?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    statusStrip

                    // Priority Face ID Human Gate Card
                    ForEach(store.tasks.filter(\.isAwaitingHuman)) { task in
                        humanGateCard(task)
                    }

                    // Quick Launch Composer + Curated Recipes
                    composerCard

                    // Tasks Timeline & Receipts
                    tasksSection

                    // Fleet Batches
                    if !store.batches.isEmpty {
                        batchesSection
                    }
                }
                .padding(16)
            }
            .background(HollowPalette.void.ignoresSafeArea())
            .navigationTitle("Agent Cockpit")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    HStack(spacing: 6) {
                        HollowStatusDot(color: store.liveSSEConnected ? HollowPalette.live : HollowPalette.caution, size: 8, pulsing: store.liveSSEConnected)
                        Text(store.liveSSEConnected ? "SSE Live" : "Standby")
                            .font(.caption2.monospaced())
                            .foregroundStyle(HollowPalette.textDim)
                    }
                }
            }
            .refreshable {
                await store.refreshAll()
            }
            .onAppear {
                if selectedProfileId.isEmpty {
                    selectedProfileId = store.profiles.first?.id ?? ""
                }
            }
            .sheet(item: $viewportProfile) { profile in
                ViewportTakeoverSheet(store: store, profile: profile)
            }
        }
    }

    private var statusStrip: some View {
        HStack(spacing: 12) {
            metricPill(title: "LIVE", value: "\(store.tasks.filter(\.isLive).count)", color: HollowPalette.live)
            metricPill(title: "GATES", value: "\(store.tasks.filter(\.isAwaitingHuman).count)", color: HollowPalette.caution)
            metricPill(title: "DONE", value: "\(store.tasks.filter(\.isDone).count)", color: HollowPalette.accent)
        }
    }

    private func metricPill(title: String, value: String, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                .foregroundStyle(HollowPalette.textFaint)
            Text(value)
                .font(.title3.monospacedDigit().weight(.bold))
                .foregroundStyle(color)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(HollowPalette.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(HollowPalette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private func humanGateCard(_ task: HollowAgentTask) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label("HUMAN GATE · APPROVAL REQUIRED", systemImage: "hand.raised.fill")
                    .font(.caption.monospaced().weight(.bold))
                    .foregroundStyle(HollowPalette.caution)
                Spacer()
                Text(store.profileName(for: task.profileId))
                    .font(.caption2.weight(.semibold))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(HollowPalette.elevated)
                    .foregroundStyle(HollowPalette.text)
                    .clipShape(Capsule())
            }

            Text(task.humanGate?.reason ?? task.task)
                .font(.headline)
                .foregroundStyle(HollowPalette.text)

            if let url = task.humanGate?.observedUrl {
                Label(url, systemImage: "link")
                    .font(.caption.monospaced())
                    .foregroundStyle(HollowPalette.textDim)
                    .lineLimit(1)
            }

            TextField("Optional 2FA code or operator note…", text: $gateNote)
                .textFieldStyle(.roundedBorder)

            HStack(spacing: 10) {
                Button {
                    let note = gateNote.isEmpty ? nil : gateNote
                    gateNote = ""
                    Task { await store.approveHumanGate(task: task, note: note) }
                } label: {
                    Label("Approve (Face ID)", systemImage: "faceid")
                        .font(.subheadline.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 10)
                        .background(HollowPalette.live)
                        .foregroundStyle(Color.black)
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                .buttonStyle(.plain)

                if let prof = store.profiles.first(where: { $0.id == task.profileId }) {
                    Button {
                        viewportProfile = prof
                    } label: {
                        Image(systemName: "eye.fill")
                            .padding(11)
                            .background(HollowPalette.elevated)
                            .foregroundStyle(HollowPalette.text)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Inspect Desktop Viewport")
                }

                Button {
                    Task { await store.cancelTask(task) }
                } label: {
                    Image(systemName: "xmark")
                        .padding(11)
                        .background(HollowPalette.veto.opacity(0.2))
                        .foregroundStyle(HollowPalette.veto)
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Cancel Task")
            }
        }
        .padding(16)
        .background(HollowPalette.raised)
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(HollowPalette.caution.opacity(0.65), lineWidth: 1.5)
        )
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private var composerCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("DISPATCH AGENT TASK")
                .font(.caption.weight(.semibold))
                .tracking(1.2)
                .foregroundStyle(HollowPalette.textFaint)

            if !store.profiles.isEmpty {
                Picker("Target Profile", selection: $selectedProfileId) {
                    ForEach(store.profiles) { prof in
                        Text(prof.name).tag(prof.id)
                    }
                }
                .pickerStyle(.menu)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(HollowPalette.elevated)
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            }

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(HollowQuickRecipe.curated) { recipe in
                        Button {
                            promptText = recipe.prompt
                            targetUrl = recipe.defaultUrl ?? ""
                            closureTier = recipe.closureTier
                        } label: {
                            Label(recipe.title, systemImage: recipe.systemImage)
                                .font(.caption.weight(.medium))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(HollowPalette.elevated)
                                .foregroundStyle(HollowPalette.text)
                                .clipShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            TextField("Describe the browser task…", text: $promptText, axis: .vertical)
                .lineLimit(2...4)
                .padding(10)
                .background(HollowPalette.panel)
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(HollowPalette.stroke, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10))

            HStack {
                Picker("Safety", selection: $closureTier) {
                    Text("Human Gate").tag("human_gate")
                    Text("Autonomous").tag("auto")
                }
                .pickerStyle(.segmented)

                Button {
                    let pid = selectedProfileId.isEmpty ? (store.profiles.first?.id ?? "") : selectedProfileId
                    let prompt = promptText
                    let url = targetUrl
                    promptText = ""
                    targetUrl = ""
                    Task {
                        await store.startAgentTask(profileId: pid, prompt: prompt, url: url, closureTier: closureTier)
                    }
                } label: {
                    Label("Run", systemImage: "paperplane.fill")
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                }
                .buttonStyle(.borderedProminent)
                .disabled(promptText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || store.profiles.isEmpty)
            }
        }
        .padding(14)
        .background(HollowPalette.raised)
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(HollowPalette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private var tasksSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("TASKS & RECEIPTS")
                .font(.caption.weight(.semibold))
                .tracking(1.2)
                .foregroundStyle(HollowPalette.textFaint)

            ForEach(store.tasks) { task in
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        HollowStatusDot(
                            color: task.isAwaitingHuman ? HollowPalette.caution : (task.isLive ? HollowPalette.live : (task.isDone ? HollowPalette.accent : HollowPalette.veto)),
                            size: 8,
                            pulsing: task.isLive
                        )
                        Text(store.profileName(for: task.profileId))
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(HollowPalette.text)
                        Spacer()
                        Text(task.state.replacingOccurrences(of: "_", with: " ").uppercased())
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .foregroundStyle(HollowPalette.textDim)
                    }

                    Text(task.task)
                        .font(.subheadline)
                        .foregroundStyle(HollowPalette.text)

                    if !task.steps.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(task.steps.suffix(3)) { step in
                                HStack(alignment: .top, spacing: 6) {
                                    Text("#\(step.index)")
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(HollowPalette.accent)
                                    Text(step.outcome)
                                        .font(.caption)
                                        .foregroundStyle(HollowPalette.textDim)
                                }
                            }
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(HollowPalette.panel)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }

                    if task.isLive {
                        HStack(spacing: 8) {
                            TextField("Live Steer note (e.g. capture tax_id)…", text: Binding(
                                get: { steerInputs[task.id] ?? "" },
                                set: { steerInputs[task.id] = $0 }
                            ))
                            .textFieldStyle(.roundedBorder)
                            Button("Steer") {
                                let msg = steerInputs[task.id] ?? ""
                                steerInputs[task.id] = ""
                                Task { await store.steerTask(task, message: msg) }
                            }
                            .buttonStyle(.bordered)
                            .disabled((steerInputs[task.id] ?? "").trimmingCharacters(in: .whitespaces).isEmpty)
                        }
                    } else if let result = task.result {
                        HStack {
                            Label(result, systemImage: "checkmark.seal.fill")
                                .font(.caption)
                                .foregroundStyle(HollowPalette.live)
                            Spacer()
                            ShareLink(item: "Hollow Task Receipt [\(task.id)]\nProfile: \(store.profileName(for: task.profileId))\nTask: \(task.task)\nResult: \(result)") {
                                Image(systemName: "square.and.arrow.up")
                                    .font(.caption)
                            }
                        }
                    }
                }
                .padding(14)
                .background(HollowPalette.raised)
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .stroke(HollowPalette.stroke, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            }
        }
    }

    private var batchesSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("FLEET BATCHES")
                .font(.caption.weight(.semibold))
                .tracking(1.2)
                .foregroundStyle(HollowPalette.textFaint)

            ForEach(store.batches) { batch in
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(batch.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(HollowPalette.text)
                        Text("\(batch.succeededPartitions)/\(batch.totalPartitions) profiles succeeded · \(batch.failedPartitions) failed")
                            .font(.caption)
                            .foregroundStyle(HollowPalette.textDim)
                    }
                    Spacer()
                    Text(batch.state.uppercased())
                        .font(.caption2.monospaced().weight(.bold))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(HollowPalette.live.opacity(0.16))
                        .foregroundStyle(HollowPalette.live)
                        .clipShape(Capsule())
                }
                .padding(14)
                .background(HollowPalette.panel)
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            }
        }
    }
}

struct ViewportTakeoverSheet: View {
    @Bindable var store: HollowAppStore
    let profile: HollowProfile
    @Environment(\.dismiss) private var dismiss

    @State private var frame: HollowViewportFrame?
    @State private var isLoading = false
    @State private var errorText: String?

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                if let frame, let data = Data(base64Encoded: frame.imageBase64), let uiImage = UIImage(data: data) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(frame.title.isEmpty ? frame.url : frame.title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(HollowPalette.text)
                        Text(frame.url)
                            .font(.caption.monospaced())
                            .foregroundStyle(HollowPalette.textDim)
                            .lineLimit(1)
                        Image(uiImage: uiImage)
                            .resizable()
                            .scaledToFit()
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 12).stroke(HollowPalette.strokeStrong, lineWidth: 1))
                    }
                } else if store.isDemoMode {
                    VStack(spacing: 12) {
                        Image(systemName: "macwindow.and.cursorarrow")
                            .font(.system(size: 44))
                            .foregroundStyle(HollowPalette.accent)
                        Text("Remote Desktop Viewport Ready")
                            .font(.headline)
                            .foregroundStyle(HollowPalette.text)
                        Text("When paired with your Mac or Windows Hollow host, this sheet streams live CDP JPEG frames from \(profile.name) so you can inspect pages or clear 2FA/CAPTCHAs directly from iOS.")
                            .font(.subheadline)
                            .foregroundStyle(HollowPalette.textDim)
                            .multilineTextAlignment(.center)
                    }
                    .padding(24)
                } else if isLoading {
                    ProgressView("Capturing live Chromium frame…")
                } else if let errorText {
                    Label(errorText, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(HollowPalette.caution)
                }

                Spacer()

                Button {
                    Task { await loadFrame() }
                } label: {
                    Label("Refresh Frame", systemImage: "arrow.clockwise")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
            }
            .padding(16)
            .background(HollowPalette.void.ignoresSafeArea())
            .navigationTitle("\(profile.name) · Viewport")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
            .task {
                await loadFrame()
            }
        }
    }

    private func loadFrame() async {
        guard !store.isDemoMode, let client = store.makeClient() else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            frame = try await client.viewportFrame(profileId: profile.id)
            errorText = nil
        } catch {
            errorText = error.localizedDescription
        }
    }
}
