//
//  DesignSystem.swift
//  Hollow
//
//  Tokens for the control-room look.
//
//  The whole app draws from this one file, so a change of palette or spacing
//  scale is a change here rather than a hunt through six views. Colours are
//  declared as components rather than as `Color(red:green:blue:)` at the use
//  site, because that is what makes a dark UI stay consistent instead of
//  drifting to slightly-off blacks.
//
//  Motion: Preferences → Effects (`HollowPrefs.visualEffects`) and system
//  Reduce Motion gate MatrixRain / Harmonica. StatusDot glow and button press
//  springs stay subtle; heavier chrome animation should check the same prefs.
//

import SwiftUI
import AppKit

// MARK: - Palette

enum Palette {
    /// Adaptive colour helper built from generated `DesignTokens.Pair`.
    private static func fromToken(
        _ pair: DesignTokens.Pair,
        darkAlpha: CGFloat? = nil,
        lightAlpha: CGFloat? = nil
    ) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let isLight = appearance.bestMatch(from: [.aqua, .darkAqua]) == .aqua
            let c = isLight ? pair.light : pair.dark
            let alpha = (isLight ? lightAlpha : darkAlpha) ?? c.a
            return NSColor(srgbRed: c.r, green: c.g, blue: c.b, alpha: alpha)
        })
    }

    /// Adaptive colour helper for bespoke non-token values (glass gradient stops, AA inks).
    private static func adaptive(
        dark: (CGFloat, CGFloat, CGFloat, CGFloat),
        light: (CGFloat, CGFloat, CGFloat, CGFloat)
    ) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let isLight = appearance.bestMatch(from: [.aqua, .darkAqua]) == .aqua
            let c = isLight ? light : dark
            return NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: c.3)
        })
    }

    // Window backdrop, sidebar/header panel, raised frosted card, smoked-glass controls, and recessed well
    // sourced from `DesignTokens.Color` (`design/tokens.json`).
    static let void = fromToken(DesignTokens.Color.bgBase)
    static let panel = fromToken(DesignTokens.Color.bgSurface, darkAlpha: 0.90, lightAlpha: 0.90)
    static let raised = fromToken(DesignTokens.Color.bgRaised, darkAlpha: 0.86, lightAlpha: 0.86)
    static let elevated = fromToken(DesignTokens.Color.bgElevated, darkAlpha: 0.90, lightAlpha: 0.92)
    static let inset = fromToken(DesignTokens.Color.bgInset, darkAlpha: 0.88, lightAlpha: 0.88)
    /// Darker smoked-glass structural rail & viewport stage.
    static let deep = fromToken(DesignTokens.Color.bgDeep)
    static let deepRaised = fromToken(DesignTokens.Color.bgDeepRaised)

    /// Smoked-glass gradient stops, specular rim highlight, and contact shadow.
    static let glassCardTop = adaptive(
        dark: (0.224, 0.271, 0.384, 0.84),
        light: (0.992, 0.995, 1.000, 0.88)
    )
    static let glassCardBottom = adaptive(
        dark: (0.153, 0.188, 0.275, 0.90),
        light: (0.918, 0.935, 0.965, 0.90)
    )
    static let glassButtonTop = adaptive(
        dark: (0.275, 0.333, 0.467, 0.90),
        light: (0.882, 0.906, 0.949, 0.92)
    )
    static let glassButtonBottom = adaptive(
        dark: (0.196, 0.243, 0.353, 0.94),
        light: (0.816, 0.849, 0.908, 0.95)
    )
    static let glassButtonPressed = adaptive(
        dark: (0.157, 0.196, 0.290, 0.96),
        light: (0.769, 0.808, 0.878, 0.97)
    )
    static let glassRimHighlight = adaptive(
        dark: (1.0, 1.0, 1.0, 0.20),
        light: (1.0, 1.0, 1.0, 0.78)
    )
    static let glassShadow = adaptive(
        dark: (0.02, 0.04, 0.09, 0.42),
        light: (0.06, 0.10, 0.20, 0.11)
    )

    /// Semantic aliases matching `design/tokens.json` (`bg.base`, `bg.surface`, `bg.deep.raised`).
    static var base: Color { void }
    static var surface: Color { panel }
    static var well: Color { deepRaised }

    static let stroke = fromToken(DesignTokens.Color.stroke)
    static let strokeStrong = fromToken(DesignTokens.Color.strokeStrong)

    static let text = fromToken(DesignTokens.Color.textPrimary)
    static let textDim = fromToken(DesignTokens.Color.textSecondary)
    static let textFaint = fromToken(DesignTokens.Color.textTertiary)

    /// A running browser. The one colour that means "this costs resources".
    static let live = fromToken(DesignTokens.Color.statusLive)
    static let starting = fromToken(DesignTokens.Color.statusStarting)
    static let failed = fromToken(DesignTokens.Color.statusFailed)
    static let accent = fromToken(DesignTokens.Color.accent)

    /// WCAG AA (>= 4.5:1) semantic foreground ink variants across all dark & light surfaces.
    static let accentInk = adaptive(
        dark: (0.639, 0.741, 1.000, 1.0),
        light: (0.118, 0.259, 0.624, 1.0)
    )
    static let liveInk = adaptive(
        dark: (0.200, 0.867, 0.616, 1.0),
        light: (0.024, 0.416, 0.271, 1.0)
    )
    static let startingInk = adaptive(
        dark: (0.992, 0.769, 0.216, 1.0),
        light: (0.522, 0.302, 0.000, 1.0)
    )
    static let failedInk = adaptive(
        dark: (1.000, 0.690, 0.690, 1.0),
        light: (0.682, 0.118, 0.118, 1.0)
    )

    /// Choose readable ink for filled semantic buttons in either appearance.
    /// Some semantic colours (such as the running and warning colours) are
    /// intentionally light, so white text is not always legible on them.
    static func contrastingInk(on color: Color, scheme: ColorScheme) -> Color {
        let appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        guard let appearance else { return .white }
        var resolved: NSColor?
        appearance.performAsCurrentDrawingAppearance {
            resolved = NSColor(color).usingColorSpace(.sRGB)
        }
        guard let rgb = resolved else { return .white }
        func linear(_ component: CGFloat) -> CGFloat {
            component <= 0.04045 ? component / 12.92 : pow((component + 0.055) / 1.055, 2.4)
        }
        let luminance = 0.2126 * linear(rgb.redComponent)
            + 0.7152 * linear(rgb.greenComponent)
            + 0.0722 * linear(rgb.blueComponent)
        return luminance > 0.179 ? Color(red: 0.035, green: 0.055, blue: 0.09) : .white
    }

    /// Resolves a WCAG AA (`>= 4.5:1`) foreground ink in BOTH dark and light modes,
    /// lifting dim semantic tints (such as `accent`/`failed` on `elevated` in dark mode)
    /// and darkening bright hues on light surfaces.
    static func readableInk(for tint: Color, scheme: ColorScheme) -> Color {
        guard let appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua) else {
            return tint
        }
        var resolved: NSColor?
        appearance.performAsCurrentDrawingAppearance {
            resolved = NSColor(tint).usingColorSpace(.sRGB)
        }
        guard let rgb = resolved else { return tint }
        func linear(_ component: CGFloat) -> CGFloat {
            component <= 0.04045 ? component / 12.92 : pow((component + 0.055) / 1.055, 2.4)
        }
        let luminance = 0.2126 * linear(rgb.redComponent)
            + 0.7152 * linear(rgb.greenComponent)
            + 0.0722 * linear(rgb.blueComponent)
        if scheme == .dark {
            // In dark mode, lift low-luminance colors toward white so ratio >= 4.5:1 even on `elevated`.
            guard luminance < 0.49 else { return tint }
            let targetLuminance: CGFloat = 0.52
            let t = min(1.0, max(0.0, (targetLuminance - luminance) / max(0.01, 1.0 - luminance)))
            let lift = pow(t, 0.65)
            return Color(
                .sRGB,
                red: Double(max(0, min(1, rgb.redComponent + (1.0 - rgb.redComponent) * lift))),
                green: Double(max(0, min(1, rgb.greenComponent + (1.0 - rgb.greenComponent) * lift))),
                blue: Double(max(0, min(1, rgb.blueComponent + (1.0 - rgb.blueComponent) * lift))),
                opacity: Double(rgb.alphaComponent)
            )
        } else {
            guard luminance > 0.095 else { return tint }
            let targetLuminance: CGFloat = 0.072
            let scale = pow(targetLuminance / max(luminance, 0.001), 1.0 / 2.2)
            return Color(
                .sRGB,
                red: Double(max(0, min(1, rgb.redComponent * scale))),
                green: Double(max(0, min(1, rgb.greenComponent * scale))),
                blue: Double(max(0, min(1, rgb.blueComponent * scale))),
                opacity: Double(rgb.alphaComponent)
            )
        }
    }

    /// Resolves a WCAG >= 3:1 non-text dot/icon fill in light mode (leaving dark mode untouched).
    static func dotFill(for color: Color, scheme: ColorScheme) -> Color {
        guard scheme == .light else { return color }
        guard let appearance = NSAppearance(named: .aqua) else { return color }
        var resolved: NSColor?
        appearance.performAsCurrentDrawingAppearance {
            resolved = NSColor(color).usingColorSpace(.sRGB)
        }
        guard let rgb = resolved else { return color }
        func linear(_ component: CGFloat) -> CGFloat {
            component <= 0.04045 ? component / 12.92 : pow((component + 0.055) / 1.055, 2.4)
        }
        let luminance = 0.2126 * linear(rgb.redComponent)
            + 0.7152 * linear(rgb.greenComponent)
            + 0.0722 * linear(rgb.blueComponent)
        guard luminance > 0.165 else { return color }
        let targetLuminance: CGFloat = 0.145
        let scale = pow(targetLuminance / max(luminance, 0.001), 1.0 / 2.2)
        return Color(
            .sRGB,
            red: Double(max(0, min(1, rgb.redComponent * scale))),
            green: Double(max(0, min(1, rgb.greenComponent * scale))),
            blue: Double(max(0, min(1, rgb.blueComponent * scale))),
            opacity: Double(rgb.alphaComponent)
        )
    }
}

