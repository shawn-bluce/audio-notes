import AudioNotesCore
import SwiftUI

/// The settings and, next to them, the hotwords, the people and how to connect AI tools.
/// Everything is saved at once.
struct SettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                Text("设置").font(.system(size: 26, weight: .bold)).frame(height: 36).accessibilityAddTraits(.isHeader)
                Segments(
                    items: [(Page.settings, "通用"), (.hotwords, "热词"), (.people, "参会人"), (.ai, "AI")],
                    selection: Binding(get: { app.page }, set: { app.show($0) }))
                switch app.page {
                case .hotwords: HotwordsView()
                case .people: PeopleView()
                case .ai: AgentsView()
                default: GeneralSettings()
                }
            }
            .contentColumn()
            .padding(.top, 8)
            .padding(.bottom, 48)
            .overlayScroller()
        }
    }
}

private struct GeneralSettings: View {
    @Environment(AppModel.self) private var app
    @Environment(Notifier.self) private var notifier

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            Card("自动化") {
                Row("保存或导入后自动语音识别", "只在保存或导入的那台 Mac 上执行") {
                    toggle("自动语音识别", \.autoTranscribe) { try $0.setAutoTranscribe(on: $1) }
                }
                Row("识别完成后自动 AI 总结") {
                    toggle("自动总结", \.autoSummarize) { try $0.setAutoSummarize(on: $1) }
                }
            }
            .disabled(app.libraryState != .ready)

            Card("AI 总结") {
                Row("默认模板", "没有单独选过模板的录音都用它") {
                    Choice(
                        title: "默认模板", items: summaryTemplates().map { ($0.id, $0.name) },
                        selection: app.setting(\.defaultTemplate) { try $0.setDefaultTemplate(template: $1) })
                }
                Row("推理强度") {
                    Choice(
                        title: "推理强度", items: efforts().map { ($0, $0) },
                        selection: app.setting(\.effort) { try $0.setEffort(effort: $1) })
                }
                Row("模型") { ModelField() }
            }
            .disabled(app.libraryState != .ready)

            Card("API Key，只存在这台 Mac 上") {
                KeyRow(kind: .asr, name: "豆包语音识别")
                KeyRow(kind: .deepSeek, name: "DeepSeek")
            }

            Card("这台 Mac") {
                Row("处理完成时通知", notificationNote) {
                    if notifier.status == .authorized || notifier.status == .denied {
                        SmallButton("打开系统设置") { notifier.openSystemSettings() }
                    }
                }
                Row("资料库", libraryPlace) {
                    if let path = app.core.libraryPath() {
                        SmallButton("在 Finder 中显示") { app.reveal(path) }
                    }
                }
                Row("日志", (app.core.logPath() as NSString).abbreviatingWithTildeInPath) {
                    SmallButton("打开") { app.reveal(app.core.logPath()) }
                }
                Row("版本") {
                    Text(app.core.version()).foregroundStyle(Theme.sub).textSelection(.enabled)
                }
                Row("本机名称") { Text(app.core.deviceName() ?? "未知").foregroundStyle(Theme.sub) }
            }
        }
    }

    /// A switch that makes the app work (and notify) by itself.
    private func toggle(
        _ title: String, _ path: WritableKeyPath<SettingsInfo, Bool>,
        _ save: @escaping @Sendable (AppCore, Bool) throws -> Void
    ) -> some View {
        let setting = app.setting(path, save)
        return Toggle(
            title,
            isOn: Binding(
                get: { setting.wrappedValue },
                set: {
                    if $0 { notifier.ensureAuthorized() }
                    setting.wrappedValue = $0
                })
        )
        .toggleStyle(SwitchStyle())
    }

    private var notificationNote: String {
        switch notifier.status {
        case .authorized: "已允许"
        case .denied: "没有允许，需要在系统设置里打开"
        case .notDetermined: "第一次开始识别或总结时会询问"
        case .unknown: "读取中…"
        case .unsupported: "开发版没有应用标识，系统不允许它发送通知"
        }
    }

    /// iCloud's folder has an unreadable path; everything else is shown as is.
    private var libraryPlace: String {
        guard let path = app.core.libraryPath() else { return "不可用" }
        guard let range = path.range(of: "/com~apple~CloudDocs/") else { return path }
        return "iCloud 云盘 / " + path[range.upperBound...].replacing("/", with: " / ")
    }
}

