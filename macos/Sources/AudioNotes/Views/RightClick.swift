import AppKit
import SwiftUI

extension View {
    /// Runs `action` on a right click or Control-click, instead of a menu.
    func onRightClick(perform action: @escaping () -> Void) -> some View {
        overlay { RightClickArea(action: action).accessibilityHidden(true) }
    }
}

/// SwiftUI can only show a menu on a right click.
private struct RightClickArea: NSViewRepresentable {
    let action: () -> Void

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) { view.action = action }

    final class Area: NSView {
        var action: () -> Void = {}

        /// Lets everything else through to what is below.
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard let event = NSApp.currentEvent, Self.isRightClick(event) else { return nil }
            return super.hitTest(point)
        }

        override func rightMouseDown(with event: NSEvent) { action() }
        override func mouseDown(with event: NSEvent) { action() }

        private static func isRightClick(_ event: NSEvent) -> Bool {
            switch event.type {
            case .rightMouseDown, .rightMouseUp: true
            case .leftMouseDown, .leftMouseUp: event.modifierFlags.contains(.control)
            default: false
            }
        }
    }
}
