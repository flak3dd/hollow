//
//  ProfileAgentPane.swift
//  Hollow
//
//  Profile → Agent subnav: run and watch local agent tasks for this profile.
//  Stub shell for Task A1; composer / run / step feed land in later tasks.
//

import SwiftUI

struct ProfileAgentPane: View {
    @Bindable var model: AppModel
    let profileId: String

    private var profile: Profile? {
        model.profiles.first { $0.id == profileId }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent")
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Text(profile?.name ?? "Unknown profile")
                        .font(Typo.body.weight(.medium))
                        .foregroundStyle(Palette.text)
                    Text("Composer and live step feed will appear here.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }
}
