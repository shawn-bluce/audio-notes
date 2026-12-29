import AudioNotesCore
import SwiftUI

/// The note, in the order it matters to the reader: what to do, what to watch,
/// what happened, then the rest.
struct SummaryView: View {
    let model: RecordingModel
    let summary: SummaryInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            todos(summary.mineLabel, summary.mine)
            if !summary.attention.items.isEmpty { attention }
            ForEach(Array(summary.paragraphs.enumerated()), id: \.offset) { _, section in
                VStack(alignment: .leading, spacing: 6) {
                    Heading(section.name)
                    texts(section.items).padding(.vertical, -4)
                }
            }
            list(summary.conclusions)
            todos(summary.othersLabel, summary.others)
            list(summary.keyPoints)
            VStack(alignment: .leading, spacing: 6) {
                FixedWords(model: model)
                Text(summary.footer).textSelection(.enabled)
            }
            .font(.system(size: 13))
            .foregroundStyle(Theme.sub)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var attention: some View {
        VStack(alignment: .leading, spacing: 8) {
            Heading(summary.attention.name).foregroundStyle(Theme.orange)
            texts(summary.attention.items)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 20)
        .padding(.vertical, 16)
        .rounded(Theme.warn, 18)
    }

    @ViewBuilder private func todos(_ title: String, _ items: [ActionInfo]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                Heading(title)
                ForEach(items, id: \.index) { TodoRow(model: model, todo: $0) }
            }
        }
    }

    @ViewBuilder private func list(_ section: SectionInfo) -> some View {
        if !section.items.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Heading(section.name)
                ForEach(Array(section.items.enumerated()), id: \.offset) { _, parts in
                    HStack(alignment: .top, spacing: 12) {
                        Circle().fill(Theme.sub).frame(width: 4, height: 4).padding(.top, 11)
                        RichText(parts: parts, fix: model.fixWord)
                    }
                }
            }
        }
    }

    private func texts(_ items: [[RichPart]]) -> some View {
        ForEach(Array(items.enumerated()), id: \.offset) { _, parts in
            RichText(parts: parts, fix: model.fixWord)
        }
    }
}

private struct Heading: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
    }
}

private struct TodoRow: View {
    let model: RecordingModel
    let todo: ActionInfo

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            CheckBox(isOn: todo.done, title: todo.task.map(\.text).joined()) { model.toggleTodo(todo) }
                .padding(.top, 4.5)
            VStack(alignment: .leading, spacing: 0) {
                RichText(parts: todo.task, color: todo.done ? Theme.sub : Theme.fg, fix: model.fixWord)
                if !todo.meta.isEmpty {
                    Text(todo.meta).font(.system(size: 13)).foregroundStyle(Theme.sub).textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let ms = todo.atMs {
                Button(todo.time) { model.play(at: ms) }
                    .buttonStyle(.plain)
                    .font(.system(size: 13))
                    .monospacedDigit()
                    .foregroundStyle(Theme.blue)
                    .padding(.top, 5)
                    .help("听这一段原话")
            }
        }
    }
}

/// The words corrected in this recording, each with a way back.
struct FixedWords: View {
    let model: RecordingModel

    var body: some View {
        if !model.detail.fixes.isEmpty {
            FlowLayout(spacing: 12) {
                Text("改掉的词")
                ForEach(model.detail.fixes, id: \.wrong) { fix in
                    HStack(spacing: 6) {
                        Text("\(fix.wrong) → \(fix.right)")
                        Button("还原") { model.undoFix(fix.wrong) }.buttonStyle(.plain).foregroundStyle(Theme.blue)
                    }
                }
            }
        }
    }
}
