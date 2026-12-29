import AudioNotesCore
import SwiftUI

struct Sidebar: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Spacer()
                IconButton("收起列表  ⌃⌘S", "sidebar.left") { app.showsSidebar = false }
                IconButton("导入音频  ⌘O", "plus") { app.chooseImports() }
                    .disabled(app.libraryState != .ready)
            }
            .padding(.trailing, 8)
            // The traffic lights are placed for the window, not for the panel.
            .frame(height: Metrics.titleBar - 2 * Metrics.inset)
            SearchField()
                .padding(EdgeInsets(top: 4, leading: 8, bottom: 8, trailing: 8))
            if let tag = app.tagFilter { ActiveTag(tag: tag) }
            Group {
                if let result = app.searchResult {
                    SearchResults(result: result)
                } else {
                    RecordingList()
                }
            }
            .floatingBar(.bottom, height: Metrics.recordBar, clear: 0.25) { RecordBar() }
        }
    }
}

private struct SearchField: View {
    @Environment(AppModel.self) private var app
    @FocusState private var isFocused: Bool

    var body: some View {
        @Bindable var app = app
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").font(.system(size: 13))
            PlainField("搜索标题、总结、转写", text: $app.searchText)
                .font(.system(size: 13))
                .focused($isFocused)
                .onExitCommand { app.searchText = "" }
            if !app.searchText.isEmpty {
                Button("清除", systemImage: "xmark") { app.searchText = "" }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.sub)
            } else if !app.tags.isEmpty {
                tagMenu
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 36)
        .rounded(Theme.lift, 18)
        .contentShape(.rect)
        .onTapGesture { isFocused = true }
        .onChange(of: app.searchRequests, initial: true) { if app.searchRequests > 0 { isFocused = true } }
        .onChange(of: isFocused) { app.isSearching = isFocused }
        .onDisappear { app.isSearching = false }
    }

    private var tagMenu: some View {
        Menu {
            Picker("标签", selection: Binding(get: { app.tagFilter }, set: { app.tagFilter = $0 })) {
                Text("全部录音").tag(String?.none)
                ForEach(app.tags, id: \.tag) { Text("\($0.tag)  \($0.count)").tag(Optional($0.tag)) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            Image(systemName: "tag")
                .font(.system(size: 12))
                .foregroundStyle(app.tagFilter == nil ? Theme.sub : Theme.blue)
                .frame(width: 20, height: 24)
                .contentShape(.rect)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("按标签筛选")
        .accessibilityLabel("按标签筛选")
    }
}

private struct ActiveTag: View {
    @Environment(AppModel.self) private var app
    let tag: String

    var body: some View {
        HStack {
            Text("标签：\(tag)").foregroundStyle(Theme.sub).lineLimit(1)
            Spacer()
            Button("显示全部") { app.tagFilter = nil }.buttonStyle(.plain).foregroundStyle(Theme.blue)
        }
        .font(.system(size: 13))
        .padding(.horizontal, 18)
        .padding(.vertical, 4)
    }
}

private struct RecordingList: View {
    @Environment(AppModel.self) private var app
    @FocusState private var isFocused: Bool

    var body: some View {
        let rows = app.visibleRows
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if app.tagFilter == nil, let queue = app.queue { QueueLine(queue: queue) }
                    ForEach(Array(rows.enumerated()), id: \.element.id) { i, row in
                        if i == 0 || rows[i - 1].group != row.group {
                            Text(row.group)
                                .font(.system(size: 12))
                                .foregroundStyle(Theme.sub)
                                .padding(EdgeInsets(top: 14, leading: 10, bottom: 4, trailing: 10))
                        }
                        RowButton(isOn: isSelected(row.id)) {
                            app.select(row.id)
                            isFocused = true
                        } label: {
                            RecordingRowView(row: row)
                        }
                        .contextMenu { RecordingMenu(row: row) }
                    }
                }
                .padding(EdgeInsets(top: 0, leading: 8, bottom: 8, trailing: 8))
                .overlayScroller()
            }
            .focusable()
            .focused($isFocused)
            .focusEffectDisabled()
            // Otherwise the search field gets the cursor when the window opens.
            .onAppear { isFocused = true }
            .onKeyPress(.space) {
                guard app.page == .recordings, let id = app.recording?.id else { return .ignored }
                app.player.toggle(id)
                return .handled
            }
            .onMoveCommand { direction in
                let step = direction == .up ? -1 : direction == .down ? 1 : 0
                if let id = app.selectNeighbor(step) { scroll.scrollTo(id) }
            }
        }
        .overlay {
            if rows.isEmpty {
                Text(emptyText)
                    .font(.system(size: 13))
                    .foregroundStyle(Theme.sub)
                    .multilineTextAlignment(.center)
                    .padding(24)
            }
        }
    }

    private func isSelected(_ id: String) -> Bool { app.page == .recordings && app.recording?.id == id }

    private var emptyText: String {
        switch app.libraryState {
        case .loading: "正在载入资料库…"
        case .failed: "资料库不可用"
        case .ready:
            app.tagFilter != nil
                ? "没有带这个标签的录音" : "还没有录音。点下方的红色按钮开始录音，或把音频文件拖进窗口导入。"
        }
    }
}

