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
    /// Adaptive colour helper that pairs lighter Slate-Blue dark surfaces with
    /// crisp Pearl-Alabaster daylight surfaces.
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

    /// Same as above for a generated token pair from `design/tokens.json`.
    private static func adaptive(_ pair: DesignTokens.Pair) -> Color {
        let d = pair.dark, l = pair.light
        return adaptive(dark: (d.r, d.g, d.b, d.a), light: (l.r, l.g, l.b, l.a))
    }

    // Values come from design/tokens.json via the generated DesignTokens.swift;
    // change them there and run `node design/generate.mjs`, not here.
    //
    // Window backdrop, sidebar/header panel, raised card, elevated tile, and input well.
    // Dark mode uses lighter slate-steel tones (#171C28 -> #273042 -> #313C52) instead of pitch black;
    // Light mode uses crisp pearl/alabaster tones (#F1F5F9 -> #E7ECF4 -> #FFFFFF).
    static let void = adaptive(DesignTokens.Color.bgBase)
    static let panel = adaptive(DesignTokens.Color.bgSurface)
    static let raised = adaptive(DesignTokens.Color.bgRaised)
    static let elevated = adaptive(DesignTokens.Color.bgElevated)
    static let inset = adaptive(DesignTokens.Color.bgInset)

    static let stroke = adaptive(DesignTokens.Color.stroke)
    static let strokeStrong = adaptive(DesignTokens.Color.strokeStrong)

    static let text = adaptive(DesignTokens.Color.textPrimary)
    static let textDim = adaptive(DesignTokens.Color.textSecondary)
    static let textFaint = adaptive(DesignTokens.Color.textTertiary)

    /// A running browser. The one colour that means "this costs resources".
    static let live = adaptive(DesignTokens.Color.statusLive)
    static let starting = adaptive(DesignTokens.Color.statusStarting)
    static let failed = adaptive(DesignTokens.Color.statusFailed)
    static let stopped = adaptive(DesignTokens.Color.statusStopped)
    static let accent = adaptive(DesignTokens.Color.accent)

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
}

extension ServerState {
    /// The one place a state is turned into a colour, so the sidebar dot, the
    /// status band and the detail header can never disagree.
    var tint: Color {
        switch self {
        case .running: Palette.live
        case .starting: Palette.starting
        case .stopped: Palette.stopped
        case .failed: Palette.failed
        }
    }
}

// MARK: - Type

/// Relative text styles, not point sizes, so text follows the user's text
/// size setting. On macOS at the default size: title3 15 pt, body 13 pt,
/// callout 12 pt, subheadline 11 pt, footnote and caption2 10 pt. Views use
/// these or `.system(<style>, …)`; a fixed `size:` is reserved for decorative
/// drawing such as MatrixRain.
enum Typo {
    static let title = Font.system(.title3, weight: .semibold)
    static let heading = Font.system(.subheadline, weight: .semibold)
    static let body = Font.system(.body)
    static let small = Font.system(.callout)
    static let value = Font.system(.body, weight: .medium)

    /// Identifiers, ports, paths and log lines. Anything a user might have to
    /// read aloud or type back in.
    static let mono = Font.system(.callout, design: .monospaced)
    static let monoSmall = Font.system(.subheadline, design: .monospaced)
    static let monoLarge = Font.system(.body, design: .monospaced, weight: .medium)
}

// MARK: - Info hint

/// A one-line hint with the full explanation behind an info button.
///
/// Long helper paragraphs pushed the fields they explain below the fold. The
/// short line says what matters; the popover (and the tooltip, and VoiceOver's
/// hint) carries the rest, so nothing is lost.
struct InfoHint: View {
    let summary: String
    let detail: String
    var tint: Color = Palette.textDim
    @State private var showing = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(summary)
                .font(Typo.small)
                .foregroundStyle(tint)
                .fixedSize(horizontal: false, vertical: true)
            Button {
                showing.toggle()
            } label: {
                Image(systemName: "info.circle")
                    .font(Typo.small)
            }
            .buttonStyle(.plain)
            .foregroundStyle(Palette.textFaint)
            .help(detail)
            .accessibilityLabel("More about this")
            .accessibilityHint(detail)
            .popover(isPresented: $showing, arrowEdge: .bottom) {
                Text(detail)
                    .font(Typo.small)
                    .foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(width: 300, alignment: .leading)
                    .padding(12)
            }
        }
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
                .tracking(0.8)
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

/// A raised panel with a hairline border and subtle elevation.
struct Card<Content: View>: View {
    var padding: CGFloat = 16
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.raised)
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .strokeBorder(Palette.stroke, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
    }
}

