import AudioNotesCore
import SwiftUI

/// One recording: title, tags, processing stages, summary and transcript,
/// with the player below.
struct DetailView: View {
    @Environment(AppModel.self) private var app
    @Bindable var model: RecordingModel

    var body: some View {
        ScrollViewReader { scroll in
            ScrollView {
                // One lazy stack, so that only visible sentences exist.
                LazyVStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: 16) {
                        Header(model: model)
                        Tags(model: model)
                        stages
                        tabs
                    }
                    .padding(.bottom, 14)
                    switch model.tab {
                    case .summary: SummaryView(detail: model.detail)
                    case .transcript: TranscriptView(model: model)
                    }
                }
                .frame(maxWidth: 740)
                .padding(.horizontal, 40)
                .padding(.top, 8)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity)
            }
            .onChange(of: model.scrollTarget) { _, index in
                guard let index else { return }
                withAnimation { scroll.scrollTo(index, anchor: UnitPoint(x: 0.5, y: 0.33)) }
                model.scrollTarget = nil
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { PlayerBar(model: model) }
        .toolbar {
            ToolbarItem { Spacer() }
            ToolbarItemGroup {
                Button("导出 Markdown", systemImage: "square.and.arrow.up") { app.exportMarkdown(model.id) }
                    .help("导出 Markdown")
                Button("在 Finder 中显示", systemImage: "folder") { app.reveal(model.detail.folder) }
                    .help("在 Finder 中显示")
                Button("删除录音", systemImage: "trash") { app.askDelete(model.id) }
                    .help("删除录音")
            }
        }
        .modifier(MergeQuestionAlert(model: model))
    }

    private var stages: some View {
        VStack(spacing: 0) {
            StageRow(name: "语音识别", icon: "waveform", stage: model.detail.transcription) {
                app.transcribe(model.id)
            }
            Divider().padding(.horizontal, 12)
            StageRow(name: "AI 总结", icon: "sparkles", stage: model.detail.summarization) {
                app.askSummary(model.id)
            }
        }
        .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 10))
    }

    private var tabs: some View {
        HStack {
            Picker("内容", selection: $model.tab) {
                Text("总结").tag(DetailTab.summary)
                Text("转写").tag(DetailTab.transcript)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: 160)
            Spacer()
            if model.tab == .summary ? model.detail.summary != nil : model.detail.transcript != nil {
                Button("复制全文", systemImage: "doc.on.doc", action: copyAll).buttonStyle(.borderless)
            }
        }
        .padding(.top, 4)
    }

    private func copyAll() {
        switch model.tab {
        case .summary:
            if let text = app.core.summaryText(id: model.id) { app.copy(text, what: "总结") }
        case .transcript:
            if let transcript = model.detail.transcript { app.copy(transcript.fullText(), what: "转写全文") }
        }
    }
}

private struct Header: View {
    @Bindable var model: RecordingModel
    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if model.titleDraft != nil {
                TextField("标题", text: Binding(get: { model.titleDraft ?? "" }, set: { model.titleDraft = $0 }))
                    .textFieldStyle(.roundedBorder)
                    .font(.title2)
                    .focused($isFocused)
                    .onAppear { isFocused = true }
                    .onSubmit { model.saveTitle() }
                    .onExitCommand { model.titleDraft = nil }
                    .onChange(of: isFocused) { _, focused in if !focused { model.saveTitle() } }
            } else {
                Text(model.detail.title)
                    .font(.title.bold())
                    .contentShape(.rect)
                    .onTapGesture { model.startTitleEdit() }
                    .help("点按修改标题")
            }
            Text(model.detail.facts.joined(separator: "  ·  ")).foregroundStyle(.secondary)
            ForEach(model.detail.corrupt, id: \.self) {
                Text($0).font(.caption).foregroundStyle(.red).textSelection(.enabled)
            }
        }
    }
}

private struct Tags: View {
    @Environment(AppModel.self) private var app
    let model: RecordingModel
    @State private var query = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            FlowLayout {
                ForEach(model.detail.tags, id: \.self) { tag in
                    HStack(spacing: 4) {
                        Text("#\(tag)")
                        Button("移除标签 \(tag)", systemImage: "xmark") { model.removeTag(tag) }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.plain)
                            .imageScale(.small)
                            .opacity(0.7)
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(Color.accentColor)
                    .padding(.leading, 9)
                    .padding(.trailing, 7)
                    .padding(.vertical, 3)
                    .background(Color.accentColor.opacity(0.14), in: .capsule)
                }
                HStack(spacing: 5) {
                    Image(systemName: "tag").foregroundStyle(.tertiary)
                    TextField("添加标签", text: $query)
                        .textFieldStyle(.plain)
                        .onSubmit { add(query) }
                }
                .font(.caption)
                .padding(.horizontal, 9)
                .padding(.vertical, 3)
                .overlay { Capsule().strokeBorder(.quaternary) }
                .frame(width: 150)
            }
            if !suggestions.isEmpty {
                FlowLayout {
                    ForEach(suggestions, id: \.self) { tag in
                        Button {
                            add(tag)
                        } label: {
                            Text("+ \(tag)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 3)
                                .background(.quaternary.opacity(0.6), in: .capsule)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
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

/// State of one processing stage and the button to (re)start it.
private struct StageRow: View {
    let name: String
    let icon: String
    let stage: StageInfo
    let action: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .foregroundStyle(.secondary)
                .frame(width: 28, height: 28)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: 7))
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(name).fontWeight(.medium)
                    badge
                    Text(stage.status).foregroundStyle(.secondary)
                }
                if let note = stage.note {
                    Text(note)
                        .font(.caption)
                        .foregroundStyle(stage.noteIsError ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                        .textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Group {
                if stage.buttonProminent {
                    Button(stage.button, action: action).buttonStyle(.borderedProminent)
                } else {
                    Button(stage.button, action: action)
                }
            }
            .disabled(!stage.buttonEnabled)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(minHeight: 48)
    }

    @ViewBuilder private var badge: some View {
        if stage.busyHere {
            ProgressView().controlSize(.mini)
        } else {
            Image(systemName: symbol).imageScale(.small).foregroundStyle(stage.tone.color)
        }
    }

    private var symbol: String {
        switch stage.tone {
        case .muted: "circle"
        case .good: "checkmark.circle.fill"
        case .bad: "exclamationmark.circle.fill"
        case .active, .warning: "exclamationmark.triangle.fill"
        }
    }
}

/// Asked when a speaker gets a name that another one already has.
private struct MergeQuestionAlert: ViewModifier {
    @Bindable var model: RecordingModel

    func body(content: Content) -> some View {
        content.alert(
            "已经有一位「\(model.merge?.into.label ?? "")」",
            isPresented: Binding(get: { model.merge != nil }, set: { if !$0 { model.merge = nil } }),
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
