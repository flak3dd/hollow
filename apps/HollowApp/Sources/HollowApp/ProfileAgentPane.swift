//
//  ProfileAgentPane.swift
//  Hollow
//
//  Autonomous Profile Agent Cockpit (Complete Redesign):
//  - `MirroredFocusBrowserContainer`: Live mirrored viewport streaming real-time
//    frames & manoeuvre focus coordinates (`GET /profiles/{id}/agent-mirror`) with
//    an animated Focus Target Reticle, gliding Autonomous Pointer, Auto-Focus
//    Camera Zoom, live reasoning HUD, recalled memory badges, and Step Filmstrip
//    Scrubber.
//  - `MemoryCloudStudio`: Per-account XChaCha20-Poly1305 encrypted Memory Cloud
//    Data Environment (`GET/PUT /agent/memory/env`, `GET/POST /agent/memory`,
//    `POST /agent/memory/sync`) surfacing continuous-learning fast-paths, pitfall
//    guards, selector hints, domain facts, operator rules, and speedup telemetry.
//  - `PlaybooksAndControls`: Hybrid playbooks, quarantined selector self-heals,
//    learned site trust, sandboxed uploads, and advanced completion proofs.
//
//  Runs are owned by `hollow-api`. Navigating away never cancels a live task.
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

enum ProfileAgentCockpitTab: String, CaseIterable, Identifiable {
    case stage
    case memoryCloud
    case playbooksAndControls

    var id: String { rawValue }

    var label: String {
        switch self {
        case .stage: "Autonomous Stage"
        case .memoryCloud: "Memory Cloud Env"
        case .playbooksAndControls: "Playbooks & Controls"
        }
    }

    var icon: String {
        switch self {
        case .stage: "viewfinder.rectangular"
        case .memoryCloud: "brain.head.profile"
        case .playbooksAndControls: "slider.horizontal.3"
        }
    }
}

struct ProfileAgentPane: View {
    @Bindable var model: AppModel
    let profileId: String

    @State private var activeTab: ProfileAgentCockpitTab = .stage
    @State private var prompt: String = ""
    @State private var targetUrl: String = ""
    @State private var showStartUrlField: Bool = false
    @State private var maxStepsInput: String = ""
    @State private var credentialEntries: [SiteCredentialModel] = []
    @State private var revealedCredentialIndices: Set<Int> = []
    @State private var copiedResult = false
    @State private var operatorResumeNote: String = ""
    @State private var requireActionApproval = false
    @State private var pinnedTabId: String? = nil
    @State private var closureTierSelection: String = "auto"
    @State private var inputRealismSelection: String = "profile_default"
    @State private var proofEntries: [ProofSpecInputModel] = []
    @State private var newProofKind: String = "url_matches"
    @State private var newProofValue: String = ""
    @State private var expandedStepIndices: Set<Int> = []
    @State private var selectedPlaybookForParams: PlaybookSummaryView? = nil
    @State private var playbookParamValues: [String: String] = [:]
    @State private var operatorNudgeInput: String = ""
    @State private var showQuickConnectModelSheet: Bool = false
    @State private var replayTaskTarget: AgentTaskView? = nil

    // Mirrored Focus Browser state
    @State private var autoFocusZoom: Bool = true
    @State private var scrubbedStepIndex: Int? = nil

    // Per-Account Memory Cloud Studio state
    @State private var didSeedMemoryEnv: Bool = false
    @State private var memAccountId: String = "local-default"
    @State private var memProvider: MemoryCloudProviderModel = .encryptedCloudFolder
    @State private var memEndpointUrl: String = "https://memory.hollowbrowser.com"
    @State private var memFolderPath: String = ""
    @State private var memApiToken: String = ""
    @State private var memPassphrase: String = ""
    @State private var memAutoRecall: Bool = true
    @State private var memAutoLearn: Bool = true
    @State private var memAutoCloudSync: Bool = true
    @State private var showMemoryEnvSnippet: Bool = false
    @State private var copiedEnvSnippet: Bool = false

    @State private var memoryKindFilter: String = "all"
    @State private var memorySearchQuery: String = ""
    @State private var showNewMemoryComposer: Bool = false
    @State private var newMemKind: AgentMemoryKindModel = .operatorRule
    @State private var newMemOrigin: String = "*"
    @State private var newMemTitle: String = ""
    @State private var newMemContent: String = ""
    @State private var newMemKeywords: String = ""

    @FocusState private var promptFocused: Bool

    private static let starterRecipes: [(title: String, icon: String, prompt: String)] = [
        (
            "Audit fingerprint",
            "shield.lefthalf.filled",
            "Open https://amiunique.org/fingerprint and summarize the reported browser platform, user agent, timezone, and WebGL renderer."
        ),
        (
            "Verify egress IP",
            "network",
            "Open https://ipinfo.io/json and report the observed IP address, country, region, timezone, and ASN."
        ),
        (
            "Summarize page",
            "doc.text",
            "Summarize the main content and key takeaways of the active page."
        ),
        (
            "Extract links",
            "link",
            "List the top navigation and content links on the active page with their titles and URLs."
        ),
    ]

    private var profile: Profile? {
        model.profiles.first { $0.id == profileId }
    }

    private var isBrowserRunning: Bool {
        model.running[profileId] != nil || mirrorFrame?.browserRunning == true
    }

    private var liveTask: AgentTaskView? {
        model.agentTasks.first { $0.profileId == profileId && $0.isLive }
    }

    private var displayedTask: AgentTaskView? {
        if let live = liveTask { return live }
        return model.agentTasks
            .filter { $0.profileId == profileId && !$0.isLive }
            .sorted { $0.updatedAt > $1.updatedAt }
            .first
    }

    private var mirrorFrame: AgentMirrorFrameModel? {
        model.agentMirrorFrames[profileId]
    }

    private var isRunning: Bool {
        model.agentBusy.contains(profileId) || liveTask != nil
    }

    private var promptIsBlank: Bool {
        prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var hasConfiguredOptions: Bool {
        !targetUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !credentialEntries.isEmpty
            || closureTierSelection != "auto"
            || inputRealismSelection != "profile_default"
            || !proofEntries.isEmpty
    }

    private var activeEndpoint: LocalEndpointView? {
        guard let cfg = model.agentConfig else { return nil }
        let candidate: LocalEndpointView?
        if let id = cfg.activeEndpointId,
           let ep = cfg.endpoints.first(where: { $0.id == id }) {
            candidate = ep
        } else {
            candidate = cfg.endpoints.first
        }
        guard let ep = candidate,
              !ep.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !ep.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return nil
        }
        return ep
    }

    private var paneStatusBadge: (text: String, tint: Color) {
        if liveTask?.isAwaitingHuman == true {
            return ("AWAITING OPERATOR", Palette.starting)
        }
        if isRunning {
            return ("MANOEUVRING", Palette.live)
        }
        if activeEndpoint != nil {
            return ("READY", Palette.accent)
        }
        return ("NO MODEL", Palette.starting)
    }