extension ServerState {
    /// The one place a state is turned into a colour, so the sidebar dot, the
    /// status band and the detail header can never disagree.
    var tint: Color {
        switch self {
        case .running: Palette.live
        case .starting: Palette.starting
        case .stopped: Palette.textFaint
        case .failed: Palette.failed
        }
    }
}

// MARK: - Type

enum Typo {
    static let display = Font.system(size: 22, weight: .bold)
    static let pageTitle = Font.system(size: 18, weight: .semibold)
    static let title = Font.system(size: 16, weight: .semibold)
    static let heading = Font.system(size: 11, weight: .semibold)
    static let body = Font.system(size: 13)
    static let small = Font.system(size: 12)
    static let micro = Font.system(size: 11, weight: .medium)
    static let value = Font.system(size: 13, weight: .semibold).monospacedDigit()
    static let metric = Font.system(size: 17, weight: .semibold).monospacedDigit()

    /// Identifiers, ports, paths and log lines. Anything a user might have to
    /// read aloud or type back in.
    static let mono = Font.system(size: 12, design: .monospaced).monospacedDigit()
    static let monoSmall = Font.system(size: 11.5, design: .monospaced).monospacedDigit()
    static let monoMicro = Font.system(size: 11, weight: .medium, design: .monospaced).monospacedDigit()
    static let monoLarge = Font.system(size: 13, weight: .medium, design: .monospaced).monospacedDigit()
}

