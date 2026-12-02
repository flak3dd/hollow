//
//  HollowPalette.swift
//  HollowKit
//
//  Canonical Midnight Atlas (dark) & Pearl Alabaster (light) design tokens
//  shared across macOS (HollowApp) and iOS / iPadOS (HollowiOS).
//

import SwiftUI

#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

public enum HollowPalette {
    private static func adaptive(
        dark: (CGFloat, CGFloat, CGFloat, CGFloat),
        light: (CGFloat, CGFloat, CGFloat, CGFloat)
    ) -> Color {
        #if canImport(UIKit)
        Color(uiColor: UIColor { traits in
            let c = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: c.0, green: c.1, blue: c.2, alpha: c.3)
        })
        #elseif canImport(AppKit)
        Color(nsColor: NSColor(name: nil) { appearance in
            let isLight = appearance.bestMatch(from: [.aqua, .darkAqua]) == .aqua
            let c = isLight ? light : dark
            return NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: c.3)
        })
        #else
        Color(red: dark.0, green: dark.1, blue: dark.2, opacity: dark.3)
        #endif
    }

    // Surfaces
    public static let void = adaptive(
        dark: (0.043, 0.055, 0.098, 1.0),    // #0B0E19 Midnight Atlas Obsidian
        light: (0.945, 0.961, 0.976, 1.0)    // #F1F5F9 Pearl Alabaster
    )
    public static let panel = adaptive(
        dark: (0.090, 0.110, 0.157, 1.0),    // #171C28 Slate Plate
        light: (0.906, 0.925, 0.957, 1.0)
    )
    public static let raised = adaptive(
        dark: (0.129, 0.161, 0.227, 1.0),    // #21293A Elevated Card
        light: (1.000, 1.000, 1.000, 1.0)
    )
    public static let elevated = adaptive(
        dark: (0.173, 0.212, 0.294, 1.0),    // #2C364B Control Well
        light: (0.933, 0.949, 0.976, 1.0)
    )
    public static let stroke = adaptive(
        dark: (1.0, 1.0, 1.0, 0.11),
        light: (0.08, 0.12, 0.20, 0.11)
    )
    public static let strokeStrong = adaptive(
        dark: (1.0, 1.0, 1.0, 0.22),
        light: (0.08, 0.12, 0.20, 0.22)
    )

    // Ink
    public static let text = adaptive(
        dark: (0.965, 0.973, 0.988, 1.0),    // #F6F8FC
        light: (0.078, 0.102, 0.153, 1.0)
    )
    public static let textDim = adaptive(
        dark: (0.765, 0.812, 0.882, 1.0),
        light: (0.275, 0.333, 0.424, 1.0)
    )
    public static let textFaint = adaptive(
        dark: (0.565, 0.620, 0.710, 1.0),
        light: (0.420, 0.478, 0.569, 1.0)
    )

    // Semantic Signals
    public static let accentTop = Color(red: 0.639, green: 0.722, blue: 1.000) // #A3B8FF Periwinkle
    public static let accent = adaptive(
        dark: (0.455, 0.588, 1.000, 1.0),    // #7496FF Hollow Indigo
        light: (0.235, 0.388, 0.867, 1.0)
    )
    public static let accentDeep = Color(red: 0.357, green: 0.475, blue: 0.949) // #5B79F2
    public static let live = adaptive(
        dark: (0.200, 0.867, 0.616, 1.0),    // #33DDA0 Live Emerald
        light: (0.055, 0.620, 0.420, 1.0)
    )
    public static let caution = adaptive(
        dark: (0.992, 0.769, 0.216, 1.0),    // #FDC437 Amber
        light: (0.812, 0.510, 0.031, 1.0)
    )
    public static let veto = adaptive(
        dark: (0.988, 0.435, 0.435, 1.0),    // #FC6F6F Veto Red
        light: (0.835, 0.200, 0.200, 1.0)
    )

    public static var hexGradient: LinearGradient {
        LinearGradient(
            colors: [accentTop, accentDeep],
            startPoint: .top,
            endPoint: .bottom
        )
    }
}

/// Canonical 2-3-2 7-hexagon honeycomb rosette emblem.
public struct HollowHexMark: View {
    public var size: CGFloat
    public var monochrome: Color?

    public init(size: CGFloat = 28, monochrome: Color? = nil) {
        self.size = size
        self.monochrome = monochrome
    }

    public var body: some View {
        Canvas { ctx, canvasSize in
            let cx = canvasSize.width / 2
            let cy = canvasSize.height / 2
            let r = min(canvasSize.width, canvasSize.height) * 0.175
            let spacing = sqrt(3.0) * r * 1.06

            // Canonical 2-3-2 rosette: center + 6 surrounding at 0°, 60°, 120°, 180°, 240°, 300°
            var centers: [CGPoint] = [CGPoint(x: cx, y: cy)]
            for deg in stride(from: 0.0, to: 360.0, by: 60.0) {
                let rad = deg * .pi / 180.0
                centers.append(CGPoint(
                    x: cx + spacing * cos(rad),
                    y: cy + spacing * sin(rad)
                ))
            }

            let fillStyle: GraphicsContext.Shading = if let monochrome {
                .color(monochrome)
            } else {
                .linearGradient(
                    Gradient(colors: [HollowPalette.accentTop, HollowPalette.accentDeep]),
                    startPoint: CGPoint(x: cx, y: 0),
                    endPoint: CGPoint(x: cx, y: canvasSize.height)
                )
            }

            for center in centers {
                var path = Path()
                for i in 0..<6 {
                    // Pointy-top hexagon (-90° + i*60°)
                    let angle = (-90.0 + Double(i) * 60.0) * .pi / 180.0
                    let pt = CGPoint(
                        x: center.x + r * cos(angle),
                        y: center.y + r * sin(angle)
                    )
                    if i == 0 {
                        path.move(to: pt)
                    } else {
                        path.addLine(to: pt)
                    }
                }
                path.closeSubpath()
                ctx.fill(path, with: fillStyle)
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel("Hollow Browser")
    }
}

public struct HollowStatusDot: View {
    public var color: Color
    public var size: CGFloat
    public var pulsing: Bool

    public init(color: Color, size: CGFloat = 8, pulsing: Bool = false) {
        self.color = color
        self.size = size
        self.pulsing = pulsing
    }

    public var body: some View {
        Circle()
            .fill(color)
            .frame(width: size, height: size)
            .shadow(color: pulsing ? color.opacity(0.65) : .clear, radius: pulsing ? 5 : 0)
    }
}
