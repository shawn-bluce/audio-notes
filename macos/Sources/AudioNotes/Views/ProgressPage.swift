import AudioNotesCore
import SwiftUI

/// A recording without a summary: 录音 → 识别 → 总结, and the button for the
/// rest of the way.
struct ProgressPage: View {
    @Environment(AppModel.self) private var app
    @Bindable var model: RecordingModel
    @State private var showsContext = false

    private var progress: ProgressInfo { model.detail.progress }

    var body: some View {
        VStack(alignment: .leading, spacing: 40) {
            HStack(alignment: .top, spacing: 0) {
                ForEach(Array(progress.steps.enumerated()), id: \.offset) { i, step in
                    StepView(step: step, symbol: ["mic", "waveform", "text.alignleft"][i], isLast: i == 2)
                }
            }
            .accessibilityLabel("处理进度")
            VStack(alignment: .leading, spacing: 16) {
                if progress.busy {
                    Text("可以先去看别的，完成后标题会自动生成。").font(.system(size: 13)).foregroundStyle(Theme.sub)
                } else {
                    start
                }
                if let note = progress.note {
                    Text(note)
                        .font(.system(size: 13))
                        .foregroundStyle(progress.noteIsError ? Theme.red : Theme.sub)
                        .textSelection(.enabled)
                }
            }
        }
    }

    private var start: some View {
        // Side by side when there is room.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 16) {
                options
                Spacer(minLength: 0)
                button
            }
            VStack(alignment: .leading, spacing: 16) {
                options
                button
            }
        }
    }

    @ViewBuilder private var options: some View {
        if progress.next != .recognize {
            HStack(spacing: 12) {
                Text("总结模板").font(.system(size: 13)).foregroundStyle(Theme.sub)
                TemplatePicker(selection: $model.template)
                TextButton(model.context.isEmpty ? "补充背景" : "已补充背景") { showsContext = true }
                    .popover(isPresented: $showsContext, arrowEdge: .bottom) {
                        VStack(alignment: .leading, spacing: 10) { ContextField(text: $model.context) }
                            .padding(16)
                            .frame(width: 400)
                            .popoverStyle()
                    }
            }
            .fixedSize()
        }
    }

    private var button: some View {
        Button {
            app.runNext(model)
        } label: {
            PrimaryLabel(progress.button)
        }
        .buttonStyle(ProminentButton())
        .disabled(!progress.buttonEnabled)
        .fixedSize()
    }
}

private struct StepView: View {
    let step: StepInfo
    let symbol: String
    let isLast: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: icon)
                    .font(.system(size: 16, weight: step.look == .done ? .semibold : .regular))
                    .foregroundStyle(foreground)
                    .frame(width: 44, height: 44)
                    .background(step.look == .done ? Theme.btn : Theme.fill, in: .circle)
                    .background { if step.look == .current { Pulse() } }
                if !isLast {
                    Capsule().fill(step.look == .done ? Theme.btn : Theme.fill2).frame(height: 2).padding(.trailing, 12)
                }
            }
            Text(step.name).font(.system(size: 15, weight: .semibold)).padding(.top, 12)
            Text(step.state)
                .font(.system(size: 13))
                .foregroundStyle(step.look == .done ? Theme.sub : foreground)
                .fixedSize()
                .padding(.top, 4)
        }
        // The last one is as wide as its circle; its text may be wider.
        .frame(width: isLast ? 44 : nil, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private var icon: String {
        switch step.look {
        case .done: "checkmark"
        case .failed: "exclamationmark"
        case .current, .waiting: symbol
        }
    }

    private var foreground: Color {
        switch step.look {
        case .done: .white
        case .current: Theme.blue
        case .waiting: Theme.sub
        case .failed: Theme.red
        }
    }
}

/// A slowly breathing ring around the current step.
private struct Pulse: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if reduceMotion {
            ring(wide: false)
        } else {
            PhaseAnimator([false, true]) {
                ring(wide: $0)
            } animation: { _ in
                .easeInOut(duration: 0.8)
            }
        }
    }

    private func ring(wide: Bool) -> some View {
        Circle().fill(wide ? Theme.fill2 : Theme.btn).padding(wide ? -5 : -2)
    }
}

/// The four kinds of summaries.
struct TemplatePicker: View {
    @Binding var selection: String

    var body: some View {
        Segments(
            items: summaryTemplates().map { ($0.id, $0.name) }, selection: $selection, width: nil, size: 13)
    }
}

/// The background note for the AI.
struct ContextField: View {
    @Binding var text: String
    @FocusState private var isFocused: Bool
    private let limit = Int(maxSummaryContext())

    var body: some View {
        Text("背景说明，可以不填。写下场合、参与者、项目和术语，帮助 AI 理解语境、纠正人名。")
            .font(.system(size: 13))
            .foregroundStyle(Theme.sub)
            .fixedSize(horizontal: false, vertical: true)
        TextEditor(text: $text)
            .font(.system(size: 14))
            .focused($isFocused)
            .scrollContentBackground(.hidden)
            .scrollIndicators(.never)
            .padding(8)
            .rounded(Theme.lift, 12)
            .overlay(alignment: .topLeading) {
                if text.isEmpty {
                    Text("例如：产品周会，讨论鲲穹项目的 Q4 预算。参与者：老张（产品）、小李（研发）")
                        .foregroundStyle(Theme.sub)
                        .padding(.leading, 13)
                        .padding(.top, 8)
                        .allowsHitTesting(false)
                }
            }
            .frame(height: 120)
            .onAppear { isFocused = true }
        if length > limit {
            Text("最多 \(limit) 个字，现在有 \(length) 个").font(.system(size: 13)).foregroundStyle(Theme.red)
        }
    }

    /// Counted like the library does: Unicode scalars.
    private var length: Int { text.unicodeScalars.count }
}

/// Asked before a summary is written again: what to redo, and how.
struct SummaryOptions: View {
    @Environment(AppModel.self) private var app
    @Bindable var model: RecordingModel
    @State private var error: String?
    @State private var isStarting = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Segments(
                items: [(false, "只重跑总结"), (true, "全部重跑")], selection: $model.rerunsAll, width: nil, size: 13)
            Text(
                model.rerunsAll
                    ? "重新识别，再重新总结。识别成功后替换转写、校对（说话人名字、“我”的标记、逐句修改）和总结。"
                    : "转写和校对不变，成功后替换现在的总结。"
            )
            .font(.system(size: 13))
            .foregroundStyle(Theme.sub)
            .fixedSize(horizontal: false, vertical: true)
            TemplatePicker(selection: $model.template).padding(.top, 8)
            Text(summaryTemplates().first { $0.id == model.template }?.description ?? "")
                .font(.system(size: 13))
                .foregroundStyle(Theme.sub)
                .fixedSize(horizontal: false, vertical: true)
            ContextField(text: $model.context)
            if let error { Text(error).font(.system(size: 13)).foregroundStyle(Theme.red) }
            HStack {
                Text("失败时保留原来的").font(.system(size: 13)).foregroundStyle(Theme.sub)
                Spacer()
                Button(action: submit) { PrimaryLabel(model.rerunsAll ? "全部重跑" : "重跑总结") }
                    .buttonStyle(ProminentButton())
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(isStarting)
            }
        }
        .padding(16)
        .frame(width: 420)
        .popoverStyle()
    }

    private func submit() {
        isStarting = true
        Task {
            error = await app.summarize(
                model.id, context: model.context, template: model.template, all: model.rerunsAll)
            isStarting = false
            if error == nil { model.showsSummaryOptions = false }
        }
    }
}
