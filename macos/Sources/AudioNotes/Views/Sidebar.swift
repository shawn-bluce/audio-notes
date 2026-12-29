import AudioNotesCore
import SwiftUI

struct Sidebar: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        @Bindable var app = app
        Group {
            if let result = app.searchResult {
                SearchResults(result: result)
            } else {
                recordings
            }
        }
        .searchable(text: $app.searchText, placement: .sidebar, prompt: "搜索标题、总结、转写")
        .safeAreaInset(edge: .bottom, spacing: 0) { RecordBar() }
        .toolbar {
            ToolbarItem {
                Button("导入音频…", systemImage: "plus") { app.chooseImports() }
                    .help("导入音频文件  ⌘O")
                    .disabled(app.libraryState != .ready)
            }
        }
    }

    private var recordings: some View {
        List(selection: selection) {
            if !app.tags.isEmpty { TagFilter().listRowSeparator(.hidden) }
            ForEach(app.visibleRows, id: \.id) { row in
                RecordingRowView(row: row)
                    .contextMenu { RecordingMenu(row: row) }
            }
        }
        .listStyle(.sidebar)
        .overlay {
            if app.visibleRows.isEmpty {
                Text(emptyText)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(24)
            }
        }
    }

    private var emptyText: String {
        switch app.libraryState {
        case .loading: "正在载入资料库…"
        case .failed: "资料库不可用"
        case .ready:
            app.tagFilter != nil
                ? "没有带这个标签的录音" : "还没有录音。点下方的红色按钮开始录音，或把音频文件拖进窗口导入。"
        }
    }

    /// The highlighted row: none on the other pages, so that a click on the
    /// recording shown before leads back to it.
    private var selection: Binding<String?> {
        Binding(
            get: { app.page == .recordings ? app.recording?.id : nil },
            set: { if let id = $0 { app.select(id) } })
    }
}

/// Chips that limit the list to one tag.
private struct TagFilter: View {
    @Environment(AppModel.self) private var app
    @State private var showsAll = false

    var body: some View {
        FlowLayout(spacing: 5) {
            chip("全部", isOn: app.tagFilter == nil) { app.tagFilter = nil }
            ForEach(showsAll ? app.tags : Array(app.tags.prefix(6)), id: \.tag) { t in
                let isOn = app.tagFilter == t.tag
                chip("\(t.tag) \(t.count)", isOn: isOn) { app.tagFilter = isOn ? nil : t.tag }
            }
            if app.tags.count > 6 {
                Button(showsAll ? "收起" : "更多…") { showsAll.toggle() }
                    .buttonStyle(.plain)
                    .font(.caption)
                    .foregroundStyle(Color.accentColor)
            }
        }
    }

    private func chip(_ title: String, isOn: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.caption.weight(isOn ? .medium : .regular))
                .foregroundStyle(isOn ? AnyShapeStyle(.white) : AnyShapeStyle(.secondary))
                .padding(.horizontal, 9)
                .padding(.vertical, 3)
                .background(
                    isOn ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.quaternary.opacity(0.6)),
                    in: .capsule)
        }
        .buttonStyle(.plain)
    }
}

private struct RecordingRowView: View {
    let row: RecordingRow

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                Text(row.title)
                    .fontWeight(.semibold)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(row.duration)
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            HStack(spacing: 8) {
                Text(([row.when] + row.tags.map { "#\($0)" }).joined(separator: "  "))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let status = row.status {
                    Text(status.text).foregroundStyle(status.tone.color).fixedSize()
                }
                if row.hasSummary {
                    Image(systemName: "sparkles").foregroundStyle(.tertiary).help("有 AI 总结")
                }
            }
            .font(.caption)
        }
        .padding(.vertical, 5)
    }
}

private struct RecordingMenu: View {
    @Environment(AppModel.self) private var app
    let row: RecordingRow

    var body: some View {
        Button("重命名", systemImage: "pencil") { app.rename(row.id) }
        Divider()
        Button(row.transcriptionAction.label, systemImage: "waveform") { app.transcribe(row.id) }
            .disabled(!row.transcriptionAction.enabled)
        Button(row.summaryAction.label, systemImage: "sparkles") { app.askSummary(row.id) }
            .disabled(!row.summaryAction.enabled)
        Divider()
        Button("删除…", systemImage: "trash", role: .destructive) { app.askDelete(row.id) }
    }
}

