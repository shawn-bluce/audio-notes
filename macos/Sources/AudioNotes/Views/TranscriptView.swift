import AudioNotesCore
import SwiftUI

/// Speakers and sentences. Expands into the lazy stack of `DetailView`.
struct TranscriptView: View {
    let model: RecordingModel

    var body: some View {
        if model.sentences.isEmpty {
            Placeholder(model.detail.transcript == nil ? model.detail.transcriptPlaceholder : "没有识别到语音")
        } else {
            VStack(alignment: .leading, spacing: 12) {
                FlowLayout(spacing: 8) {
                    ForEach(model.speakers, id: \.id) { SpeakerChip(model: model, speaker: $0) }
                    if model.detail.canEdit, model.detail.transcript?.speakersUntouched() == false {
                        Button("全部还原") { model.askResetSpeakers() }
                            .buttonStyle(.borderless)
                            .font(.caption)
                    }
                }
                Text(
                    model.detail.canEdit
                        ? "点说话人只看 TA 的话；点句子从该处播放，悬停后点笔修改。右键说话人或点箭头可重命名、标记“我”，重名即合并。"
                        : "点说话人可以只看 TA 的话、一句句听；点句子从该处播放。"
                )
                .font(.caption)
                .foregroundStyle(.tertiary)
            }
            .padding(.bottom, 12)
            ForEach(Array(model.sentences.enumerated()), id: \.element.index) { position, sentence in
                SentenceRow(model: model, position: position, sentence: sentence)
            }
        }
    }
}

private struct SpeakerChip: View {
    let model: RecordingModel
    let speaker: SpeakerInfo

    private var isFocused: Bool { model.focusedSpeaker == speaker.id }
    private var color: Color { .speaker(speaker.colorIndex) }

    var body: some View {
        if let edit = model.speakerEdit, edit.speaker == speaker.id {
            InlineEditor(
                prompt: "说话人的名字", initial: edit.text, save: model.saveSpeakerName,
                cancel: model.cancelSpeakerEdit
            )
            .frame(width: 290)
        } else if model.detail.canEdit {
            chip.contextMenu { menu }
        } else {
            chip
        }
    }

    private var chip: some View {
        HStack(spacing: 2) {
            Button {
                model.toggleFocus(speaker.id)
            } label: {
                HStack(spacing: 6) {
                    Circle().fill(color).frame(width: 8, height: 8)
                    Text(speaker.label).fontWeight(.medium)
                    if speaker.merged > 0 {
                        Text("+\(speaker.merged)").font(.caption).foregroundStyle(.tertiary)
                    }
                }
                .padding(.leading, 10)
                .padding(.trailing, model.detail.canEdit ? 2 : 12)
                .frame(height: 26)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help(help)
            if model.detail.canEdit {
                Menu {
                    menu
                } label: {
                    Image(systemName: "chevron.down").imageScale(.small)
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .foregroundStyle(.secondary)
                .fixedSize()
                .padding(.trailing, 9)
                .accessibilityLabel("\(speaker.label)的操作")
            }
        }
        .background(
            isFocused ? AnyShapeStyle(color.opacity(0.16)) : AnyShapeStyle(.quaternary.opacity(0.6)), in: .capsule
        )
        .overlay { if isFocused { Capsule().strokeBorder(color) } }
    }

    private var help: String {
        if isFocused { return "取消突出" }
        return speaker.merged > 0
            ? "突出 TA 的话（已合并 \(speaker.merged) 位说话人）" : "突出 TA 的话，可以一句一句地听"
    }

    @ViewBuilder private var menu: some View {
        if speaker.merged > 0 { Section("已合并 \(speaker.merged) 位说话人") { nameItems } } else { nameItems }
        Divider()
        Button("还原成识别结果") { model.resetSpeaker(speaker.id) }.disabled(!speaker.marked)
    }

    @ViewBuilder private var nameItems: some View {
        Button("重命名…", systemImage: "pencil") { model.editSpeaker(speaker) }
        Toggle("这是我", isOn: Binding(get: { speaker.isMe }, set: { _ in model.toggleMe(speaker.id) }))
    }
}

private struct SentenceRow: View {
    @Environment(AppModel.self) private var app
    let model: RecordingModel
    let position: Int
    let sentence: SentenceInfo
    @State private var isHovered = false

    private var isActive: Bool { model.activeSentence == position }
    private var isDimmed: Bool { model.focusedSpeaker.map { $0 != sentence.speaker } ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if sentence.turnStart, !sentence.label.isEmpty {
                Button(sentence.label) { model.toggleFocus(sentence.speaker) }
                    .buttonStyle(.plain)
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(Color.speaker(sentence.colorIndex))
                    .padding(.leading, 64)
                    .padding(.top, position > 0 ? 14 : 0)
            }
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(sentence.time)
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(isActive ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.tertiary))
                    .frame(width: 52, alignment: .leading)
                if let edit = model.sentenceEdit, edit.index == sentence.index {
                    InlineEditor(
                        prompt: "留空会删除这句话", initial: edit.text, save: model.saveSentence,
                        cancel: model.cancelSentenceEdit)
                } else {
                    text
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
            .background(background, in: .rect(cornerRadius: 8))
            .padding(.horizontal, -12)
            .onHover { isHovered = $0 }
        }
        .opacity(isDimmed ? 0.35 : 1)
    }

    private var background: AnyShapeStyle {
        if isActive { return AnyShapeStyle(Color.accentColor.opacity(0.14)) }
        return isHovered ? AnyShapeStyle(.quaternary.opacity(0.4)) : AnyShapeStyle(.clear)
    }

    private var text: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(sentence.text)
                .font(.system(size: 15))
                .italic(sentence.edited)
                .lineSpacing(5)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(.rect)
                .onTapGesture { model.play(from: sentence) }
                .accessibilityAddTraits(.isButton)
            if model.detail.canEdit {
                Button("修改这句", systemImage: "pencil") { model.editSentence(sentence) }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .opacity(isHovered ? 1 : 0)
            }
        }
        .contextMenu {
            Button("从这里播放", systemImage: "play") { model.play(from: sentence) }
            Button("复制这句", systemImage: "doc.on.doc") { app.copy(sentence.text, what: "这句话") }
            if model.detail.canEdit {
                Button("修改…", systemImage: "pencil") { model.editSentence(sentence) }
            }
        }
    }
}

/// A focused text field with save and cancel (also Return and Escape).
private struct InlineEditor: View {
    let prompt: String
    let save: (String) -> Void
    let cancel: () -> Void
    @State private var text: String
    @FocusState private var isFocused: Bool

    init(prompt: String, initial: String, save: @escaping (String) -> Void, cancel: @escaping () -> Void) {
        self.prompt = prompt
        self.save = save
        self.cancel = cancel
        _text = State(initialValue: initial)
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            TextField(prompt, text: $text, axis: .vertical)
                .textFieldStyle(.roundedBorder)
                .focused($isFocused)
                .onSubmit { save(text) }
                .onExitCommand(perform: cancel)
                .onAppear { isFocused = true }
            Button("保存") { save(text) }.buttonStyle(.borderedProminent)
            Button("取消", action: cancel)
        }
        .controlSize(.small)
    }
}
