import AppKit
import SwiftUI

/// The app's palette, from the design. Each color has a dark and a light
/// value; nothing else in the app names a color value.
enum Theme {
    /// Behind the content.
    static let bg = color(dark: 0x19191B, light: 0xFFFFFF)
    /// Behind floating panels where there is no glass (before macOS 26).
    static let side = color(dark: 0x212124, light: 0xF4F4F6)
    /// Cards, fields and other quiet surfaces.
    static let fill = color(dark: 0x262629, light: 0xF4F4F6)
    /// Selected, hovered, or a control on a quiet surface.
    static let fill2 = color(dark: 0x343438, light: 0xE4E4E9)
    /// Selected, hovered, or a control on glass: lets it shine through.
    static let lift = color(dark: 0xFFFFFF, light: 0x000000, opacity: (0.11, 0.07))
    static let fg = color(dark: 0xF1F1F3, light: 0x18181B)
    /// Secondary text.
    static let sub = color(dark: 0xA2A2A9, light: 0x62626A)
    /// Text that can be clicked, and work in progress.
    static let blue = color(dark: 0x6AA8FF, light: 0x1C5FD1)
    /// Filled controls, with white on top.
    static let btn = color(dark: 0x2F6FE0, light: 0x1C5FD1)
    static let orange = color(dark: 0xF0A860, light: 0x985000)
    static let warn = color(dark: 0x33291D, light: 0xFDF1E0)
    static let red = color(dark: 0xFF5A4D, light: 0xD8321F)

    /// Speakers in the order they appear; repeats after eight.
    static func speaker(_ index: UInt32) -> Color { speakers[Int(index) % speakers.count] }

    private static let speakers = [
        blue, orange,
        color(dark: 0x6FD08C, light: 0x1E7A3C), color(dark: 0xD59BF6, light: 0x8A3FB8),
        color(dark: 0x5FCBD3, light: 0x0F727B), color(dark: 0xF58FB1, light: 0xB62A5C),
        color(dark: 0xD9C45C, light: 0x776200), color(dark: 0xA9A4F5, light: 0x5A4FC4),
    ]

    private static func color(dark: Int, light: Int, opacity: (dark: CGFloat, light: CGFloat) = (1, 1)) -> Color {
        Color(
            nsColor: NSColor(name: nil) { appearance in
                let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                let hex = isDark ? dark : light
                return NSColor(
                    srgbRed: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255,
                    blue: CGFloat(hex & 0xFF) / 255, alpha: isDark ? opacity.dark : opacity.light)
            })
    }
}

/// Sizes the areas of the window share.
enum Metrics {
    static let sidebar: CGFloat = 280
    /// Between the floating panels and the edge of the window.
    static let inset: CGFloat = 8
    /// Corners of the sidebar: those of the window, less the inset.
    static let panelRadius: CGFloat = 18
    static let titleBar: CGFloat = 52
    static let bottomBar: CGFloat = 84
    static let recordBar: CGFloat = 68
    /// Longest line of the content, without its margins.
    static let content: CGFloat = 676
    static let margin: CGFloat = 32
    /// Room for the window's close, minimize and zoom buttons.
    static let trafficLights: CGFloat = 78
}