// MARK: - Keyboard shortcut badge

/// Crisp Raycast/Linear-style keyboard shortcut keycap pill (`⌘K`, `⌘1`, `ESC`).
struct KbdBadge: View {
    let keys: String
    var tint: Color = Palette.textDim

    init(_ keys: String, tint: Color = Palette.textDim) {
        self.keys = keys
        self.tint = tint
    }

    var body: some View {
        Text(keys)
            .font(Typo.monoMicro)
            .foregroundStyle(tint)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(
                RoundedRectangle(cornerRadius: 4, style: .continuous)
                    .fill(Palette.inset)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
    }
}

// MARK: - Section label

/// An uppercase, letter-spaced section heading.
///
/// `Section` headers cannot be styled this precisely on macOS, and a control
/// room reads by its labels, so the app draws its own.
struct SectionLabel: View {
    let text: String
    var trailing: String?

    var body: some View {
        HStack(spacing: 6) {
            Text(text.uppercased())
                .font(Typo.heading)
                .tracking(0.85)
                .foregroundStyle(Palette.textFaint)
            Spacer(minLength: 4)
            if let trailing {
                Text(trailing)
                    .font(Typo.monoMicro)
                    .foregroundStyle(Palette.textFaint)
            }
        }
        .padding(.horizontal, 2)
    }
}

// MARK: - Glassmorphic Containers & Buttons

struct GlassContainerModifier: ViewModifier {
    var cornerRadius: CGFloat = 10
    var isHighlighted: Bool = false
    var strokeColor: Color? = nil

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        content
            .background {
                ZStack {
                    shape.fill(.ultraThinMaterial)
                    shape.fill(
                        LinearGradient(
                            colors: [Palette.glassCardTop, Palette.glassCardBottom],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [Palette.glassRimHighlight, Color.clear],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1
                )
            )
            .overlay(
                shape.strokeBorder(
                    isHighlighted ? Palette.accent : (strokeColor ?? Palette.strokeStrong),
                    lineWidth: isHighlighted ? 1.5 : 1
                )
            )
            .clipShape(shape)
            .shadow(color: Palette.glassShadow, radius: 10, x: 0, y: 4)
    }
}

struct GlassPillButtonModifier: ViewModifier {
    var cornerRadius: CGFloat = 7
    var tint: Color? = nil
    var isActive: Bool = false
    @Environment(\.colorScheme) private var colorScheme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let activeTint = tint ?? Palette.accent
        content
            .background {
                ZStack {
                    shape.fill(.ultraThinMaterial)
                    if isActive {
                        shape.fill(activeTint.opacity(colorScheme == .light ? 0.18 : 0.24))
                    } else {
                        shape.fill(
                            LinearGradient(
                                colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    }
                }
            }
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [Palette.glassRimHighlight, Color.clear],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1
                )
            )
            .overlay(
                shape.strokeBorder(
                    isActive ? activeTint.opacity(0.48) : Palette.strokeStrong,
                    lineWidth: 1
                )
            )
            .clipShape(shape)
            .shadow(color: Palette.glassShadow.opacity(0.75), radius: 3, x: 0, y: 1.5)
    }
}

extension View {
    func glassContainer(cornerRadius: CGFloat = 10, isHighlighted: Bool = false, strokeColor: Color? = nil) -> some View {
        modifier(GlassContainerModifier(cornerRadius: cornerRadius, isHighlighted: isHighlighted, strokeColor: strokeColor))
    }

    func glassPillButton(cornerRadius: CGFloat = 7, tint: Color? = nil, isActive: Bool = false) -> some View {
        modifier(GlassPillButtonModifier(cornerRadius: cornerRadius, tint: tint, isActive: isActive))
    }
}

// MARK: - Card

/// A frosted glassmorphic panel with darker smoked depth, top specular rim, and crisp border.
struct Card<Content: View>: View {
    var padding: CGFloat = 15
    var strokeColor: Color = Palette.strokeStrong
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassContainer(cornerRadius: 10, strokeColor: strokeColor)
    }
}

