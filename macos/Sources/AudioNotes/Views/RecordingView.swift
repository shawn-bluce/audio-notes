import AudioNotesCore
import SwiftUI

/// One recording: the note, or how far it is from being one; with the player
/// below.
struct RecordingView: View {
    @Environment(AppModel.self) private var app
    @Bindable var model: RecordingModel

    var body: some View {
        Group {
            ScrollViewReader { scroll in
                ScrollView {
                    // One lazy stack, so that only visible sentences exist.
                    LazyVStack(alignment: .leading, spacing: 0) {
                        VStack(alignment: .leading, spacing: 0) {
                            Title(model: model)
                            Facts(model: model).padding(.top, 10)
                            ForEach(model.detail.corrupt, id: \.self) {
                                Text($0)
                                    .font(.system(size: 13))
                                    .foregroundStyle(Theme.red)
                                    .textSelection(.enabled)
                                    .padding(.top, 8)
                            }
                            if model.isNote { tabs.padding(.top, 24) }
                            if let rerun = model.detail.rerun { RerunLine(id: model.id, rerun: rerun) }
                        }
                        .padding(.bottom, model.isNote ? 24 : 32)
                        if model.isNote, model.tab == .transcript {
                            TranscriptView(model: model)
                        } else if let summary = model.detail.summary {
                            SummaryView(model: model, summary: summary)
                        } else {
                            ProgressPage(model: model)
                        }
                    }
                    .contentColumn()
                    .padding(.top, 8)
                    .padding(.bottom, 48)
                    .overlayScroller()
                }
                .onChange(of: model.tab == .transcript ? model.scrollTarget : nil, initial: true) { _, index in
                    guard let index else { return }
                    withAnimation { scroll.scrollTo(index, anchor: UnitPoint(x: 0.5, y: 0.33)) }
                    model.scrollTarget = nil
                }
            }
        }
        .floatingBar(.bottom, height: Metrics.bottomBar, clear: 0.8) { PlayerBar(model: model) }
        .modifier(MergeQuestionAlert(model: model))
    }

    private var tabs: some View {
        HStack(spacing: 8) {
            Segments(items: [(.summary, "总结"), (.transcript, "转写")], selection: $model.tab)
            Spacer(minLength: 0)
            switch model.tab {
            case .summary:
                if model.detail.summary != nil {
                    redo(model.detail.summaryAction) { model.showsSummaryOptions = true }
                        .popover(isPresented: $model.showsSummaryOptions, arrowEdge: .bottom) {
                            SummaryOptions(model: model)
                        }
                    CopyButton { app.core.summaryText(id: model.id) }
                }
            case .transcript:
                redo(model.detail.transcriptionAction) { app.transcribe(model.id) }
                if let transcript = model.detail.transcript { CopyButton { transcript.fullText() } }
            }
        }
    }

    private func redo(_ action: StageAction, run: @escaping () -> Void) -> some View {
        TextButton(action.label, action: run).disabled(!action.enabled).help(action.reason ?? "")
    }
}

/// Above results that are older than the last attempt.
private struct RerunLine: View {
    @Environment(AppModel.self) private var app
    let id: String
    let rerun: RerunInfo

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(rerun.text)
                .foregroundStyle(rerun.isError ? Theme.red : Theme.sub)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            if rerun.canDismiss {
                Button("知道了") { app.dismissFailedRerun(id) }.buttonStyle(.plain).foregroundStyle(Theme.blue)
            }
        }
        .font(.system(size: 13))
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .rounded(Theme.fill, 14)
        .padding(.top, 14)
    }
}

/// "复制全文", which says for a moment that it did.
private struct CopyButton: View {
    let text: () -> String?
    @State private var copies = 0

    var body: some View {
        TextButton(copies > 0 ? "已复制" : "复制全文") {
            guard let text = text() else { return }
            NSPasteboard.copy(text)
            copies += 1
        }
        .task(id: copies) {
            guard copies > 0 else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copies = 0 }
        }
    }
}

