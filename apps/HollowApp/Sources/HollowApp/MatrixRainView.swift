//
//  MatrixRainView.swift
//  Hollow
//
//  Native SwiftUI port of the hollow_ascii_rain bash script.
//
//  A Matrix-style digital rain with a glowing hollow ring in the centre.
//  Characters in the annulus are bright green, the inner void is empty, and
//  background rain is dim green — the same three-zone scheme the bash script
//  implements with ANSI escapes.
//
//  Uses `TimelineView(.animation)` + `Canvas` for efficient Metal-backed
//  rendering. The rain state lives in a plain class (not `@Observable`) so
//  mutations inside the draw closure do not trigger SwiftUI reactivity —
//  the `TimelineView` is what drives redraws, not observation.
//

import SwiftUI

// MARK: - Public view

/// The Hollow ASCII rain background.
///
/// Intended as a `.background` layer: the colours are dim enough to sit
/// behind the panel's dark chrome without competing for attention.
struct MatrixRainView: View {
    @State private var engine = RainEngine()
    /// Pause stepping when the window is not key (U14 perf).
    var isActive: Bool = true

    var body: some View {
        // This is decorative rather than interactive; 10 fps avoids spending
        // the resources needed by the browser on an always-on background.
        TimelineView(.animation(minimumInterval: isActive ? 0.10 : 3600)) { _ in
            Canvas { ctx, size in
                if isActive {
                    engine.step(size: size)
                }
                engine.render(in: &ctx, size: size)
            }
        }
        // Metal layer must never participate in hit-testing. A hittable
        // drawingGroup in .background ate clicks from Launch/Save/Stop
        // (especially after ProfileDetailView tab swaps). Pair with
        // isMovableByWindowBackground == false — rain-only was not enough.
        .drawingGroup()
        .allowsHitTesting(false)
    }
}

// MARK: - Engine

/// Holds the mutable rain state outside of SwiftUI's observation system.
///
/// Not `@Observable`: mutations happen inside the Canvas draw closure on every
/// frame, and making SwiftUI observe them would cause a feedback loop. The
/// `TimelineView` is what drives redraws — this class just holds the physics.
private final class RainEngine {
    // Character set matching the original bash script.
    private static let glyphs: [Character] = Array(
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789@#%&*+=-"
    )

    // Grid metrics — monospaced characters on a fixed grid.
    private let cellW: CGFloat = 11
    private let cellH: CGFloat = 18
    /// How many rows behind the head are still visible before being erased.
    private let trailLen = 7

    // Grid state
    private var cols = 0
    private var rows = 0
    /// The y-position of each column's raindrop head. Negative values mean
    /// the drop has not entered the visible area yet, which staggers the
    /// initial appearance so columns do not all start at once.
    private var drops: [Int] = []
    /// The character index at each `(col, row)`, so glyphs are stable as
    /// drops pass through rather than flickering every frame.
    private var chars: [[UInt8]] = []
    private var knownSize: CGSize = .zero

    // MARK: - Harmonica Particle Sparks
    private struct Spark {
        var projectile: Harmonica.Projectile
        var glyph: Character
        var life: Double
    }
    private var sparks: [Spark] = []

    // MARK: Frame update

    func step(size: CGSize) {
        if size != knownSize { resize(size) }

        // Update Harmonica projectile sparks
        for i in (0..<sparks.count).reversed() {
            sparks[i].projectile.update()
            sparks[i].life -= 0.04
            if sparks[i].life <= 0 {
                sparks.remove(at: i)
            }
        }

        // Advance every other column (stride-2), matching the bash `x+=2`.
        for c in stride(from: 0, to: cols, by: 2) {
            let y = drops[c]
            // Stamp a new random character at the drop head.
            if y >= 0 && y < rows {
                chars[c][y] = UInt8(Int.random(in: 0..<Self.glyphs.count))
            }
            drops[c] += 1

            // Harmonica physics: spawn kinetic sparks when raindrops reach the terminal floor
            if drops[c] == rows && sparks.count < 30 {
                let initX = Double(c) * cellW
                let initY = Double(rows - 1) * cellH
                let vx = Double.random(in: -30...30)
                let vy = Double.random(in: -65 ... -25)
                let proj = Harmonica.Projectile(
                    deltaTime: 0.05,
                    initialPosition: Harmonica.Point(initX, initY, 0),
                    initialVelocity: Harmonica.Vector(vx, vy, 0),
                    initialAcceleration: Harmonica.Vector(0, 160, 0)
                )
                let glyph = Self.glyphs[Int.random(in: 0..<Self.glyphs.count)]
                sparks.append(Spark(projectile: proj, glyph: glyph, life: 1.0))
            }

            // Reset off-screen drops to a random position above the viewport
            // so re-entry is staggered.
            if drops[c] > rows + trailLen {
                drops[c] = Int.random(in: (-rows / 3)...0)
            }
        }
    }

    // MARK: Rendering

