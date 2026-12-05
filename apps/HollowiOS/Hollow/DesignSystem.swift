import SwiftUI
import UIKit

// MARK: - Palette (tokens carried over from the macOS HollowApp)

nonisolated private func hex(_ value: UInt32, _ alpha: CGFloat = 1) -> UIColor {
    UIColor(
        red: CGFloat((value >> 16) & 0xFF) / 255,
        green: CGFloat((value >> 8) & 0xFF) / 255,
        blue: CGFloat(value & 0xFF) / 255,
        alpha: alpha
    )
}

nonisolated private func adaptive(_ dark: UIColor, _ light: UIColor) -> Color {
    Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? dark : light })
}

enum Palette {
    static let base = adaptive(hex(0x21283A), hex(0xF1F4F9))
    static let surface = adaptive(hex(0x283147), hex(0xE6EBF3))
    static let raised = adaptive(hex(0x323D57), hex(0xFBFCFE))
    static let elevated = adaptive(hex(0x3F4D6D), hex(0xD2DAE9))
    static let inset = adaptive(hex(0x191F2E), hex(0xDAE0EC))
    static let deep = adaptive(hex(0x181D2C), hex(0xDFE5EF))

    static let text = adaptive(hex(0xF8FAFF), hex(0x141A27))
    static let textSecondary = adaptive(hex(0xD2DCF0), hex(0x46556C))
    static let textTertiary = adaptive(hex(0xBAC7DE), hex(0x4A5668))

    static let accent = adaptive(hex(0x82A2FF), hex(0x3866E3))
    static let live = adaptive(hex(0x33DD9D), hex(0x10A26D))
    static let starting = adaptive(hex(0xFDC437), hex(0xD5880A))
    static let failed = adaptive(hex(0xFC6F6F), hex(0xD83737))

    static let stroke = adaptive(UIColor.white.withAlphaComponent(0.14), UIColor(red: 0.07, green: 0.11, blue: 0.20, alpha: 0.15))
    static let strokeStrong = adaptive(UIColor.white.withAlphaComponent(0.24), UIColor(red: 0.07, green: 0.11, blue: 0.20, alpha: 0.25))

    /// Ink that reads on top of a filled tint.
    static func ink(on scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(uiColor: hex(0x0B0E19)) : .white
    }
}

enum Radius {
    static let small: CGFloat = 6
    static let medium: CGFloat = 8
    static let card: CGFloat = 11
}

enum Typo {
    static let display = Font.system(.largeTitle, design: .default).weight(.bold)
    static let title = Font.system(.title2).weight(.semibold)
    static let headline = Font.system(.headline)
    static let body = Font.system(.body)
    static let small = Font.system(.subheadline)
    static let caption = Font.system(.caption)
    static let mono = Font.system(.footnote, design: .monospaced)
    static let monoSmall = Font.system(.caption, design: .monospaced)
    static let label = Font.system(.caption2, design: .monospaced).weight(.semibold)
}

extension Color {
    /// Parses "#RRGGBB" (profile lamp colors from the server).
    init(hexString: String?) {
        var s = (hexString ?? "").trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("#") { s.removeFirst() }
        guard s.count == 6, let v = UInt32(s, radix: 16) else {
            self = Palette.accent
            return
        }
        self = Color(uiColor: hex(v))
    }
}

// MARK: - Surfaces

struct CardModifier: ViewModifier {
    var padding: CGFloat = 16
    var fill: Color = Palette.raised
    func body(content: Content) -> some View {
        content
            .padding(padding)
            .background(
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                    .fill(fill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
    }
}

extension View {
    func card(padding: CGFloat = 16, fill: Color = Palette.raised) -> some View {
        modifier(CardModifier(padding: padding, fill: fill))
    }
}

/// Uppercase, tracked, monospaced section label: the source's signature.
struct SectionLabel: View {
    let text: String
    var trailing: String? = nil
    var body: some View {
        HStack {
            Text(text.uppercased())
                .font(Typo.label)
                .tracking(1.4)
                .foregroundStyle(Palette.textTertiary)
            Spacer()
            if let trailing {
                Text(trailing)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textTertiary)
            }
        }
    }
}

struct MetricTile: View {
    let label: String
    let value: String
    var icon: String
    var tint: Color = Palette.accent

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Image(systemName: icon)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(tint)
                    .frame(width: 26, height: 26)
                    .background(tint.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.small, style: .continuous))
                Spacer()
            }
            Text(value)
                .font(.system(size: 30, weight: .semibold, design: .rounded))
                .monospacedDigit()
                .foregroundStyle(Palette.text)
                .contentTransition(.numericText())
            Text(label.uppercased())
                .font(Typo.label)
                .tracking(1.2)
                .foregroundStyle(Palette.textTertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .card(padding: 14)
    }
}