/// Compact elevated metric tile used in summary grids (Command Deck, Browser, Coherence).
struct MetricTile: View {
    let icon: String
    let label: String
    let value: String
    var detail: String? = nil
    var tint: Color = Palette.accent

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(tint)
                    .frame(width: 18, height: 18)
                    .background(tint.opacity(0.15))
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                Text(label.uppercased())
                    .font(Typo.monoMicro)
                    .tracking(0.65)
                    .foregroundStyle(Palette.textFaint)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            Text(value)
                .font(Typo.value)
                .monospacedDigit()
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .truncationMode(.tail)
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(Typo.monoSmall)
                    .monospacedDigit()
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassContainer(cornerRadius: 9, strokeColor: Palette.strokeStrong)
    }
}

// MARK: - Row

/// A label/value row, with the value in the monospaced face.
struct FieldRow<Content: View>: View {
    let label: String
    @ViewBuilder var content: Content

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.body)
                .foregroundStyle(Palette.textDim)
                .frame(width: 132, alignment: .leading)
            content
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

// MARK: - Status dot

/// The status lamp. Pulses only while a browser is actually running, so a
/// static screenshot still reads and a live one is unmistakable.
struct StatusDot: View {
    let color: Color
    var size: CGFloat = 8
    var glow: Bool = false
    @State private var pulse = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage(HollowPrefs.visualEffects) private var visualEffectsRaw = VisualEffectsPref.full.rawValue

    private var shouldAnimate: Bool {
        glow && !reduceMotion && visualEffectsRaw == VisualEffectsPref.full.rawValue
    }

    var body: some View {
        let dotColor = Palette.dotFill(for: color, scheme: colorScheme)
        Circle()
            .fill(dotColor)
            .frame(width: size, height: size)
            .overlay(
                Circle()
                    .fill(dotColor)
                    .blur(radius: 3)
                    .opacity(pulse ? 0.55 : 0)
                    .scaleEffect(pulse ? 1.9 : 1)
            )
            .animation(
                shouldAnimate
                    ? .easeInOut(duration: 1.6).repeatForever(autoreverses: true)
                    : .default,
                value: pulse
            )
            .onAppear {
                pulse = shouldAnimate
            }
            .onChange(of: shouldAnimate) { _, animate in
                pulse = animate
            }
    }
}

// MARK: - Controls

/// The app's button style: a bordered slab rather than the system capsule.
///
/// Hit target is the full rounded slab (`contentShape`), not just the glyph.
/// Still requires `isMovableByWindowBackground == false` (see HollowApp) —
/// otherwise AppKit steals mouseDown before this style sees it.
struct SlabButtonStyle: ButtonStyle {
    var tint: Color = Palette.text
    var filled = false
    var compact = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: compact ? 6 : 8, style: .continuous)
        let activeFg: Color = filled
            ? Palette.contrastingInk(on: tint, scheme: colorScheme)
            : Palette.readableInk(for: tint, scheme: colorScheme)
        let fg: Color = isEnabled ? activeFg : Palette.textFaint
        let border: Color = isEnabled
            ? (filled ? tint.opacity(0.55) : (tint == Palette.text || tint == Palette.textDim ? Palette.strokeStrong : tint.opacity(0.38)))
            : Palette.stroke

        configuration.label
            .font((compact ? Typo.small : Typo.body).weight(.medium))
            .monospacedDigit()
            .foregroundStyle(fg)
            .padding(.horizontal, compact ? 10 : 12.5)
            .padding(.vertical, compact ? 5 : 6.5)
            .background {
                if isEnabled {
                    if filled {
                        ZStack {
                            shape.fill(tint)
                            shape.fill(
                                LinearGradient(
                                    colors: [Color.white.opacity(0.22), Color.black.opacity(0.14)],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                        }
                    } else {
                        ZStack {
                            shape.fill(.ultraThinMaterial)
                            shape.fill(
                                LinearGradient(
                                    colors: configuration.isPressed
                                        ? [Palette.glassButtonPressed, Palette.glassButtonPressed]
                                        : [Palette.glassButtonTop, Palette.glassButtonBottom],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                        }
                    }
                } else {
                    shape.fill(Palette.inset)
                }
            }
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [isEnabled ? Palette.glassRimHighlight.opacity(filled ? 0.45 : 0.9) : Color.clear, Color.clear],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1
                )
            )
            .overlay(shape.strokeBorder(border, lineWidth: 1))
            .shadow(color: isEnabled ? Palette.glassShadow.opacity(filled ? 0.9 : 0.75) : .clear, radius: 3, x: 0, y: 1.5)
            .opacity(isEnabled && configuration.isPressed ? 0.88 : 1.0)
            .scaleEffect(isEnabled && configuration.isPressed && !reduceMotion ? 0.985 : 1.0)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: configuration.isPressed)
            .contentShape(shape)
    }
}

