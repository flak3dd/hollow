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

    private let steps: [(icon: String, badge: String, title: String, body: String)] = [
        (
            "server.rack",
            "LOCAL-FIRST ENGINE",
            "Your local workspace is private by default",
            "Hollow runs hollow-api locally on loopback (127.0.0.1) so your profiles, staged cookie jars, and Keychain-sealed proxy secrets stay strictly on your Mac. The server starts automatically when Hollow opens."
        ),
        (
            "person.crop.rectangle.stack",
            "ISOLATED PROFILES",
            "Create profiles with coherent blueprints & proxies",
            "Press ⌘N or click + to build a profile with its own data directory, 30 Chrome/Edge crowd blueprints, reusable Geo Identities, and optional Require Proxy locks to prevent accidental direct-IP launches."
        ),
        (
            "checkmark.shield",
            "10-GATE COHERENCE",
            "Audit pre-launch & repair config drift in one click",
            "Open any profile’s Fingerprint tab to run the 4-Pillar, 10-Gate Coherence & Hygiene Audit—even while stopped. Review the Short Audit Report, hit Quick Fix Config to align mismatched browser settings, or selectively purge stale WAF tokens without logging out."
        ),
        (
            "brain.head.profile",
            "AI AGENTS & 76 MCP TOOLS",
            "Automate visually or connect Claude, Cursor & Codex",
            "Use the built-in Profile Agent with Ollama, vLLM, LM Studio, or hosted OpenAI-compatible models (with one-click endpoint health probes), or wire hollow-mcp over stdio for 76 native MCP browser tools."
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
                                .foregroundStyle(serverRunning ? Palette.liveInk : Palette.startingInk)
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
                            .foregroundStyle(Palette.accentInk)
                            .frame(width: 44, height: 44)
                            .background(Palette.inset)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .accessibilityHidden(true)
                        Text(current.badge)
                            .font(.system(size: 10, weight: .bold, design: .monospaced))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(Palette.accent.opacity(0.14), in: Capsule())
                            .foregroundStyle(Palette.accentInk)
                    }
                    Text(current.title)
                        .font(.system(size: 19, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text(current.body)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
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