/// Compact elevated metric tile used in summary grids (Overview, Browser, Fingerprint).
struct MetricTile: View {
    let icon: String
    let label: String
    let value: String
    var detail: String? = nil
    var tint: Color = Palette.accent

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(.footnote, weight: .semibold))
                    .foregroundStyle(tint)
                Text(label)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                Spacer(minLength: 0)
            }
            Text(value)
                .font(Typo.value)
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .truncationMode(.tail)
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.elevated.opacity(0.65))
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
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
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage(HollowPrefs.visualEffects) private var visualEffectsRaw = VisualEffectsPref.defaultValue.rawValue

    private var shouldAnimate: Bool {
        glow && !reduceMotion && visualEffectsRaw == VisualEffectsPref.full.rawValue
    }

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
        configuration.label
            .font((compact ? Typo.small : Typo.body).weight(.medium))
            .foregroundStyle(filled ? Palette.contrastingInk(on: tint, scheme: colorScheme) : tint)
            .padding(.horizontal, compact ? 10 : 13)
            .padding(.vertical, compact ? 5 : 7)
            .background(
                shape.fill(filled ? tint : Palette.elevated.opacity(configuration.isPressed ? 0.95 : 0.65))
            )
            .overlay(
                shape.strokeBorder(filled ? tint.opacity(0.4) : tint.opacity(DesignTokens.Opacity.outline), lineWidth: 1)
            )
            .opacity(isEnabled ? (configuration.isPressed ? 0.85 : 1) : 0.45)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.98 : 1.0)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: configuration.isPressed)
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
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.isEnabled) private var isEnabled

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        content
            .font(Typo.body.weight(.medium))
            .foregroundStyle(filled ? Palette.contrastingInk(on: tint, scheme: colorScheme) : tint)
            .padding(.horizontal, 13)
            .padding(.vertical, 7)
            .background(shape.fill(filled ? tint : Palette.elevated.opacity(0.65)))
            .overlay(shape.strokeBorder(filled ? tint.opacity(0.4) : tint.opacity(DesignTokens.Opacity.outline), lineWidth: 1))
            .opacity(isEnabled ? 1 : 0.45)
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
/// A text field. Monospaced by default, for values people compare
/// character by character (hosts, ports, ids, locales); pass `mono: false`
/// for names, URLs and free text, which read better in the body font.
struct MonoField: View {
    let placeholder: String
    @Binding var text: String
    var mono: Bool = true
    @FocusState private var focused: Bool

    var body: some View {
        TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .focused($focused)
            .font(mono ? Typo.mono : Typo.body)
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(focused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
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
    @FocusState private var focused: Bool

    var body: some View {
        SecureField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .focused($focused)
            .font(Typo.mono)
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(focused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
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
        VStack(spacing: 13) {
            Image(systemName: icon)
                .font(.system(.title, weight: .medium))
                .foregroundStyle(Palette.accent)
                .frame(width: 50, height: 50)
                .background(Palette.accent.opacity(DesignTokens.Opacity.tint))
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
    /// Change this value to move keyboard focus into the field (⌘F).
    var focusTrigger: Int = 0
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(.subheadline))
                .foregroundStyle(Palette.textFaint)
            TextField(placeholder, text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(.subheadline))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .onChange(of: focusTrigger) { _, _ in focused = true }
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(focused ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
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
            .background(tint.opacity(DesignTokens.Opacity.tintStrong))
            .foregroundStyle(tint)
            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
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

/// Horizontal segmented subnav for profile detail (and similar panes).
struct SubnavTabBar<Tab: Hashable>: View {
    let items: [SubnavTabItem<Tab>]
    @Binding var selection: Tab
    /// Rich accessibility description per item (e.g. "Cookies, 12").
    var accessibilityLabel: (SubnavTabItem<Tab>) -> String = { $0.title }

    init(tabs: [(Tab, String)], selection: Binding<Tab>) {
        self.items = tabs.map { SubnavTabItem(tab: $0.0, title: $0.1) }
        self._selection = selection
    }

    init(
        items: [SubnavTabItem<Tab>],
        selection: Binding<Tab>,
        accessibilityLabel: @escaping (SubnavTabItem<Tab>) -> String = { $0.title }
    ) {
        self.items = items
        self._selection = selection
        self.accessibilityLabel = accessibilityLabel
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
        HStack(spacing: 4) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                let isOn = selection == item.tab
                Button {
                    selection = item.tab
                } label: {
                    HStack(spacing: 6) {
                        if let icon = item.icon {
                            Image(systemName: icon)
                                .font(.system(.subheadline, weight: isOn ? .semibold : .regular))
                                .foregroundStyle(isOn ? Palette.accent : Palette.textFaint)
                        }
                        Text(item.title)
                            .font(Typo.small.weight(isOn ? .semibold : .medium))
                            .foregroundStyle(isOn ? Palette.text : Palette.textDim)
                        if let badge = item.badge {
                            Text(badge)
                                .font(Typo.monoSmall)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(item.badgeTint.opacity(0.18))
                                .foregroundStyle(item.badgeTint)
                                .clipShape(RoundedRectangle(cornerRadius: 3, style: .continuous))
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(isOn ? Palette.elevated.opacity(0.85) : Color.clear)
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
                .accessibilityLabel(accessibilityLabel(item))
                .accessibilityAddTraits(isOn ? [.isSelected] : [])
                .help(item.title)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 5)
        }
        .background(Palette.panel)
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
                        .font(.system(.subheadline, weight: .semibold))
                        .foregroundStyle(Palette.accent)
                }
                Text(current.title)
                    .font(Typo.small.weight(.semibold))
                    .foregroundStyle(Palette.text)
                if let badge = current.badge {
                    PillBadge(text: badge, tint: current.badgeTint)
                }
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(.caption2, weight: .semibold))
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
                .font(.system(.callout))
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
        .background(Palette.failed.opacity(DesignTokens.Opacity.wash))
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