    func render(in ctx: inout GraphicsContext, size: CGSize) {
        guard cols > 0, rows > 0 else { return }

        // ── Ring geometry (matching the bash script) ──────────────────────
        //
        //   cx, cy  = centre of the grid
        //   rOuter  = outer ring radius (rows / 3) — squared for distance checks
        //   rInner  = inner void radius (rows / 4) — squared
        //   dx      = (col - cx) / 2   aspect-ratio correction (terminal chars
        //             are ~twice as tall as wide)
        let cx = Double(cols) / 2.0
        let cy = Double(rows) / 2.0
        let rOuterSq = pow(Double(rows) / 3.0, 2)
        let rInnerSq = pow(Double(rows) / 4.0, 2)

        // Pre-resolve a set of characters at discrete brightness levels for
        // both the ring (bright green) and the background (dim green). This
        // avoids resolving a new `Text` for every cell on every frame.
        let mono = Font.system(size: 13, design: .monospaced).weight(.regular)
        let levels = 6
        var ringResolved: [[GraphicsContext.ResolvedText]] = []
        var bgResolved: [[GraphicsContext.ResolvedText]] = []

        for level in 0..<levels {
            let fade = 1.0 - Double(level) / Double(levels)
            var ringRow: [GraphicsContext.ResolvedText] = []
            var bgRow: [GraphicsContext.ResolvedText] = []

            let ringColor = Color(red: 0, green: fade, blue: fade * 0.10)
            let bgColor = Color(red: 0, green: fade * 0.45, blue: 0)

            for glyph in Self.glyphs {
                let t = Text(String(glyph)).font(mono)
                ringRow.append(ctx.resolve(t.foregroundColor(ringColor)))
                bgRow.append(ctx.resolve(t.foregroundColor(bgColor)))
            }
            ringResolved.append(ringRow)
            bgResolved.append(bgRow)
        }

        // ── Draw active trail segments ───────────────────────────────────
        for c in stride(from: 0, to: cols, by: 2) {
            let head = drops[c]
            let lo = max(0, head - trailLen)
            let hi = min(rows - 1, head)
            guard lo <= hi else { continue }

            // Aspect-ratio-corrected horizontal distance for this column.
            let dx = (Double(c) - cx) / 2.0

            for r in lo...hi {
                let dy = Double(r) - cy
                let distSq = dx * dx + dy * dy

                // Inside the void — draw nothing.
                if distSq < rInnerSq { continue }

                // Brightness level: 0 = head (brightest), levels-1 = tail tip.
                let distFromHead = head - r
                let level = min(levels - 1, distFromHead * levels / (trailLen + 1))

                let isRing = distSq <= rOuterSq
                let charIdx = Int(chars[c][r])
                let resolved = isRing
                    ? ringResolved[level][charIdx]
                    : bgResolved[level][charIdx]

                ctx.draw(
                    resolved,
                    at: CGPoint(x: Double(c) * cellW, y: Double(r) * cellH),
                    anchor: .topLeading
                )
            }
        }

        // ── Draw Harmonica projectile particle sparks ───────────────────
        for spark in sparks {
            let alpha = max(0, min(1, spark.life))
            let sparkColor = Color(red: 0.2 * alpha, green: 1.0 * alpha, blue: 0.65 * alpha)
            let t = Text(String(spark.glyph)).font(mono).foregroundColor(sparkColor)
            ctx.draw(
                ctx.resolve(t),
                at: CGPoint(x: spark.projectile.position.x, y: spark.projectile.position.y),
                anchor: .center
            )
        }
    }

    // MARK: Layout

    private func resize(_ size: CGSize) {
        cols = max(1, Int(size.width / cellW))
        rows = max(1, Int(size.height / cellH))
        // Stagger the initial drop positions so columns start at different
        // heights, giving a natural "already raining" look on first frame.
        drops = (0..<cols).map { _ in Int.random(in: (-rows / 2)..<rows) }
        chars = (0..<cols).map { _ in
            (0..<rows).map { _ in UInt8(Int.random(in: 0..<Self.glyphs.count)) }
        }
        knownSize = size
    }
}

/// Honours Preferences → Effects and Reduce Motion.
struct MatrixRainBackground: View {
    @AppStorage(HollowPrefs.visualEffects) private var visualEffectsRaw = VisualEffectsPref.defaultValue.rawValue
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.controlActiveState) private var controlActiveState

    var body: some View {
        let pref = VisualEffectsPref(rawValue: visualEffectsRaw) ?? .defaultValue
        let active = controlActiveState == .key
        if pref == .off {
            Color.clear
                .allowsHitTesting(false)
        } else {
            // Reduced motion must actually stop the timeline, not merely dim
            // an animation that is still running at 20 frames per second.
            MatrixRainView(isActive: active && pref == .full && !reduceMotion)
                .opacity(pref == .reduce || reduceMotion ? 0.18 : 0.35)
                .allowsHitTesting(false)
        }
    }
}
