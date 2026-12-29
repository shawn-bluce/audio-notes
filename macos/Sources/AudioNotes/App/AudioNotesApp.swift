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
        .defaultSize(width: 1120, height: 740)
        .windowToolbarStyle(.unified(showsTitle: false))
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
        open(.recordings)
        // The field exists only once the window is laid out.
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                guard let window, let field = searchField(in: window.contentView?.superview) else { return }
                window.makeFirstResponder(field)
            }
        }
    }

    private static func searchField(in view: NSView?) -> NSSearchField? {
        guard let view else { return nil }
        if let field = view as? NSSearchField { return field }
        for v in view.subviews { if let found = searchField(in: v) { return found } }
        return nil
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
        }
        CommandGroup(replacing: .newItem) {
            Button(app.recorder == .idle ? "开始录音" : "停止录音") { app.toggleRecording() }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(app.recorder == .stopping)
            Button("导入音频…") { app.chooseImports() }
                .keyboardShortcut("o")
                .disabled(app.libraryState != .ready)
        }
        CommandGroup(before: .saveItem) {
            Button("保存热词") { app.hotwordsEditor.save(in: app) }
                .keyboardShortcut("s")
                .disabled(app.page != .hotwords || !app.hotwordsEditor.isDirty)
        }
        CommandGroup(after: .textEditing) {
            Button("搜索录音") { MainWindow.focusSearch() }.keyboardShortcut("k")
        }
        SidebarCommands()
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
        alert.messageText = "正在录音，要停止并退出吗？"
        alert.informativeText = "录音会先保存进资料库，然后 AudioNotes 退出。"
        alert.addButton(withTitle: "停止录音并退出")
        alert.addButton(withTitle: "取消")
        return alert.runModal() == .alertFirstButtonReturn
    }
}
