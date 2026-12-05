//
//  HelpView.swift
//  Hollow
//
//  Getting started, keyboard shortcuts, and setup notes.
//

import SwiftUI

struct HelpView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Help")
                        .font(.system(.title, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    Text("Start with the local server, then create and launch a browser profile.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Getting started")
                    Card {
                        VStack(alignment: .leading, spacing: 14) {
                            step("1", "Start the server", "Hollow needs the hollow-api executable. Start it in Server if it is not already running. If startup fails, read the error there and check Logs.")
                            step("2", "Create a profile", "Use the sidebar + button or ⌘N. Add a proxy or identity if you need one; both are optional.")
                            step("3", "Launch a browser", "A plain launch needs a supported installed browser or a configured engine. Live cookie lists and fingerprint reports require a running browser. Cookies imported while stopped are staged for the next launch.")
                            step("4", "Choose a skin if needed", "Panel & browser skin (under System) sets the look of the web panel and themed browser launches. Themed launch requires a compatible engine pinned in Hollow’s data root; it is not downloaded automatically.")
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Setting up a themed engine")
                    Card {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("From a repository checkout, use the data root shown in Server in place of <data root>:")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                            Text("HOLLOW_DATA_DIR=\"<data root>\" ./scripts/fetch-engine.sh")
                                .font(Typo.mono)
                                .foregroundStyle(Palette.text)
                                .textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                            Text("Run this from the repository root. It downloads and pins Chrome for Testing, requiring network access, disk space, curl, unzip and Python 3. A configured pin is also used for plain launches.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Important notes")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            bullet("Stopping or restarting the server attempts to stop tracked browsers and ends in-memory agent tasks. Stop failures may not be reported. Deleting a profile also attempts to stop it first.")
                            bullet("Proxies and identities must be configured for your situation; verify your setup rather than assuming every connection or site behaves as expected.")
                            bullet("Archives are unsigned. A checksum verifies integrity, not the source or trustworthiness of an archive.")
                            bullet("The data root contains profile data and the API token. Keep it and any exports private.")
                            bullet("For engine installation and build prerequisites, see the repository README and docs/hollow-app-build-guide.md.")
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Calm-Browser Co-Pilot & Presence Dial")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            bullet("Whisper (default): zero ambient chrome at rest. Summon on demand with ⌘K Spotlight or ⌃Space inside any input.")
                            bullet("Co-Pilot: shows a single focused ✦ fill affordance, cell-by-cell ghost-diff previews (Tab to apply, ⌘Z to undo), and calm 15-minute ambient sentinels.")
                            bullet("Cockpit: opens the persistent ⌘⇧A Chrome Side Panel companion and evicts the in-page capsule so only one surface is active at a time.")
                            bullet("Vault (@vault:alias): AES-256-GCM origin-pinned credentials injected strictly at the CDP fill boundary — plaintext never reaches the LLM.")
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Mac app keyboard shortcuts")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            row("⌘N", "New profile")
                            row("⌘K", "Open Quick Jump command palette")
                            row("⌘0", "Switch to All Profiles overview")
                            row("⌘I", "Toggle Profile Settings inspector")
                            row("⌘1–⌘5", "Jump to Inspector lens (Route, Device, Coherence, Cookies, AI Rules)")
                            row("⌘S", "Save active Profile, Proxy, or Identity draft")
                            row("⌘R", "Refresh workspace")
                            row("⌘?", "Open Hollow Help & Shortcuts")
                            row("↑ / ↓", "Move profile selection in the sidebar")
                            row("Esc", "Clear sidebar filter or close overlays")
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "In-browser Co-Pilot shortcuts")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            row("⌘K / ⌘⇧K", "In-browser Co-Pilot Spotlight & Playbook recorder")
                            row("⌃Space", "Inline ✦ fill on the focused browser input")
                            row("Tab / ⌘Z", "Apply staged form ghost-diffs / Undo last agent write")
                            row("⌥Click", "Pin exact DOM element into Co-Pilot")
                            row("⌘⇧E", "Vision snip region for multimodal prompt")
                            row("⌘⇧A", "Toggle Chrome Side Panel companion")
                            row("Esc", "Dismiss top transient browser surface or yield task")
                        }
                    }
                }
            }
            .frame(maxWidth: 800, alignment: .leading)
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func step(_ number: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Text(number)
                .font(Typo.value)
                .foregroundStyle(Palette.accentInk)
                .frame(width: 22, height: 22)
                .background(Palette.inset)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(Typo.value)
                    .foregroundStyle(Palette.text)
                Text(detail)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func bullet(_ text: String) -> some View {
        HStack(alignment: .top, spacing: 9) {
            Text("•")
                .foregroundStyle(Palette.accentInk)
                .accessibilityHidden(true)
            Text(text)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func row(_ key: String, _ label: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(key)
                .font(Typo.mono)
                .foregroundStyle(Palette.accentInk)
                .frame(width: 72, alignment: .leading)
            Text(label)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
    }
}