    private var mirrorLoopKey: String {
        "\(profileId)|\(activeTab.rawValue)|\(isRunning)|\(model.running[profileId] != nil)"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            cockpitTopRibbon
            cockpitModeBar

            switch activeTab {
            case .stage:
                autonomousStageContent
            case .memoryCloud:
                memoryCloudStudioContent
            case .playbooksAndControls:
                playbooksAndControlsContent
            }
        }
        .onAppear {
            consumePendingPrompt()
            Task {
                await model.loadAgentConfig()
                await model.loadAgentCopilotContext(profileId: profileId)
                seedMemoryEnvDraftIfNeeded()
                await model.syncAgentTasksFromServer()
            }
        }
        .task(id: mirrorLoopKey) {
            guard activeTab == .stage else { return }
            while !Task.isCancelled {
                let shouldPollFast = isRunning
                let shouldPollIdle = model.running[profileId] != nil
                if shouldPollFast || shouldPollIdle {
                    await model.refreshProfileAgentMirror(profileId: profileId)
                }
                let delayMs = shouldPollFast ? 380 : 2200
                try? await Task.sleep(for: .milliseconds(delayMs))
                if !shouldPollFast && !shouldPollIdle {
                    break
                }
            }
        }
        .onChange(of: model.agentMemoryBank?.env) { _, _ in
            seedMemoryEnvDraftIfNeeded()
        }
        .onChange(of: liveTask?.id) { _, newId in
            if newId != nil {
                scrubbedStepIndex = nil
            }
        }
        .onChange(of: model.pendingAgentPrompt) { _, pending in
            guard pending != nil else { return }
            consumePendingPrompt()
            activeTab = .stage
        }
        .sheet(isPresented: $showQuickConnectModelSheet) {
            QuickConnectModelSheet(model: model) {
                showQuickConnectModelSheet = false
            }
        }
        .sheet(item: $replayTaskTarget) { target in
            TaskReplaySheet(
                task: target,
                profileName: profile?.name ?? "Profile",
                onDismiss: { replayTaskTarget = nil }
            )
        }
    }

    // MARK: - Top Telemetry Ribbon & Mode Switcher

    private var cockpitTopRibbon: some View {
        let status = paneStatusBadge
        let stats = model.agentMemoryBank?.stats
        let env = model.agentMemoryBank?.env
        let currentPresence = profile?.settings.agentPresence ?? .whisper

        return Card(padding: 12) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .center, spacing: 10) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(status.tint.opacity(0.14))
                            .frame(width: 32, height: 32)
                        Image(systemName: isRunning ? "scope" : "sparkles")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(status.tint)
                    }

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 7) {
                            Text("Autonomous Cockpit")
                                .font(Typo.heading)
                                .foregroundStyle(Palette.text)
                            PillBadge(text: status.text, tint: status.tint)
                            if let ep = activeEndpoint {
                                endpointSelectorPill(active: ep)
                            } else {
                                Button {
                                    showQuickConnectModelSheet = true
                                } label: {
                                    Label("Connect Model…", systemImage: "bolt.horizontal.circle")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            }
                        }
                        Text("Live mirrored focus browser + continuous-learning account memory cloud.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }

                    Spacer(minLength: 8)

                    // Continuous-Learning Memory Efficiency Pill
                    Button {
                        activeTab = .memoryCloud
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "brain.head.profile")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(Palette.live)
                            Text("\(stats?.totalMemories ?? 0) Mem")
                                .font(Typo.monoSmall.weight(.semibold))
                                .foregroundStyle(Palette.text)
                            if let speedup = stats?.estimatedSpeedupPct, speedup > 0 {
                                Text("+\(Int(speedup.rounded()))% Speed")
                                    .font(Typo.monoSmall.weight(.bold))
                                    .foregroundStyle(Palette.live)
                            }
                            Text("· \(env?.accountId ?? mirrorFrame?.memoryAccountId ?? "local-default")")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                                .lineLimit(1)
                        }
                        .padding(.horizontal, 9)
                        .padding(.vertical, 5)
                        .background(Palette.live.opacity(0.09))
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Palette.live.opacity(0.32), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .help("Open per-account Continuous-Learning Memory Cloud Env")

                    // Compact 3-Stop Presence Segmented Control
                    HStack(spacing: 2) {
                        ForEach(AgentPresenceMode.allCases, id: \.self) { mode in
                            let selected = currentPresence == mode
                            Button {
                                Task { await model.setProfileAgentPresence(profileId: profileId, mode: mode) }
                            } label: {
                                Text(mode.label)
                                    .font(Typo.monoSmall.weight(selected ? .semibold : .regular))
                                    .foregroundStyle(selected ? Palette.text : Palette.textDim)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(selected ? Palette.accent.opacity(0.22) : Color.clear)
                                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                            }
                            .buttonStyle(.plain)
                            .help(mode.subtitle)
                        }
                    }
                    .padding(2)
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }

                if let health = model.agentConfigHealth, !health.reachable, let err = health.error {
                    InlineError(message: "Model endpoint error: \(err)")
                }
            }
        }
    }

    @ViewBuilder
    private func endpointSelectorPill(active: LocalEndpointView) -> some View {
        let allEndpoints = model.agentConfig?.endpoints ?? []
        HStack(spacing: 5) {
            if allEndpoints.count > 1 {
                Menu {
                    ForEach(allEndpoints) { candidate in
                        Button {
                            Task { await model.setActiveAgentEndpoint(id: candidate.id) }
                        } label: {
                            HStack {
                                Text("\(candidate.name) · \(candidate.model)")
                                if candidate.id == active.id {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                    Divider()
                    Button("Test Active Endpoint") {
                        Task { await model.checkAgentConfigHealth() }
                    }
                    Button("Quick Connect / Manage…") {
                        showQuickConnectModelSheet = true
                    }
                } label: {
                    HStack(spacing: 4) {
                        StatusDot(
                            color: model.agentConfigHealth?.reachable == false ? Palette.failed : Palette.live,
                            size: 6,
                            glow: true
                        )
                        Text(active.model)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        Image(systemName: "chevron.down")
                            .font(.system(size: 8, weight: .bold))
                            .foregroundStyle(Palette.textDim)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Palette.inset)
                    .overlay(
                        Capsule().strokeBorder(Palette.strokeStrong, lineWidth: 1)
                    )
                    .clipShape(Capsule())
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
            } else {
                Button {
                    Task { await model.checkAgentConfigHealth() }
                } label: {
                    HStack(spacing: 5) {
                        StatusDot(
                            color: model.agentConfigHealth?.reachable == false ? Palette.failed : Palette.live,
                            size: 6,
                            glow: true
                        )
                        Text("\(active.name) · \(active.model)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Palette.inset)
                    .overlay(
                        Capsule().strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("Click to probe \(active.baseUrl)")
            }
        }
    }

    private var cockpitModeBar: some View {
        HStack(spacing: 8) {
            ForEach(ProfileAgentCockpitTab.allCases, id: \.self) { tab in
                let selected = activeTab == tab
                Button {
                    withAnimation(.easeOut(duration: 0.16)) {
                        activeTab = tab
                    }
                    if tab == .memoryCloud {
                        Task { await model.loadAgentMemoryBank(profileId: profileId) }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: tab.icon)
                            .font(.system(size: 11, weight: .semibold))
                        Text(tab.label)
                            .font(Typo.small.weight(selected ? .semibold : .medium))
                        if tab == .memoryCloud, let count = model.agentMemoryBank?.stats.totalMemories, count > 0 {
                            PillBadge(text: "\(count)", tint: selected ? Palette.live : Palette.textDim)
                        }
                        if tab == .playbooksAndControls, hasConfiguredOptions {
                            StatusDot(color: Palette.accent, size: 5, glow: true)
                        }
                    }
                    .foregroundStyle(selected ? Palette.text : Palette.textDim)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(selected ? Palette.elevated : Palette.raised)
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(selected ? Palette.accent.opacity(0.55) : Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(.plain)
            }

            Spacer(minLength: 0)

            if let task = displayedTask, !task.steps.isEmpty {
                Button {
                    replayTaskTarget = task
                } label: {
                    Label("Full Replay", systemImage: "play.rectangle.on.rectangle")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
            }
        }
    }

    // MARK: - Mode 1: Autonomous Stage (Mirrored Focus Browser + Mission Control)

    @ViewBuilder
    private var autonomousStageContent: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 14) {
                mirroredFocusBrowserContainer
                    .frame(minWidth: 510, idealWidth: 600, maxWidth: .infinity)

                missionControlColumn
                    .frame(minWidth: 380, idealWidth: 430, maxWidth: 490)
            }

            VStack(alignment: .leading, spacing: 14) {
                mirroredFocusBrowserContainer
                missionControlColumn
            }
        }
    }

    // MARK: - Mirrored Focus Browser Container

    private var mirroredFocusBrowserContainer: some View {
        let scrubbedStep: AgentStep? = scrubbedStepIndex.flatMap { idx in
            displayedTask?.steps.first(where: { $0.index == idx })
        }
        let activeFrameUrl: String? = {
            if let s = scrubbedStep, let shot = s.screenshotDataUrl {
                return shot
            }
            if let liveShot = mirrorFrame?.frameDataUrl {
                return liveShot
            }
            return displayedTask?.steps.reversed().compactMap(\.screenshotDataUrl).first
        }()
        let displayUrl: String = {
            if let s = scrubbedStep, let u = s.action.url, !u.isEmpty {
                return u
            }
            if let u = mirrorFrame?.url, !u.isEmpty {
                return u
            }
            if let nav = displayedTask?.steps.reversed().compactMap({ $0.action.url }).first {
                return nav
            }
            return profile?.settings.homepage ?? "about:blank"
        }()
        let liveReticle: AgentFocusReticleModel? = (scrubbedStep == nil) ? mirrorFrame?.focusReticle : nil
        let recalledList: [String] = {
            if let liveMems = liveTask?.recalledMemories, !liveMems.isEmpty {
                return liveMems
            }
            if let mirMems = mirrorFrame?.recalledMemories, !mirMems.isEmpty {
                return mirMems
            }
            return displayedTask?.recalledMemories ?? []
        }()

        return Card(padding: 0) {
            VStack(alignment: .leading, spacing: 0) {
                // 1. Mirrored Browser Chrome Bar
                HStack(spacing: 8) {
                    HStack(spacing: 5) {
                        Circle().fill(Palette.failed.opacity(0.65)).frame(width: 8, height: 8)
                        Circle().fill(Palette.starting.opacity(0.65)).frame(width: 8, height: 8)
                        Circle().fill(Palette.live.opacity(0.65)).frame(width: 8, height: 8)
                    }

                    if let scrubbed = scrubbedStep {
                        PillBadge(text: "SCRUB #\(String(format: "%02d", scrubbed.index))", tint: Palette.accent)
                    } else if isRunning {
                        HStack(spacing: 5) {
                            StatusDot(color: Palette.live, size: 6, glow: true)
                            Text("LIVE MANOEUVRE")
                                .font(Typo.monoSmall.weight(.bold))
                                .foregroundStyle(Palette.live)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Palette.live.opacity(0.12))
                        .clipShape(Capsule())
                    } else if isBrowserRunning {
                        PillBadge(text: "MIRROR LIVE", tint: Palette.live)
                    } else {
                        PillBadge(text: "STANDBY", tint: Palette.textDim)
                    }

                    // Address pill
                    HStack(spacing: 5) {
                        Image(systemName: displayUrl.hasPrefix("https") ? "lock.fill" : "globe")
                            .font(.system(size: 9))
                            .foregroundStyle(displayUrl.hasPrefix("https") ? Palette.live : Palette.textFaint)
                        Text(displayUrl)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Palette.inset)
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(Palette.stroke, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))

                    Button {
                        withAnimation(.spring(response: 0.35, dampingFraction: 0.8)) {
                            autoFocusZoom.toggle()
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "scope")
                                .font(.system(size: 10, weight: .semibold))
                            Text(autoFocusZoom ? "Focus 1.3×" : "1.0×")
                                .font(Typo.monoSmall)
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: autoFocusZoom ? Palette.accent : Palette.textDim, compact: true))
                    .help("Automatically zoom & track the active DOM target while the agent manoeuvres")

                    Button {
                        scrubbedStepIndex = nil
                        Task { await model.refreshProfileAgentMirror(profileId: profileId) }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 10, weight: .semibold))
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    .help("Capture fresh viewport frame")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background(Palette.elevated.opacity(0.65))

                Rectangle().fill(Palette.stroke).frame(height: 1)

                // 2. Live Viewport Stage with Focus Target Reticle & Autonomous Pointer
                GeometryReader { geo in
                    let stageSize = geo.size
                    let vw = max(mirrorFrame?.viewportWidth ?? 1280, 320)
                    let vh = max(mirrorFrame?.viewportHeight ?? 800, 240)
                    let zoomFactor: CGFloat = (autoFocusZoom && liveReticle != nil && isRunning) ? 1.30 : 1.0
                    let focusAnchor: UnitPoint = {
                        guard let r = liveReticle else { return .center }
                        let nx = min(max((r.cursorX) / vw, 0.12), 0.88)
                        let ny = min(max((r.cursorY) / vh, 0.12), 0.88)
                        return UnitPoint(x: nx, y: ny)
                    }()

                    ZStack(alignment: .bottom) {
                        Palette.void

                        if let frameUrl = activeFrameUrl, let nsImg = decodeMirrorDataUrl(frameUrl) {
                            ZStack(alignment: .topLeading) {
                                Image(nsImage: nsImg)
                                    .resizable()
                                    .aspectRatio(contentMode: .fill)
                                    .frame(width: stageSize.width, height: stageSize.height)
                                    .clipped()

                                // Focus Target Bounding Box + Gliding Autonomous Pointer
                                if let r = liveReticle {
                                    focusReticleCanvas(
                                        reticle: r,
                                        stageSize: stageSize,
                                        viewportWidth: vw,
                                        viewportHeight: vh
                                    )
                                }
                            }
                            .scaleEffect(zoomFactor, anchor: focusAnchor)
                            .animation(.spring(response: 0.42, dampingFraction: 0.82), value: liveReticle)
                            .animation(.spring(response: 0.35, dampingFraction: 0.85), value: zoomFactor)
                        } else {
                            standbyMirrorStage(recalledList: recalledList)
                                .frame(width: stageSize.width, height: stageSize.height)
                        }

                        // Top-left live step & recalled memory floating pills
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 6) {
                                if let stepIdx = scrubbedStep?.index ?? mirrorFrame?.stepIndex ?? liveTask?.steps.count,
                                   stepIdx > 0 {
                                    let cap = mirrorFrame?.maxSteps ?? 24
                                    Text("STEP \(stepIdx)/\(cap)")
                                        .font(Typo.monoSmall.weight(.bold))
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 4)
                                        .background(Color.black.opacity(0.68))
                                        .overlay(
                                            Capsule().strokeBorder(Palette.live.opacity(0.55), lineWidth: 1)
                                        )
                                        .clipShape(Capsule())
                                }

                                if !recalledList.isEmpty {
                                    HStack(spacing: 4) {
                                        Image(systemName: "bolt.fill")
                                            .font(.system(size: 9))
                                            .foregroundStyle(Palette.live)
                                        Text("\(recalledList.count) Hot Memory Recall\(recalledList.count == 1 ? "" : "s")")
                                            .font(Typo.monoSmall.weight(.semibold))
                                            .foregroundStyle(.white)
                                    }
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(Color.black.opacity(0.68))
                                    .overlay(
                                        Capsule().strokeBorder(Palette.live.opacity(0.45), lineWidth: 1)
                                    )
                                    .clipShape(Capsule())
                                }
                                Spacer(minLength: 0)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(10)

                        // Bottom Reasoning & Manoeuvre Telemetry HUD
                        if let hud = activeReasoningHud(scrubbedStep: scrubbedStep) {
                            VStack(alignment: .leading, spacing: 4) {
                                HStack(spacing: 7) {
                                    Image(systemName: isRunning ? "sparkles" : "checkmark.seal.fill")
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(isRunning ? Palette.live : Palette.accent)
                                    Text(hud.action.uppercased())
                                        .font(Typo.monoSmall.weight(.bold))
                                        .foregroundStyle(.white)
                                    if let detail = hud.thought, !detail.isEmpty {
                                        Text("· \(detail)")
                                            .font(Typo.small)
                                            .foregroundStyle(Color.white.opacity(0.86))
                                            .lineLimit(2)
                                    }
                                    Spacer(minLength: 0)
                                }

                                if !recalledList.isEmpty {
                                    ScrollView(.horizontal, showsIndicators: false) {
                                        HStack(spacing: 6) {
                                            ForEach(Array(recalledList.prefix(3).enumerated()), id: \.offset) { _, mem in
                                                Text("⚡ \(mem)")
                                                    .font(Typo.monoSmall)
                                                    .foregroundStyle(Palette.live)
                                                    .lineLimit(1)
                                                    .padding(.horizontal, 7)
                                                    .padding(.vertical, 2)
                                                    .background(Palette.live.opacity(0.14))
                                                    .clipShape(Capsule())
                                            }
                                        }
                                    }
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 9)
                            .background(Color.black.opacity(0.76))
                        }
                    }
                }
                .frame(height: 356)
                .clipped()

                // 3. Inline Human Gate Review Bar (when paused for operator approval/CAPTCHA)
                if let gateTask = liveTask, gateTask.isAwaitingHuman, let gate = gateTask.humanGate {
                    inlineHumanGateBar(task: gateTask, gate: gate)
                }

                // 4. Step Filmstrip Scrubber
                if let task = displayedTask, !task.steps.isEmpty {
                    Rectangle().fill(Palette.stroke).frame(height: 1)
                    mirrorFilmstripBar(task: task)
                }
            }
        }
    }

    @ViewBuilder
    private func focusReticleCanvas(
        reticle: AgentFocusReticleModel,
        stageSize: CGSize,
        viewportWidth: Double,
        viewportHeight: Double
    ) -> some View {
        let sx = stageSize.width / CGFloat(max(viewportWidth, 1))
        let sy = stageSize.height / CGFloat(max(viewportHeight, 1))
        let boxW = max(CGFloat(reticle.width) * sx, 28)
        let boxH = max(CGFloat(reticle.height) * sy, 22)
        let boxCenterX = CGFloat(reticle.x + reticle.width * 0.5) * sx
        let boxCenterY = CGFloat(reticle.y + reticle.height * 0.5) * sy
        let ptrX = min(max(CGFloat(reticle.cursorX) * sx, 12), stageSize.width - 12)
        let ptrY = min(max(CGFloat(reticle.cursorY) * sy, 12), stageSize.height - 12)

        ZStack(alignment: .topLeading) {
            // Highlighted Element Bounding Box
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(Palette.live.opacity(0.14))
                .frame(width: boxW + 8, height: boxH + 8)
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(Palette.live, lineWidth: 2)
                )
                .shadow(color: Palette.live.opacity(0.45), radius: 8)
                .position(x: boxCenterX, y: boxCenterY)

            // Target Verb + Ref Label Tag above the bounding box
            HStack(spacing: 4) {
                Text(reticle.actionVerb.uppercased())
                    .font(Typo.monoSmall.weight(.bold))
                    .foregroundStyle(.black)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(Palette.live)
                    .clipShape(RoundedRectangle(cornerRadius: 3, style: .continuous))
                if let ref = reticle.refId {
                    Text(ref)
                        .font(Typo.monoSmall.weight(.semibold))
                        .foregroundStyle(.white)
                }
                if !reticle.label.isEmpty {
                    Text(reticle.label)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Color.white.opacity(0.9))
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            .background(Color.black.opacity(0.82))
            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            .position(
                x: min(max(boxCenterX, 75), stageSize.width - 75),
                y: max(boxCenterY - (boxH * 0.5) - 16, 16)
            )

            // Gliding Autonomous Pointer + Pulse Ring
            ZStack {
                Circle()
                    .strokeBorder(Palette.accent.opacity(0.85), lineWidth: 2)
                    .frame(width: 26, height: 26)
                Circle()
                    .fill(Palette.live)
                    .frame(width: 9, height: 9)
                Image(systemName: "cursorarrow.motionlines")
                    .font(.system(size: 14, weight: .bold))
                    .foregroundStyle(.white)
                    .shadow(color: .black.opacity(0.75), radius: 3)
                    .offset(x: 6, y: 7)
            }
            .position(x: ptrX, y: ptrY)
        }
    }

    @ViewBuilder
    private func standbyMirrorStage(recalledList: [String]) -> some View {
        let memCount = model.agentMemoryBank?.stats.totalMemories ?? 0
        let launching = model.busy.contains(profileId)

        VStack(spacing: 12) {
            ZStack {
                Circle()
                    .fill(Palette.accent.opacity(0.12))
                    .frame(width: 56, height: 56)
                Image(systemName: isBrowserRunning ? "eye.circle.fill" : "macwindow.on.rectangle")
                    .font(.system(size: 24, weight: .medium))
                    .foregroundStyle(Palette.accent)
            }

            VStack(spacing: 4) {
                Text(
                    isBrowserRunning
                        ? "Mirrored Focus Viewport Ready"
                        : "Mirrored Focus Browser Standby"
                )
                .font(Typo.heading)
                .foregroundStyle(Palette.text)

                Text(
                    isBrowserRunning
                        ? "Dispatch a mission on the right — live page frames, target reticles, and autonomous pointer manoeuvres stream here automatically."
                        : "Run any mission to auto-launch this profile's isolated browser, or launch it now to preview the live mirrored viewport."
                )
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 420)
            }

            HStack(spacing: 10) {
                if !isBrowserRunning {
                    Button {
                        let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                        Task {
                            await model.launch(profileId: profileId, themed: themed)
                            await model.refreshProfileAgentMirror(profileId: profileId)
                        }
                    } label: {
                        Label(
                            launching ? "Launching…" : "Launch Profile Browser",
                            systemImage: "play.fill"
                        )
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .disabled(!model.serverState.isRunning || launching)
                } else {
                    Button {
                        Task { await model.refreshProfileAgentMirror(profileId: profileId) }
                    } label: {
                        Label("Capture Live Viewport", systemImage: "camera.viewfinder")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                }

                if memCount > 0 {
                    Button {
                        activeTab = .memoryCloud
                    } label: {
                        Label("\(memCount) Learned Memories Armed", systemImage: "brain.head.profile")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live))
                }
            }
        }
        .padding(24)
    }

    private func activeReasoningHud(scrubbedStep: AgentStep?) -> (action: String, thought: String?)? {
        if let step = scrubbedStep {
            let label = [step.action.action, step.action.targetSummary].compactMap { $0 }.joined(separator: " ")
            return (label, step.action.thought ?? step.outcome)
        }
        if isRunning {
            let act = mirrorFrame?.activeActionLabel
                ?? liveTask?.steps.last.map { "\($0.action.action) \($0.action.targetSummary ?? "")" }
                ?? "Observing DOM & Recalling Account Memory"
            let thought = mirrorFrame?.activeThought ?? liveTask?.steps.last?.action.thought
            return (act, thought)
        }
        if let doneTask = displayedTask {
            if doneTask.isDone {
                return ("Completed in \(doneTask.steps.count) steps", doneTask.result)
            }
            if doneTask.isFailed {
                return ("Stopped", doneTask.error)
            }
        }
        return nil
    }

    @ViewBuilder
    private func inlineHumanGateBar(task: AgentTaskView, gate: HumanGateModel) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "hand.raised.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Palette.starting)
                PillBadge(text: "OPERATOR GATE · \(gate.kind.uppercased())", tint: Palette.starting)
                Text(gate.reason)
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.text)
                    .lineLimit(2)
                Spacer(minLength: 0)
            }

            HStack(spacing: 8) {
                MonoField(
                    placeholder: "Optional guidance note for the agent on resume…",
                    text: $operatorResumeNote
                )
                Button {
                    let note = operatorResumeNote
                    operatorResumeNote = ""
                    Task { await model.resumeAgentTask(id: task.id, operatorNote: note) }
                } label: {
                    Label("Approve & Continue", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))

                Button {
                    cancelTask(id: task.id)
                } label: {
                    Label("Stop", systemImage: "stop.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
            }
        }
        .padding(12)
        .background(Palette.starting.opacity(0.11))
    }

    @ViewBuilder
    private func mirrorFilmstripBar(task: AgentTaskView) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                Button {
                    scrubbedStepIndex = nil
                } label: {
                    HStack(spacing: 4) {
                        StatusDot(color: scrubbedStepIndex == nil ? Palette.live : Palette.textFaint, size: 5, glow: scrubbedStepIndex == nil)
                        Text("LIVE")
                            .font(Typo.monoSmall.weight(.bold))
                    }
                    .foregroundStyle(scrubbedStepIndex == nil ? Palette.live : Palette.textDim)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(scrubbedStepIndex == nil ? Palette.live.opacity(0.14) : Palette.inset)
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                }
                .buttonStyle(.plain)

                ForEach(task.steps, id: \.index) { step in
                    let isSelected = scrubbedStepIndex == step.index
                    Button {
                        scrubbedStepIndex = isSelected ? nil : step.index
                    } label: {
                        HStack(spacing: 4) {
                            Text("#\(String(format: "%02d", step.index))")
                                .font(Typo.monoSmall.weight(.semibold))
                                .foregroundStyle(isSelected ? Palette.accent : Palette.textFaint)
                            Text(step.action.action)
                                .font(Typo.monoSmall)
                                .foregroundStyle(isSelected ? Palette.text : Palette.textDim)
                            if step.screenshotDataUrl != nil {
                                Image(systemName: "photo")
                                    .font(.system(size: 8))
                                    .foregroundStyle(Palette.textFaint)
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(isSelected ? Palette.accent.opacity(0.18) : Palette.inset)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(isSelected ? Palette.accent.opacity(0.55) : Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
        }
        .background(Palette.raised)
    }

    // MARK: - Mission Control Column (Composer + Live Manoeuvre Timeline)

    private var missionControlColumn: some View {
        VStack(alignment: .leading, spacing: 14) {
            missionComposerCard
            manoeuvreFeedCard
        }
    }

    private var missionComposerCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 11) {
                HStack(spacing: 8) {
                    Text("MISSION DIRECTIVE")
                        .font(Typo.monoSmall.weight(.semibold))
                        .tracking(0.6)
                        .foregroundStyle(Palette.textDim)
                    Spacer(minLength: 0)
                    Button {
                        withAnimation(.easeOut(duration: 0.14)) {
                            showStartUrlField.toggle()
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "link")
                                .font(.system(size: 9))
                            Text(targetUrl.isEmpty ? "Start URL" : "URL Set")
                                .font(Typo.monoSmall)
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: targetUrl.isEmpty ? Palette.textDim : Palette.accent, compact: true))

                    Button {
                        activeTab = .playbooksAndControls
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "slider.horizontal.3")
                                .font(.system(size: 9))
                            Text("Guards")
                                .font(Typo.monoSmall)
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: hasConfiguredOptions ? Palette.accent : Palette.textDim, compact: true))
                }

                copilotContextChips

                if showStartUrlField || !targetUrl.isEmpty {
                    MonoField(
                        placeholder: "Optional start URL (e.g. https://app.example.com)",
                        text: $targetUrl
                    )
                    .disabled(isRunning)
                }

                ZStack(alignment: .topLeading) {
                    if prompt.isEmpty {
                        Text("Describe what the autonomous agent should manoeuvre and verify…")
                            .font(Typo.mono)
                            .foregroundStyle(Palette.textFaint)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 10)
                            .allowsHitTesting(false)
                    }
                    TextEditor(text: $prompt)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.text)
                        .scrollContentBackground(.hidden)
                        .focused($promptFocused)
                        .disabled(isRunning)
                        .padding(6)
                        .frame(minHeight: 84, maxHeight: 150)
                }
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(promptFocused ? Palette.accent.opacity(0.65) : Palette.strokeStrong, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                if !isRunning {
                    starterRecipesBar
                }

                // Run / Yield / Nudge / Cancel Bar
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        if let live = liveTask {
                            if !live.isAwaitingHuman {
                                Button {
                                    Task {
                                        await model.yieldAgentTask(
                                            id: live.id,
                                            reason: "Operator took over browser control"
                                        )
                                    }
                                } label: {
                                    Label("Take Over", systemImage: "hand.raised")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.starting, filled: true))
                            }
                            Button {
                                cancelTask(id: live.id)
                            } label: {
                                Label("Cancel", systemImage: "stop.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                        } else {
                            Button {
                                runTask()
                            } label: {
                                Label(
                                    model.agentBusy.contains(profileId) ? "Starting…" : "Run Mission",
                                    systemImage: "play.fill"
                                )
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .keyboardShortcut(.return, modifiers: [.command])
                            .disabled(
                                !model.serverState.isRunning
                                    || promptIsBlank
                                    || isRunning
                                    || activeEndpoint == nil
                            )

                            Toggle("Approve writes", isOn: $requireActionApproval)
                                .toggleStyle(.checkbox)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }

                        Spacer(minLength: 0)
                    }

                    if let live = liveTask, !live.isAwaitingHuman {
                        HStack(spacing: 6) {
                            MonoField(
                                placeholder: "Live nudge: steer next step without stopping…",
                                text: $operatorNudgeInput
                            )
                            Button {
                                let msg = operatorNudgeInput
                                Task {
                                    if await model.nudgeAgentTask(id: live.id, message: msg) {
                                        operatorNudgeInput = ""
                                    }
                                }
                            } label: {
                                Label("Steer", systemImage: "paperplane.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            .disabled(operatorNudgeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var copilotContextChips: some View {
        let tabs = model.profileTabs[profileId] ?? []
        let secrets = model.vaultSecretChips
        if !tabs.isEmpty || !secrets.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(tabs) { tab in
                        let selected = pinnedTabId == tab.id
                        Button {
                            pinnedTabId = selected ? nil : tab.id
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: selected ? "pin.fill" : "macwindow")
                                    .font(.system(size: 9))
                                Text("@Tab: \(tab.title.isEmpty ? tab.url : tab.title)")
                                    .font(Typo.monoSmall)
                                    .lineLimit(1)
                            }
                            .foregroundStyle(selected ? Palette.accent : Palette.textDim)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(selected ? Palette.accent.opacity(0.16) : Palette.inset)
                            .clipShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }

                    ForEach(secrets) { chip in
                        Button {
                            let token = "@vault:\(chip.alias)"
                            if !prompt.contains(token) {
                                prompt = prompt.isEmpty ? "Sign in using \(token) " : "\(prompt) \(token)"
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "key.fill")
                                    .font(.system(size: 9))
                                Text("@vault:\(chip.alias)")
                                    .font(Typo.monoSmall)
                            }
                            .foregroundStyle(Palette.live)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Palette.live.opacity(0.11))
                            .clipShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private var starterRecipesBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(Self.starterRecipes, id: \.title) { item in
                    Button {
                        prompt = item.prompt
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: item.icon)
                                .font(.system(size: 9))
                            Text(item.title)
                                .font(Typo.small)
                        }
                        .foregroundStyle(Palette.textDim)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Palette.elevated.opacity(0.75))
                        .overlay(
                            Capsule().strokeBorder(Palette.stroke, lineWidth: 1)
                        )
                        .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    // MARK: - Live Manoeuvre Timeline Card

    @ViewBuilder
    private var manoeuvreFeedCard: some View {
        if let task = displayedTask {
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        StatusDot(
                            color: task.isLive ? Palette.live : (task.isDone ? Palette.live : Palette.failed),
                            size: 7,
                            glow: task.isLive
                        )
                        Text(task.isLive ? "Live Manoeuvre Stream" : "Last Mission Trace")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        PillBadge(
                            text: task.state.replacingOccurrences(of: "_", with: " ").uppercased(),
                            tint: task.isLive ? Palette.accent : (task.isDone ? Palette.live : Palette.failed)
                        )
                        if let usage = task.usage, usage.totalTokens > 0 {
                            PillBadge(text: "\(usage.totalTokens) tok", tint: Palette.textDim)
                        }
                        Spacer(minLength: 0)
                        Text("\(task.steps.count) step\(task.steps.count == 1 ? "" : "s")")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }

                    // Recalled Memory Acceleration Banner
                    if let recalled = task.recalledMemories, !recalled.isEmpty {
                        HStack(spacing: 6) {
                            Image(systemName: "bolt.shield.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Palette.live)
                            Text("Accelerated by \(recalled.count) hot account memor\(recalled.count == 1 ? "y" : "ies")")
                                .font(Typo.small.weight(.medium))
                                .foregroundStyle(Palette.live)
                            Spacer(minLength: 0)
                            Button("Inspect") {
                                activeTab = .memoryCloud
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                        }
                        .padding(8)
                        .background(Palette.live.opacity(0.08))
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    // Typed Workspace Milestones
                    if let ws = task.workspace, (!ws.milestones.isEmpty || !ws.entities.isEmpty) {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("WORKSPACE PROGRESS")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                                Spacer()
                                Text("\(ws.doneCount)/\(ws.milestones.count)")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.live)
                            }
                            ForEach(Array(ws.milestones.enumerated()), id: \.offset) { _, m in
                                HStack(spacing: 6) {
                                    Image(systemName: m.done ? "checkmark.circle.fill" : "circle.dashed")
                                        .font(.system(size: 10))
                                        .foregroundStyle(m.done ? Palette.live : Palette.textFaint)
                                    Text(m.label)
                                        .font(Typo.small)
                                        .foregroundStyle(m.done ? Palette.text : Palette.textDim)
                                }
                            }
                        }
                        .padding(8)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    // Compact Step Feed
                    if task.steps.isEmpty {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Attaching CDP session & recalling account memories…")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        .padding(.vertical, 6)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(task.steps.suffix(12).enumerated()), id: \.element.index) { offset, step in
                                let isExpanded = expandedStepIndices.contains(step.index)
                                let isScrubbed = scrubbedStepIndex == step.index
                                VStack(alignment: .leading, spacing: 5) {
                                    HStack(alignment: .top, spacing: 7) {
                                        Button {
                                            scrubbedStepIndex = isScrubbed ? nil : step.index
                                        } label: {
                                            Text(String(format: "#%02d", step.index))
                                                .font(Typo.monoSmall.weight(.semibold))
                                                .foregroundStyle(isScrubbed ? Palette.live : Palette.textFaint)
                                        }
                                        .buttonStyle(.plain)
                                        .help("Preview this step on the Mirrored Focus Browser")

                                        PillBadge(text: step.action.action, tint: Palette.accent)

                                        VStack(alignment: .leading, spacing: 2) {
                                            if let summary = step.action.targetSummary, !summary.isEmpty {
                                                Text(summary)
                                                    .font(Typo.monoSmall)
                                                    .foregroundStyle(Palette.text)
                                                    .lineLimit(isExpanded ? 4 : 1)
                                            }
                                            Text(step.outcome)
                                                .font(Typo.small)
                                                .foregroundStyle(Palette.textDim)
                                                .lineLimit(isExpanded ? 5 : 1)
                                        }
                                        Spacer(minLength: 0)

                                        if let ms = step.durationMs {
                                            Text("\(ms)ms")
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                        Button {
                                            if isExpanded {
                                                expandedStepIndices.remove(step.index)
                                            } else {
                                                expandedStepIndices.insert(step.index)
                                            }
                                        } label: {
                                            Image(systemName: isExpanded ? "chevron.up" : "chevron.down")
                                                .font(.system(size: 9, weight: .semibold))
                                                .foregroundStyle(Palette.textFaint)
                                        }
                                        .buttonStyle(.plain)
                                    }

                                    if isExpanded, let thought = step.action.thought, !thought.isEmpty {
                                        Text("Thought: \(thought)")
                                            .font(Typo.small)
                                            .foregroundStyle(Palette.textDim)
                                            .padding(.leading, 30)
                                    }
                                }
                                .padding(.vertical, 7)
                                .padding(.horizontal, 8)
                                .background(isScrubbed ? Palette.accent.opacity(0.08) : Color.clear)
                                .overlay(alignment: .bottom) {
                                    if offset < min(task.steps.count, 12) - 1 {
                                        Rectangle().fill(Palette.stroke).frame(height: 0.5)
                                    }
                                }
                            }
                        }
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    // Terminal Summary / Result Card
                    if !task.isLive {
                        let summary = task.result ?? task.error ?? ""
                        if !summary.isEmpty {
                            VStack(alignment: .leading, spacing: 6) {
                                HStack {
                                    Text(task.error != nil ? "ERROR" : "RESULT")
                                        .font(Typo.monoSmall.weight(.semibold))
                                        .foregroundStyle(task.error != nil ? Palette.failed : Palette.live)
                                    Spacer()
                                    Button {
                                        NSPasteboard.general.clearContents()
                                        NSPasteboard.general.setString(summary, forType: .string)
                                        copiedResult = true
                                        Task {
                                            try? await Task.sleep(for: .seconds(1.5))
                                            copiedResult = false
                                        }
                                    } label: {
                                        Label(copiedResult ? "Copied" : "Copy", systemImage: copiedResult ? "checkmark" : "doc.on.doc")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: copiedResult ? Palette.live : Palette.textDim, compact: true))
                                }
                                Text(summary)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(task.error != nil ? Palette.failed : Palette.text)
                                    .padding(9)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(task.error != nil ? Palette.failed.opacity(0.08) : Palette.inset)
                                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                    .textSelection(.enabled)
                            }
                        }
                    }
                }
            }
        } else {
            Card {
                HStack(spacing: 10) {
                    Image(systemName: "bolt.horizontal.circle")
                        .font(.system(size: 16))
                        .foregroundStyle(Palette.accent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Ready for Autonomous Execution")
                            .font(Typo.small.weight(.semibold))
                            .foregroundStyle(Palette.text)
                        Text("Every attempt automatically distills fast-paths and pitfall guards into your account's Memory Cloud.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                }
            }
        }
    }

    // MARK: - Mode 2: Continuous-Learning Memory Cloud Data Env Studio

    private var memoryCloudStudioContent: some View {
        let bank = model.agentMemoryBank
        let stats = bank?.stats
        let env = bank?.env
        let memories = filteredMemories(from: bank?.memories ?? [])

        return VStack(alignment: .leading, spacing: 16) {
            // 1. Efficiency & Continuous-Learning Telemetry Strip
            Card {
                LazyVGrid(
                    columns: [
                        GridItem(.flexible(), spacing: 10),
                        GridItem(.flexible(), spacing: 10),
                        GridItem(.flexible(), spacing: 10),
                        GridItem(.flexible(), spacing: 10),
                    ],
                    spacing: 10
                ) {
                    MetricTile(
                        icon: "brain.head.profile",
                        label: "Account Memories",
                        value: "\(stats?.totalMemories ?? 0)",
                        detail: "\(stats?.distinctOrigins ?? 0) origins · \(stats?.fastPathsCount ?? 0) fast paths",
                        tint: Palette.accent
                    )
                    MetricTile(
                        icon: "flame.fill",
                        label: "Hot-Path Recalls",
                        value: "\(stats?.totalRecalls ?? 0)",
                        detail: "\(stats?.totalSuccesses ?? 0) verified completions",
                        tint: Palette.live
                    )
                    MetricTile(
                        icon: "gauge.with.dots.needle.67percent",
                        label: "Avg Steps Learned",
                        value: stats?.avgStepsLearned.map { String(format: "%.1f", $0) } ?? "—",
                        detail: "vs 24-step cold baseline",
                        tint: Palette.accent
                    )
                    MetricTile(
                        icon: "bolt.badge.clock.fill",
                        label: "Completion Speedup",
                        value: "+\(Int((stats?.estimatedSpeedupPct ?? 0).rounded()))%",
                        detail: env?.encryptionArmed == true ? "XChaCha20 E2EE Cloud Env" : "Account: \(memAccountId)",
                        tint: Palette.live
                    )
                }
            }

            // 2. Per-Account Memory Cloud Data Env Configuration Card
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        Image(systemName: "icloud.shield.fill")
                            .font(.system(size: 14))
                            .foregroundStyle(Palette.accent)
                        Text("Per-Account Memory Cloud Data Environment")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        PillBadge(text: "XChaCha20-Poly1305 E2EE", tint: Palette.live)
                        if env?.envOverrideActive == true {
                            PillBadge(text: "HOLLOW_MEMORY_* ENV ACTIVE", tint: Palette.accent)
                        }
                        Spacer(minLength: 0)

                        Button {
                            Task { await model.syncAgentMemoryCloud(profileId: profileId) }
                        } label: {
                            Label(
                                model.agentMemoryBusy ? "Syncing…" : "Sync Cloud Now",
                                systemImage: "arrow.triangle.2.circlepath.icloud.fill"
                            )
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                        .disabled(!model.serverState.isRunning || model.agentMemoryBusy)
                    }

                    Text("Isolates all learned fast-paths, selector landmarks, domain facts, and pitfall guards per Account ID. High-frequency proven memories are ranked higher on every step so repeat workflows finish faster.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)

                    Picker("Cloud Provider", selection: $memProvider) {
                        ForEach(MemoryCloudProviderModel.allCases, id: \.self) { p in
                            Text(p.label).tag(p)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)

                    TwoColumnRow(spacing: 12) {
                        FieldRow(label: "Account ID") {
                            MonoField(placeholder: "e.g. acct-growth-01", text: $memAccountId)
                        }
                    } trailing: {
                        FieldRow(label: "E2EE Key") {
                            SecureMonoField(
                                placeholder: env?.encryptionArmed == true
                                    ? "Passphrase armed (leave blank to keep)"
                                    : "Optional cross-device E2EE passphrase",
                                text: $memPassphrase
                            )
                        }
                    }

                    switch memProvider {
                    case .encryptedCloudFolder:
                        FieldRow(label: "Cloud Dir") {
                            HStack(spacing: 8) {
                                MonoField(
                                    placeholder: env?.effectiveFolderPath ?? "~/Library/Application Support/Hollow/memory-cloud",
                                    text: $memFolderPath
                                )
                                Button("Choose…") {
                                    let panel = NSOpenPanel()
                                    panel.canChooseDirectories = true
                                    panel.canChooseFiles = false
                                    panel.canCreateDirectories = true
                                    if panel.runModal() == .OK, let url = panel.url {
                                        memFolderPath = url.path
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                            }
                        }
                    case .hollowMemoryCloud:
                        TwoColumnRow(spacing: 12) {
                            FieldRow(label: "Cloud URL") {
                                MonoField(placeholder: "https://memory.hollowbrowser.com", text: $memEndpointUrl)
                            }
                        } trailing: {
                            FieldRow(label: "API Token") {
                                SecureMonoField(
                                    placeholder: env?.hasApiToken == true
                                        ? "Token sealed (leave blank to keep)"
                                        : "Bearer API token",
                                    text: $memApiToken
                                )
                            }
                        }
                    }

                    HStack(spacing: 16) {
                        Toggle("Hot-Path Auto-Recall", isOn: $memAutoRecall)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Toggle("Continuous Post-Attempt Learning", isOn: $memAutoLearn)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Toggle("Auto-Sync Cloud Env", isOn: $memAutoCloudSync)
                            .toggleStyle(.checkbox)
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Spacer(minLength: 0)

                        Button {
                            showMemoryEnvSnippet.toggle()
                        } label: {
                            Label("Data Env Vars", systemImage: "terminal")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                        Button {
                            let input = AgentMemoryEnvInputModel(
                                accountId: memAccountId.trimmingCharacters(in: .whitespacesAndNewlines),
                                provider: memProvider,
                                endpointUrl: memEndpointUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                                folderPath: memFolderPath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : memFolderPath,
                                autoRecall: memAutoRecall,
                                autoLearn: memAutoLearn,
                                autoCloudSync: memAutoCloudSync,
                                apiToken: memApiToken.isEmpty ? nil : memApiToken,
                                encryptionPassphrase: memPassphrase.isEmpty ? nil : memPassphrase
                            )
                            Task {
                                if await model.saveAgentMemoryEnv(input, profileId: profileId) {
                                    memApiToken = ""
                                    memPassphrase = ""
                                }
                            }
                        } label: {
                            Label("Save Account Env", systemImage: "checkmark.shield.fill")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                        .disabled(!model.serverState.isRunning || model.agentMemoryBusy || memAccountId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }

                    if let synced = env?.lastSyncedAt {
                        Text("Last encrypted sync: \(synced) · Rev #\(env?.lastRevision ?? 0) (\(env?.lastEncryptedBytes ?? 0) bytes)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                    }
                    if let err = env?.lastError, !err.isEmpty {
                        InlineError(message: err)
                    }

                    if showMemoryEnvSnippet, let snippet = env?.envVarsTemplate {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("PORTABLE ACCOUNT CLOUD DATA ENV (.env)")
                                    .font(Typo.monoSmall.weight(.semibold))
                                    .foregroundStyle(Palette.textDim)
                                Spacer()
                                Button(copiedEnvSnippet ? "Copied" : "Copy Env") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(snippet, forType: .string)
                                    copiedEnvSnippet = true
                                    Task {
                                        try? await Task.sleep(for: .seconds(1.5))
                                        copiedEnvSnippet = false
                                    }
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, compact: true))
                            }
                            Text(snippet)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)
                                .padding(8)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(Palette.inset)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .textSelection(.enabled)
                        }
                    }
                }
            }

            // 3. Learned Memory Explorer & Operator Rule Studio
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        Text("Learned Account Memory Bank")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        PillBadge(text: "\(memories.count) shown", tint: Palette.accent)
                        Spacer(minLength: 0)

                        Button {
                            withAnimation(.easeOut(duration: 0.15)) {
                                showNewMemoryComposer.toggle()
                            }
                        } label: {
                            Label(showNewMemoryComposer ? "Close" : "+ Teach Memory", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: !showNewMemoryComposer, compact: true))

                        if !(bank?.memories.isEmpty ?? true) {
                            Button("Clear Bank") {
                                Task { await model.clearAgentMemories(origin: nil, profileId: profileId) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }

                    // Filter & Search Bar
                    HStack(spacing: 6) {
                        memoryFilterPill(id: "all", label: "All")
                        ForEach(AgentMemoryKindModel.allCases, id: \.rawValue) { kind in
                            memoryFilterPill(id: kind.rawValue, label: kind.label)
                        }
                        Spacer(minLength: 8)
                        MonoField(placeholder: "Filter by origin, selector, or keyword…", text: $memorySearchQuery)
                            .frame(maxWidth: 260)
                    }

                    // Operator Rule / Domain Memory Composer
                    if showNewMemoryComposer {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 8) {
                                Picker("Kind", selection: $newMemKind) {
                                    ForEach(AgentMemoryKindModel.allCases, id: \.self) { k in
                                        Text(k.label).tag(k)
                                    }
                                }
                                .frame(width: 170)

                                MonoField(placeholder: "Origin (e.g. https://github.com or *)", text: $newMemOrigin)
                                MonoField(placeholder: "Short title (e.g. Dismiss cookie modal first)", text: $newMemTitle)
                            }
                            MonoField(
                                placeholder: "Actionable fast-path, selector hint, or rule the agent should recall…",
                                text: $newMemContent
                            )
                            HStack {
                                MonoField(placeholder: "Optional trigger keywords (space/comma separated)", text: $newMemKeywords)
                                Button {
                                    let input = CreateAgentMemoryInputModel(
                                        profileId: profileId,
                                        origin: newMemOrigin.trimmingCharacters(in: .whitespacesAndNewlines),
                                        kind: newMemKind,
                                        title: newMemTitle.trimmingCharacters(in: .whitespacesAndNewlines),
                                        content: newMemContent.trimmingCharacters(in: .whitespacesAndNewlines),
                                        triggerKeywords: newMemKeywords.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : newMemKeywords
                                    )
                                    Task {
                                        if await model.createAgentMemory(input, profileId: profileId) {
                                            newMemTitle = ""
                                            newMemContent = ""
                                            newMemKeywords = ""
                                            showNewMemoryComposer = false
                                        }
                                    }
                                } label: {
                                    Label("Pin to Account Memory", systemImage: "pin.fill")
                                }
                                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                                .disabled(
                                    newMemTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                        || newMemContent.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                )
                            }
                        }
                        .padding(10)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    // Memory Rows
                    if memories.isEmpty {
                        Text("No memories match this filter yet. Run any autonomous task on this profile — winning action trajectories, self-heals, and pitfall lessons will populate here automatically.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .padding(.vertical, 10)
                    } else {
                        VStack(spacing: 8) {
                            ForEach(memories) { item in
                                memoryRowCard(item)
                            }
                        }
                    }
                }
            }
        }
    }

    private func memoryFilterPill(id: String, label: String) -> some View {
        let selected = memoryKindFilter == id
        return Button {
            memoryKindFilter = id
        } label: {
            Text(label)
                .font(Typo.monoSmall.weight(selected ? .semibold : .regular))
                .foregroundStyle(selected ? Palette.text : Palette.textDim)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(selected ? Palette.accent.opacity(0.2) : Palette.inset)
                .clipShape(Capsule())
        }
        .buttonStyle(.plain)
    }

    private func memoryRowCard(_ item: AgentMemoryItemModel) -> some View {
        let kindTint: Color = {
            switch item.kind {
            case .fastPath: return Palette.live
            case .pitfallAvoidance: return Palette.starting
            case .selectorHint: return Palette.accent
            case .domainFact: return Palette.textDim
            case .operatorRule: return Palette.accent
            }
        }()

        return HStack(alignment: .top, spacing: 10) {
            Image(systemName: item.kind.icon)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(kindTint)
                .frame(width: 26, height: 26)
                .background(kindTint.opacity(0.14))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))

            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    PillBadge(text: item.kind.label.uppercased(), tint: kindTint)
                    Text(item.title)
                        .font(Typo.small.weight(.semibold))
                        .foregroundStyle(Palette.text)
                    PillBadge(text: item.origin, tint: Palette.textDim)
                    if item.recallCount > 0 {
                        PillBadge(text: "CALLED \(item.recallCount)×", tint: Palette.live)
                    }
                    if let avg = item.avgStepsToComplete {
                        PillBadge(text: String(format: "%.1f STEPS", avg), tint: Palette.accent)
                    }
                    Spacer(minLength: 0)
                    Text("\(Int((item.confidence * 100).rounded()))% conf")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                }

                Text(item.content)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }

            Button {
                Task { await model.deleteAgentMemory(id: item.id, profileId: profileId) }
            } label: {
                Image(systemName: "trash")
                    .font(.system(size: 11))
                    .foregroundStyle(Palette.textFaint)
            }
            .buttonStyle(.plain)
            .help("Remove memory from account bank")
        }
        .padding(10)
        .background(Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func filteredMemories(from items: [AgentMemoryItemModel]) -> [AgentMemoryItemModel] {
        let q = memorySearchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return items.filter { item in
            let matchesKind = memoryKindFilter == "all" || item.kind.rawValue == memoryKindFilter
            guard matchesKind else { return false }
            guard !q.isEmpty else { return true }
            return item.title.lowercased().contains(q)
                || item.content.lowercased().contains(q)
                || item.origin.lowercased().contains(q)
                || (item.triggerKeywords?.lowercased().contains(q) ?? false)
        }
    }

    private func seedMemoryEnvDraftIfNeeded() {
        guard !didSeedMemoryEnv, let env = model.agentMemoryBank?.env else { return }
        didSeedMemoryEnv = true
        memAccountId = env.accountId
        memProvider = env.provider
        memEndpointUrl = env.endpointUrl
        memFolderPath = env.effectiveFolderPath
        memAutoRecall = env.autoRecall
        memAutoLearn = env.autoLearn
        memAutoCloudSync = env.autoCloudSync
    }

    // MARK: - Mode 3: Playbooks, Trust & Execution Guards

    private var playbooksAndControlsContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            savedPlaybooksCard
            learnedTrustAndShortcutsCard
            executionGuardsCard
            promptHistoryCard
        }
    }

    private var savedPlaybooksCard: some View {
        let playbooks = model.savedPlaybooks
        let pendingHeals = playbooks.flatMap { pb in
            (pb.pendingHeals ?? []).map { (playbook: pb, heal: $0) }
        }

        return Card {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Hybrid Playbooks & Selector Self-Heals")
                        .font(Typo.heading)
                        .foregroundStyle(Palette.text)
                    PillBadge(text: "\(playbooks.count)", tint: Palette.accent)
                    Spacer()
                }

                if playbooks.isEmpty {
                    Text("No saved playbooks yet. Record a demonstration inside the browser (⌘K → Record Playbook) or create one in the Agents hub.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                } else {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(playbooks) { pb in
                                Button {
                                    let params = pb.parameters ?? []
                                    if params.isEmpty {
                                        Task { await model.runSavedPlaybook(profileId: profileId, playbook: pb) }
                                    } else {
                                        var defaults: [String: String] = [:]
                                        for p in params { defaults[p.name] = p.defaultValue ?? "" }
                                        playbookParamValues = defaults
                                        selectedPlaybookForParams = pb
                                    }
                                } label: {
                                    HStack(spacing: 6) {
                                        Image(systemName: "play.circle.fill")
                                            .foregroundStyle(Palette.accent)
                                        Text(pb.name)
                                            .font(Typo.monoSmall.weight(.semibold))
                                            .foregroundStyle(Palette.text)
                                        Text("v\(pb.version)")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(Palette.inset)
                                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                }
                                .buttonStyle(.plain)
                                .disabled(isRunning)
                            }
                        }
                    }
                }

                if let selected = selectedPlaybookForParams {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Run “\(selected.name)”")
                            .font(Typo.small.weight(.semibold))
                        ForEach(selected.parameters ?? [], id: \.name) { param in
                            MonoField(
                                placeholder: "\(param.name): \(param.description)",
                                text: Binding(
                                    get: { playbookParamValues[param.name] ?? "" },
                                    set: { playbookParamValues[param.name] = $0 }
                                )
                            )
                        }
                        HStack {
                            Button("Run Playbook") {
                                let pb = selected
                                let vals = playbookParamValues
                                selectedPlaybookForParams = nil
                                Task { await model.runSavedPlaybook(profileId: profileId, playbook: pb, params: vals) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                            Button("Cancel") { selectedPlaybookForParams = nil }
                                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        }
                    }
                    .padding(10)
                    .background(Palette.inset)
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }

                if !pendingHeals.isEmpty {
                    ForEach(pendingHeals, id: \.heal.id) { item in
                        HStack(spacing: 8) {
                            PillBadge(text: "QUARANTINED HEAL", tint: Palette.starting)
                            Text("\(item.playbook.name): \(item.heal.originalLocator) → \(item.heal.proposedLocator)")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                            Spacer()
                            Button("Promote") {
                                Task { await model.promotePlaybookHeals(playbookId: item.playbook.id, healIds: [item.heal.healId]) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true, compact: true))
                            Button("Discard") {
                                Task { await model.discardPlaybookHeals(playbookId: item.playbook.id) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                        }
                    }
                }
            }
        }
    }

    private var learnedTrustAndShortcutsCard: some View {
        let records = model.profileOriginTrust[profileId] ?? []
        return Card {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("In-Browser Co-Pilot Shortcuts & Learned Site Trust")
                        .font(Typo.heading)
                        .foregroundStyle(Palette.text)
                    Spacer()
                    if !records.isEmpty {
                        Button("Reset All Trust") {
                            Task { await model.resetProfileOriginTrust(profileId: profileId, origin: nil) }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                }

                HStack(spacing: 8) {
                    shortcutChip("⌘K", "Command Bar")
                    shortcutChip("⌥Click", "Pin Element")
                    shortcutChip("⌘⇧E", "Region Snip")
                    shortcutChip("⌘⇧A", "Side Cockpit")
                }

                if !records.isEmpty {
                    ForEach(records.prefix(6)) { rec in
                        HStack(spacing: 8) {
                            Text(rec.origin)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.text)
                            PillBadge(text: rec.tierLabel, tint: Palette.live)
                            Text("\(rec.cleanRuns) clean runs")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                            Spacer()
                            Button("Reset") {
                                Task { await model.resetProfileOriginTrust(profileId: profileId, origin: rec.origin) }
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                        }
                    }
                }
            }
        }
    }

    private func shortcutChip(_ keys: String, _ label: String) -> some View {
        HStack(spacing: 5) {
            Text(keys)
                .font(Typo.monoSmall.weight(.semibold))
                .foregroundStyle(Palette.accent)
            Text(label)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Palette.inset)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var executionGuardsCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Execution Guards, Proofs & Sandboxed Uploads")
                        .font(Typo.heading)
                        .foregroundStyle(Palette.text)
                    Spacer()
                    if hasConfiguredOptions {
                        Button("Reset Options") {
                            resetTaskOptions()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                }

                HStack(spacing: 12) {
                    FieldRow(label: "Max Steps") {
                        MonoField(placeholder: "24 (1–64)", text: $maxStepsInput)
                            .frame(width: 110)
                    }
                    Picker("Closure Tier", selection: $closureTierSelection) {
                        Text("Auto").tag("auto")
                        Text("Skim (5s)").tag("skim")
                        Text("Human Gate").tag("human_gate")
                    }
                    .frame(width: 210)

                    Picker("Cadence", selection: $inputRealismSelection) {
                        Text("Profile Default").tag("profile_default")
                        Text("Natural Seeded").tag("natural_seeded")
                        Text("Instant").tag("instant")
                    }
                    .frame(width: 220)
                }

                // Completion Proofs
                HStack(spacing: 8) {
                    Picker("Proof", selection: $newProofKind) {
                        Text("URL matches").tag("url_matches")
                        Text("Title contains").tag("title_contains")
                        Text("Page contains").tag("page_text_contains")
                        Text("Selector present").tag("selector_present")
                        Text("Cookie present").tag("cookie_present")
                    }
                    .labelsHidden()
                    .frame(width: 155)

                    MonoField(placeholder: "Completion proof value…", text: $newProofValue)

                    Button("Add Proof") {
                        let v = newProofValue.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !v.isEmpty else { return }
                        var spec = ProofSpecInputModel(type: newProofKind)
                        switch newProofKind {
                        case "url_matches": spec.pattern = v
                        case "title_contains", "page_text_contains": spec.substring = v
                        case "selector_present": spec.selector = v
                        case "cookie_present": spec.name = v
                        default: break
                        }
                        proofEntries.append(spec)
                        newProofValue = ""
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                }

                if !proofEntries.isEmpty {
                    HStack(spacing: 6) {
                        ForEach(Array(proofEntries.enumerated()), id: \.offset) { idx, item in
                            HStack(spacing: 4) {
                                Text(item.summaryLabel)
                                    .font(Typo.monoSmall)
                                Button {
                                    proofEntries.remove(at: idx)
                                } label: {
                                    Image(systemName: "xmark.circle.fill")
                                        .font(.system(size: 10))
                                }
                                .buttonStyle(.plain)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(Palette.inset)
                            .clipShape(Capsule())
                        }
                    }
                }

                // Sandboxed Uploads + Credentials Import
                HStack(spacing: 8) {
                    Button {
                        stageUploadFileViaDialog()
                    } label: {
                        Label("Stage File Upload…", systemImage: "arrow.up.doc")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))

                    Button {
                        importCredentialFile()
                    } label: {
                        Label("Import Credentials (JSON/CSV)…", systemImage: "square.and.arrow.down")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))

                    if !model.stagedUploadFiles.isEmpty {
                        Text("\(model.stagedUploadFiles.count) file(s) staged in task-uploads/")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                    if !credentialEntries.isEmpty {
                        PillBadge(text: "\(credentialEntries.count) inline cred(s)", tint: Palette.starting)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var promptHistoryCard: some View {
        let history = model.agentPromptHistory
        if !history.isEmpty {
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Recent Mission Directives")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Spacer()
                        Button("Clear") {
                            model.clearAgentPromptHistory()
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
                    }
                    ForEach(Array(history.prefix(6).enumerated()), id: \.offset) { _, item in
                        Button {
                            prompt = item
                            activeTab = .stage
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: "clock.arrow.circlepath")
                                    .font(.system(size: 10))
                                    .foregroundStyle(Palette.textFaint)
                                Text(item)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .lineLimit(1)
                                Spacer()
                                Text("Use")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.accent)
                            }
                            .padding(.vertical, 4)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    // MARK: - Helpers & Actions

    private func decodeMirrorDataUrl(_ dataUrl: String) -> NSImage? {
        guard let commaIdx = dataUrl.firstIndex(of: ",") else { return nil }
        let b64 = String(dataUrl[dataUrl.index(after: commaIdx)...])
        guard let data = Data(base64Encoded: b64, options: .ignoreUnknownCharacters) else {
            return nil
        }
        return NSImage(data: data)
    }

    private func consumePendingPrompt() {
        guard let pending = model.pendingAgentPrompt else { return }
        prompt = pending
        model.pendingAgentPrompt = nil
    }

    private func resetTaskOptions() {
        targetUrl = ""
        maxStepsInput = ""
        credentialEntries = []
        revealedCredentialIndices = []
        closureTierSelection = "auto"
        inputRealismSelection = "profile_default"
        proofEntries = []
        newProofValue = ""
    }

    private func stageUploadFileViaDialog() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            DispatchQueue.main.async {
                _ = self.model.stageTaskUploadFile(from: url)
            }
        }
    }

    private func runTask() {
        let task = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty, liveTask == nil else { return }
        let url = targetUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let parsedSteps = Int(maxStepsInput.trimmingCharacters(in: .whitespacesAndNewlines))
        let maxSteps = parsedSteps.flatMap { $0 > 0 ? min($0, 64) : nil }
        let creds = credentialEntries.filter { !$0.site.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        let realism = inputRealismSelection == "profile_default" ? nil : inputRealismSelection
        let tier = closureTierSelection == "auto" ? nil : closureTierSelection
        let proofs = proofEntries
        scrubbedStepIndex = nil
        Task {
            await model.startAgentTask(
                profileId: profileId,
                task: task,
                url: url.isEmpty ? nil : url,
                maxSteps: maxSteps,
                credentials: creds,
                requireActionApproval: requireActionApproval,
                targetTabId: pinnedTabId,
                closureTier: tier,
                inputRealism: realism,
                proofs: proofs
            )
            await model.refreshProfileAgentMirror(profileId: profileId)
        }
    }

    private func cancelTask(id: String) {
        Task {
            await model.cancelAgentTask(id: id)
            let state = model.agentTasks.first(where: { $0.id == id })?.state
            if state != "cancelled", model.banner?.text == "Task cancelled." {
                model.banner = Banner(
                    level: .info,
                    text: state.map { "Cancellation requested. Latest task status: \($0)." }
                        ?? "Cancellation requested; the final task status is unavailable."
                )
            }
        }
    }

    private func importCredentialFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json, .commaSeparatedText, .plainText]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            do {
                let data = try Data(contentsOf: url)
                let parsed = try JSONDecoder().decode([SiteCredentialModel].self, from: data)
                DispatchQueue.main.async {
                    self.credentialEntries.append(contentsOf: parsed)
                }
            } catch {
                do {
                    let text = try String(contentsOf: url, encoding: .utf8)
                    var entries: [SiteCredentialModel] = []
                    for line in text.split(whereSeparator: \.isNewline) where !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        let parts = line.split(separator: ",", omittingEmptySubsequences: false)
                        if parts.count >= 3 {
                            entries.append(SiteCredentialModel(
                                site: String(parts[0]).trimmingCharacters(in: .whitespacesAndNewlines),
                                username: String(parts[1]).trimmingCharacters(in: .whitespacesAndNewlines),
                                password: String(parts[2]).trimmingCharacters(in: .whitespacesAndNewlines)
                            ))
                        }
                    }
                    if !entries.isEmpty {
                        DispatchQueue.main.async {
                            self.credentialEntries.append(contentsOf: entries)
                        }
                    }
                } catch { /* silent */ }
            }
        }
    }
}
