import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

private enum LA {
    static let base = Color(hollowHex: "#12151C")
    static let accent = Color(hollowHex: "#7496FF")
    static let waiting = Color(hollowHex: "#FDC437")
    static let done = Color(hollowHex: "#33DD9D")
    static let failed = Color(hollowHex: "#FC6F6F")

    static func tint(_ s: AgentActivityAttributes.ContentState) -> Color {
        if s.needsApproval { return waiting }
        switch s.state {
        case "done": return done
        case "failed": return failed
        case "cancelled", "detached": return .gray
        default:
            return Double(s.step) >= Double(max(s.maxSteps, 1)) * 0.8 ? waiting : accent
        }
    }

    static func isLive(_ s: AgentActivityAttributes.ContentState) -> Bool {
        ["queued", "launching", "running", "awaiting_human", "verifying"].contains(s.state)
    }

    static func progress(_ s: AgentActivityAttributes.ContentState) -> Double {
        min(Double(s.step) / Double(max(s.maxSteps, 1)), 1)
    }
}

private struct ProgressRing: View {
    let value: Double
    let tint: Color
    var lineWidth: CGFloat = 3

    var body: some View {
        ZStack {
            Circle().stroke(tint.opacity(0.25), lineWidth: lineWidth)
            Circle()
                .trim(from: 0, to: max(value, 0.03))
                .stroke(tint, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
    }
}

private struct ActionButtons: View {
    let context: ActivityViewContext<AgentActivityAttributes>

    var body: some View {
        let s = context.state
        if LA.isLive(s) {
            HStack(spacing: 8) {
                if s.needsApproval {
                    Button(intent: ApproveTaskIntent(taskId: context.attributes.taskId)) {
                        Label("Approve", systemImage: "checkmark")
                            .font(.system(size: 13, weight: .semibold))
                            .frame(maxWidth: .infinity)
                    }
                    .tint(LA.waiting)
                }
                Button(intent: AddStepsIntent(taskId: context.attributes.taskId)) {
                    Label("+15 steps", systemImage: "plus")
                        .font(.system(size: 13, weight: .semibold))
                        .frame(maxWidth: .infinity)
                }
                .tint(LA.accent)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.capsule)
        }
    }
}

private struct LockScreenActivityView: View {
    let context: ActivityViewContext<AgentActivityAttributes>

    var body: some View {
        let s = context.state
        let tint = LA.tint(s)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Circle().fill(Color(hollowHex: context.attributes.colorHex)).frame(width: 8, height: 8)
                Text(context.attributes.profileName.uppercased())
                    .font(.system(size: 11, weight: .heavy)).tracking(1)
                    .foregroundStyle(.white.opacity(0.6))
                    .lineLimit(1)
                Spacer()
                Text(s.needsApproval ? "NEEDS YOU" : s.stateLabel.uppercased())
                    .font(.system(size: 11, weight: .heavy)).tracking(1)
                    .foregroundStyle(tint)
            }
            Text(s.needsApproval ? (s.approvalLabel ?? context.attributes.title) : context.attributes.title)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(.white)
                .lineLimit(2)
            HStack(spacing: 8) {
                ProgressView(value: LA.progress(s)).tint(tint)
                Text("\(s.step)/\(s.maxSteps)")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.75))
            }
            ActionButtons(context: context)
        }
        .padding(16)
        .activityBackgroundTint(LA.base)
        .activitySystemActionForegroundColor(.white)
        .widgetURL(URL(string: "hollow://task/\(context.attributes.taskId)"))
    }
}

struct AgentLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: AgentActivityAttributes.self) { context in
            LockScreenActivityView(context: context)
        } dynamicIsland: { context in
            let s = context.state
            let tint = LA.tint(s)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Label {
                        Text(context.attributes.profileName).lineLimit(1)
                    } icon: {
                        Image(systemName: s.needsApproval ? "hand.raised.fill" : "sparkles")
                            .foregroundStyle(tint)
                    }
                    .font(.system(size: 13, weight: .semibold))
                    .padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text("\(s.step)/\(s.maxSteps)")
                        .font(.system(size: 13, weight: .semibold, design: .monospaced))
                        .foregroundStyle(tint)
                        .padding(.trailing, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(s.needsApproval ? (s.approvalLabel ?? context.attributes.title) : context.attributes.title)
                            .font(.system(size: 14, weight: .medium))
                            .lineLimit(2)
                        ProgressView(value: LA.progress(s)).tint(tint)
                        ActionButtons(context: context)
                    }
                    .padding(.horizontal, 4)
                }
            } compactLeading: {
                Image(systemName: s.needsApproval ? "hand.raised.fill" : "sparkles")
                    .foregroundStyle(tint)
            } compactTrailing: {
                Text("\(s.step)/\(s.maxSteps)")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(tint)
            } minimal: {
                ProgressRing(value: LA.progress(s), tint: tint, lineWidth: 2.5)
                    .padding(2)
            }
            .widgetURL(URL(string: "hollow://task/\(context.attributes.taskId)"))
            .keylineTint(tint)
        }
    }
}

// MARK: - Lock Screen widgets

struct AgentsLockWidget: Widget {
    let kind = "AgentsLockWidget"

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: Provider()) { entry in
            AgentsLockView(entry: entry)
        }
        .configurationDisplayName("Hollow agents")
        .description("How many agents are running and how many need you.")
        .supportedFamilies([.accessoryCircular, .accessoryRectangular, .accessoryInline])
    }
}

private struct AgentsLockView: View {
    @Environment(\.widgetFamily) private var family
    let entry: Entry

    var body: some View {
        let running = entry.snapshot?.taskLiveCount ?? 0
        let waiting = entry.snapshot?.waitingCount ?? 0
        Group {
            switch family {
            case .accessoryCircular:
                ZStack {
                    AccessoryWidgetBackground()
                    VStack(spacing: 0) {
                        Image(systemName: waiting > 0 ? "hand.raised.fill" : "sparkles")
                            .font(.system(size: 13, weight: .bold))
                        Text("\(waiting > 0 ? waiting : running)")
                            .font(.system(size: 20, weight: .bold, design: .rounded))
                            .widgetAccentable()
                    }
                }
                .accessibilityLabel("\(running) running, \(waiting) need you")
            case .accessoryInline:
                Label(waiting > 0 ? "\(waiting) agent\(waiting == 1 ? "" : "s") need you" : "\(running) agent\(running == 1 ? "" : "s") running",
                      systemImage: waiting > 0 ? "hand.raised.fill" : "sparkles")
            default:
                VStack(alignment: .leading, spacing: 2) {
                    Label("HOLLOW", systemImage: "sparkles")
                        .font(.system(size: 11, weight: .heavy))
                        .widgetAccentable()
                    Text("\(running) running")
                        .font(.system(size: 15, weight: .semibold))
                    Text(waiting > 0 ? "\(waiting) need\(waiting == 1 ? "s" : "") your OK" : (entry.snapshot?.host ?? "Open Hollow once"))
                        .font(.system(size: 12))
                        .lineLimit(1)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .containerBackground(for: .widget) { Color.clear }
        .widgetURL(URL(string: "hollow://agents"))
    }
}

// MARK: - Control Center

struct PauseAgentsControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.hollowbrowser.ios.pause-agents") {
            ControlWidgetButton(action: PauseAgentsControlIntent()) {
                Label("Pause agents", systemImage: "pause.circle.fill")
            }
        }
        .displayName("Pause Hollow agents")
        .description("Pauses every agent running on your Mac.")
    }
}
