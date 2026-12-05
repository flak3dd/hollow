//
//  TrialStrip.swift
//  Hollow
//
//  Thin bar at the top of the workspace while the free trial runs: time left,
//  Get Access Key, and Enter Access Key.
//

import SwiftUI

struct TrialStrip: View {
    let expiresAt: Date
    let now: () -> Date
    let onEnterKey: () -> Void
    @Environment(\.openURL) private var openURL

    var body: some View {
        TimelineView(.periodic(from: .now, by: 60)) { _ in
            HStack(spacing: 10) {
                Image(systemName: "hourglass")
                    .font(.system(.subheadline))
                    .foregroundStyle(Palette.accentInk)
                    .accessibilityHidden(true)
                Text("Free trial · \(TrialPolicy.remainingLabel(until: expiresAt, now: now()))")
                    .font(Typo.small)
                    .foregroundStyle(Palette.text)
                Text("Get an access key at hollowbrowser.com.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                Spacer(minLength: 8)
                Button {
                    openURL(LicenseClient.buyURL)
                } label: {
                    Label("Get Access Key", systemImage: "arrow.up.right")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                Button(action: onEnterKey) {
                    Label("Enter Access Key", systemImage: "key")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: true))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .background(Palette.accent.opacity(0.08))
            .overlay(alignment: .bottom) {
                Rectangle().fill(Palette.stroke).frame(height: 1)
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Free trial")
        }
    }
}