/// Visual chrome matching `SlabButtonStyle` for `Menu` labels.
///
/// Do not apply `SlabButtonStyle` to a `Menu` — custom `ButtonStyle` intercepts
/// the menu trigger and the popup never opens (Profiles → Launch).
struct SlabMenuLabelStyle: ViewModifier {
    var tint: Color = Palette.text
    var filled = false
    var compact = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.isEnabled) private var isEnabled

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: compact ? 6 : 8, style: .continuous)
        let activeFg: Color = filled
            ? Palette.contrastingInk(on: tint, scheme: colorScheme)
            : Palette.readableInk(for: tint, scheme: colorScheme)
        let border: Color = isEnabled
            ? (filled ? tint.opacity(0.55) : (tint == Palette.text || tint == Palette.textDim ? Palette.strokeStrong : tint.opacity(0.38)))
            : Palette.stroke

        content
            .font((compact ? Typo.small : Typo.body).weight(.medium))
            .monospacedDigit()
            .foregroundStyle(isEnabled ? activeFg : Palette.textFaint)
            .padding(.horizontal, compact ? 10 : 12.5)
            .padding(.vertical, compact ? 5 : 6.5)
            .background {
                if isEnabled {
                    if filled {
                        ZStack {
                            shape.fill(tint)
                            shape.fill(
                                LinearGradient(
                                    colors: [Color.white.opacity(0.22), Color.black.opacity(0.14)],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                        }
                    } else {
                        ZStack {
                            shape.fill(.ultraThinMaterial)
                            shape.fill(
                                LinearGradient(
                                    colors: [Palette.glassButtonTop, Palette.glassButtonBottom],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                        }
                    }
                } else {
                    shape.fill(Palette.inset)
                }
            }
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [isEnabled ? Palette.glassRimHighlight.opacity(filled ? 0.45 : 0.9) : Color.clear, Color.clear],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1
                )
            )
            .overlay(shape.strokeBorder(border, lineWidth: 1))
            .shadow(color: isEnabled ? Palette.glassShadow.opacity(filled ? 0.9 : 0.75) : .clear, radius: 3, x: 0, y: 1.5)
            .contentShape(shape)
    }
}

extension View {
    func slabMenuLabel(tint: Color = Palette.text, filled: Bool = false, compact: Bool = false) -> some View {
        modifier(SlabMenuLabelStyle(tint: tint, filled: filled, compact: compact))
    }
}

// MARK: - Window drag (title strip only)

/// Explicit window-drag surface for the custom title band.
///
/// Replaces `NSWindow.isMovableByWindowBackground`, which cannot tell SwiftUI
/// slab buttons from empty chrome and therefore steals Profiles-tab clicks.
struct WindowDragHandle: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { PerformDragView() }
    func updateNSView(_ nsView: NSView, context: Context) {}
}

private final class PerformDragView: NSView {
    override var isOpaque: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        window?.performDrag(with: event)
    }
}

/// Prefer `WindowDragGesture` on macOS 15+; fall back to `performDrag`.
struct TitlebarDragModifier: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15.0, *) {
            content.gesture(WindowDragGesture())
        } else {
            // ZStack so the drag view actually receives clicks; a .background
            // behind hit-test-disabled content would pass events to the sidebar.
            ZStack {
                WindowDragHandle()
                content.allowsHitTesting(false)
            }
        }
    }
}

/// A single-line text field that matches the surfaces around it.
struct MonoField: View {
    let placeholder: String
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .focused($focused)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(focused ? Palette.accent : Palette.stroke, lineWidth: 1)
            )
            .contentShape(Rectangle())
            .onTapGesture { focused = true }
    }
}

/// A password field matching `MonoField`.
///
/// Lives beside it so a secret is never rendered in a style that does not look
/// like a secret field, and so the placeholder can say plainly that the server
/// will not give the value back.
struct SecureMonoField: View {
    let placeholder: String
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        SecureField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .focused($focused)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(focused ? Palette.accent : Palette.stroke, lineWidth: 1)
            )
            .contentShape(Rectangle())
            .onTapGesture { focused = true }
    }
}

/// A reliable macOS multiline monospaced editor backed by `TextEditor` (`NSTextView`).
///
/// Used inside `ScrollView` drawers for long single-value strings such as WebGL
/// renderer strings and User-Agents where `TextField(..., axis: .vertical)` with
/// `.textFieldStyle(.plain)` drops clicks and selection on macOS.
struct MonoMultilineField: View {
    let placeholder: String
    @Binding var text: String
    var minHeight: CGFloat = 58
    var maxHeight: CGFloat = 92
    /// Strip line breaks on edit so HTTP headers / GL renderer strings stay single-line values.
    var stripNewlines: Bool = true

    @FocusState private var focused: Bool

    private var sanitizedBinding: Binding<String> {
        Binding(
            get: { text },
            set: { incoming in
                if stripNewlines {
                    let cleaned = incoming
                        .replacingOccurrences(of: "\r\n", with: " ")
                        .replacingOccurrences(of: "\n", with: " ")
                        .replacingOccurrences(of: "\r", with: " ")
                    if cleaned != text {
                        text = cleaned
                    }
                } else {
                    text = incoming
                }
            }
        )
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            if text.isEmpty {
                Text(placeholder)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 9)
                    .allowsHitTesting(false)
            }
            TextEditor(text: sanitizedBinding)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.text)
                .scrollContentBackground(.hidden)
                .focused($focused)
                .padding(.horizontal, 6)
                .padding(.vertical, 5)
                .frame(minHeight: minHeight, maxHeight: maxHeight)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(focused ? Palette.accent : Palette.stroke, lineWidth: 1)
        )
        .contentShape(Rectangle())
        .onTapGesture { focused = true }
    }
}

