//
//  HollowLiveActivityBundle.swift
//  HollowLiveActivity
//
//  Dynamic Island & Lock Screen Live Activity showing live Hollow agent step
//  progress and instant `human_gate` approval alerts.
//

import ActivityKit
import HollowKit
import SwiftUI
import WidgetKit

@main
struct HollowLiveActivityBundle: WidgetBundle {
    var body: some Widget {
        HollowAgentLiveActivity()
    }
}

struct HollowAgentLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: HollowAgentActivityAttributes.self) { context in
            // Lock Screen / Banner presentation
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    HollowHexMark(size: 18)
                    Text(context.attributes.profileName)
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(context.state.isHumanGate ? "APPROVAL NEEDED" : "STEP \(context.state.stepCount)")
                        .font(.caption2.monospaced().weight(.bold))
                        .foregroundStyle(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
                }

                Text(context.state.gateReason ?? context.state.currentAction)
                    .font(.caption)
                    .lineLimit(2)

                ProgressView(value: context.state.progress)
                    .tint(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
            }
            .padding(14)
            .activityBackgroundTint(HollowPalette.void)
            .widgetURL(URL(string: "hollow://task/\(context.attributes.taskId)/gate"))
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    HStack(spacing: 6) {
                        HollowHexMark(size: 18)
                        Text(context.attributes.profileName)
                            .font(.caption.weight(.semibold))
                            .lineLimit(1)
                    }
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(context.state.isHumanGate ? "Gate" : "#\(context.state.stepCount)")
                        .font(.caption.monospaced().weight(.bold))
                        .foregroundStyle(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(context.state.gateReason ?? context.state.currentAction)
                            .font(.caption)
                            .lineLimit(2)
                        ProgressView(value: context.state.progress)
                            .tint(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
                    }
                }
            } compactLeading: {
                HollowHexMark(size: 14)
            } compactTrailing: {
                Text(context.state.isHumanGate ? "GATE" : "\(context.state.stepCount)")
                    .font(.caption2.monospaced().weight(.bold))
                    .foregroundStyle(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
            } minimal: {
                Image(systemName: context.state.isHumanGate ? "hand.raised.fill" : "hexagon.fill")
                    .foregroundStyle(context.state.isHumanGate ? HollowPalette.caution : HollowPalette.live)
            }
            .widgetURL(URL(string: "hollow://task/\(context.attributes.taskId)/gate"))
        }
    }
}