/// How many recordings wait for recognition, and the button for all of them.
private struct QueueLine: View {
    @Environment(AppModel.self) private var app
    let queue: QueueInfo

    var body: some View {
        HStack {
            Text(queue.text).foregroundStyle(Theme.sub).monospacedDigit()
            Spacer()
            if queue.canStart {
                Button("全部识别") { app.recognizeAll() }.help("一条接一条地识别，最新的在前")
            } else if queue.canStop {
                Button("停止") { app.stopQueue() }.help("取消还没开始的，正在识别的会继续")
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.blue)
        .font(.system(size: 13))
        .padding(EdgeInsets(top: 8, leading: 10, bottom: 4, trailing: 10))
    }
}

private struct RowButton<Label: View>: View {
    let isOn: Bool
    let action: () -> Void
    @ViewBuilder let label: Label

    var body: some View {
        Button(action: action) {
            label
                .padding(.vertical, 9)
                .padding(.horizontal, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(QuietButton(isOn: isOn, radius: 12))
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

private struct RecordingRowView: View {
    let row: RecordingRow

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Text(row.title)
                    .fontWeight(row.hasSummary ? .semibold : .regular)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(row.duration).font(.system(size: 12)).monospacedDigit().foregroundStyle(Theme.sub)
            }
            .frame(height: 22)
            HStack(spacing: 8) {
                Text(([row.when] + row.tags.map { "#\($0)" }).joined(separator: "  "))
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let status = row.status {
                    Text(status.text).foregroundStyle(status.tone.color).fixedSize()
                }
            }
            .font(.system(size: 12))
            .foregroundStyle(Theme.sub)
            .frame(height: 19)
        }
    }
}

private struct RecordingMenu: View {
    @Environment(AppModel.self) private var app
    let row: RecordingRow

    var body: some View {
        Button("重命名") { app.rename(row.id) }
        Divider()
        Button(row.transcriptionAction.label) { app.transcribe(row.id) }
            .disabled(!row.transcriptionAction.enabled)
        Button(row.summaryAction.label) { app.askSummary(row.id) }
            .disabled(!row.summaryAction.enabled)
        Divider()
        Button("删除…", role: .destructive) { app.askDelete(row.id) }
    }
}

private struct SearchResults: View {
    @Environment(AppModel.self) private var app
    let result: Result<[SearchHit], AppError>

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                switch result {
                case .failure(let error): message(error.reason)
                case .success(let hits) where hits.isEmpty: message("没有找到匹配的录音")
                case .success(let hits):
                    message("\(hits.count) 条结果")
                    ForEach(hits, id: \.id) { hit in
                        RowButton(isOn: app.page == .recordings && app.recording?.id == hit.id) {
                            app.select(hit.id, tab: hit.showTranscript ? .transcript : .summary)
                        } label: {
                            HitRow(hit: hit)
                        }
                    }
                }
            }
            .padding(EdgeInsets(top: 0, leading: 8, bottom: 8, trailing: 8))
            .overlayScroller()
        }
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 13))
            .foregroundStyle(Theme.sub)
            .padding(EdgeInsets(top: 8, leading: 10, bottom: 4, trailing: 10))
    }
}

private struct HitRow: View {
    let hit: SearchHit

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(hit.title).font(.system(size: 14)).foregroundStyle(Theme.fg).lineLimit(1).frame(height: 22)
            Text("\(hit.when)，在\(hit.fields)里").lineLimit(1)
            ForEach(Array(hit.snippets.enumerated()), id: \.offset) { _, parts in
                Text(highlighted(parts)).lineLimit(3).lineSpacing(3)
            }
        }
        .font(.system(size: 12))
        .foregroundStyle(Theme.sub)
    }

    private func highlighted(_ parts: [TextPart]) -> AttributedString {
        parts.reduce(into: AttributedString()) { all, part in
            var text = AttributedString(part.text)
            if part.highlighted {
                text.inlinePresentationIntent = .stronglyEmphasized
                text.foregroundColor = Theme.fg
            }
            all += text
        }
    }
}
