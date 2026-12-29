import AudioNotesCore
import SwiftUI

/// Building blocks shared by the views. Colors are the system's semantic
/// ones, so light, dark and increased contrast need no work here.

extension Color {
    /// Speakers are told apart by hue only; the palette repeats after eight.
    static func speaker(_ index: UInt32) -> Color {
        let hues = [0.58, 0.08, 0.36, 0.83, 0.15, 0.50, 0.95, 0.70]
        return Color(hue: hues[Int(index) % hues.count], saturation: 0.71, brightness: 0.74)
    }
}

extension Tone {
    var color: Color {
        switch self {
        case .muted: .secondary
        case .active: .accentColor
        case .good: .green
        case .warning: .orange
        case .bad: .red
        }
    }
}

extension Binding where Value: Sendable {
    /// True while there is a value; setting false clears it.
    func isPresent<T: Sendable>() -> Binding<Bool> where Value == T? {
        Binding<Bool>(get: { wrappedValue != nil }, set: { if !$0 { wrappedValue = nil } })
    }
}

/// A small colored label.
struct Badge: View {
    let text: String
    let color: Color

    init(_ text: String, _ color: Color) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption.weight(.medium))
            .foregroundStyle(color)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(color.opacity(0.14), in: .capsule)
            .fixedSize()
    }
}

/// An input level between 0 and 1.
struct LevelMeter: View {
    let level: Float
    let width: CGFloat

    var body: some View {
        Capsule()
            .fill(.quaternary)
            .overlay(alignment: .leading) {
                Capsule()
                    .fill(level > 0.02 ? AnyShapeStyle(.green) : AnyShapeStyle(.tertiary))
                    .frame(width: width * CGFloat(min(max(level, 0), 1)))
            }
            .frame(width: width, height: 4)
    }
}

/// Lays children out in rows, wrapping like text.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6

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
                (x, y, rowHeight) = (0, y + rowHeight + spacing, 0)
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