struct PillBadge: View {
    let text: String
    var tint: Color = Palette.accent
    var filled = false
    var body: some View {
        Text(text)
            .font(.system(size: 10, weight: .bold, design: .monospaced))
            .tracking(0.8)
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .foregroundStyle(tint)
            .background(Capsule().fill(tint.opacity(filled ? 0.22 : 0.10)))
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
    }
}

/// Status dot with the source's soft pulse glow; static under Reduce Motion.
struct StatusDot: View {
    var color: Color
    var pulsing: Bool = false
    var size: CGFloat = 8
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var phase = false

    var body: some View {
        ZStack {
            if pulsing && !reduceMotion {
                Circle()
                    .fill(color.opacity(0.45))
                    .frame(width: size, height: size)
                    .scaleEffect(phase ? 2.6 : 1)
                    .opacity(phase ? 0 : 0.9)
            }
            Circle()
                .fill(color)
                .frame(width: size, height: size)
                .shadow(color: color.opacity(pulsing ? 0.8 : 0), radius: 4)
        }
        .frame(width: size * 2.6, height: size * 2.6)
        .onAppear {
            guard pulsing, !reduceMotion else { return }
            withAnimation(.easeOut(duration: 1.6).repeatForever(autoreverses: false)) { phase = true }
        }
    }
}

/// Profile lamp: a colored rounded square with the profile's initial.
struct ProfileLamp: View {
    let name: String
    let color: String
    var live = false
    var size: CGFloat = 40

    var body: some View {
        let tint = Color(hexString: color)
        ZStack(alignment: .bottomTrailing) {
            RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                .fill(
                    LinearGradient(colors: [tint.opacity(0.95), tint.opacity(0.6)], startPoint: .topLeading, endPoint: .bottomTrailing)
                )
                .overlay(
                    Text(String(name.prefix(1)).uppercased())
                        .font(.system(size: size * 0.42, weight: .bold, design: .rounded))
                        .foregroundStyle(.white.opacity(0.95))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                        .strokeBorder(.white.opacity(0.18), lineWidth: 1)
                )
                .shadow(color: tint.opacity(live ? 0.6 : 0.2), radius: live ? 10 : 4)
                .frame(width: size, height: size)
            if live {
                Circle()
                    .fill(Palette.live)
                    .frame(width: size * 0.3, height: size * 0.3)
                    .overlay(Circle().strokeBorder(Palette.raised, lineWidth: 2))
                    .offset(x: 3, y: 3)
            }
        }
    }
}

struct SlabButtonStyle: ButtonStyle {
    var tint: Color = Palette.text
    var filled = false
    var compact = false
    var fullWidth = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: compact ? Radius.small : Radius.medium, style: .continuous)
        configuration.label
            .font((compact ? Typo.small : Typo.body).weight(.semibold))
            .foregroundStyle(filled ? Palette.ink(on: colorScheme) : tint)
            .padding(.horizontal, compact ? 11 : 16)
            .padding(.vertical, compact ? 7 : 12)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: 44)
            .background(shape.fill(filled ? tint : Palette.elevated.opacity(configuration.isPressed ? 0.95 : 0.65)))
            .overlay(shape.strokeBorder(filled ? tint.opacity(0.4) : tint.opacity(0.32), lineWidth: 1))
            .opacity(isEnabled ? (configuration.isPressed ? 0.85 : 1) : 0.45)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1.0)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: configuration.isPressed)
            .contentShape(shape)
    }
}

struct EmptyStateView: View {
    let icon: String
    let title: String
    let message: String
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: icon)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(Palette.accent)
                .frame(width: 64, height: 64)
                .background(Palette.accent.opacity(0.10), in: Circle())
            Text(title)
                .font(Typo.headline)
                .foregroundStyle(Palette.text)
            Text(message)
                .font(Typo.small)
                .multilineTextAlignment(.center)
                .foregroundStyle(Palette.textSecondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 28)
        .padding(.horizontal, 20)
    }
}