/// Full-row clickable disclosure control for macOS SwiftUI drawers.
///
/// Native macOS `DisclosureGroup` inside a `ScrollView` only responds to clicks on
/// its tiny leading chevron triangle, making the label row appear dead. `CalmDisclosure`
/// makes the entire header row a first-class interactive button with hover feedback.
struct CalmDisclosure<Content: View>: View {
    let title: String
    var detail: String? = nil
    var titleSize: CGFloat = 13
    var titleColor: Color = Palette.text
    @Binding var isExpanded: Bool
    @ViewBuilder var content: () -> Content

    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                if reduceMotion {
                    isExpanded.toggle()
                } else {
                    withAnimation(.easeOut(duration: 0.16)) {
                        isExpanded.toggle()
                    }
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(isExpanded ? Palette.accentInk : Palette.textFaint)
                        .rotationEffect(.degrees(isExpanded ? 90 : 0))
                        .frame(width: 12, height: 12)

                    Text(title)
                        .font(.system(size: titleSize, weight: .medium))
                        .foregroundStyle(titleColor)
                        .lineLimit(1)

                    Spacer(minLength: 8)

                    if let detail, !detail.isEmpty {
                        Text(detail)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(
                            hovering
                                ? Palette.elevated.opacity(0.65)
                                : (isExpanded ? Palette.inset.opacity(0.75) : Palette.inset.opacity(0.40))
                        )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(isExpanded ? Palette.strokeStrong : Palette.stroke.opacity(hovering ? 1 : 0.7), lineWidth: 1)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
            .accessibilityLabel(title)
            .accessibilityValue(isExpanded ? "Expanded" : "Collapsed")

            if isExpanded {
                content()
            }
        }
    }
}


// MARK: - Empty state

/// Centred empty / first-run / gated surface with an optional primary action.
///
/// Use for no-profiles, server-down detail panes, cookies-not-running, and
/// library empties so the copy and CTA layout stay consistent.
struct EmptyState: View {
    let icon: String
    let title: String
    let message: String
    var primaryTitle: String? = nil
    var primaryAction: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: 13) {
            Image(systemName: icon)
                .font(.system(size: 22, weight: .medium))
                .foregroundStyle(Palette.accentInk)
                .frame(width: 50, height: 50)
                .background(Palette.accent.opacity(0.12))
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                .accessibilityHidden(true)
            Text(title)
                .font(Typo.title)
                .foregroundStyle(Palette.text)
            Text(message)
                .font(Typo.body)
                .foregroundStyle(Palette.textDim)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
            if let primaryTitle, let primaryAction {
                Button(action: primaryAction) {
                    Text(primaryTitle)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(24)
    }
}

// MARK: - Search field

/// MonoField-styled filter field with a leading magnifying glass.
struct SearchField: View {
    let placeholder: String
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(Palette.textFaint)
            TextField(placeholder, text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
                .font(Typo.mono)
                .foregroundStyle(Palette.text)
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(focused ? Palette.accent : Palette.stroke, lineWidth: 1)
        )
    }
}

// MARK: - Pill badge

/// Compact status / count chip used in section headers, pipeline stages, and lists.
struct PillBadge: View {
    let text: String
    var tint: Color = Palette.textDim
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let ink = Palette.readableInk(for: tint, scheme: colorScheme)
        Text(text)
            .font(Typo.monoMicro.weight(.semibold))
            .monospacedDigit()
            .lineLimit(1)
            .padding(.horizontal, 6.5)
            .padding(.vertical, 2)
            .background(tint.opacity(colorScheme == .light ? 0.12 : 0.14))
            .foregroundStyle(ink)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(tint.opacity(colorScheme == .light ? 0.34 : 0.26), lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            .fixedSize(horizontal: true, vertical: false)
    }
}

// MARK: - 3-Stage Pipeline Strip

struct PipelineStageItem: Identifiable {
    let id: String
    let step: String
    let title: String
    let icon: String
    let statusTint: Color
    var statusGlow: Bool = false
    let badge: String
    let badgeTint: Color
    let shortcut: String
    let isActive: Bool
    let accessibilityLabel: String
    let action: () -> Void
}

/// Reusable interactive 3-stage horizontal pipeline bar (`01 Identity & Route` ──▶ `02 Coherence Gate` ──▶ `03 Live Agent`).
struct PipelineStageStrip: View {
    let items: [PipelineStageItem]

