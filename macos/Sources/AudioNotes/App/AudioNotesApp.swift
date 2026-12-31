import AppKit
import AudioNotesCore
import SwiftUI

@main
struct AudioNotesApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    private let app = AppModel.shared

    var body: some Scene {
        Window("AudioNotes", id: MainWindow.id) {
            MainView()
                .environment(app)
                .environment(app.player)
                .environment(app.notifier)
        }
        .defaultSize(width: 1200, height: 800)
        .windowStyle(.hiddenTitleBar)
        .commands { AppCommands(app: app) }
    }
}

/// The main window, reachable from outside SwiftUI (menu bar, notifications).
@MainActor
enum MainWindow {
    static let id = "main"
    /// SwiftUI's action for opening the scene, captured by `AppCommands`.
    private static var openScene: OpenWindowAction?

    fileprivate static func capture(_ action: OpenWindowAction) { openScene = action }

    static var window: NSWindow? {
        NSApp.windows.first { $0.identifier?.rawValue.hasPrefix(id) == true && $0.canBecomeMain }
    }
    static var isOpen: Bool { window.map { $0.isVisible || $0.isMiniaturized } ?? false }
    static var isFrontmost: Bool { NSApp.isActive && window?.isKeyWindow == true }

    static func open(_ page: Page? = nil) {
        // Shows the Dock icon; without a window the app lives in the menu bar.
        NSApp.setActivationPolicy(.regular)
        openScene?(id: id)
        window?.deminiaturize(nil)
        window?.makeKeyAndOrderFront(nil)
        if !DevScript.isRunning { NSApp.activate(ignoringOtherApps: true) }
        if let page { AppModel.shared.show(page) }
    }

    static func focusSearch() {
        open()
        AppModel.shared.focusSearch()
    }
}

private struct AppCommands: Commands {
    let app: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        let _ = MainWindow.capture(openWindow)
        CommandGroup(replacing: .appSettings) {
            Button("设置…") { MainWindow.open(.settings) }.keyboardShortcut(",")
            Button("热词…") { MainWindow.open(.hotwords) }
            Button("参会人…") { MainWindow.open(.people) }
        }
        CommandGroup(replacing: .newItem) {
            Button(app.recorder == .idle ? "开始录音" : "结束录音") { app.toggleRecording() }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(app.recorder == .stopping)
            Button(app.live?.paused == true ? "继续录音" : "暂停录音") { app.togglePause() }
                .keyboardShortcut("p", modifiers: [.command, .shift])
                .disabled(app.recorder != .recording)
            Button("导入音频…") { app.chooseImports() }
                .keyboardShortcut("o")
                .disabled(app.libraryState != .ready)
        }
        CommandGroup(after: .textEditing) {
            Button("搜索录音") { MainWindow.focusSearch() }.keyboardShortcut("k")
        }
        CommandGroup(replacing: .sidebar) {
            Button(app.showsSidebar ? "收起列表" : "展开列表") { app.showsSidebar.toggle() }
                .keyboardShortcut("s", modifiers: [.command, .control])
        }
        CommandGroup(replacing: .help) {}
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var menuBar: MenuBar?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let app = AppModel.shared
        app.notifier.start()
        menuBar = MenuBar(app: app)
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowWillClose), name: NSWindow.willCloseNotification, object: nil)
        NotificationCenter.default.addObserver(
            self, selector: #selector(sheetWillOpen), name: NSWindow.willBeginSheetNotification, object: nil)
        for (name, isFullScreen) in [
            (NSWindow.didEnterFullScreenNotification, true), (NSWindow.willExitFullScreenNotification, false),
        ] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { AppModel.shared.isFullScreen = isFullScreen }
            }
        }
        app.start()
        MainWindow.open()
        DevScript.start(menuBar: menuBar!)
    }

    @objc private func windowWillClose(_ notification: Notification) {
        guard notification.object as? NSWindow === MainWindow.window else { return }
        // Menu bar only: no Dock icon until the window opens again.
        NSApp.setActivationPolicy(.accessory)
    }

    /// An open question must not make "quit" in the menu bar do nothing.
    @objc private func sheetWillOpen(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        DispatchQueue.main.async {
            MainActor.assumeIsolated { window.attachedSheet?.preventsApplicationTerminationWhenModal = false }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        MainWindow.open()
        return false
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        AppModel.shared.notifier.refreshStatus()
    }

    /// Never loses audio: asks while recording, then waits until it is saved.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let app = AppModel.shared
        guard app.core.hasUnsavedAudio() else { return .terminateNow }
        if app.core.recorderState() == .recording, !confirmQuit() { return .terminateCancel }
        Task { [core = app.core] in
            _ = try? await offMain { core.finishForQuit() }
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    private func confirmQuit() -> Bool {
        NSApp.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = "正在录音，要结束并退出吗？"
        alert.informativeText = "录音会先保存进资料库，然后 AudioNotes 退出。"
        alert.addButton(withTitle: "结束录音并退出")
        alert.addButton(withTitle: "取消")
        return alert.runModal() == .alertFirstButtonReturn
    }
}
