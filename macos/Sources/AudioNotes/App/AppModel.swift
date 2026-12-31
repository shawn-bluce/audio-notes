import AppKit
import AudioNotesCore
import Observation
import SwiftUI

enum Page { case recordings, hotwords, people, ai, settings }

/// A message at the bottom of the window.
struct Notice: Identifiable, Equatable {
    /// A way back, e.g. "撤销".
    struct Action {
        let title: String
        let run: @MainActor () -> Void
    }

    let id = UUID()
    let kind: NoticeKind
    let text: String
    var action: Action?

    static func == (a: Notice, b: Notice) -> Bool { a.id == b.id }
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
    private(set) var people: [PersonInfo] = []
    /// Whose merge popover is open.
    var mergingPerson: String?
    /// Recordings waiting for recognition; nil when there are none.
    private(set) var queue: QueueInfo?
    private(set) var recorder = RecorderState.idle
    private(set) var live: LiveStatus?
    /// The last input levels, newest last.
    private(set) var levels = [Float](repeating: 0, count: 14)
    private(set) var silentWarning: SilentWarning?
    private(set) var notices: [Notice] = []

    private(set) var page = Page.recordings
    /// The recording on the right. Set it through `select`.
    private(set) var recording: RecordingModel?
    var tagFilter: String?
    var showsSidebar = !UserDefaults.standard.bool(forKey: AppModel.sidebarKey) {
        didSet { if !DevScript.isRunning { UserDefaults.standard.set(!showsSidebar, forKey: Self.sidebarKey) } }
    }
    private static let sidebarKey = "hidesSidebar"
    var isFullScreen = false
    /// Counts requests to put the cursor into the search field.
    private(set) var searchRequests = 0
    var isSearching = false

    /// The text in the hotword field.
    var hotwordQuery = "" { didSet { addPastedLines(hotwordQuery, addHotwords) } }
    /// The text in the field for people.
    var personQuery = "" { didSet { addPastedLines(personQuery, addPeople) } }
    /// All hotwords as text while they are edited that way.
    var hotwordsText: String?
    /// The AI tool whose instructions the settings show.
    var agent = ""

