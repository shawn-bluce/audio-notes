import AppKit
import AudioNotesCore
import SwiftUI

/// Development only: `AN_SCRIPT="step;step:arg;…"` drives the app, and
/// `AN_SNAPSHOT_DIR` receives the pictures. The steps are listed in README.md.
@MainActor
enum DevScript {
    private static let env = ProcessInfo.processInfo.environment
    static let isRunning = env["AN_SCRIPT"] != nil
    private static let folder = URL(filePath: env["AN_SNAPSHOT_DIR"] ?? "/tmp")
    private static var app: AppModel { .shared }

    static func start(menuBar: MenuBar) {
        switch env["AN_APPEARANCE"] {
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        default: break
        }
        guard let script = env["AN_SCRIPT"] else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(1500))
            for step in script.split(separator: ";") {
                let parts = step.split(separator: ":", maxSplits: 1).map(String.init)
                let name = parts[0].trimmingCharacters(in: .whitespacesAndNewlines)
                let arg = parts.count > 1 ? parts[1] : ""
                if name == "wait" {
                    try? await Task.sleep(for: .milliseconds(Int(arg) ?? 500))
                } else {
                    await run(name, arg, menuBar)
                    try? await Task.sleep(for: .milliseconds(400))
                }
            }
        }
    }

    private static func say(_ text: String) {
        FileHandle.standardError.write(Data("SCRIPT \(text)\n".utf8))
    }

    private static func run(_ step: String, _ arg: String, _ menuBar: MenuBar) async {
        let model = app.recording
        let on = arg != "off"
        switch step {
        case "snap": snapshot(arg)
        case "select": if let row = app.rows.dropFirst(Int(arg) ?? 0).first { app.select(row.id) }
        case "search": app.searchText = arg
        case "result":  // N, from 0
            if case .success(let hits) = app.searchResult, let i = Int(arg), hits.indices.contains(i) {
                app.open(hits[i])
            }
        case "focussearch":
            MainWindow.focusSearch()
            try? await Task.sleep(for: .milliseconds(200))
            say("focussearch \(app.isSearching)")
        case "page":
            let pages: [String: Page] = ["hotwords": .hotwords, "people": .people, "ai": .ai, "settings": .settings]
            app.show(pages[arg] ?? .recordings)
        case "agent": app.agent = arg
        case "tab": model?.tab = arg == "transcript" ? .transcript : .summary
        case "record": app.toggleRecording()
        case "pause": app.togglePause()
        case "sidebar": app.showsSidebar = on
        case "filter": app.tagFilter = arg.isEmpty ? nil : arg
        case "import": app.importFiles(arg.split(separator: "|").map { URL(filePath: String($0)) })
        case "play": if let model { app.player.toggle(model.id) }
        case "speed": app.player.nextRate()
        case "seek": app.player.seek(UInt64(arg) ?? 0)
        case "playfrom":
            if let model, let i = Int(arg), model.sentences.indices.contains(i) { model.play(from: model.sentences[i]) }
        case "tag": model?.addTag(arg)
        case "rename":
            model?.startTitleEdit()
            model?.titleDraft = arg
            model?.saveTitle()
        case "editsentence":  // N|TEXT, or N to leave the editor open
            guard let model else { return }
            let parts = arg.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
            model.editSentence(model.sentences[Int(parts[0]) ?? 0])
            if parts.count > 1 {
                model.sentenceEdit?.text = parts[1]
                model.saveSentence()
            }
        case "speaker": if let s = speaker(arg) { model?.toggleFocus(s.id) }
        case "speakername":  // N|NAME, or N to leave the editor open
            let parts = arg.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
            guard let model, let s = speaker(parts[0]) else { return }
            model.editSpeaker(s)
            if parts.count > 1 {
                model.nameSpeaker(parts[1])
            }
        case "speakertype": model?.typeSpeakerName(arg)
        case "speakerleave": model?.leaveSpeakerEdit()
        case "speakerme": if let s = speaker(arg) { model?.toggleMe(s.id) }
        case "speakerstep": model?.step(forward: arg != "prev")
        case "speakeronly": model?.focusOnly = on
        case "speakerreset":
            if arg == "all" { model?.askResetSpeakers() } else if let s = speaker(arg) { model?.resetSpeaker(s.id) }
        case "dialog":
            guard let id = model?.id else { return }
            switch arg {
            case "summary": app.askSummary(id)
            case "rerunall":
                app.askSummary(id)
                app.recording?.rerunsAll = true
            case "delete": app.askDelete(id)
            default: app.transcribe(id)
            }
        case "press": press(arg)
        case "hotwordquery": app.hotwordQuery = arg
        case "personquery": app.personQuery = arg
        case "addpeople": app.addPeople(arg.replacing("\\n", with: "\n"))
        case "mergeperson": app.mergingPerson = arg  // Opens the popover.
        case "removeperson": app.removePerson(arg)
        case "addhotwords": app.addHotwords(arg.replacing("\\n", with: "\n"))
        case "removehotword": app.removeHotword(arg)
        case "bulk":  // TEXT, or nothing to open the editor
            app.editHotwords()
            if !arg.isEmpty {
                app.hotwordsText = arg.replacing("\\n", with: "\n")
                app.saveHotwords()
            }
        case "fix":  // WRONG|RIGHT
            let parts = arg.split(separator: "|").map(String.init)
            if parts.count == 2 { model?.fixWord(parts[0], parts[1]) }
        case "todo":
            if let i = Int(arg), let todos = model?.detail.summary?.mine, i < todos.count {
                model?.toggleTodo(todos[i])
            }
        case "undo":  // What the message at the bottom offers.
            if let notice = app.notices.last {
                app.dismiss(notice)
                notice.action?.run()
            }
        case "template": model?.template = arg
        case "next": if let model { app.runNext(model) }
        case "all": app.recognizeAll()
        case "stopall": app.stopQueue()
        case "auto":
            app.setting(\.autoTranscribe) { try $0.setAutoTranscribe(on: $1) }.wrappedValue = on
        case "exportmd":
            guard let id = model?.id, let file = app.core.markdown(id: id) else { return }
            let url = folder.appending(path: file.name)
            try? file.text.write(to: url, atomically: true, encoding: .utf8)
            say("exported \(url.path)")
        case "copyall":
            say("transcript \(model?.detail.transcript?.fullText().prefix(80) ?? "-")")
        case "runasr": if let id = model?.id { app.transcribe(id) }
        case "runsummary":  // TEMPLATE|CONTEXT
            guard let id = model?.id else { return }
            let parts = arg.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
            let error = await app.summarize(id, context: parts.dropFirst().first ?? "", template: parts[0])
            say("runsummary \(error ?? "ok")")
        case "click", "rclick":  // X,Y from the window's top left
            let xy = arg.split(separator: ",").compactMap { Double($0) }
            if xy.count == 2 { await click(xy[0], xy[1], right: step == "rclick") }
        case "hit":  // X,Y: which views would get a click there, without clicking
            let xy = arg.split(separator: ",").compactMap { Double($0) }
            guard xy.count == 2, let window = MainWindow.window, let frame = window.contentView?.superview else {
                return
            }
            let point = NSPoint(x: xy[0], y: window.frame.height - xy[1])
            let views = sequence(first: frame.hitTest(point)) { $0?.superview }.compactMap { $0 }
            say("hit \(arg): \(views.prefix(5).map { "\(type(of: $0))".prefix(60) }.joined(separator: " < "))")
        case "key": key(arg)
        case "focusfield": focusField()
        case "windows":  // Where typing goes.
            for window in NSApp.windows where window.isVisible && window.level != .statusBar {
                let focus = window.firstResponder.map { "\(type(of: $0))" } ?? "-"
                say("window \(type(of: window)) key=\(window.isKeyWindow) active=\(NSApp.isActive) focus=\(focus)")
            }
        case "type":  // Pasted into the field that has the cursor.
            let board = NSPasteboard.withUniqueName()
            board.setString(arg.replacing("\\n", with: "\n"), forType: .string)
            (MainWindow.window?.firstResponder as? NSTextView)?.readSelection(from: board)
            board.releaseGlobally()
        case "stage-end": stageEnd(arg)
        case "notify-status": say("notify-status \(app.notifier.status)")
        case "menubar": say("menubar \(menuBar.summary)")
        case "menus":
            for menu in NSApp.mainMenu?.items.compactMap(\.submenu) ?? [] {
                say("menu \(menu.title): \(menu.items.map(\.title).filter { !$0.isEmpty }.joined(separator: " | "))")
            }
        case "state": state()
        case "bench": bench()
        case "activate": NSApp.activate(ignoringOtherApps: true)
        case "open": MainWindow.open()
        case "size":  // WIDTH,HEIGHT
            let size = arg.split(separator: ",").compactMap { Double($0) }
            if size.count == 2 { MainWindow.window?.setContentSize(NSSize(width: size[0], height: size[1])) }
        case "fullscreen":
            MainWindow.window?.toggleFullScreen(nil)
            try? await Task.sleep(for: .seconds(3))
            say(
                "fullscreen \(app.isFullScreen) behavior=\(MainWindow.window?.collectionBehavior.rawValue ?? 0) active=\(NSApp.isActive) key=\(MainWindow.window?.isKeyWindow ?? false) \(MainWindow.window?.frame ?? .zero)"
            )
        case "close": MainWindow.window?.performClose(nil)
        case "quit":
            // Like a menu click: outside of the main queue, which the alert's
            // own event loop has to keep serving.
            NSApp.perform(#selector(NSApplication.terminate), with: nil, afterDelay: 0)
        default: say("unknown step \(step)")
        }
    }

    /// The N-th speaker (from 1) in the order of the chips.
    private static func speaker(_ n: String) -> SpeakerInfo? {
        guard let i = Int(n), let speakers = app.recording?.speakers, speakers.indices.contains(i - 1)
        else { return nil }
        return speakers[i - 1]
    }

    /// What the app believes is going on, for checks without a picture.
    private static func state() {
        let model = app.recording
        say(
            """
            state key=\(MainWindow.isFrontmost) library=\(app.libraryState) page=\(app.page) rows=\(app.rows.count) \
            recorder=\(app.recorder) window=\(MainWindow.isOpen) policy=\(NSApp.activationPolicy().rawValue) \
            levels=\(app.levels.map { Int($0 * 100) }) sidebar=\(app.showsSidebar) speed=\(app.player.rate) queue=\(app.queue?.text ?? "-") live=\(app.live.map { "\($0.elapsedMs)\($0.paused ? " paused" : "")" } ?? "-") \
            hotwords=\(app.hotwords) fixes=\(model?.detail.fixes.map { "\($0.wrong)>\($0.right)" } ?? []) \
            steps=\(model?.detail.progress.steps.map(\.state) ?? []) done=\(model?.detail.summary?.mine.map(\.done) ?? []) \
            notices=\(app.notices.map(\.text)) results=\((try? app.searchResult?.get().count) ?? -1) \
            selected=\(model?.detail.title ?? "-") tab=\(model.map { "\($0.tab)" } ?? "-") \
            speakers=\(model?.speakers.map(\.label) ?? []) focus=\(model?.focusedSpeaker ?? "-") \
            active=\(model?.activeSentence ?? -1) playing=\(app.player.isPlaying) at=\(app.player.positionMs) \
            question=\(app.confirmation?.title ?? "-") people=\(app.people.map(\.name)) \
            suggested=\(model?.speakerEdit?.suggestions.people.map(\.name) ?? []) choice=\(model?.speakerEdit?.choice ?? -1)
            """)
    }

    /// How long the main thread is busy re-reading and drawing everything.
    private static func bench() {
        func time(_ what: String, _ work: () -> Void) {
            let t = ContinuousClock().measure(work)
            say("bench \(what) \(t.formatted(.units(allowed: [.milliseconds], fractionalPart: .show(length: 1))))")
        }
        func draw() {
            // Lets SwiftUI process the change, then draws it.
            RunLoop.main.run(until: Date())
            MainWindow.window?.displayIfNeeded()
        }
        time("read list") { _ = app.core.recordings() }
        if let id = app.recording?.id {
            time("read recording") { _ = app.core.recording(id: id)?.transcript?.sentences() }
        }
        time("reload") { app.reload() }
        time("draw") { draw() }
        if let model = app.recording {
            time("summary tab") {
                model.tab = .summary
                draw()
            }
            time("transcript tab") {
                model.tab = .transcript
                draw()
            }
            time("focus speaker") {
                if let s = model.speakers.first { model.toggleFocus(s.id) }
                draw()
            }
            time("player tick") {
                model.playerMoved()
                draw()
            }
        }
    }

    private static func stageEnd(_ kind: String) {
        guard let id = app.recording?.id else { return say("stage-end: nothing selected") }
        app.stageEnded(
            StageNotice(
                recording: id, identifier: "\(id)-\(kind)", target: kind == "transcript" ? .transcript : .summary,
                title: app.recording?.detail.title ?? "", body: "测试通知"))
    }

    // MARK: Windows

    /// The front window's sheet or alert, or the window itself.
    private static var front: NSWindow? { NSApp.modalWindow ?? MainWindow.window?.attachedSheet ?? MainWindow.window }

    private static func press(_ title: String) {
        func find(_ view: NSView) -> NSButton? {
            if let button = view as? NSButton, button.title == title { return button }
            return view.subviews.lazy.compactMap(find).first
        }
        guard let button = front?.contentView.flatMap(find) else { return say("press: no button \(title)") }
        button.performClick(nil)
    }

    private static var popover: NSWindow? {
        MainWindow.window?.childWindows?.first { $0 != MainWindow.window?.attachedSheet }
    }

    /// Puts the cursor into the field of an open popover, which happens by
    /// itself only in the active app. Keys can then be tried in the background.
    private static func focusField() {
        func find(_ view: NSView) -> NSTextField? {
            if let field = view as? NSTextField, field.isEditable { return field }
            return view.subviews.lazy.compactMap(find).first
        }
        let field = popover?.contentView.flatMap(find)
        say("focusfield \(field.map { popover?.makeFirstResponder($0) == true } ?? false)")
    }

    /// esc, space, up, down, return or cmd-return, sent to where typing goes:
    /// an open popover, or else the front window.
    private static func key(_ name: String) {
        guard let window = popover ?? front else { return }
        let keys: [String: (UInt16, String)] = [
            "esc": (53, "\u{1b}"), "space": (49, " "), "down": (125, "\u{F701}"), "up": (126, "\u{F700}"),
        ]
        let (code, text) = keys[name] ?? (36, "\r")
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            let event = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: name.hasPrefix("cmd") ? .command : [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)
            if let event { NSApp.postEvent(event, atStart: false) }
        }
    }

    private static func click(_ x: Double, _ y: Double, right: Bool) async {
        guard let window = front else { return }
        let point = NSPoint(x: x, y: window.frame.height - y)
        let types: [NSEvent.EventType] = right ? [.rightMouseDown, .rightMouseUp] : [.leftMouseDown, .leftMouseUp]
        for type in types {
            let event = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
            if let event { NSApp.postEvent(event, atStart: false) }
            // Gestures ignore a click that takes no time.
            try? await Task.sleep(for: .milliseconds(80))
        }
    }

    /// Writes NAME.png, and NAME-sheet.png if a sheet or alert is open,
    /// NAME-popover.png for a popover.
    private static func snapshot(_ name: String) {
        for (window, suffix) in [
            (MainWindow.window, ""), (MainWindow.window?.attachedSheet, "-sheet"), (popover, "-popover"),
        ] {
            guard let window else { continue }
            let url = folder.appending(path: "\(name)\(suffix).png")
            let image = capture(window).flatMap { NSBitmapImageRep(cgImage: $0) } ?? draw(window)
            let png = image?.representation(using: .png, properties: [:])
            let done = (try? png?.write(to: url)) != nil
            say("snap \(url.path) \(done ? "ok" : "FAILED")")
        }
    }

    /// The window as the window server shows it. The function is no longer in
    /// the SDK, but still the only one that needs no permission for our own
    /// windows; nil when the display sleeps.
    private static func capture(_ window: NSWindow) -> CGImage? {
        typealias Create = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage") else { return nil }
        let create = unsafeBitCast(symbol, to: Create.self)
        // Only this window, without its shadow.
        return create(.null, 1 << 3, UInt32(window.windowNumber), 1)?.takeRetainedValue()
    }

    /// Fallback: lets the views draw themselves (no blur or glass).
    private static func draw(_ window: NSWindow) -> NSBitmapImageRep? {
        guard let view = window.contentView?.superview,
            let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)
        else { return nil }
        view.cacheDisplay(in: view.bounds, to: rep)
        return rep
    }
}
