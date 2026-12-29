import SwiftUI

// Liquid Glass, for controls that float over the content: the sidebar, the
// buttons at the top, the player and messages. The content itself stays solid,
// and glass never lies on glass: controls on it use `Theme.lift`.
// Before macOS 26 the same shapes are filled with a color.

extension View {
    /// Puts the view on a piece of glass, colored when `tint` is given.
    @ViewBuilder func glass(_ shape: some Shape = .capsule, tint: Color? = nil, interactive: Bool = false)
        -> some View
    {
        if #available(macOS 26, *) {
            glassEffect(.regular.tint(tint).interactive(interactive), in: shape)
        } else {
            background(tint ?? Theme.side, in: shape)
        }
    }

    /// A bar over the content, which scrolls on under it and fades out.
    /// `clear` is how much of the bar's height it takes to be gone: less for
    /// bars without glass, whose text would mix with the content's.
    /// (The system's scroll edge effect does not show in this window.)
    func floatingBar(
        _ edge: VerticalEdge, height: CGFloat, clear: CGFloat = 1, @ViewBuilder bar: () -> some View
    ) -> some View {
        mask {
            VStack(spacing: 0) {
                if edge == .bottom { Rectangle() }
                LinearGradient(
                    stops: [.init(color: .black, location: 0), .init(color: .clear, location: clear)],
                    startPoint: edge == .top ? .bottom : .top, endPoint: edge == .top ? .top : .bottom
                )
                .frame(height: height)
                if edge == .top { Rectangle() }
            }
            .ignoresSafeArea()
        }
        .safeAreaInset(edge: edge, spacing: 0, content: bar)
    }

    /// Popovers are glass by themselves; a veil keeps small text readable on
    /// whatever is behind.
    @ViewBuilder func popoverStyle() -> some View {
        let styled = font(.system(size: 14)).foregroundStyle(Theme.fg)
        if #available(macOS 26, *) {
            styled.background(Theme.side.opacity(0.6).padding(-80))
        } else {
            styled.background(Theme.fill2.padding(-80))
        }
    }
}

/// Neighboring pieces of glass that are drawn, and flow, together.
struct GlassGroup<Content: View>: View {
    var spacing: CGFloat = 8
    @ViewBuilder let content: Content

    var body: some View {
        if #available(macOS 26, *) {
            GlassEffectContainer(spacing: spacing) { content }
        } else {
            content
        }
    }
}

/// The one thing to do next: colored glass that reacts to the pointer.
struct ProminentButton: ButtonStyle {
    var tint = Theme.btn
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.controlActiveState) private var activeState

    /// In a window that is not active, glass loses its color and white text
    /// would be lost on it.
    private var isColored: Bool {
        if #available(macOS 26, *) { activeState != .inactive } else { true }
    }

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(isColored ? .white : Theme.fg)
            .contentShape(.capsule)
            .glass(.capsule, tint: tint, interactive: isEnabled)
            .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : 0.45)
    }
}