    @State private var hoveredId: String? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                stageButton(item)
                if index < items.count - 1 {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(Palette.textFaint)
                        .accessibilityHidden(true)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.stroke).frame(height: 1) }
    }

    private func stageButton(_ item: PipelineStageItem) -> some View {
        let isHovered = hoveredId == item.id
        return Button(action: item.action) {
            HStack(spacing: 6.5) {
                Text(item.step)
                    .font(Typo.monoMicro.weight(.bold))
                    .monospacedDigit()
                    .foregroundStyle(item.isActive ? Palette.accentInk : Palette.textFaint)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(
                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                            .fill(item.isActive ? Palette.accent.opacity(0.16) : Palette.inset)
                    )

                StatusDot(color: item.statusTint, size: 6, glow: item.statusGlow)
                    .accessibilityHidden(true)

                Text(item.title)
                    .font(Typo.small.weight(item.isActive ? .semibold : .medium))
                    .foregroundStyle(item.isActive ? Palette.text : Palette.textDim)
                    .lineLimit(1)

                Spacer(minLength: 4)

                PillBadge(text: item.badge, tint: item.badgeTint)

                KbdBadge(item.shortcut, tint: item.isActive ? Palette.accent : Palette.textDim)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(
                        item.isActive
                            ? Palette.raised
                            : (isHovered ? Palette.elevated.opacity(0.45) : Palette.inset.opacity(0.55))
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(item.isActive ? Palette.accent.opacity(0.58) : Palette.stroke, lineWidth: 1)
            )
            .overlay(alignment: .bottom) {
                Capsule()
                    .fill(Palette.accent)
                    .frame(height: 2)
                    .padding(.horizontal, 10)
                    .opacity(item.isActive ? 1 : 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hoveredId = $0 ? item.id : (hoveredId == item.id ? nil : hoveredId) }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: item.isActive)
        .accessibilityLabel(item.accessibilityLabel)
        .accessibilityAddTraits(item.isActive ? [.isSelected] : [])
    }
}

// MARK: - Subnav tab bar

struct SubnavTabItem<Tab: Hashable> {
    let tab: Tab
    let title: String
    var icon: String? = nil
    var badge: String? = nil
    var badgeTint: Color = Palette.textDim
}

/// Horizontal segmented subnav for studios and multi-lens panes.
struct SubnavTabBar<Tab: Hashable>: View {
    let items: [SubnavTabItem<Tab>]
    @Binding var selection: Tab

    init(tabs: [(Tab, String)], selection: Binding<Tab>) {
        self.items = tabs.map { SubnavTabItem(tab: $0.0, title: $0.1) }
        self._selection = selection
    }

    init(items: [SubnavTabItem<Tab>], selection: Binding<Tab>) {
        self.items = items
        self._selection = selection
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 5) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    let isOn = selection == item.tab
                    Button {
                        selection = item.tab
                    } label: {
                        HStack(spacing: 6) {
                            if let icon = item.icon {
                                Image(systemName: icon)
                                    .font(.system(size: 11, weight: isOn ? .semibold : .regular))
                                    .foregroundStyle(isOn ? Palette.accentInk : Palette.textFaint)
                            }
                            Text(item.title)
                                .font(Typo.small.weight(isOn ? .semibold : .medium))
                                .foregroundStyle(isOn ? Palette.text : Palette.textDim)
                            if let badge = item.badge {
                                Text(badge)
                                    .font(Typo.monoMicro)
                                    .monospacedDigit()
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1.5)
                                    .background(item.badgeTint.opacity(0.16))
                                    .foregroundStyle(item.badgeTint)
                                    .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                            }
                        }
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(isOn ? Palette.raised : Color.clear)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(isOn ? Palette.strokeStrong : Color.clear, lineWidth: 1)
                        )
                        .overlay(alignment: .bottom) {
                            Capsule()
                                .fill(Palette.accent)
                                .frame(height: 2)
                                .padding(.horizontal, 8)
                                .opacity(isOn ? 1 : 0)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(item.title)
                    .accessibilityAddTraits(isOn ? [.isSelected] : [])
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
        }
        .background(Palette.base)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 1)
        }
        .zIndex(1)
    }
}
// MARK: - Two column layout

/// Two equal-width, top-aligned columns for settings cards.
///
/// Used to pair related cards side-by-side so a tab doesn't become an endless
/// scroll. Each column keeps its natural height; the leading column is
/// left-aligned so cards stay flush with the pane edge.
struct TwoColumnRow<Leading: View, Trailing: View>: View {
    var spacing: CGFloat = 14
    @ViewBuilder var leading: Leading
    @ViewBuilder var trailing: Trailing

    init(
        spacing: CGFloat = 14,
        @ViewBuilder leading: () -> Leading,
        @ViewBuilder trailing: () -> Trailing
    ) {
        self.spacing = spacing
        self.leading = leading()
        self.trailing = trailing()
    }

    var body: some View {
        HStack(alignment: .top, spacing: spacing) {
            leading
                .frame(maxWidth: .infinity, alignment: .leading)
            trailing
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

// MARK: - Dropdown tab selector

/// A dropdown (menu) tab selector — the compact alternative to a long
/// segmented subnav. The closed control shows the active tab (icon, title and
/// its status badge); the open menu lists every tab with icon and badge.
struct DropdownTabSelector<Tab: Hashable>: View {
    let items: [SubnavTabItem<Tab>]
    @Binding var selection: Tab
    /// Rich accessibility description per item, mirroring the old subnav.
    var accessibilityLabel: (SubnavTabItem<Tab>) -> String = { $0.title }

    private var current: SubnavTabItem<Tab> {
        items.first(where: { $0.tab == selection }) ?? items.first!
    }

    var body: some View {
        Menu {
            ForEach(items, id: \.tab) { item in
                Button {
                    selection = item.tab
                } label: {
                    HStack(spacing: 6) {
                        if let icon = item.icon {
                            Image(systemName: icon)
                        }
                        Text(menuTitle(item))
                    }
                }
                .disabled(item.tab == selection)
            }
        } label: {
            HStack(spacing: 7) {
                if let icon = current.icon {
                    Image(systemName: icon)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Palette.accentInk)
                }
                Text(current.title)
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.text)
                if let badge = current.badge {
                    PillBadge(text: badge, tint: current.badgeTint)
                }
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 8, weight: .semibold))
                    .foregroundStyle(Palette.textFaint)
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 7)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Palette.elevated.opacity(0.85))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(accessibilityLabel(current))
        .accessibilityAddTraits([.isSelected])
        .help("Switch section")
    }

    /// Menu rows render plain text only, so badges ride along in the title.
    private func menuTitle(_ item: SubnavTabItem<Tab>) -> String {
        guard let badge = item.badge else { return item.title }
        return "\(item.title)   —   \(badge)"
    }
}