    /// Shown by the main window.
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
            if recording == nil, page == .recordings { select(rows.first?.id) }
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
        update(\.people, core.people())
        update(\.queue, core.queue())
        if let tagFilter, !tags.contains(where: { $0.tag == tagFilter }) { self.tagFilter = nil }
        if libraryState == .ready, let recording, !recording.reload() { self.recording = nil }
        if !searchText.isEmpty { search(after: .zero) }
    }

    // MARK: Notices

    func show(_ kind: NoticeKind, _ text: String, action: Notice.Action? = nil) {
        let notice = Notice(kind: kind, text: text, action: action)
        // Only errors may pile up.
        notices.removeAll { $0.kind != .error }
        notices.append(notice)
        if kind == .error {
            // Errors stay until dismissed, and must be seen.
            if !MainWindow.isOpen { MainWindow.open() }
        } else {
            Task {
                try? await Task.sleep(for: .seconds(action == nil ? 4 : 8))
                dismiss(notice)
            }
        }
    }

    func dismiss(_ notice: Notice) { notices.removeAll { $0.id == notice.id } }

    /// Runs a library write in the background; a failure becomes a notice.
    func write(
        _ work: @escaping @Sendable (AppCore) throws -> Void, then: @escaping @MainActor () -> Void = {}
    ) {
        let core = core
        Task {
            do {
                try await inOrder { try work(core) }
                then()
            } catch {
                show(.error, error.reason)
            }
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

    /// Switches the right side.
    func show(_ page: Page) {
        guard page != self.page else { return }
        self.page = page
        if page == .settings { notifier.refreshStatus() }
    }

    /// Selects the recording above or below; returns its id.
    func selectNeighbor(_ step: Int) -> String? {
        let rows = visibleRows
        guard step != 0, let at = rows.firstIndex(where: { $0.id == recording?.id }),
            rows.indices.contains(at + step)
        else { return nil }
        select(rows[at + step].id)
        return rows[at + step].id
    }

    func focusSearch() {
        showsSidebar = true
        searchRequests += 1
    }

    func select(_ id: String?, tab: DetailTab? = nil) {
        show(.recordings)
        if recording?.id != id {
            recording = id.flatMap { RecordingModel(id: $0, app: self) }
        }
        if let tab { recording?.tab = tab }
    }

    /// Shows a search result, at the sentence that was found.
    func open(_ hit: SearchHit) {
        select(hit.id, tab: hit.showTranscript ? .transcript : .summary)
        recording?.showFound(hit.sentence)
    }

    /// Whether the user is looking at this recording right now.
    private func isViewing(_ id: String) -> Bool { MainWindow.isFrontmost && isSelected(id) }

    /// Whether the window shows this recording.
    func isSelected(_ id: String) -> Bool { page == .recordings && recording?.id == id }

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
    func togglePause() { core.togglePause() }

    /// Polls time and levels while recording. In the common run-loop modes,
    /// so the menu bar keeps moving while its menu is open.
    private func updateLive() {
        guard recorder == .recording else {
            liveTimer?.invalidate()
            liveTimer = nil
            live = nil
            levels = levels.map { _ in 0 }
            return
        }
        live = core.live()
        guard liveTimer == nil else { return }
        let timer = Timer(timeInterval: 0.1, repeats: true) { _ in
            MainActor.assumeIsolated {
                let model = AppModel.shared
                model.live = model.core.live()
                if let live = model.live, !live.paused {
                    model.levels = model.levels.dropFirst() + [max(live.mic, live.system)]
                }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        liveTimer = timer
    }

    // MARK: Operations on a recording

    /// Starts recognition; asks first when that replaces existing results.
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
            title: "重新识别？",
            message: "识别成功后，现有的转写、校对（说话人名字、“我”的标记、逐句修改）和 AI 总结会被替换。识别失败时都会保留。",
            action: "重新识别", run: run)
    }

    /// Shows the choices for a summary: in a popover when there is one
    /// already, otherwise they are on the page.
    func askSummary(_ id: String) {
        select(id, tab: .summary)
        if recording?.detail.summary != nil { recording?.showsSummaryOptions = true }
    }

    /// Starts the summary, after recognizing again if `all`; returns why it
    /// could not.
    func summarize(_ id: String, context: String, template: String, all: Bool = false) async -> String? {
        let core = core
        do {
            try await inOrder {
                if all {
                    try core.runBoth(id: id, context: context, template: template)
                } else {
                    try core.runSummary(id: id, context: context, template: template)
                }
            }
            notifier.ensureAuthorized()
            return nil
        } catch {
            return error.reason
        }
    }

    /// The button under the progress of a recording.
    func runNext(_ model: RecordingModel) {
        let (id, next, context, template) = (model.id, model.detail.progress.next, model.context, model.template)
        write { core in
            switch next {
            case .recognizeAndSummarize: try core.runBoth(id: id, context: context, template: template)
            case .recognize: try core.runTranscription(id: id)
            case .summarize: try core.runSummary(id: id, context: context, template: template)
            }
        } then: { [self] in
            notifier.ensureAuthorized()
        }
    }

    func dismissFailedRerun(_ id: String) { write { try $0.dismissFailedRerun(id: id) } }

    func recognizeAll() {
        write {
            try $0.recognizeAll()
        } then: { [self] in
            notifier.ensureAuthorized()
        }
    }

    func stopQueue() { write { try $0.stopQueue() } }

    // MARK: Hotwords

    func addHotwords(_ text: String) {
        write { _ = try $0.addHotwords(text: text) }
        hotwordQuery = ""
    }

    /// Several pasted lines are several words, not a search.
    private func addPastedLines(_ text: String, _ add: @escaping @MainActor (String) -> Void) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        // Later: the field ignores a change made while it reports its own.
        if text.contains(where: \.isNewline) { Task { add(text) } }
    }

    func removeHotword(_ word: String) {
        remove(word) {
            try $0.removeHotword(word: word)
        } undo: {
            try $0.restoreHotword(word: word, at: $1)
        }
    }

    /// Removes from a list, and offers to put it back where it was.
    private func remove(
        _ name: String, _ work: @escaping @Sendable (AppCore) throws -> UInt32,
        undo: @escaping @Sendable (AppCore, UInt32) throws -> Void
    ) {
        let core = core
        Task {
            do {
                let at = try await inOrder { try work(core) }
                let undo = Notice.Action(title: "撤销") { [self] in write { try undo($0, at) } }
                show(.info, "已删除“\(name)”", action: undo)
            } catch {
                show(.error, error.reason)
            }
        }
    }

    func editHotwords() {
        hotwordsText = hotwords.joined(separator: "\n")
        hotwordQuery = ""
    }

    func saveHotwords() {
        guard let text = hotwordsText else { return }
        write {
            _ = try $0.saveHotwords(text: text)
        } then: { [self] in
            hotwordsText = nil
        }
    }

    // MARK: People

    func addPeople(_ text: String) {
        write { _ = try $0.addPeople(text: text) }
        personQuery = ""
    }

    func removePerson(_ name: String) {
        remove(name) {
            try $0.removePerson(name: name)
        } undo: {
            try $0.restorePerson(name: name, at: $1)
        }
    }

    /// Asks before two people become one in every recording.
    func askMergePeople(_ person: PersonInfo, into target: String) {
        let name = person.name
        let effect =
            person.recordings > 0 ? "\(person.recordings) 条录音里的“\(name)”会改成“\(target)”，同时有两个人的录音里合成一位说话人。已有的总结不变。" : ""
        confirmation = Confirmation(
            title: "把“\(name)”合并到“\(target)”？",
            message: effect + "以后参会人里只剩“\(target)”。", action: "合并"
        ) { [self] in
            Task {
                do {
                    let merge = try await inOrder { [core] in try core.mergePeople(from: name, into: target) }
                    let undo = Notice.Action(title: "撤销") { [self] in
                        write { try $0.undoMergePeople(merge: merge) }
                    }
                    show(merge.isComplete() ? .info : .error, merge.message(), action: undo)
                } catch {
                    show(.error, error.reason)
                }
            }
        }
    }

    func askDelete(_ id: String) {
        guard let row = row(id) else { return }
        var message = "录音文件、转写、总结和校对会一起移到废纸篓，所有 Mac 上都不再显示。需要时可以从废纸篓放回。"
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
        if isSelected(id) { recording?.startTitleEdit() }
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
        NSPasteboard.copy(text)
        show(.success, "已复制\(what)")
    }

    func reveal(_ path: String) {
        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
    }
}

extension NSPasteboard {
    static func copy(_ text: String) {
        general.clearContents()
        general.setString(text, forType: .string)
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
