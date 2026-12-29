import AudioNotesCore
import SwiftUI

/// Building blocks shared by the views.

extension Tone {
    var color: Color {
        switch self {
        case .muted, .good: Theme.sub
        case .active: Theme.blue
        case .warning: Theme.orange
        case .bad: Theme.red
        }
    }
}

extension Binding where Value: Sendable {
    /// True while there is a value; setting false clears it.
    func isPresent<T: Sendable>() -> Binding<Bool> where Value == T? {
        Binding<Bool>(get: { wrappedValue != nil }, set: { if !$0 { wrappedValue = nil } })
    }
}

extension View {
    /// The text of notes: 15 pt in lines of 26 pt. Half of the room between
    /// lines is above the first and below the last one, as on the web.
    func reading() -> some View {
        font(.system(size: 15)).lineSpacing(Reading.lineSpacing).padding(.vertical, Reading.lineSpacing / 2)
    }

    /// Scroll bars that lie on the content and hide, also when the system
    /// always shows them: a permanent bar would move the columns.
    /// Goes on the content of a scroll view.
    func overlayScroller() -> some View { background(OverlayScroller()) }

    func rounded(_ color: Color, _ radius: CGFloat) -> some View {
        background(color, in: .rect(cornerRadius: radius))
    }

    /// The content column: centered, never wider than is easy to read.
    func contentColumn() -> some View {
        frame(maxWidth: Metrics.content, alignment: .leading)
            .padding(.horizontal, Metrics.margin)
            .frame(maxWidth: .infinity)
    }
}

enum Reading {
    static let lineSpacing: CGFloat = 8
}

private struct OverlayScroller: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { Finder() }
    func updateNSView(_ view: NSView, context: Context) { (view as? Finder)?.apply() }

    private final class Finder: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
            NotificationCenter.default.removeObserver(self)
            guard window != nil else { return }
            // Plugging in a mouse resets the style.
            NotificationCenter.default.addObserver(
                self, selector: #selector(styleChanged), name: NSScroller.preferredScrollerStyleDidChangeNotification,
                object: nil)
        }

        @objc private func styleChanged() {
            // After the scroll view has reacted to it.
            DispatchQueue.main.async { [weak self] in self?.apply() }
        }

        func apply() { enclosingScrollView?.scrollerStyle = .overlay }
    }
}

/// A button that only shows a background under the pointer.
struct QuietButton: ButtonStyle {
    var isOn = false
    var radius: CGFloat = 8
    /// Under the pointer and while on.
    var highlight = Theme.lift
    @State private var isHovered = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(.rect)
            .rounded(isOn || (isHovered && isEnabled) ? highlight : .clear, radius)
            .opacity(isEnabled ? (configuration.isPressed ? 0.7 : 1) : 0.45)
            .onHover { isHovered = $0 }
    }
}

/// A button with a background of its own.
struct FilledButton: ButtonStyle {
    var color = Theme.lift
    var radius: CGFloat = 17
    @State private var isHovered = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(.rect)
            .rounded(color, radius)
            .opacity(isEnabled ? (configuration.isPressed ? 0.75 : isHovered ? 0.88 : 1) : 0.45)
            .onHover { isHovered = $0 }
    }
}

/// A 34 pt icon button.
struct IconButton: View {
    let title: String
    let symbol: String
    var isOn = false
    let action: () -> Void

    init(_ title: String, _ symbol: String, isOn: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.symbol = symbol
        self.isOn = isOn
        self.action = action
    }

    var body: some View {
        Button(action: action) { IconLabel(symbol: symbol) }
            .buttonStyle(QuietButton(isOn: isOn, radius: 17))
            .help(title)
            .accessibilityLabel(title)
    }
}

struct IconLabel: View {
    let symbol: String

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 14.5))
            .foregroundStyle(Theme.fg)
            .frame(width: 34, height: 34)
            .contentShape(.rect)
    }
}

/// Quiet text that does something: "重新总结", "复制全文".
struct TextButton: View {
    let title: String
    let action: () -> Void

    init(_ title: String, action: @escaping () -> Void) {
        self.title = title
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13))
                .foregroundStyle(Theme.sub)
                .padding(.horizontal, 12)
                .frame(height: 34)
        }
        .buttonStyle(QuietButton(radius: 17))
    }
}