private struct SearchResults: View {
    @Environment(AppModel.self) private var app
    let result: Result<[SearchHit], AppError>

    var body: some View {
        switch result {
        case .failure(let error):
            message(error.reason).foregroundStyle(.red)
        case .success(let hits) where hits.isEmpty:
            message("没有找到匹配的录音").foregroundStyle(.secondary)
        case .success(let hits):
            List(selection: selection(hits)) {
                Section("\(hits.count) 条结果") {
                    ForEach(hits, id: \.id) { HitRow(hit: $0) }
                }
            }
            .listStyle(.sidebar)
        }
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .font(.callout)
            .multilineTextAlignment(.center)
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private func selection(_ hits: [SearchHit]) -> Binding<String?> {
        Binding(
            get: { app.page == .recordings ? app.recording?.id : nil },
            set: { id in
                guard let hit = hits.first(where: { $0.id == id }) else { return }
                app.select(hit.id, tab: hit.showTranscript ? .transcript : .summary)
            })
    }
}

private struct HitRow: View {
    let hit: SearchHit

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(hit.title).fontWeight(.semibold).lineLimit(1)
            Text("\(hit.when)  ·  命中\(hit.fields)").font(.caption).foregroundStyle(.secondary)
            ForEach(Array(hit.snippets.enumerated()), id: \.offset) { _, parts in
                Text(highlighted(parts)).font(.caption).foregroundStyle(.secondary).lineLimit(3)
            }
        }
        .padding(.vertical, 5)
    }

    private func highlighted(_ parts: [TextPart]) -> AttributedString {
        parts.reduce(into: AttributedString()) { all, part in
            var text = AttributedString(part.text)
            if part.highlighted {
                text.inlinePresentationIntent = .stronglyEmphasized
                text.foregroundColor = .primary
                text.backgroundColor = .orange.opacity(0.35)
            }
            all += text
        }
    }
}

/// Bottom of the sidebar: hotwords, the record button (with time and levels
/// while recording) and settings.
private struct RecordBar: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        HStack {
            pageButton("热词", "text.book.closed", .hotwords, help: "热词")
            Spacer(minLength: 0)
            HStack(spacing: 12) {
                recordButton
                status
            }
            Spacer(minLength: 0)
            pageButton("设置", "gearshape", .settings, help: "设置  ⌘,")
        }
        .padding(.horizontal, 12)
        .frame(height: 68)
        .background(alignment: .top) { Divider() }
    }

    private func pageButton(_ title: String, _ image: String, _ page: Page, help: String) -> some View {
        Button(title, systemImage: image) { app.show(app.page == page ? .recordings : page) }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .font(.title3)
            .foregroundStyle(app.page == page ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
            .frame(width: 30, height: 30)
            .help(help)
    }

    private var isRecording: Bool { app.recorder == .recording }

    private var recordButton: some View {
        Button {
            app.toggleRecording()
        } label: {
            ZStack {
                Circle().strokeBorder(.quaternary, lineWidth: 3)
                switch app.recorder {
                case .recording:
                    RoundedRectangle(cornerRadius: 3).fill(.red).frame(width: 14, height: 14)
                case .idle:
                    Circle().fill(.red).frame(width: 26, height: 26)
                case .starting, .stopping:
                    ProgressView().controlSize(.small)
                }
            }
            .frame(width: 38, height: 38)
            .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .disabled(app.libraryState != .ready || app.recorder == .starting || app.recorder == .stopping)
        .help(isRecording ? "停止录音  ⌘⇧R" : "开始录音  ⌘⇧R")
        .accessibilityLabel(isRecording ? "停止录音" : "开始录音")
    }

    @ViewBuilder private var status: some View {
        if isRecording, let live = app.live {
            VStack(alignment: .leading, spacing: 3) {
                Text(clock(ms: live.elapsedMs))
                    .font(.callout.weight(.semibold))
                    .monospacedDigit()
                    .foregroundStyle(.red)
                HStack(spacing: 4) {
                    Text("麦")
                    LevelMeter(level: live.mic, width: 30)
                    Text("系统").padding(.leading, 2)
                    LevelMeter(level: live.system, width: 30)
                }
                .font(.caption2)
                .foregroundStyle(.secondary)
            }
            .fixedSize()
        } else if app.recorder != .idle {
            Text("请稍候…").font(.caption).foregroundStyle(.secondary)
        }
    }
}
