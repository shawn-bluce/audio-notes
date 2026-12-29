import AudioNotesCore
import SwiftUI

struct SummaryView: View {
    let detail: RecordingDetail

    var body: some View {
        if let summary = detail.summary {
            VStack(alignment: .leading, spacing: 8) { sections(summary) }
                .font(.system(size: 15))
                .lineSpacing(5)
                .textSelection(.enabled)
        } else {
            Placeholder(detail.summaryPlaceholder)
        }
    }

    @ViewBuilder private func sections(_ s: SummaryInfo) -> some View {
        if let title = s.title { Text(title).font(.title3.weight(.semibold)) }
        ForEach(numbered(s.paragraphs), id: \.0) { Text($0.1) }
        if !s.attention.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Label(s.attentionLabel, systemImage: "lightbulb")
                    .font(.callout.bold())
                    .foregroundStyle(.orange)
                bullets(s.attention)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.orange.opacity(0.12), in: .rect(cornerRadius: 12))
            .padding(.top, 10)
        }
        if !s.conclusions.isEmpty {
            heading(s.conclusionsLabel)
            bullets(s.conclusions)
        }
        if !s.actions.isEmpty {
            heading(s.actionsLabel)
            ForEach(Array(s.actions.enumerated()), id: \.offset) { ActionRow(action: $0.element) }
        }
        if !s.keyPoints.isEmpty {
            heading(s.keyPointsLabel)
            bullets(s.keyPoints)
        }
        Label(s.footer, systemImage: "sparkles")
            .font(.caption)
            .foregroundStyle(.tertiary)
            .padding(.top, 20)
    }

    private func heading(_ text: String) -> some View {
        Text(text).font(.title3.bold()).padding(.top, 14)
    }

    private func bullets(_ items: [String]) -> some View {
        ForEach(numbered(items), id: \.0) { _, text in
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Circle().fill(.tertiary).frame(width: 5, height: 5).alignmentGuide(.firstTextBaseline) { $0.height + 3 }
                Text(text)
            }
        }
    }

    private func numbered(_ items: [String]) -> [(Int, String)] { items.enumerated().map { ($0, $1) } }
}

private struct ActionRow: View {
    let action: ActionInfo

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: "square")
                .foregroundStyle(action.mine ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.tertiary))
            VStack(alignment: .leading, spacing: 2) {
                Text(action.task)
                if !action.meta.isEmpty {
                    Text(action.meta).font(.caption).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if action.mine { Badge("我的", .accentColor) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(action.mine ? Color.accentColor.opacity(0.1) : .clear, in: .rect(cornerRadius: 10))
        .padding(.horizontal, -12)
    }
}

/// What to show instead of content that isn't there (yet).
struct Placeholder: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 32)
    }
}

/// Asks what the recording is about before summarizing it.
struct SummarySheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State var dialog: SummaryDialog
    @State private var error: String?
    @State private var isStarting = false
    @FocusState private var isFocused: Bool
    private let templates = summaryTemplates()
    private let limit = Int(maxSummaryContext())

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("这个录音是什么内容？").font(.headline)
            Picker("总结模板", selection: $dialog.template) {
                ForEach(templates, id: \.id) { Text($0.name).tag($0.id) }
            }
            .pickerStyle(.segmented)
            Text(templates.first { $0.id == dialog.template }?.description ?? "")
                .font(.caption)
                .foregroundStyle(.secondary)
            Text("背景说明，可选。说明场合、参与者、项目和术语，帮助 AI 理解语境、纠正人名。不会被当作录音内容复述。")
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 6)
            TextEditor(text: $dialog.context)
                .font(.body)
                .focused($isFocused)
                .scrollContentBackground(.hidden)
                .padding(6)
                .background(.background, in: .rect(cornerRadius: 6))
                .overlay { RoundedRectangle(cornerRadius: 6).strokeBorder(.quaternary) }
                .overlay(alignment: .topLeading) {
                    if dialog.context.isEmpty {
                        Text("例如：产品周会，讨论鲲穹项目的 Q4 预算。参与者：老张（产品）、小李（研发）")
                            .foregroundStyle(.tertiary)
                            .padding(.leading, 11)
                            .padding(.top, 6)
                            .allowsHitTesting(false)
                    }
                }
                .frame(height: 130)
            HStack {
                // Counted like the library does: Unicode scalars.
                Text(verbatim: "\(length) / \(limit)")
                    .foregroundStyle(length > limit ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                Spacer()
                Text("⌘↩ 开始总结").foregroundStyle(.secondary)
            }
            .font(.caption)
            if let error { Text(error).font(.callout).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button("取消", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("开始总结", action: submit)
                    .keyboardShortcut(.return, modifiers: .command)
                    .buttonStyle(.borderedProminent)
                    .disabled(length > limit || isStarting)
            }
            .padding(.top, 4)
        }
        .padding(20)
        .frame(width: 520)
        .onAppear { isFocused = true }
    }

    private var length: Int { dialog.context.unicodeScalars.count }

    private func submit() {
        isStarting = true
        Task {
            error = await app.summarize(dialog)
            isStarting = false
            if error == nil { dismiss() }
        }
    }
}