/// The one thing to do next.
struct PrimaryLabel: View {
    let title: String
    var height: CGFloat = 36

    init(_ title: String, height: CGFloat = 36) {
        self.title = title
        self.height = height
    }

    var body: some View {
        Text(title)
            .fontWeight(.semibold)
            .padding(.horizontal, 18)
            .frame(height: height)
    }
}

/// Buttons in one rounded box, one of them selected.
struct Segments<Value: Hashable>: View {
    let items: [(value: Value, title: String)]
    @Binding var selection: Value
    /// Equal widths, or as wide as the text.
    var width: CGFloat? = 76
    var size: CGFloat = 14
    @Namespace private var thumb
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 0) {
            ForEach(items, id: \.value) { item in
                Button {
                    selection = item.value
                } label: {
                    Text(item.title)
                        .font(.system(size: size))
                        .padding(.horizontal, width == nil ? 14 : 0)
                        .frame(width: width, height: 30)
                        .contentShape(.rect)
                        .background {
                            if item.value == selection {
                                Capsule().fill(Theme.lift).matchedGeometryEffect(id: 0, in: thumb)
                            }
                        }
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(item.value == selection ? .isSelected : [])
            }
        }
        .padding(3)
        .rounded(Theme.fill, 18)
        .animation(reduceMotion ? nil : .snappy(duration: 0.25), value: selection)
        .fixedSize()
    }
}

struct SwitchStyle: ToggleStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        Button {
            configuration.isOn.toggle()
        } label: {
            Capsule()
                .fill(configuration.isOn ? Theme.btn : Theme.fill2)
                .frame(width: 42, height: 25)
                .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                    Circle().fill(.white).frame(width: 19, height: 19).padding(3)
                }
                .contentShape(.capsule)
                .animation(.easeOut(duration: 0.12), value: configuration.isOn)
        }
        .buttonStyle(.plain)
        .opacity(isEnabled ? 1 : 0.5)
        .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
    }
}

/// The to-dos' checkbox.
struct CheckBox: View {
    let isOn: Bool
    let title: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            RoundedRectangle(cornerRadius: 3.5)
                .fill(isOn ? Theme.btn : .clear)
                .strokeBorder(isOn ? .clear : Theme.sub, lineWidth: 1.2)
                .frame(width: 17, height: 17)
                .overlay {
                    if isOn {
                        Image(systemName: "checkmark").font(.system(size: 10, weight: .bold)).foregroundStyle(.white)
                    }
                }
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityRepresentation { Toggle(title, isOn: .init(get: { isOn }, set: { _ in action() })) }
    }
}

/// A single-line field without decoration.
struct PlainField: View {
    let prompt: String
    @Binding var text: String

    init(_ prompt: String, text: Binding<String>) {
        self.prompt = prompt
        _text = text
    }

    var body: some View {
        // The system draws prompts too faint for these backgrounds.
        TextField(prompt, text: $text, prompt: Text(verbatim: ""))
            .textFieldStyle(.plain)
            .labelsHidden()
            .overlay(alignment: .leading) {
                if text.isEmpty {
                    Text(prompt).foregroundStyle(Theme.sub).lineLimit(1).allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
    }
}

/// Lays children out in rows, wrapping like text.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(subviews, width: proposal.width ?? .infinity).size
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (view, frame) in zip(subviews, arrange(subviews, width: bounds.width).frames) {
            view.place(
                at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                proposal: ProposedViewSize(frame.size))
        }
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> (frames: [CGRect], size: CGSize) {
        var frames: [CGRect] = []
        var (x, y, rowHeight, widest): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        var rowStart = 0
        // Centers the finished row's items on its height.
        func endRow() {
            for i in rowStart..<frames.count { frames[i].origin.y += (rowHeight - frames[i].height) / 2 }
            rowStart = frames.count
        }
        for view in subviews {
            var size = view.sizeThatFits(.unspecified)
            size.width = min(size.width, width)
            if x > 0, x + size.width > width {
                endRow()
                (x, y, rowHeight) = (0, y + rowHeight + (lineSpacing ?? spacing), 0)
            }
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            widest = max(widest, x - spacing)
        }
        endRow()
        return (frames, CGSize(width: widest, height: y + rowHeight))
    }
}