/// A label/value row in monospace, used for ids, ports and settings facts.
struct FactRow: View {
    let label: String
    let value: String
    var mono = true
    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(label)
                .font(Typo.small)
                .foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 12)
            Text(value)
                .font(mono ? Typo.mono : Typo.small)
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
        }
    }
}

struct ErrorBanner: View {
    let message: String
    var conflict = false
    var onDismiss: (() -> Void)? = nil
    var body: some View {
        let tint = conflict ? Palette.starting : Palette.failed
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: conflict ? "exclamationmark.triangle.fill" : "xmark.octagon.fill")
                .foregroundStyle(tint)
            Text(message)
                .font(Typo.small)
                .foregroundStyle(Palette.text)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let onDismiss {
                Button(action: onDismiss) {
                    Image(systemName: "xmark").font(.caption.weight(.bold)).foregroundStyle(Palette.textTertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss")
            }
        }
        .padding(12)
        .background(tint.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(tint.opacity(0.35)))
    }
}

/// The background every tab sits on: base color, a faint accent bloom, and
/// the source's matrix rain in dark mode.
struct HollowBackdrop: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            Palette.base
            RadialGradient(colors: [Palette.accent.opacity(scheme == .dark ? 0.16 : 0.10), .clear], center: .topLeading, startRadius: 0, endRadius: 420)
            if scheme == .dark {
                MatrixRain(isActive: !reduceMotion)
                    .opacity(0.22)
                    .mask(LinearGradient(colors: [.black, .black.opacity(0.2), .clear], startPoint: .top, endPoint: .center))
            }
        }
        .ignoresSafeArea()
    }
}

// MARK: - Matrix rain

struct MatrixRain: View {
    var isActive = true
    @State private var engine = RainEngine()

    var body: some View {
        TimelineView(.animation(minimumInterval: 0.11, paused: !isActive)) { _ in
            Canvas { ctx, size in
                if isActive { engine.step(size: size) } else { engine.prepare(size: size) }
                engine.render(in: &ctx)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private final class RainEngine {
    private static let glyphs: [Character] = Array("abcdefghijklmnopqrstuvwxyz0123456789@#%&*+=-")
    private let cellW: CGFloat = 12
    private let cellH: CGFloat = 18
    private let trail = 8
    private var cols = 0
    private var rows = 0
    private var drops: [Int] = []
    private var chars: [[Int]] = []
    private var known: CGSize = .zero

    func prepare(size: CGSize) {
        guard size != known, size.width > 0, size.height > 0 else { return }
        known = size
        cols = Int(size.width / cellW)
        rows = Int(size.height / cellH)
        drops = (0..<cols).map { _ in Int.random(in: -rows...rows) }
        chars = (0..<cols).map { _ in (0..<max(rows, 1)).map { _ in Int.random(in: 0..<Self.glyphs.count) } }
    }

    func step(size: CGSize) {
        prepare(size: size)
        guard rows > 0 else { return }
        for c in stride(from: 0, to: cols, by: 2) {
            let y = drops[c]
            if y >= 0 && y < rows { chars[c][y] = Int.random(in: 0..<Self.glyphs.count) }
            drops[c] += 1
            if drops[c] > rows + trail { drops[c] = Int.random(in: (-rows / 2)...0) }
        }
    }

    func render(in ctx: inout GraphicsContext) {
        guard cols > 0, rows > 0 else { return }
        let font = Font.system(size: 12, design: .monospaced)
        for c in stride(from: 0, to: cols, by: 2) {
            let head = drops[c]
            let lo = max(0, head - trail)
            let hi = min(rows - 1, head)
            guard lo <= hi else { continue }
            for r in lo...hi {
                let age = Double(head - r) / Double(trail)
                let fade = max(0, 1 - age)
                let color = r == head
                    ? Color(red: 0.75, green: 1, blue: 0.85)
                    : Color(red: 0, green: 0.85 * fade, blue: 0.35 * fade)
                let glyph = Self.glyphs[chars[c][r]]
                ctx.draw(
                    Text(String(glyph)).font(font).foregroundStyle(color),
                    at: CGPoint(x: CGFloat(c) * cellW + cellW / 2, y: CGFloat(r) * cellH + cellH / 2)
                )
            }
        }
    }
}
