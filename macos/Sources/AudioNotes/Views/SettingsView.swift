import AudioNotesCore
import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var app
    @Environment(Notifier.self) private var notifier

    var body: some View {
        // Centered, with the scroll bar still at the window's edge.
        GeometryReader { geometry in
            form.contentMargins(.horizontal, max(0, (geometry.size.width - 720) / 2), for: .scrollContent)
        }
    }

    private var form: some View {
        Form {
            Section {
                KeyRow(kind: .asr, name: "豆包语音识别 API Key")
                KeyRow(kind: .deepSeek, name: "DeepSeek API Key")
            } header: {
                Text("API Key（仅本机）")
            } footer: {
                note("Key 保存在这台 Mac 的钥匙串里，不会写进 iCloud 资料库。每台 Mac 需要各自填写。")
            }

            Section {
                Toggle("保存或导入后自动语音识别", isOn: automation(\.autoTranscribe) { try $0.setAutoTranscribe(on: $1) })
                Toggle("识别完成后自动 AI 总结", isOn: automation(\.autoSummarize) { try $0.setAutoSummarize(on: $1) })
            } header: {
                Text("自动化")
            } footer: {
                note("所有 Mac 共用这两个开关；只在保存或导入这条录音的那台 Mac 上自动执行。")
            }
            .disabled(app.libraryState != .ready)

            Section {
                ModelField()
                Picker("推理强度", selection: app.setting(\.effort) { try $0.setEffort(effort: $1) }) {
                    ForEach(efforts(), id: \.self) { Text($0) }
                }
                .pickerStyle(.segmented)
                Picker(selection: app.setting(\.defaultTemplate) { try $0.setDefaultTemplate(template: $1) }) {
                    ForEach(summaryTemplates(), id: \.id) { Text($0.name).tag($0.id) }
                } label: {
                    Text("默认模板")
                    Text("自动总结和没有选过模板的录音使用它")
                }
                .pickerStyle(.segmented)
            } header: {
                Text("AI 总结")
            } footer: {
                note("所有 Mac 共用。")
            }
            .disabled(app.libraryState != .ready)

            Section("通知（仅本机）") { notifications }

            Section("资料库") {
                LabeledContent {
                    if let path = app.core.libraryPath() {
                        Button("在 Finder 中显示") { app.reveal(path) }
                    }
                } label: {
                    Text("资料库位置")
                    Text(app.core.libraryPath() ?? "不可用").textSelection(.enabled)
                }
                LabeledContent("本机", value: app.core.deviceName() ?? "未知")
                LabeledContent {
                    Button("打开") { app.reveal(app.core.logPath()) }
                } label: {
                    Text("日志")
                    Text((app.core.logPath() as NSString).abbreviatingWithTildeInPath)
                }
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A switch that makes the app work (and notify) by itself.
    private func automation(
        _ path: WritableKeyPath<SettingsInfo, Bool>,
        _ save: @escaping @Sendable (AppCore, Bool) throws -> Void
    ) -> Binding<Bool> {
        let setting = app.setting(path, save)
        return Binding(
            get: { setting.wrappedValue },
            set: {
                if $0 { notifier.ensureAuthorized() }
                setting.wrappedValue = $0
            })
    }

    private var notifications: some View {
        LabeledContent {
            HStack {
                Badge(status.badge, status.color)
                if notifier.status == .authorized || notifier.status == .denied {
                    Button("打开系统设置") { notifier.openSystemSettings() }
                }
            }
        } label: {
            Text("处理完成时通知")
            if !status.note.isEmpty { Text(status.note) }
        }
    }

    private var status: (badge: String, color: Color, note: String) {
        switch notifier.status {
        case .authorized:
            ("已允许", .green, "语音识别和 AI 总结在这台 Mac 上完成或失败时通知你。可以在系统设置里调整样式或关闭。")
        case .denied:
            ("未允许", .orange, "通知被关闭了。想在处理完成时收到通知，请在系统设置里允许 AudioNotes 发送通知。")
        case .notDetermined:
            ("尚未询问", .secondary, "第一次开始语音识别或 AI 总结时会询问是否允许通知。")
        case .unknown:
            ("读取中…", .secondary, "")
        case .unsupported:
            ("开发版不支持", .secondary, "从终端运行的开发版没有应用标识，系统不允许它发送通知（只写入日志）。")
        }
    }
}

private struct KeyRow: View {
    @Environment(AppModel.self) private var app
    let kind: KeyKind
    let name: String
    @State private var text = ""
    @State private var saved = ""
    @State private var isRevealed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(name)
                Spacer()
                saved.isEmpty ? Badge("未填写", .secondary) : Badge("已保存在钥匙串", .green)
            }
            HStack {
                Group {
                    if isRevealed {
                        TextField(name, text: $text, prompt: Text("未填写"))
                    } else {
                        SecureField(name, text: $text, prompt: Text("未填写"))
                    }
                }
                .labelsHidden()
                .textFieldStyle(.roundedBorder)
                .onSubmit { save(text) }
                Button(isRevealed ? "隐藏" : "显示", systemImage: isRevealed ? "eye.slash" : "eye") {
                    isRevealed.toggle()
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                Button("保存") { save(text) }.buttonStyle(.borderedProminent).disabled(text == saved)
                Button("清除") { save("") }.disabled(saved.isEmpty && text.isEmpty)
            }
        }
        .padding(.vertical, 4)
        .onAppear(perform: load)
        // The keys are read from the Keychain before the library opens.
        .onChange(of: app.libraryState) { if text == saved { load() } }
    }

    private func load() {
        saved = app.core.apiKey(kind: kind)
        text = saved
    }

    private func save(_ value: String) {
        Task { [core = app.core] in
            do {
                app.show(.success, try await inOrder { try core.setApiKey(kind: kind, value: value) })
                load()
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
        TextField("DeepSeek 模型", text: $text, prompt: Text(defaultModel()))
            .focused($isFocused)
            .onSubmit(save)
            .onChange(of: isFocused) { if !isFocused { save() } }
            .onAppear { text = app.settings.model }
            .onDisappear(perform: save)
            .onChange(of: app.settings.model) { if !isFocused { text = app.settings.model } }
    }

    private func save() {
        guard app.libraryState == .ready, text != app.settings.model else { return }
        app.write { [text] in try $0.setModel(model: text) }
    }
}
