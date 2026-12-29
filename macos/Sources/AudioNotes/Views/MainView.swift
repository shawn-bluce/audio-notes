import AudioNotesCore
import SwiftUI

/// The main window: the list on the left; the selected recording or the
/// settings on the right. Everything but the content floats on glass.
struct MainView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isDropTarget = false

    var body: some View {
        HStack(spacing: 0) {
            if app.showsSidebar {
                Sidebar()
                    .frame(width: Metrics.sidebar)
                    .clipShape(.rect(cornerRadius: Metrics.panelRadius))
                    .glass(.rect(cornerRadius: Metrics.panelRadius))
                    .padding([.leading, .vertical], Metrics.inset)
                    .transition(.move(edge: .leading).combined(with: .opacity))
            }
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .floatingBar(.top, height: Metrics.titleBar) {
                    VStack(spacing: 0) {
                        TitleRow()
                        if let warning = app.silentWarning { SilentBanner(warning: warning) }
                    }
                }
                .overlay(alignment: .bottom) { Toasts().padding(.bottom, Metrics.bottomBar + 16) }
        }
        .animation(reduceMotion ? nil : .smooth(duration: 0.3), value: app.showsSidebar)
        .font(.system(size: 14))
        .foregroundStyle(Theme.fg)
        .frame(minWidth: 800, minHeight: 520)
        .background(Theme.bg)
        .background(WindowSetup())
        .ignoresSafeArea()
        .dropDestination(for: URL.self) { urls, _ in
            app.importFiles(urls)
            return true
        } isTargeted: {
            isDropTarget = $0
        }
        .overlay {
            if isDropTarget {
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(Theme.btn, lineWidth: 3)
                    .background(Theme.btn.opacity(0.08))
                    .allowsHitTesting(false)
                    .ignoresSafeArea()
            }
        }
        .modifier(Dialogs())
    }

    @ViewBuilder private var content: some View {
        if app.page != .recordings {
            SettingsView()
        } else if case .failed(let reason) = app.libraryState {
            Message("无法打开资料库", reason)
        } else if let recording = app.recording {
            RecordingView(model: recording).id(recording.id)
        } else if app.libraryState == .ready {
            Message("选择一条录音", "也可以把音频文件拖进窗口导入")
        }
    }
}

/// Text in the middle of an empty area.
private struct Message: View {
    let title: String
    let text: String

    init(_ title: String, _ text: String) {
        self.title = title
        self.text = text
    }

    var body: some View {
        VStack(spacing: 6) {
            Text(title).font(.system(size: 15, weight: .semibold))
            Text(text).font(.system(size: 13)).foregroundStyle(Theme.sub).textSelection(.enabled)
        }
        .multilineTextAlignment(.center)
        .padding(32)
    }
}

/// Top of the content: what the hidden sidebar would offer, and what can be
/// done with the recording.
private struct TitleRow: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        HStack(spacing: 8) {
            if !app.showsSidebar {
                GlassGroup {
                    HStack(spacing: 8) {
                        IconButton("展开列表  ⌃⌘S", "sidebar.left") { app.showsSidebar = true }
                            .glass(.circle, interactive: true)
                        if app.recorder == .recording {
                            MiniRecorder().padding(.leading, 3).glass()
                        }
                    }
                }
                .padding(.leading, app.isFullScreen ? 0 : Metrics.trafficLights)
            }
            Spacer(minLength: 0)
            if app.page == .recordings, let recording = app.recording {
                HStack(spacing: 2) {
                    ShareMenu(id: recording.id)
                    IconButton("在 Finder 中显示", "folder") { app.reveal(recording.detail.folder) }
                    IconButton("删除", "trash") { app.askDelete(recording.id) }
                }
                .padding(.horizontal, 3)
                .glass(interactive: true)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: Metrics.titleBar)
    }
}

private struct ShareMenu: View {
    @Environment(AppModel.self) private var app
    let id: String

    var body: some View {
        Menu {
            Button("导出 Markdown…") { app.exportMarkdown(id) }
            ShareLink("分享 Markdown…", item: SharedNote(id: id, core: app.core), preview: SharePreview("Markdown"))
        } label: {
            IconLabel(symbol: "square.and.arrow.up")
        }
        .menuStyle(.button)
        .buttonStyle(QuietButton(radius: 17))
        .menuIndicator(.hidden)
        .fixedSize()
        .help("分享")
        .accessibilityLabel("分享")
    }
}

/// A recording as a Markdown file, written when it is really shared.
private struct SharedNote: Transferable {
    let id: String
    let core: AppCore

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .init(filenameExtension: "md") ?? .plainText) { note in
            guard let file = note.core.markdown(id: note.id) else { throw CocoaError(.fileNoSuchFile) }
            let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appending(path: file.name)
            try file.text.write(to: url, atomically: true, encoding: .utf8)
            return SentTransferredFile(url)
        }
    }
}

/// The questions that belong to the window.
private struct Dialogs: ViewModifier {
    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        content
            .alert(
                app.confirmation?.title ?? "",
                isPresented: Binding(
                    get: { app.confirmation != nil }, set: { if !$0 { app.confirmation = nil } }),
                presenting: app.confirmation
            ) { question in
                Button(question.action, role: .destructive) { question.run() }
                Button("取消", role: .cancel) {}
            } message: {
                Text($0.message)
            }
    }
}

/// Shown when an input stays silent: most likely a missing permission.
private struct SilentBanner: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    let warning: SilentWarning

    var body: some View {
        HStack(spacing: 12) {
            Text(warning.text)
                .font(.system(size: 13))
                .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                if let url = URL(string: warning.settingsUrl) { openURL(url) }
            } label: {
                Text("打开系统设置").font(.system(size: 13)).padding(.horizontal, 12).frame(height: 32)
            }
            .buttonStyle(FilledButton())
            IconButton("关闭", "xmark") { app.core.dismissSilentWarning() }
        }
        .padding(.leading, 20)
        .padding(.trailing, 10)
        .padding(.vertical, 10)
        .rounded(Theme.warn, 18)
        .contentColumn()
        .padding(.bottom, 8)
    }
}

/// Short messages at the bottom, some with a way back.
private struct Toasts: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(spacing: 8) {
            ForEach(app.notices) { notice in
                HStack(alignment: .firstTextBaseline, spacing: 16) {
                    Text(notice.text).textSelection(.enabled)
                    Button(notice.action?.title ?? "知道了") {
                        app.dismiss(notice)
                        notice.action?.run()
                    }
                    .buttonStyle(.plain)
                    .fontWeight(.semibold)
                    .foregroundStyle(Theme.blue)
                    .fixedSize()
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 11)
                .glass(.rect(cornerRadius: 20))
                .frame(maxWidth: 560)
                .transition(.opacity)
            }
        }
        .padding(.horizontal, 24)
        .animation(.easeOut(duration: 0.15), value: app.notices)
    }
}

/// Makes the window's title bar an empty, 52 pt high strip on top of the
/// content, with the traffic lights centered in it.
private struct WindowSetup: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { SetupView() }
    func updateNSView(_ view: NSView, context: Context) {}

    private final class SetupView: NSView {
        override func viewDidMoveToWindow() {
            guard let window else { return }
            window.styleMask.insert(.fullSizeContentView)
            window.titleVisibility = .hidden
            window.titlebarAppearsTransparent = true
            window.titlebarSeparatorStyle = .none
            window.toolbarStyle = .unified
            window.toolbar = NSToolbar(identifier: "empty")
            window.backgroundColor = NSColor(Theme.bg)
        }
    }
}
