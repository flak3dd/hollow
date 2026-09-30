//
//  FirstRunTourView.swift
//  Hollow
//
//  Lightweight dismissible first-run tour (A2).
//

import SwiftUI

struct FirstRunTourView: View {
    var onDismiss: () -> Void

    @State private var step = 0

    private let steps: [(icon: String, title: String, body: String)] = [
        (
            "circle.hexagongrid.fill",
            "Welcome to Hollow",
            "Hollow is a local control centre for isolated browser profiles. Each profile gets its own Chromium process, cookies, and optional proxy — nothing is shared between them."
        ),
        (
            "person.crop.rectangle.stack",
            "Profiles",
            "Create a profile from the sidebar (+ or ⌘N). Launch starts a real browser; Stop ends it. Themed launch applies the Appearance skin as a Chrome extension."
        ),
        (
            "network",
            "Proxies, identities & personas",
            "Proxies live in the library and attach per profile. Identities carry geo/locale; personas hold reusable form fields. Attach them from a profile’s Overview tab."
        ),
        (
            "server.rack",
            "Local server",
            "HollowApp starts hollow-api on loopback. Keep it running while you work. Quit stops browsers first, then the API — that order matters."
        ),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Getting started")
                    .font(Typo.title)
                    .foregroundStyle(Palette.text)
                Spacer()
                Button("Skip") { onDismiss() }
                    .buttonStyle(SlabButtonStyle())
                    .accessibilityLabel("Skip tour")
            }
            .padding(18)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            let current = steps[step]
            VStack(alignment: .leading, spacing: 14) {
                Image(systemName: current.icon)
                    .font(.system(size: 28))
                    .foregroundStyle(Palette.accent)
                Text(current.title)
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text(current.body)
                    .font(Typo.body)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)

                HStack(spacing: 6) {
                    ForEach(0..<steps.count, id: \.self) { i in
                        Circle()
                            .fill(i == step ? Palette.accent : Palette.textFaint.opacity(0.4))
                            .frame(width: 6, height: 6)
                    }
                }
                .padding(.top, 8)
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)

            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack {
                if step > 0 {
                    Button("Back") { step -= 1 }
                        .buttonStyle(SlabButtonStyle())
                }
                Spacer()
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
            .padding(18)
        }
        .frame(width: 480, height: 380)
        .background(Palette.panel)
        .environment(\.colorScheme, .dark)
    }
}
