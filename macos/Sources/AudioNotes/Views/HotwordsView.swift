import AudioNotesCore
import SwiftUI

struct HotwordsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        @Bindable var editor = app.hotwordsEditor
        let check = app.core.checkHotwords(text: editor.text)
        VStack(alignment: .leading, spacing: 12) {
            Text("热词").font(.title.bold())
            Text("语音识别时会优先识别这些词，例如人名、项目名、专有名词。一行一个，每个最多 50 个字符，最多 5000 个；保存时自动去掉空行和重复项。所有 Mac 共用。")
                .foregroundStyle(.secondary)
            TextEditor(text: $editor.text)
                .font(.body)
                .scrollContentBackground(.hidden)
                .padding(8)
                .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 10))
            HStack(spacing: 12) {
                Text("\(check.count) 个热词").fontWeight(.medium)
                if let error = check.error {
                    Text(error).foregroundStyle(.red)
                } else if editor.isDirty {
                    Text("有未保存的修改").foregroundStyle(.orange)
                } else {
                    Text("已保存").foregroundStyle(.secondary)
                }
                Spacer()
                Button("保存  ⌘S") { editor.save(in: app) }
                    .buttonStyle(.borderedProminent)
                    .disabled(!editor.isDirty || check.error != nil)
            }
        }
        .frame(maxWidth: 600)
        .padding(.horizontal, 40)
        .padding(.top, 8)
        .padding(.bottom, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