// MARK: - Inline error

/// Card-level failure with an optional retry control.
struct InlineError: View {
    let message: String
    var retryTitle: String = "Retry"
    var retry: (() -> Void)? = nil

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle")
                .font(.system(size: 12))
                .foregroundStyle(Palette.failedInk)
            Text(message)
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            if let retry {
                Button(retryTitle, action: retry)
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
            }
        }
        .padding(10)
        .background(Palette.failed.opacity(0.08))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(Palette.failed.opacity(0.28), lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

// MARK: - Colour

extension Color {
    /// Parses `#rgb` or `#rrggbb`, returning `nil` for anything else so the
    /// caller can fall back rather than silently showing black.
    init?(hex: String) {
        var text = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.hasPrefix("#") { text.removeFirst() }
        guard text.count == 3 || text.count == 6,
              let value = UInt32(text, radix: 16) else { return nil }
        let r, g, b: Double
        if text.count == 3 {
            // #abc means #aabbcc, so each nibble is doubled.
            r = Double((value >> 8) & 0xF) / 15
            g = Double((value >> 4) & 0xF) / 15
            b = Double(value & 0xF) / 15
        } else {
            r = Double((value >> 16) & 0xFF) / 255
            g = Double((value >> 8) & 0xFF) / 255
            b = Double(value & 0xFF) / 255
        }
        self.init(.sRGB, red: r, green: g, blue: b, opacity: 1)
    }

    /// Renders as the long `#rrggbb` form, lowercased to match the server.
    var hexString: String {
        let resolved = NSColor(self).usingColorSpace(.sRGB)
        let r = Int((resolved?.redComponent ?? 0) * 255)
        let g = Int((resolved?.greenComponent ?? 0) * 255)
        let b = Int((resolved?.blueComponent ?? 0) * 255)
        return String(format: "#%02x%02x%02x", r, g, b)
    }
}

/// A profile's colour as a lamp, with a glow while it is running.
func profileLamp(_ hex: String, running: Bool, size: CGFloat = 9) -> some View {
    let base = Color(hex: hex) ?? Palette.textFaint
    return StatusDot(color: base, size: size, glow: running)
}

// MARK: - Precision Instrument Workbench Primitives

/// Edge-to-edge 1pt hairline divider replacing nested card borders.
struct HairlineDivider: View {
    enum Axis { case horizontal, vertical }
    var axis: Axis = .horizontal
    var strong: Bool = false

    var body: some View {
        Rectangle()
            .fill(strong ? Palette.strokeStrong : Palette.stroke)
            .frame(
                width: axis == .vertical ? 1 : nil,
                height: axis == .horizontal ? 1 : nil
            )
    }
}

/// Flush uppercase instrument section header strip for the Right Inspector Drawer and Split Bench.
struct WorkbenchSectionHeader<Trailing: View>: View {
    let title: String
    var icon: String? = nil
    @ViewBuilder var trailing: Trailing

    init(_ title: String, icon: String? = nil, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.icon = icon
        self.trailing = trailing()
    }

    init(_ title: String, icon: String? = nil) where Trailing == EmptyView {
        self.title = title
        self.icon = icon
        self.trailing = EmptyView()
    }

    var body: some View {
        HStack(spacing: 6) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Palette.accentInk)
            }
            Text(title.uppercased())
                .font(Typo.monoMicro.weight(.semibold))
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .lineLimit(1)
            Spacer(minLength: 4)
            trailing
        }
    }
}

/// Stacked inspector field tailored for the 370pt edge-to-edge drawer so inputs stay full-width.
struct InspectorField<Content: View>: View {
    let label: String
    var detail: String? = nil
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4.5) {
            HStack(spacing: 6) {
                Text(label.uppercased())
                    .font(Typo.monoMicro)
                    .tracking(0.6)
                    .foregroundStyle(Palette.textFaint)
                Spacer(minLength: 4)
                if let detail {
                    Text(detail)
                        .font(Typo.monoMicro)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                }
            }
            content
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Compact clickable readout pill for the 34pt permanent bottom telemetry strip.
struct TelemetryStripPill: View {
    let icon: String
    let text: String
    var tint: Color = Palette.textDim
    var dotColor: Color? = nil
    var dotGlow: Bool = false
    var highlighted: Bool = false
    var action: () -> Void

    @State private var hovering = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let ink = Palette.readableInk(for: tint, scheme: colorScheme)
        Button(action: action) {
            HStack(spacing: 5) {
                if let dotColor {
                    StatusDot(color: dotColor, size: 6, glow: dotGlow)
                } else {
                    Image(systemName: icon)
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(ink)
                }
                Text(text)
                    .font(Typo.monoMicro.weight(highlighted ? .semibold : .medium))
                    .monospacedDigit()
                    .foregroundStyle(highlighted ? ink : Palette.text)
                    .lineLimit(1)
            }
            .padding(.horizontal, 7.5)
            .padding(.vertical, 3.5)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(
                        highlighted
                            ? tint.opacity(colorScheme == .light ? 0.12 : 0.14)
                            : (hovering ? Palette.elevated.opacity(0.7) : Palette.surface.opacity(0.85))
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(highlighted ? tint.opacity(colorScheme == .light ? 0.36 : 0.32) : Palette.stroke, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}
