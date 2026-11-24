//
//  FirstRunTourView.swift
//  Hollow
//
//  Dismissible, interactive first-run onboarding sheet.
//

import SwiftUI

struct FirstRunTourView: View {
    var serverRunning: Bool = true
    var onCreateProfile: (() -> Void)? = nil
    var onDismiss: () -> Void

    @State private var step = 0

    // Plain language, short, and only claims the app can back up: data lives
    // in Hollow's data folder (proxy passwords encrypted), the server listens on loopback,
    // and agent traffic goes to whichever model provider the user picks.
    private let steps: [(icon: String, badge: String, title: String, body: String, whereToFind: String)] = [
        (
            "server.rack",
            "Local server",
            "Hollow runs a small server on your Mac",
            "It starts when Hollow opens and only accepts connections from this Mac. Profiles and settings are stored in Hollow’s data folder on this Mac, with proxy passwords encrypted.",
            "System › Server"
        ),
        (
            "person.crop.rectangle.stack",
            "Profiles",
            "Each profile is its own browser",
            "A profile keeps its own cookies, settings and browser data, and can use its own proxy. Press ⌘N to create one.",
            "Profiles in the sidebar, or ⌘N"
        ),
        (
            "checkmark.shield",
            "Checks",
            "Check a profile before you launch it",
            "Checks look for setup problems, such as a time zone that doesn’t match the proxy, and can fix many of them for you. They work while the browser is stopped.",
            "Open a profile › Checks tab"
        ),
        (
            "brain.head.profile",
            "Agents",
            "Let an agent use a profile",
            "Connect a local or hosted model to let an agent browse with a profile, or connect tools like Claude or Cursor through hollow-mcp. Agent requests go to the model provider you choose.",
            "Workspace › Agents"
        ),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Welcome to Hollow")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    HStack(spacing: 8) {
                        Text("Step \(step + 1) of \(steps.count)")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        HStack(spacing: 5) {
                            Circle()
                                .fill(serverRunning ? Palette.live : Palette.starting)
                                .frame(width: 6, height: 6)
                            Text(serverRunning ? "Local server online" : "Starting local server…")
                                .font(Typo.small)
                                .foregroundStyle(serverRunning ? Palette.live : Palette.starting)
                        }
                    }
                }
                Spacer(minLength: 12)
                Button("Skip") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .keyboardShortcut(.cancelAction)
                    .help("Close onboarding; you can reopen it anytime from Preferences")
            }
            .padding(20)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            let current = steps[step]
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(spacing: 12) {
                        Image(systemName: current.icon)
                            .font(.system(size: 22, weight: .medium))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 44, height: 44)
                            .background(Palette.inset)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .accessibilityHidden(true)
                        Text(current.badge)
                            .font(Typo.small.weight(.semibold))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(Palette.accent.opacity(0.14), in: Capsule())
                            .foregroundStyle(Palette.accent)
                    }
                    Text(current.title)
                        .font(.system(.title2, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text(current.body)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                    Label {
                        Text("Where to find it: \(current.whereToFind)")
                    } icon: {
                        Image(systemName: "location")
                    }
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .padding(.top, 2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(24)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)

            // Progress pills
            HStack(spacing: 6) {
                ForEach(0..<steps.count, id: \.self) { idx in
                    Button {
                        step = idx
                    } label: {
                        Capsule()
                            .fill(idx == step ? Palette.accent : Palette.stroke)
                            .frame(width: idx == step ? 24 : 8, height: 6)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Go to step \(idx + 1)")
                }
                Spacer()
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 12)

            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack(spacing: 10) {
                Button("Back") { step -= 1 }
                    .buttonStyle(SlabButtonStyle())
                    .disabled(step == 0)
                Spacer(minLength: 12)
                if step < steps.count - 1 {
                    Button("Next") { step += 1 }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .keyboardShortcut(.defaultAction)
                } else {
                    if let onCreateProfile, serverRunning {
                        Button("Explore workspace") { onDismiss() }
                            .buttonStyle(SlabButtonStyle())
                        Button {
                            onDismiss()
                            onCreateProfile()
                        } label: {
                            Label("Create first profile", systemImage: "plus")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .keyboardShortcut(.defaultAction)
                    } else {
                        Button("Get started") { onDismiss() }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                            .keyboardShortcut(.defaultAction)
                    }
                }
            }
            .padding(20)
        }
        .frame(minWidth: 460, idealWidth: 520, minHeight: 400, idealHeight: 440)
        .background(Palette.panel)
    }
}
