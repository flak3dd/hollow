//
//  FirstRunTourView.swift
//  Hollow
//
//  First-run setup. Each step does the thing rather than describing where it
//  lives: create a profile, add a proxy (optional), launch and check, and
//  optionally connect an AI app. Steps tick themselves off from real state.
//

import SwiftUI

struct FirstRunSetup {
    struct Step: Equatable {
        let title: String
        let detail: String
        let done: Bool
        let optional: Bool
    }

    let hasProfile: Bool
    let hasProxy: Bool
    let launchedOrChecked: Bool

    var steps: [Step] {
        [
            Step(title: "Create your first profile",
                 detail: "Each profile is its own browser, with its own cookies, settings and data.",
                 done: hasProfile, optional: false),
            Step(title: "Add a proxy",
                 detail: "Optional. Give a profile its own route; without one it connects directly.",
                 done: hasProxy, optional: true),
            Step(title: "Launch and check",
                 detail: "Open the profile, run its setup check, then launch the browser.",
                 done: launchedOrChecked, optional: false),
            Step(title: "Connect an AI app",
                 detail: "Optional. Let Claude Desktop or Cursor drive your profiles through MCP.",
                 done: false, optional: true),
        ]
    }

    var requiredDone: Int { steps.filter { !$0.optional && $0.done }.count }
    var requiredCount: Int { steps.filter { !$0.optional }.count }
}

struct FirstRunTourView: View {
    var model: AppModel? = nil
    var onNavigate: ((NavItem) -> Void)? = nil
    var onCreateProfile: (() -> Void)? = nil
    var onDismiss: () -> Void

    private var setup: FirstRunSetup {
        guard let model else { return FirstRunSetup(hasProfile: false, hasProxy: false, launchedOrChecked: false) }
        return FirstRunSetup(
            hasProfile: !model.profiles.isEmpty,
            hasProxy: !model.proxies.isEmpty,
            launchedOrChecked: !model.running.isEmpty || !model.coherenceReports.isEmpty
        )
    }

    private var serverRunning: Bool { model?.serverState.isRunning ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Set up Hollow")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("\(setup.requiredDone) of \(setup.requiredCount) essentials done · everything stays on this Mac")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer(minLength: 12)
                Button("Later") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)
                    .help("Close setup; reopen it from Settings › General")
            }
            .padding(DesignTokens.Space.lg + 4)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            VStack(alignment: .leading, spacing: DesignTokens.Space.md) {
                ForEach(Array(setup.steps.enumerated()), id: \.offset) { index, step in
                    HStack(alignment: .top, spacing: DesignTokens.Space.md) {
                        Image(systemName: step.done ? "checkmark.circle.fill" : "\(index + 1).circle")
                            .font(.system(.title3))
                            .foregroundStyle(step.done ? Palette.live : Palette.accent)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(step.title)
                                .font(Typo.value)
                                .foregroundStyle(Palette.text)
                            Text(step.detail)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityValue(step.done ? "done" : (step.optional ? "optional" : "to do"))
                        Spacer(minLength: 8)
                        action(for: index, done: step.done)
                    }
                    .padding(DesignTokens.Space.md)
                    .background(Palette.raised, in: RoundedRectangle(cornerRadius: DesignTokens.Radius.lg, style: .continuous))
                }

                Text("Hollow's local service only accepts connections from this Mac. Profiles and settings are stored in its data folder, with proxy passwords encrypted.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 4)
            }
            .padding(DesignTokens.Space.lg + 4)

            Spacer(minLength: 0)
            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack {
                if !serverRunning {
                    Label("Starting Hollow…", systemImage: "hourglass")
                        .font(Typo.small)
                        .foregroundStyle(Palette.starting)
                }
                Spacer()
                Button("Done") { onDismiss() }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .keyboardShortcut(.defaultAction)
            }
            .padding(DesignTokens.Space.lg + 4)
        }
        .frame(minWidth: 520, idealWidth: 560, minHeight: 440, idealHeight: 480)
        .background(Palette.panel)
    }

    @ViewBuilder
    private func action(for index: Int, done: Bool) -> some View {
        switch index {
        case 0:
            Button(done ? "New profile" : "Create profile") {
                onDismiss()
                onCreateProfile?()
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: !done, compact: true))
            .disabled(!serverRunning || onCreateProfile == nil)
        case 1:
            Button("Add proxy") { onDismiss(); onNavigate?(.proxies) }
                .buttonStyle(SlabButtonStyle(compact: true))
                .disabled(onNavigate == nil)
        case 2:
            Button("Open profile") {
                if let first = model?.profiles.first {
                    onDismiss()
                    onNavigate?(.profile(first.id))
                    model?.profileTabRequest = .fingerprint
                }
            }
            .buttonStyle(SlabButtonStyle(compact: true))
            .disabled(model?.profiles.isEmpty ?? true)
        default:
            Button("Open Agents") { onDismiss(); onNavigate?(.agents) }
                .buttonStyle(SlabButtonStyle(compact: true))
                .disabled(onNavigate == nil)
        }
    }
}
