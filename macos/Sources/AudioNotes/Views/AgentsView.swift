import AudioNotesCore
import SwiftUI

/// How to connect AI tools to the MCP server, with everything to copy.
struct AgentsView: View {
    @Environment(AppModel.self) private var app
    private let guides = agentGuides()

    var body: some View {
        let selected = guides.first { $0.id == app.agent } ?? guides[0]
        VStack(alignment: .leading, spacing: 28) {
            Text("接入后，AI 工具可以查询你的录音、总结和转写。直接问就行，例如“上周的预算会定了什么”。")
                .foregroundStyle(Theme.sub)

            VStack(alignment: .leading, spacing: 16) {
                FlowLayout(spacing: 8) {
                    ForEach(guides, id: \.id) { guide in
                        AgentChip(name: guide.name, isOn: guide.id == selected.id) { app.agent = guide.id }
                    }
                }
                Card("接入 \(selected.name)") {
                    ForEach(Array(selected.steps.enumerated()), id: \.offset) { index, step in
                        StepRow(number: index + 1, step: step)
                    }
                }
            }

            Card("说明") {
                Row("只能查询", "AI 工具不能修改录音，也不能开始识别或总结。AudioNotes 不用开着。") {}
                Row("读到的内容会发给模型", "总结和转写会发给这个工具使用的模型，只接入你信任的工具。") {}
                Row("可能会询问权限", "macOS 可能会问是否允许那个工具（或终端）访问 iCloud 云盘，需要允许。") {}
                Row("接入或更新后要重新打开", "已经打开的 AI 工具或会话，重新打开后才会用上新的设置和版本。") {}
            }
        }
    }
}

private struct AgentChip: View {
    let name: String
    let isOn: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(name)
                .foregroundStyle(isOn ? .white : Theme.fg)
                .padding(.horizontal, 14)
                .frame(height: 34)
        }
        .buttonStyle(FilledButton(color: isOn ? Theme.btn : Theme.fill))
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

private struct StepRow: View {
    @Environment(AppModel.self) private var app
    let number: Int
    let step: GuideStep

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text("\(number)").monospacedDigit().foregroundStyle(Theme.sub)
            VStack(alignment: .leading, spacing: 10) {
                Text(step.text).textSelection(.enabled)
                if let snippet = step.snippet {
                    HStack(alignment: .top, spacing: 12) {
                        Text(snippet.text)
                            .font(.system(size: 12, design: .monospaced))
                            .lineSpacing(3)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.vertical, 9)
                        SmallButton("复制") { app.copy(snippet.text, what: snippet.kind) }
                            .accessibilityLabel("复制\(snippet.kind)")
                    }
                    .padding(EdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 8))
                    .rounded(Theme.fill2, 14)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, 12)
    }
}