/// A titled group of rows.
struct Card<Content: View>: View {
    let title: String
    let content: Content

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Theme.sub)
                .accessibilityAddTraits(.isHeader)
            VStack(spacing: 0) { content }
                .padding(.horizontal, 20)
                .padding(.vertical, 6)
                .rounded(Theme.fill, 18)
        }
    }
}

struct Row<Control: View>: View {
    let title: String
    let note: String?
    let control: Control

    init(_ title: String, _ note: String? = nil, @ViewBuilder control: () -> Control) {
        self.title = title
        self.note = note
        self.control = control()
    }

    var body: some View {
        HStack(spacing: 24) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                if let note {
                    Text(note).font(.system(size: 13)).foregroundStyle(Theme.sub).textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control
        }
        .padding(.vertical, 8)
        .frame(minHeight: 52)
    }
}

struct SmallButton: View {
    let title: String
    let action: () -> Void

    init(_ title: String, action: @escaping () -> Void) {
        self.title = title
        self.action = action
    }

    var body: some View {
        Button(action: action) { Text(title).padding(.horizontal, 14).frame(height: 34).fixedSize() }
            .buttonStyle(FilledButton())
    }
}

/// A pop-up menu that looks like the other controls.
private struct Choice: View {
    let title: String
    let items: [(id: String, name: String)]
    @Binding var selection: String

    var body: some View {
        Menu {
            Picker(title, selection: $selection) {
                ForEach(items, id: \.id) { Text($0.name).tag($0.id) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            HStack {
                Text(items.first { $0.id == selection }?.name ?? selection)
                Spacer(minLength: 0)
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .medium))
            }
            .padding(.horizontal, 14)
            .frame(width: 120, height: 34)
        }
        .menuStyle(.button)
        .buttonStyle(FilledButton())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(title)
        .accessibilityValue(selection)
    }
}

private struct KeyRow: View {
    @Environment(AppModel.self) private var app
    let kind: KeyKind
    let name: String
    @State private var isSaved = false
    /// The new key while it is being typed.
    @State private var draft: String?
    @FocusState private var isFocused: Bool

    var body: some View {
        Row(name, isSaved ? "已保存" : "还没有填写") {
            if draft != nil {
                SecureField(name, text: Binding(get: { draft ?? "" }, set: { draft = $0 }), prompt: Text("粘贴新的 Key"))
                    .labelsHidden()
                    .textFieldStyle(.plain)
                    .focused($isFocused)
                    .onAppear { isFocused = true }
                    .onSubmit(save)
                    .onExitCommand { draft = nil }
                    .padding(.horizontal, 12)
                    .frame(width: 220, height: 34)
                    .rounded(Theme.fill2, 17)
                if draft?.isEmpty == false {
                    SmallButton("保存", action: save)
                } else if isSaved {
                    SmallButton("清除") { store("") }
                }
                SmallButton("取消") { draft = nil }
            } else {
                SmallButton(isSaved ? "更换" : "填写") { draft = "" }
            }
        }
        .onAppear(perform: load)
        // The keys are read before the library opens.
        .onChange(of: app.libraryState, load)
    }

    private func load() { isSaved = app.core.hasApiKey(kind: kind) }

    private func save() {
        if let draft, !draft.isEmpty { store(draft) }
    }

    private func store(_ value: String) {
        Task { [core = app.core] in
            do {
                app.show(.success, try await inOrder { try core.setApiKey(kind: kind, value: value) })
                draft = nil
                load()
                // Whether something can be started depends on the keys.
                app.reload()
            } catch {
                app.show(.error, error.reason)
            }
        }
    }
}

/// Saves on Return or when it loses focus.
private struct ModelField: View {
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @FocusState private var isFocused: Bool

    var body: some View {
        PlainField(defaultModel(), text: $text)
            .multilineTextAlignment(.trailing)
            .foregroundStyle(isFocused ? Theme.fg : Theme.sub)
            .focused($isFocused)
            .onSubmit(save)
            .onChange(of: isFocused) { if !isFocused { save() } }
            .onAppear { text = app.settings.model }
            .onDisappear(perform: save)
            .onChange(of: app.settings.model) { if !isFocused { text = app.settings.model } }
            .padding(.horizontal, isFocused ? 12 : 0)
            .frame(width: 240, height: 34)
            .rounded(isFocused ? Theme.fill2 : .clear, 17)
            .accessibilityLabel("模型")
    }

    private func save() {
        guard app.libraryState == .ready, text != app.settings.model else { return }
        app.write { [text] in try $0.setModel(model: text) }
    }
}
