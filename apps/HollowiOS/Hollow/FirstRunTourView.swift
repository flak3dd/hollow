import SwiftUI

struct FirstRunTourView: View {
    let onFinish: () -> Void
    @State private var step = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private struct Step: Identifiable {
        let id: Int
        let icon: String
        let tint: Color
        let title: String
        let text: String
        let whereToFind: String
    }

    private let steps: [Step] = [
        Step(id: 0, icon: "server.rack", tint: Palette.accent,
             title: "Hollow runs on your own server",
             text: "This iPhone is a remote for it. Profiles, browsers and agents run on the server; settings and proxy passwords stay there, encrypted.",
             whereToFind: "Settings › Server"),
        Step(id: 1, icon: "person.crop.rectangle.stack", tint: Palette.live,
             title: "Each profile is its own browser",
             text: "A profile keeps its own cookies, settings and browser data, and can use its own proxy and identity.",
             whereToFind: "Profiles › +"),
        Step(id: 2, icon: "checkmark.shield", tint: Palette.starting,
             title: "Check a profile before you launch it",
             text: "Checks look for setup problems, such as a time zone that doesn't match the proxy, and can fix many of them for you. They work while the browser is stopped.",
             whereToFind: "Open a profile › Checks"),
        Step(id: 3, icon: "sparkles", tint: Color(hexString: "#B48CFF"),
             title: "Let an agent use a profile",
             text: "Describe a job in plain words and an agent browses with that profile. Agent requests go to the model provider your server uses.",
             whereToFind: "Agents › +"),
    ]

    var body: some View {
        let current = steps[step]
        ZStack {
            Palette.deep.ignoresSafeArea()
            RadialGradient(colors: [current.tint.opacity(0.35), .clear], center: .top, startRadius: 10, endRadius: 520)
                .ignoresSafeArea()
                .animation(.smooth(duration: 0.6), value: step)

            VStack(spacing: 0) {
                HStack {
                    Text("STEP \(step + 1) OF \(steps.count)")
                        .font(Typo.label).tracking(1.4).foregroundStyle(Palette.textTertiary)
                    Spacer()
                    if step < steps.count - 1 {
                        Button("Skip", action: onFinish)
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Palette.textSecondary)
                    }
                }
                .padding(.horizontal, 24)
                .padding(.top, 12)

                TabView(selection: $step) {
                    ForEach(steps) { s in
                        page(s).tag(s.id)
                    }
                }
                .tabViewStyle(.page(indexDisplayMode: .never))

                HStack(spacing: 7) {
                    ForEach(steps) { s in
                        Capsule()
                            .fill(s.id == step ? current.tint : Palette.strokeStrong)
                            .frame(width: s.id == step ? 22 : 7, height: 7)
                    }
                }
                .animation(.snappy, value: step)
                .padding(.bottom, 22)

                Button {
                    if step < steps.count - 1 {
                        withAnimation(reduceMotion ? nil : .snappy) { step += 1 }
                    } else {
                        onFinish()
                    }
                } label: {
                    Text(step < steps.count - 1 ? "Continue" : "Get started")
                }
                .buttonStyle(SlabButtonStyle(tint: current.tint, filled: true, fullWidth: true))
                .sensoryFeedback(.selection, trigger: step)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)
            }
            .frame(maxWidth: 560)
        }
        .preferredColorScheme(.dark)
    }

    private func page(_ s: Step) -> some View {
        VStack(spacing: 28) {
            Spacer()
            ZStack {
                ForEach(0..<3) { ring in
                    Circle()
                        .strokeBorder(s.tint.opacity(0.22 - Double(ring) * 0.06), lineWidth: 1)
                        .frame(width: 130 + CGFloat(ring) * 54, height: 130 + CGFloat(ring) * 54)
                }
                Image(systemName: s.icon)
                    .font(.system(size: 46, weight: .medium))
                    .foregroundStyle(s.tint)
                    .symbolEffect(.bounce, value: step == s.id)
                    .frame(width: 110, height: 110)
                    .background(s.tint.opacity(0.14), in: RoundedRectangle(cornerRadius: 30, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 30, style: .continuous).strokeBorder(s.tint.opacity(0.4)))
                    .shadow(color: s.tint.opacity(0.4), radius: 24)
            }
            VStack(spacing: 12) {
                Text(s.title)
                    .font(.system(.title, weight: .bold))
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Palette.text)
                Text(s.text)
                    .font(Typo.body)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 6) {
                    Image(systemName: "location.fill").font(.caption2)
                    Text(s.whereToFind)
                }
                .font(Typo.monoSmall)
                .foregroundStyle(s.tint)
                .padding(.horizontal, 12).padding(.vertical, 6)
                .background(Capsule().fill(s.tint.opacity(0.12)))
                .padding(.top, 4)
            }
            .padding(.horizontal, 28)
            Spacer()
            Spacer()
        }
    }
}
