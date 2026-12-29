import AppKit
import AudioNotesCore
import Observation
import SwiftUI

enum Page { case recordings, hotwords, settings }

struct Notice: Identifiable, Equatable {
    let id = UUID()
    let kind: NoticeKind
    let text: String
}

/// App-wide state for the views: a main-actor mirror of `AppCore` plus
/// navigation. Rust says *that* something changed; this re-reads it.
@MainActor @Observable
final class AppModel {
    static let shared = AppModel()

    @ObservationIgnored let core: AppCore
    let player: Player
    let notifier = Notifier()

    private(set) var libraryState = LibraryState.loading
    /// Newest first.
    private(set) var rows: [RecordingRow] = []
    private(set) var tags: [TagCount] = []
    private(set) var settings: SettingsInfo
    private(set) var hotwords: [String] = []
    private(set) var recorder = RecorderState.idle
    private(set) var live: LiveStatus?
    private(set) var silentWarning: SilentWarning?
    private(set) var notices: [Notice] = []

    private(set) var page = Page.recordings
    /// The recording on the right. Set it through `select`.
    private(set) var recording: RecordingModel?
    var tagFilter: String?
    let hotwordsEditor = HotwordsEditor()
    /// The page to go to once the user agreed to drop hotword edits.
    var leavingHotwordsFor: Page?

    /// Dialogs, shown by the main window.
    var summaryDialog: SummaryDialog?
    var confirmation: Confirmation?

    var searchText = "" { didSet { if searchText != oldValue { search(after: .milliseconds(250)) } } }
    private(set) var searchResult: Result<[SearchHit], AppError>?
    @ObservationIgnored private var searchTask: Task<Void, Never>?
    @ObservationIgnored private var liveTimer: Timer?

    private init() {
        let core = AppCore(listener: Listener())
        self.core = core
        player = Player(core: core)
        settings = core.settings()
        player.onTick = { [weak self] in self?.recording?.playerMoved() }
    }

    func start() {
        core.start()
        // Stage states depend on time (a heartbeat older than 5 minutes means
        // "interrupted"), so look again now and then.
        let timer = Timer(timeInterval: 30, repeats: true) { _ in
            MainActor.assumeIsolated { AppModel.shared.reload() }
        }
        RunLoop.main.add(timer, forMode: .common)
    }

    // MARK: Events

    private final class Listener: AppListener {
        func onEvent(event: AppEvent) {
            // The main queue keeps events in order.
            DispatchQueue.main.async {
                MainActor.assumeIsolated { AppModel.shared.handle(event) }
            }
        }
    }

    private func handle(_ event: AppEvent) {
        switch event {
        case .libraryState:
            libraryState = core.libraryState()
            reload()
            if settings.autoTranscribe || settings.autoSummarize { notifier.ensureAuthorized() }
        case .libraryChanged:
            reload()
        case .recorder:
            recorder = core.recorderState()
            silentWarning = core.silentWarning()
            updateLive()
        case .wantsWindow:
            MainWindow.open()
        case .notice(let kind, let text):
            show(kind, text)
        case .stageEnded(let notice):
            stageEnded(notice)
        }
    }

    /// Re-reads everything that comes from the library. Assigns only what
    /// changed, so unaffected views are left alone.
    func reload() {
        func update<T: Equatable>(_ path: ReferenceWritableKeyPath<AppModel, T>, _ new: T) {
            if self[keyPath: path] != new { self[keyPath: path] = new }
        }
        update(\.rows, core.recordings())
        update(\.tags, core.tagCounts())
        update(\.settings, core.settings())
        update(\.hotwords, core.hotwords())
        hotwordsEditor.libraryChanged(hotwords)
        if let tagFilter, !tags.contains(where: { $0.tag == tagFilter }) { self.tagFilter = nil }
        if libraryState == .ready, let recording, !recording.reload() { self.recording = nil }
        if !searchText.isEmpty { search(after: .zero) }
    }

    // MARK: Notices

    func show(_ kind: NoticeKind, _ text: String) {
        let notice = Notice(kind: kind, text: text)
        notices.append(notice)
        if kind == .error {
            // Errors stay until dismissed, and must be seen.
            if !MainWindow.isOpen { MainWindow.open() }
        } else {
            Task {
                try? await Task.sleep(for: .seconds(4))
                dismiss(notice)
            }
        }
    }

    func dismiss(_ notice: Notice) { notices.removeAll { $0.id == notice.id } }

    /// Runs a library write in the background; a failure becomes a notice.
    func write(_ work: @escaping @Sendable (AppCore) throws -> Void) {
        let core = core
        Task {
            do { try await inOrder { try work(core) } } catch { show(.error, error.reason) }
        }
    }

    /// A synced setting: shows the new value at once, then saves it.
    func setting<T: Sendable>(
        _ path: WritableKeyPath<SettingsInfo, T>,
        _ save: @escaping @Sendable (AppCore, T) throws -> Void
    ) -> Binding<T> {
        Binding(
            get: { self.settings[keyPath: path] },
            set: { [core] value in
                self.settings[keyPath: path] = value
                Task {
                    do { try await inOrder { try save(core, value) } } catch {
                        self.show(.error, error.reason)
                        self.reload()
                    }
                }
            })
    }

    // MARK: Navigation

    var visibleRows: [RecordingRow] {
        guard let tagFilter else { return rows }
        return rows.filter { $0.tags.contains(tagFilter) }
    }

    func row(_ id: String) -> RecordingRow? { rows.first { $0.id == id } }

