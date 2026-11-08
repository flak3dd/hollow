//
//  HelpView.swift
//  Hollow
//
//  Getting started, keyboard cheatsheet, and product notes.
//

import SwiftUI

struct HelpView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SectionLabel(text: "Help")
                Text("Hollow is a local operator console for isolated browser profiles.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)

                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Getting started")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        bullet("Start the local server from the sidebar or Server pane.")
                        bullet("Create a profile, attach a proxy / identity / persona if needed.")
                        bullet("Launch (or Launch themed). The cookie list and the fingerprint report need a live browser; importing cookies while a profile is stopped stages them for its next launch.")
                        bullet("A proxied profile sends its HTTP through the proxy only. WebRTC's non-proxied UDP and QUIC are disabled at launch, and loopback / link-local destinations are refused, so the page cannot reach this machine around it.")
                        bullet("Deleting a profile stops its browser and its proxy endpoint first.")
                        bullet("Archives are unsigned: checksum verifies integrity, not trust.")
                    }
                }

                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Keyboard")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        row("⌘N", "New profile")
                        row("⌘R", "Refresh")
                        row("⌘S", "Save profile draft")
                        row("↑ / ↓", "Move profile selection in the sidebar")
                        row("Esc", "Clear profile filter")
                    }
                }

                Card {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Notes")
                            .font(Typo.heading)
                            .foregroundStyle(Palette.text)
                        Text("Preferences control themed launch default, auto-start, effects, and quit confirm while browsers are live. Appearance skins the HTML panel / themed engine — not the operator chrome.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .padding(18)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func bullet(_ text: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text("·")
                .font(Typo.body)
                .foregroundStyle(Palette.accent)
            Text(text)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func row(_ key: String, _ label: String) -> some View {
        HStack(spacing: 12) {
            Text(key)
                .font(Typo.mono)
                .foregroundStyle(Palette.accent)
                .frame(width: 72, alignment: .leading)
            Text(label)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            Spacer(minLength: 0)
        }
    }
}
