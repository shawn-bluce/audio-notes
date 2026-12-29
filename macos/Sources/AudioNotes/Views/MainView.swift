import AudioNotesCore
import SwiftUI

/// The main window: recordings (or search results) on the left; the selected
/// recording, hotwords or settings on the right.
struct MainView: View {
    @Environment(AppModel.self) private var app
    @State private var isDropTarget = false

    var body: some View {
        NavigationSplitView {
            Sidebar()
                .navigationSplitViewColumnWidth(min: 250, ideal: 288, max: 420)
        } detail: {
            content
                .frame(minWidth: 460, maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(nsColor: .textBackgroundColor))
                .safeAreaInset(edge: .top, spacing: 0) {
                    if let warning = app.silentWarning { SilentBanner(warning: warning) }
                }
        }
        .frame(minWidth: 780, minHeight: 480)
        .overlay(alignment: .topTrailing) { NoticeStack() }
        .dropDestination(for: URL.self) { urls, _ in
            app.importFiles(urls)
            return true
        } isTargeted: {
            isDropTarget = $0
        }
        .overlay {
            if isDropTarget {
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(Color.accentColor, lineWidth: 3)
                    .background(Color.accentColor.opacity(0.08))
                    .allowsHitTesting(false)
                    .ignoresSafeArea()
            }
        }
        .modifier(Dialogs())
    }

    @ViewBuilder private var content: some View {
        if case .failed(let reason) = app.libraryState, app.page != .settings {
            ContentUnavailableView(
                "无法打开资料库", systemImage: "exclamationmark.triangle", description: Text(reason))
        } else {
            switch app.page {
            case .hotwords: HotwordsView()
            case .settings: SettingsView()
            case .recordings:
                if let recording = app.recording {
                    DetailView(model: recording).id(recording.id)
                } else {
                    ContentUnavailableView(
                        "选择一条录音", systemImage: "waveform", description: Text("也可以把音频文件拖进窗口导入"))
                }
            }
        }
    }
}

/// The questions and sheets that belong to the window.
private struct Dialogs: ViewModifier {
    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        @Bindable var app = app
        content
            .sheet(item: $app.summaryDialog) { SummarySheet(dialog: $0) }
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
            .alert("热词有未保存的修改", isPresented: $app.leavingHotwordsFor.isPresent()) {
                Button("放弃修改并离开", role: .destructive) { app.leaveHotwords() }
                Button("留在这里", role: .cancel) { app.leavingHotwordsFor = nil }
            } message: {
                Text("离开后修改会丢失。")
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
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            Text(warning.text)
                .font(.callout)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button("打开系统设置") {
                if let url = URL(string: warning.settingsUrl) { openURL(url) }
            }
            Button("关闭", systemImage: "xmark") { app.core.dismissSilentWarning() }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Color.orange.opacity(0.14), in: .rect(cornerRadius: 10))
        .background(.background, in: .rect(cornerRadius: 10))
        .padding(.horizontal, 24)
        .padding(.vertical, 8)
    }
}

/// Short messages in the corner of the window.
private struct NoticeStack: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            ForEach(app.notices) { notice in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    icon(notice.kind)
                    Text(notice.text)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("关闭", systemImage: "xmark") { app.dismiss(notice) }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                }
                .font(.callout)
                .padding(12)
                .background(.regularMaterial, in: .rect(cornerRadius: 10))
                .shadow(color: .black.opacity(0.18), radius: 8, y: 2)
                .frame(maxWidth: 380, alignment: .trailing)
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }
        }
        .padding(16)
        .animation(.default, value: app.notices)
    }

    private func icon(_ kind: NoticeKind) -> some View {
        switch kind {
        case .info: Image(systemName: "info.circle.fill").foregroundStyle(Color.accentColor)
        case .success: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        case .error: Image(systemName: "exclamationmark.octagon.fill").foregroundStyle(.red)
        }
    }
}
