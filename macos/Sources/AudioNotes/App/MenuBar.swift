import AppKit
import AudioNotesCore
import SwiftUI

/// The menu bar item: record/stop, live time and levels, windows, quit.
/// An NSStatusItem rather than MenuBarExtra: its menu has to keep updating
/// while it is open.
@MainActor
final class MenuBar: NSObject, NSMenuDelegate {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let record = NSMenuItem()
    private let pause = NSMenuItem()
    private let levels = NSMenuItem()
    private let app: AppModel

    init(app: AppModel) {
        self.app = app
        super.init()
        let menu = NSMenu()
        menu.autoenablesItems = false
        configure(record, "开始录音", #selector(toggleRecording))
        menu.addItem(record)
        menu.addItem(configure(pause, "暂停录音", #selector(togglePause)))
        let view = NSHostingView(rootView: MenuLevels(app: app))
        view.frame.size = view.fittingSize
        levels.view = view
        menu.addItem(levels)
        menu.addItem(.separator())
        menu.addItem(configure(NSMenuItem(), "打开主窗口", #selector(openMain)))
        menu.addItem(configure(NSMenuItem(), "热词…", #selector(openHotwords)))
        menu.addItem(configure(NSMenuItem(), "设置…", #selector(openSettings), key: ","))
        menu.addItem(.separator())
        menu.addItem(configure(NSMenuItem(), "退出 AudioNotes", #selector(quit), key: "q"))
        item.menu = menu
        item.button?.imagePosition = .imageLeading
        observe()
    }

    @discardableResult
    private func configure(
        _ item: NSMenuItem, _ title: String, _ action: Selector, key: String = ""
    ) -> NSMenuItem {
        item.title = title
        item.action = action
        item.target = self
        item.keyEquivalent = key
        return item
    }

    /// Updates the item now and again whenever something it read changes.
    private func observe() {
        withObservationTracking {
            update(
                app.recorder, seconds: (app.live?.elapsedMs ?? 0) / 1000, isPaused: app.live?.paused ?? false)
        } onChange: { [weak self] in
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.observe() } }
        }
    }

    private func update(_ state: RecorderState, seconds: UInt64, isPaused: Bool) {
        // Shown as recording from the click on, at 00:00.
        let on = state == .starting || state == .recording
        record.title = on ? "结束录音" : state == .stopping ? "正在保存…" : "开始录音"
        record.isEnabled = state != .stopping
        levels.isHidden = !on
        pause.isHidden = state != .recording
        pause.title = isPaused ? "继续录音" : "暂停录音"
        guard let button = item.button else { return }
        let title = on ? (isPaused ? "❙❙ " : "● ") + Self.clock(seconds) : ""
        if button.title != title {
            button.title = title
            button.font = .monospacedDigitSystemFont(ofSize: 0, weight: .regular)
        }
        if on != (button.image == nil) {
            button.image =
                on ? nil : NSImage(systemSymbolName: "waveform.circle", accessibilityDescription: "AudioNotes")
        }
    }

    /// `mm:ss`, or `h:mm:ss` from an hour on.
    static func clock(_ s: UInt64) -> String {
        s >= 3600
            ? String(format: "%llu:%02llu:%02llu", s / 3600, s / 60 % 60, s % 60)
            : String(format: "%02llu:%02llu", s / 60, s % 60)
    }

    /// For self-tests.
    var summary: String {
        "title=\(item.button?.title ?? "-") image=\(item.button?.image != nil) record=\(record.title) levels=\(!levels.isHidden) pause=\(pause.isHidden ? "-" : pause.title)"
    }

    @objc private func toggleRecording() { app.toggleRecording() }
    @objc private func togglePause() { app.togglePause() }
    @objc private func openMain() { MainWindow.open() }
    @objc private func openHotwords() { MainWindow.open(.hotwords) }
    @objc private func openSettings() { MainWindow.open(.settings) }
    @objc private func quit() { NSApp.terminate(nil) }
}

/// The two input levels inside the menu.
private struct MenuLevels: View {
    let app: AppModel

    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 6) {
            GridRow {
                Text("麦克风")
                LevelMeter(level: app.live?.mic ?? 0, width: 110)
            }
            GridRow {
                Text("系统声音")
                LevelMeter(level: app.live?.system ?? 0, width: 110)
            }
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 14)
        .padding(.vertical, 6)
    }
}

/// An input level between 0 and 1.
private struct LevelMeter: View {
    let level: Float
    let width: CGFloat

    var body: some View {
        Capsule()
            .fill(.quaternary)
            .overlay(alignment: .leading) {
                Capsule()
                    .fill(level > 0.02 ? AnyShapeStyle(.green) : AnyShapeStyle(.tertiary))
                    .frame(width: width * CGFloat(min(max(level, 0), 1)))
            }
            .frame(width: width, height: 4)
    }
}