private struct Title: View {
    @Bindable var model: RecordingModel
    @FocusState private var isFocused: Bool

    var body: some View {
        Group {
            if model.titleDraft != nil {
                PlainField("标题", text: Binding(get: { model.titleDraft ?? "" }, set: { model.titleDraft = $0 }))
                    .focused($isFocused)
                    .onAppear { isFocused = true }
                    .onSubmit { model.saveTitle() }
                    .onExitCommand { model.titleDraft = nil }
                    .onChange(of: isFocused) { _, focused in if !focused { model.saveTitle() } }
                    .padding(.horizontal, 10)
                    .rounded(Theme.fill, 8)
                    .padding(.horizontal, -10)
            } else {
                Text(model.detail.title)
                    .lineSpacing(3)
                    .contentShape(.rect)
                    .onTapGesture { model.startTitleEdit() }
                    .help("点按修改标题")
                    .accessibilityAddTraits(.isHeader)
            }
        }
        .font(.system(size: 26, weight: .bold))
        .frame(minHeight: 35, alignment: .leading)
    }
}

/// Date, length, source and tags in one line.
private struct Facts: View {
    @Environment(AppModel.self) private var app
    let model: RecordingModel
    @State private var query = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            FlowLayout(spacing: 14, lineSpacing: 6) {
                ForEach(model.detail.facts, id: \.self) { Text($0).frame(minHeight: 21) }
                ForEach(model.detail.tags, id: \.self) { TagChip(tag: $0, model: model) }
                if model.isNote || !model.detail.tags.isEmpty {
                    PlainField("添加标签", text: $query)
                        .onSubmit { add(query) }
                        .padding(.horizontal, 10)
                        .frame(width: 96, height: 26)
                        .rounded(Theme.fill, 13)
                }
            }
            if !suggestions.isEmpty {
                FlowLayout(spacing: 8) {
                    ForEach(suggestions, id: \.self) { tag in
                        Button {
                            add(tag)
                        } label: {
                            Text(tag).padding(.horizontal, 10).frame(height: 26)
                        }
                        .buttonStyle(FilledButton(radius: 13))
                    }
                }
            }
        }
        .font(.system(size: 13))
        .foregroundStyle(Theme.sub)
    }

    private var suggestions: [String] {
        query.trimmingCharacters(in: .whitespaces).isEmpty
            ? [] : app.core.tagSuggestions(id: model.id, query: query)
    }

    private func add(_ tag: String) {
        model.addTag(tag)
        query = ""
    }
}

private struct TagChip: View {
    let tag: String
    let model: RecordingModel
    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 5) {
            Text(tag)
            Button("移除标签 \(tag)", systemImage: "xmark") { model.removeTag(tag) }
                .labelStyle(.iconOnly)
                .buttonStyle(.plain)
                .font(.system(size: 9, weight: .semibold))
                .opacity(isHovered ? 1 : 0.4)
        }
        .padding(.leading, 10)
        .padding(.trailing, 8)
        .frame(height: 26)
        .rounded(Theme.fill, 13)
        .onHover { isHovered = $0 }
    }
}

/// Asked when a speaker gets a name that another one already has.
private struct MergeQuestionAlert: ViewModifier {
    @Bindable var model: RecordingModel

    func body(content: Content) -> some View {
        content.alert(
            "已经有一位「\(model.merge?.into.label ?? "")」",
            isPresented: $model.merge.isPresent(),
            presenting: model.merge
        ) { question in
            Button("合并") { model.mergeSpeakers(question) }
            Button("不合并，都叫这个名字") { model.keepApart(question) }
            Button("取消", role: .cancel) {}
        } message: { question in
            Text(
                "要把「\(question.from.label)」合并到「\(question.into.label)」吗？合并后两边的话都算作同一个人，转写、复制、导出和之后的总结都会跟着变。以后可以在说话人的菜单里点「还原成识别结果」拆开。"
            )
        }
    }
}
