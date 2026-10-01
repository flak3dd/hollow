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
    // Window backdrop, then two raised surfaces. Three steps is enough to
    // separate sidebar, card and control without a border doing all the work.
    static let void = Color(red: 0.031, green: 0.035, blue: 0.043)
    static let panel = Color(red: 0.055, green: 0.063, blue: 0.075)
    static let raised = Color(red: 0.086, green: 0.098, blue: 0.118)
    static let inset = Color(red: 0.024, green: 0.027, blue: 0.035)

    static let stroke = Color.white.opacity(0.07)
    static let strokeStrong = Color.white.opacity(0.14)

    static let text = Color(red: 0.910, green: 0.925, blue: 0.945)
    static let textDim = Color(red: 0.596, green: 0.639, blue: 0.694)
    static let textFaint = Color(red: 0.353, green: 0.392, blue: 0.443)

    /// A running browser. The one colour that means "this costs resources".
    static let live = Color(red: 0.204, green: 0.827, blue: 0.600)
    static let starting = Color(red: 0.984, green: 0.749, blue: 0.141)
    static let failed = Color(red: 0.973, green: 0.443, blue: 0.443)
    static let accent = Color(red: 0.486, green: 0.612, blue: 1.0)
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
    static let title = Font.system(size: 15, weight: .semibold)
    static let heading = Font.system(size: 11, weight: .semibold)
    static let body = Font.system(size: 12.5)
    static let small = Font.system(size: 11)
    static let value = Font.system(size: 12.5, weight: .medium)

    /// Identifiers, ports, paths and log lines. Anything a user might have to
    /// read aloud or type back in.
    static let mono = Font.system(size: 11.5, design: .monospaced)
    static let monoSmall = Font.system(size: 10.5, design: .monospaced)
    static let monoLarge = Font.system(size: 13, weight: .medium, design: .monospaced)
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
                .tracking(1.1)
                .foregroundStyle(Palette.textFaint)
            Spacer(minLength: 4)
            if let trailing {
                Text(trailing)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textFaint)
            }
        }
        .padding(.horizontal, 2)
    }
}

// MARK: - Card

/// A raised panel with a hairline border.
struct Card<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.raised)
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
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

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: size, height: size)
            .overlay(
                Circle()
                    .fill(color)
                    .blur(radius: 3)
                    .opacity(pulse ? 0.55 : 0)
                    .scaleEffect(pulse ? 1.9 : 1)
            )
            .animation(
                glow
                    ? .easeInOut(duration: 1.6).repeatForever(autoreverses: true)
                    : .default,
                value: pulse
            )
            .onAppear {
                if glow { pulse = true }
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

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        configuration.label
            .font(Typo.body.weight(.medium))
            .foregroundStyle(filled ? Palette.void : tint)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(
                shape.fill(filled ? tint : Color.white.opacity(configuration.isPressed ? 0.12 : 0.06))
            )
            .overlay(
                shape.strokeBorder(filled ? .clear : tint.opacity(0.28), lineWidth: 1)
            )
            .opacity(configuration.isPressed ? 0.8 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1.0)
            .animation(.spring(response: 0.28, dampingFraction: 0.65), value: configuration.isPressed)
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

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        content
            .font(Typo.body.weight(.medium))
            .foregroundStyle(filled ? Palette.void : tint)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(shape.fill(filled ? tint : Color.white.opacity(0.06)))
            .overlay(shape.strokeBorder(filled ? .clear : tint.opacity(0.28), lineWidth: 1))
            .contentShape(shape)
    }
}

extension View {
    func slabMenuLabel(tint: Color = Palette.text, filled: Bool = false) -> some View {
        modifier(SlabMenuLabelStyle(tint: tint, filled: filled))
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

    var body: some View {
        TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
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

    var body: some View {
        SecureField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Palette.inset)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Palette.strokeStrong, lineWidth: 1)
            )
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
        VStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 26))
                .foregroundStyle(Palette.textFaint)
            Text(title)
                .font(Typo.title)
                .foregroundStyle(Palette.textDim)
            Text(message)
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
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

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(Palette.textFaint)
            TextField(placeholder, text: $text)
                .textFieldStyle(.plain)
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
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(Palette.inset)
        .overlay(
            RoundedRectangle(cornerRadius: 5, style: .continuous)
                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
        )
    }
}

// MARK: - Pill badge

/// Compact status / count chip used in section headers and lists.
struct PillBadge: View {
    let text: String
    var tint: Color = Palette.textDim

    var body: some View {
        Text(text)
            .font(Typo.monoSmall)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(tint.opacity(0.16))
            .foregroundStyle(tint)
            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
    }
}

// MARK: - Subnav tab bar

/// Horizontal segmented subnav for profile detail (and similar panes).
struct SubnavTabBar<Tab: Hashable>: View {
    let tabs: [(Tab, String)]
    @Binding var selection: Tab

    var body: some View {
        HStack(spacing: 2) {
            ForEach(Array(tabs.enumerated()), id: \.offset) { _, pair in
                let tab = pair.0
                let title = pair.1
                let isOn = selection == tab
                Button {
                    selection = tab
                } label: {
                    Text(title)
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(isOn ? Palette.text : Palette.textDim)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(isOn ? Color.white.opacity(0.08) : Color.clear)
                        )
                        .overlay(alignment: .bottom) {
                            Rectangle()
                                .fill(Palette.accent)
                                .frame(height: 2)
                                .opacity(isOn ? 1 : 0)
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(title)
                .accessibilityAddTraits(isOn ? [.isSelected] : [])
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .background(Palette.panel)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 1)
        }
        .zIndex(1)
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
                .foregroundStyle(Palette.failed)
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
