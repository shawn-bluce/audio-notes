import AppKit
import AudioNotesCore
import SwiftUI

/// Note text in which misheard hotwords have a wavy underline; a click on one
/// corrects it everywhere.
struct RichText: View {
    let parts: [RichPart]
    var color = Theme.fg
    /// Called with the misheard text and the hotword.
    let fix: (String, String) -> Void

    var body: some View {
        if parts.contains(where: { $0.fix != nil }) {
            MarkedText(parts: parts, color: NSColor(color), fix: fix).padding(.vertical, Reading.lineSpacing / 2)
        } else {
            Text(parts.map(\.text).joined())
                .reading()
                .foregroundStyle(color)
                .textSelection(.enabled)
        }
    }
}

/// SwiftUI's `Text` has neither wavy lines nor tooltips for a part of it.
private struct MarkedText: NSViewRepresentable {
    let parts: [RichPart]
    let color: NSColor
    let fix: (String, String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSTextView {
        let storage = NSTextStorage()
        let layout = WavyLayoutManager()
        let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        let view = NSTextView(frame: .zero, textContainer: container)
        view.isEditable = false
        view.drawsBackground = false
        view.textContainerInset = .zero
        view.linkTextAttributes = [.cursor: NSCursor.pointingHand]
        view.delegate = context.coordinator
        // The text storage is what keeps the other two alive.
        context.coordinator.storage = storage
        return view
    }

    func updateNSView(_ view: NSTextView, context: Context) {
        context.coordinator.fix = fix
        let text = attributed
        guard context.coordinator.storage?.isEqual(to: text) != true else { return }
        context.coordinator.storage?.setAttributedString(text)
        // The waves are outside of what AppKit considers changed.
        view.needsDisplay = true
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSTextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        let height = attributed.boundingRect(
            with: CGSize(width: width, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading]
        ).height
        return CGSize(width: width, height: ceil(height))
    }

    private var attributed: NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = Reading.lineSpacing
        let base: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 15), .foregroundColor: color, .paragraphStyle: style,
        ]
        let text = NSMutableAttributedString()
        for part in parts {
            var attributes = base
            if let right = part.fix {
                attributes[.link] = [part.text, right]
                attributes[.toolTip] = "可能是“\(right)”，点一下全部改掉"
            }
            text.append(NSAttributedString(string: part.text, attributes: attributes))
        }
        return text
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var storage: NSTextStorage?
        var fix: (String, String) -> Void = { _, _ in }

        func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
            guard let pair = link as? [String], pair.count == 2 else { return false }
            fix(pair[0], pair[1])
            return true
        }
    }
}

/// Draws a wavy line under links.
private final class WavyLayoutManager: NSLayoutManager {
    override func drawGlyphs(forGlyphRange glyphs: NSRange, at origin: NSPoint) {
        super.drawGlyphs(forGlyphRange: glyphs, at: origin)
        guard let storage = textStorage, let container = textContainers.first else { return }
        let characters = characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        NSColor(Theme.orange).setStroke()
        storage.enumerateAttribute(.link, in: characters) { value, range, _ in
            guard value != nil else { return }
            let marked = glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            let none = NSRange(location: NSNotFound, length: 0)
            enumerateEnclosingRects(forGlyphRange: marked, withinSelectedGlyphRange: none, in: container) { rect, _ in
                Self.wave(from: rect.minX + origin.x, to: rect.maxX + origin.x, y: rect.minY + origin.y + 20.5)
            }
        }
    }

    private static func wave(from start: CGFloat, to end: CGFloat, y: CGFloat) {
        let path = NSBezierPath()
        path.lineWidth = 1
        path.move(to: NSPoint(x: start, y: y))
        var (x, up) = (start, true)
        while x < end {
            let next = min(x + 3, end)
            let bend = NSPoint(x: (x + next) / 2, y: y + (up ? -2.4 : 2.4))
            path.curve(to: NSPoint(x: next, y: y), controlPoint1: bend, controlPoint2: bend)
            (x, up) = (next, !up)
        }
        path.stroke()
    }
}
