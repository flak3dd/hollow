//
//  FirstRunTourView.swift
//  Hollow
//
//  Dismissible first-run guidance.
//

import SwiftUI

struct FirstRunTourView: View {
    var onDismiss: () -> Void

    @State private var step = 0

    private let steps: [(icon: String, title: String, body: String)] = [
        (
            "server.rack",
            "Start the local server",
            "Hollow uses hollow-api to manage profiles. It normally starts when Hollow opens; otherwise, start it from Server. If it fails, check the error and Logs. The hollow-api executable must be available."
        ),
        (
            "person.crop.rectangle.stack",
            "Create and launch a profile",
            "Use the sidebar + button or ⌘N to create a profile. A plain launch needs a supported installed browser or configured engine. Each profile uses its own browser data directory."
        ),
        (
            "network",
            "Add a proxy or identity",
            "These are optional. Create them in their libraries and attach them from the profile’s Overview. Check your configuration before relying on it."
        ),
        (
            "paintpalette",
            "Choose a browser skin",
            "Appearance changes the web panel and the skin used by themed launches. Themed launch requires a compatible engine pinned in Hollow’s data root; it is not downloaded automatically."
        ),
        (
            "checklist",
            "Ready to work",
            "Keep the server running while you use profiles. Stopping or restarting it attempts to stop tracked browsers and ends in-memory agent tasks; stop failures may not be reported. Find setup notes in Help and reopen this tour from Preferences."
        ),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Getting started")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Step \(step + 1) of \(steps.count)")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
                Spacer(minLength: 12)
                Button("Skip tour") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .help("Close the tour; you can reopen it in Preferences")
            }
            .padding(20)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            let current = steps[step]
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Image(systemName: current.icon)
                        .font(.system(.largeTitle, weight: .medium))
                        .foregroundStyle(Palette.accent)
                        .frame(width: 44, height: 44)
                        .background(Palette.inset)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .accessibilityHidden(true)
                    Text(current.title)
                        .font(.system(.title2, weight: .semibold))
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
                    Button("Done") { onDismiss() }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .keyboardShortcut(.defaultAction)
                }
            }
            .padding(20)
        }
        .frame(minWidth: 440, idealWidth: 500, minHeight: 380, idealHeight: 420)
        .background(Palette.panel)
    }
}