    /// Switches the right side; asks first when hotword edits would be lost.
    func show(_ page: Page) {
        guard page != self.page else { return }
        if self.page == .hotwords, hotwordsEditor.isDirty {
            leavingHotwordsFor = page
            return
        }
        self.page = page
        if page == .settings { notifier.refreshStatus() }
    }

    func leaveHotwords() {
        guard let page = leavingHotwordsFor else { return }
        leavingHotwordsFor = nil
        hotwordsEditor.reset(to: hotwords)
        show(page)
    }

    func select(_ id: String?, tab: DetailTab? = nil) {
        show(.recordings)
        guard page == .recordings else { return }
        if recording?.id != id {
            recording = id.flatMap { RecordingModel(id: $0, app: self) }
        }
        if let tab { recording?.tab = tab }
    }

    /// Whether the user is looking at this recording right now.
    private func isViewing(_ id: String) -> Bool {
        MainWindow.isFrontmost && page == .recordings && recording?.id == id
    }

    func stageEnded(_ notice: StageNotice) {
        if isViewing(notice.recording) {
            core.log(warning: false, message: "notification \(notice.identifier) skipped: being viewed")
        } else {
            notifier.post(notice)
        }
    }

    func openNotification(recording id: String, tab: DetailTab?) {
        MainWindow.open()
        if core.recording(id: id) != nil { select(id, tab: tab) }
    }

    // MARK: Search

    private func search(after delay: Duration) {
        searchTask?.cancel()
        let query = searchText
        guard !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            searchResult = nil
            return
        }
        searchTask = Task { [core] in
            if delay > .zero { try? await Task.sleep(for: delay) }
            guard !Task.isCancelled else { return }
            let result: Result<[SearchHit], AppError>
            do {
                result = .success(try await offMain { try core.search(query: query) })
            } catch {
                result = .failure(.Failed(reason: error.reason))
            }
            if !Task.isCancelled { searchResult = result }
        }
    }

    // MARK: Recording

    func toggleRecording() { core.toggleRecording() }

    /// Polls time and levels while recording. In the common run-loop modes,
    /// so the menu bar keeps moving while its menu is open.
    private func updateLive() {
        guard recorder == .recording else {
            liveTimer?.invalidate()
            liveTimer = nil
            live = nil
            return
        }
        live = core.live()
        guard liveTimer == nil else { return }
        let timer = Timer(timeInterval: 0.1, repeats: true) { _ in
            MainActor.assumeIsolated {
                let model = AppModel.shared
                model.live = model.core.live()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        liveTimer = timer
    }

    // MARK: Operations on a recording

    /// Starts recognition; asks first when that deletes existing results.
    func transcribe(_ id: String) {
        guard let row = row(id) else { return }
        let run: @MainActor () -> Void = { [self] in
            Task {
                do {
                    try await inOrder { [core] in try core.runTranscription(id: id) }
                    notifier.ensureAuthorized()
                } catch {
                    show(.error, error.reason)
                }
            }
        }
        guard row.hasResults else { return run() }
        confirmation = Confirmation(
            title: "重跑语音识别？",
            message: "会删除现有的转写校对（说话人名字、“我”的标记、逐句修改）和 AI 总结。",
            action: "重跑", run: run)
    }

    func askSummary(_ id: String) {
        guard let detail = core.recording(id: id) else { return }
        summaryDialog = SummaryDialog(
            id: id, context: detail.summaryContext, template: detail.summaryTemplate)
    }

    /// Starts the summary; returns why it could not.
    func summarize(_ dialog: SummaryDialog) async -> String? {
        let core = core
        do {
            try await inOrder {
                try core.runSummary(id: dialog.id, context: dialog.context, template: dialog.template)
            }
            notifier.ensureAuthorized()
            return nil
        } catch {
            return error.reason
        }
    }

    func askDelete(_ id: String) {
        guard let row = row(id) else { return }
        var message = "录音文件、转写、总结和校对都会被删除，所有 Mac 上都会消失。"
        if row.active { message += "这条录音有正在进行的任务，删除后该任务会被放弃。" }
        confirmation = Confirmation(
            title: "删除“\(row.title)”？", message: message, action: "删除"
        ) { [self] in
            player.forget(id)
            write { try $0.delete(id: id) }
        }
    }

    func rename(_ id: String) {
        select(id)
        if recording?.id == id, page == .recordings { recording?.startTitleEdit() }
    }

    // MARK: Files

    func importFiles(_ urls: [URL]) {
        let paths = urls.filter(\.isFileURL).map { $0.path(percentEncoded: false) }
        if !paths.isEmpty { core.importFiles(paths: paths) }
    }

    func chooseImports() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.prompt = "导入"
        panel.begin { response in
            if response == .OK { self.importFiles(panel.urls) }
        }
    }

    func exportMarkdown(_ id: String) {
        guard let file = core.markdown(id: id) else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = file.name
        panel.directoryURL = .downloadsDirectory
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            do {
                try file.text.write(to: url, atomically: true, encoding: .utf8)
                self.show(.success, "已导出到 \(url.path(percentEncoded: false))")
            } catch {
                self.show(.error, "导出失败：\(error.localizedDescription)")
            }
        }
    }

    func copy(_ text: String, what: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        show(.success, "已复制\(what)")
    }

    func reveal(_ path: String) {
        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
    }
}

/// A question with one consequential answer.
struct Confirmation: Identifiable {
    let id = UUID()
    let title: String
    let message: String
    let action: String
    let run: @MainActor () -> Void
}

/// The "what is this recording" dialog before a summary.
struct SummaryDialog: Identifiable, Equatable {
    let id: String
    var context: String
    var template: String
}
