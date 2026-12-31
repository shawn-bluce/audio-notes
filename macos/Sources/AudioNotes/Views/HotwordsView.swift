import AudioNotesCore
import SwiftUI

/// The words recognition should prefer: find, add and delete one by one, or
/// edit all as text.
struct HotwordsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("人名、项目名、专有名词加在这里，识别时会优先用这些写法。所有 Mac 共用。").foregroundStyle(Theme.sub)
            if app.hotwordsText == nil { WordChips(words: app.hotwords) } else { BulkEditor() }
        }
        .disabled(app.libraryState != .ready)
    }
}

private struct WordChips: View {
    @Environment(AppModel.self) private var app
    /// Not shown directly: a change makes the view look them up again.
    let words: [String]

    var body: some View {
        @Bindable var app = app
        let lookup = app.core.hotwordLookup(query: app.hotwordQuery)
        AddField("查找，或输入新词按回车添加", text: $app.hotwordQuery, canAdd: lookup.canAdd) {
            app.addHotwords(app.hotwordQuery)
        }
        HStack {
            Text(lookup.info)
            Spacer()
            Button {
                app.editHotwords()
            } label: {
                Text("批量编辑").padding(.horizontal, 10).frame(height: 32)
            }
            .buttonStyle(QuietButton(radius: 16))
        }
        .font(.system(size: 13))
        .foregroundStyle(Theme.sub)
        FlowLayout(spacing: 8) {
            ForEach(lookup.matches, id: \.self) { word in
                ListChip(text: word, isExact: word.lowercased() == app.hotwordQuery.lowercased()) {
                    app.removeHotword(word)
                }
            }
        }
    }
}

/// Finds something in a list, or adds it.
struct AddField: View {
    let prompt: String
    @Binding var text: String
    let canAdd: Bool
    let add: () -> Void
    @FocusState private var isFocused: Bool

    init(_ prompt: String, text: Binding<String>, canAdd: Bool, add: @escaping () -> Void) {
        self.prompt = prompt
        _text = text
        self.canAdd = canAdd
        self.add = add
    }

    var body: some View {
        HStack(spacing: 8) {
            PlainField(prompt, text: $text)
                .font(.system(size: 15))
                .focused($isFocused)
                .onSubmit {
                    if canAdd { add() }
                    isFocused = true
                }
                .onExitCommand { text = "" }
                .padding(.horizontal, 16)
                .frame(height: 44)
                .rounded(Theme.fill, 22)
            Button(action: add) {
                Text("添加")
                    .fontWeight(.semibold)
                    .foregroundStyle(canAdd ? .white : Theme.sub)
                    .padding(.horizontal, 22)
                    .frame(height: 44)
            }
            .buttonStyle(FilledButton(color: canAdd ? Theme.btn : Theme.fill, radius: 22))
            .allowsHitTesting(canAdd)
        }
        .onAppear { isFocused = true }
    }
}

/// One of a list, which can be deleted unless `remove` is nil.
struct ListChip: View {
    let text: String
    var note: String?
    let isExact: Bool
    let remove: (() -> Void)?
    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 8) {
            Text(text)
            if let note { Text(note).font(.system(size: 12)).foregroundStyle(Theme.sub) }
        }
        .lineLimit(1)
        .padding(.horizontal, 14)
        .frame(height: 34)
        .rounded(isExact ? Theme.fill2 : Theme.fill, 17)
        .overlay(alignment: .trailing) {
            if isHovered, let remove {
                Button("删除 \(text)", systemImage: "xmark", action: remove)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .font(.system(size: 10, weight: .medium))
                    .frame(width: 30, height: 34)
                    .contentShape(.rect)
                    .rounded(Theme.fill2, 17)
                    .help("删除 \(text)")
            }
        }
        .onHover { isHovered = $0 }
        .contextMenu { if let remove { Button("删除", action: remove) } }
        .accessibilityAction(named: "删除") { remove?() }
    }
}

private struct BulkEditor: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let text = Binding(get: { app.hotwordsText ?? "" }, set: { app.hotwordsText = $0 })
        let check = app.core.checkHotwords(text: text.wrappedValue)
        VStack(alignment: .leading, spacing: 12) {
            TextEditor(text: text)
                .font(.system(size: 14))
                .lineSpacing(7)
                .autocorrectionDisabled()
                .scrollContentBackground(.hidden)
                .scrollIndicators(.never)
                .padding(.horizontal, 15)
                .padding(.vertical, 16)
                .frame(height: 400)
                .rounded(Theme.fill, 18)
                .accessibilityLabel("批量编辑热词，一行一个")
            HStack(spacing: 8) {
                Text(check.error ?? "一行一个，空行和重复的会自动去掉")
                    .font(.system(size: 13))
                    .foregroundStyle(check.error == nil ? Theme.sub : Theme.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                    app.hotwordsText = nil
                } label: {
                    Text("取消").padding(.horizontal, 18).frame(height: 40)
                }
                .buttonStyle(FilledButton(radius: 20))
                .keyboardShortcut(.cancelAction)
                Button {
                    app.saveHotwords()
                } label: {
                    PrimaryLabel("保存", height: 40)
                }
                .buttonStyle(ProminentButton())
                .keyboardShortcut("s")
                .disabled(check.error != nil)
            }
        }
    }
}
