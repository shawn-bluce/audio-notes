import AudioNotesCore
import SwiftUI

/// Speakers and sentences. Expands into the lazy stack of `RecordingView`.
struct TranscriptView: View {
    let model: RecordingModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            FlowLayout(spacing: 8) {
                ForEach(model.speakers, id: \.id) { SpeakerChip(model: model, speaker: $0) }
                if model.detail.canEdit, model.detail.transcript?.speakersUntouched() == false {
                    TextButton("全部还原") { model.askResetSpeakers() }
                }
            }
            if model.focusedSpeaker != nil { FocusBar(model: model) }
            FixedWords(model: model).font(.system(size: 13)).foregroundStyle(Theme.sub)
        }
        .padding(.bottom, 6)
        ForEach(model.shownSentences, id: \.sentence.index) { shown in
            SentenceRow(model: model, shown: shown)
        }
    }
}

private struct SpeakerChip: View {
    @Bindable var model: RecordingModel
    let speaker: SpeakerInfo

    private var isOn: Bool { model.focusedSpeaker == speaker.id }

    var body: some View {
        HStack(spacing: 0) {
            Button {
                model.toggleFocus(speaker.id)
            } label: {
                HStack(spacing: 8) {
                    Circle().fill(Theme.speaker(speaker.colorIndex)).frame(width: 8, height: 8)
                    Text(speaker.label)
                    if speaker.merged > 0 { Text("+\(speaker.merged)").foregroundStyle(Theme.sub) }
                }
                .padding(.leading, 14)
                .padding(.trailing, model.detail.canEdit ? 4 : 14)
                .frame(height: 34)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help(isOn ? "显示所有人说的" : "只看 TA 说的")
            .accessibilityAddTraits(isOn ? .isSelected : [])
            if model.detail.canEdit {
                Button("修改 \(speaker.label)", systemImage: "chevron.down") { model.editSpeaker(speaker) }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .font(.system(size: 10, weight: .medium))
                    .frame(width: 34, height: 34)
                    .contentShape(.rect)
                    .speakerEditor(model, speaker, at: nil)
            }
        }
        .rounded(isOn ? Theme.fill2 : Theme.fill, 17)
        .onRightClick { model.editSpeaker(speaker) }
    }
}

/// The speaker above their sentences. A click opens the editor, like a right
/// click does.
private struct SpeakerHeading: View {
    let model: RecordingModel
    let sentence: SentenceInfo

    var body: some View {
        if model.detail.canEdit, let speaker = model.speakers.first(where: { $0.id == sentence.speaker }) {
            Button {
                model.editSpeaker(speaker, at: sentence.index)
            } label: {
                name.contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help("修改说话人")
            .onRightClick { model.editSpeaker(speaker, at: sentence.index) }
            .speakerEditor(model, speaker, at: sentence.index)
        } else {
            name
        }
    }

    private var name: some View {
        Text(sentence.label)
            .font(.system(size: 13, weight: .semibold))
            .foregroundStyle(Theme.speaker(sentence.colorIndex))
    }
}

extension View {
    /// The editor, when it was opened from here.
    fileprivate func speakerEditor(_ model: RecordingModel, _ speaker: SpeakerInfo, at sentence: UInt32?) -> some View {
        var isOpen: Bool { model.speakerEdit?.speaker == speaker.id && model.speakerEdit?.sentence == sentence }
        // Closing it keeps the typed name, like leaving a field does.
        let isPresented = Binding(get: { isOpen }, set: { if !$0, isOpen { model.leaveSpeakerEdit() } })
        return popover(isPresented: isPresented, arrowEdge: .bottom) { SpeakerEditor(model: model, speaker: speaker) }
    }
}

/// Name, "我" and undoing, for one speaker.
private struct SpeakerEditor: View {
    @Bindable var model: RecordingModel
    let speaker: SpeakerInfo
    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            PlainField(
                "名字",
                text: Binding(
                    get: { model.speakerEdit?.text ?? "" }, set: { model.typeSpeakerName($0) })
            )
            .focused($isFocused)
            .onAppear { isFocused = true }
            .onSubmit { model.submitSpeakerName() }
            .onKeyPress(.downArrow) { move(1) }
            .onKeyPress(.upArrow) { move(-1) }
            .onExitCommand { model.cancelSpeakerEdit() }
            .padding(.horizontal, 10)
            .frame(height: 34)
            .rounded(Theme.lift, 10)
            if let edit = model.speakerEdit, !edit.suggestions.people.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(edit.suggestions.people.enumerated()), id: \.element.name) { i, person in
                        suggestion(person, isChosen: i == edit.choice)
                    }
                }
                .padding(.bottom, 6)
            }
            item(speaker.isMe ? "这是我（已标记）" : "标记为我") { model.toggleMe(speaker.id) }
            if speaker.marked { item("还原成识别结果") { model.resetSpeaker(speaker.id) } }
            if speaker.merged > 0 {
                Text("已合并 \(speaker.merged) 位说话人").foregroundStyle(Theme.sub).padding(.horizontal, 10)
            }
        }
        .font(.system(size: 13))
        .padding(10)
        .frame(width: 220)
        .popoverStyle()
    }

    private func move(_ step: Int) -> KeyPress.Result {
        // An input method uses the arrows for its own candidates.
        if (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() == true { return .ignored }
        model.moveChoice(step)
        return .handled
    }

    private func suggestion(_ person: PersonSuggestion, isChosen: Bool) -> some View {
        Button {
            model.nameSpeaker(person.name)
        } label: {
            HStack(spacing: 8) {
                Text(person.name).lineLimit(1)
                Spacer(minLength: 0)
                if person.merges { Text("合并").font(.system(size: 12)).foregroundStyle(Theme.sub) }
            }
            .padding(.horizontal, 10)
            .frame(minHeight: 30)
        }
        .buttonStyle(QuietButton(isOn: isChosen, radius: 10))
        .help(person.merges ? "这段录音里已经有 TA，选中后两位说话人合并" : "")
    }

    private func item(_ title: String, action: @escaping () -> Void) -> some View {
        Button {
            model.leaveSpeakerEdit()
            action()
        } label: {
            Text(title).padding(.horizontal, 10).frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
        }
        .buttonStyle(QuietButton(radius: 10))
    }
}

/// Listening to one speaker sentence by sentence.
private struct FocusBar: View {
    @Bindable var model: RecordingModel

    var body: some View {
        HStack(spacing: 4) {
            if let progress = model.focusProgress {
                Text(progress.reached == 0 ? "共 \(progress.total) 句" : "第 \(progress.reached) / \(progress.total) 句")
                    .monospacedDigit()
                    .padding(.trailing, 4)
            }
            TextButton("上一句") { model.step(forward: false) }.disabled(!model.canStepBack)
            TextButton("下一句") { model.step(forward: true) }.disabled(!model.canStepForward)
            Spacer(minLength: 0)
            Text("只播放 TA 说的").padding(.trailing, 4)
            Toggle("只播放 TA 说的", isOn: $model.focusOnly).toggleStyle(SwitchStyle())
        }
        .font(.system(size: 13))
        .foregroundStyle(Theme.sub)
    }
}

private struct SentenceRow: View {
    @Environment(AppModel.self) private var app
    let model: RecordingModel
    let shown: RecordingModel.ShownSentence
    @State private var isHovered = false

    private var sentence: SentenceInfo { shown.sentence }
    private var isActive: Bool { model.activeSentence == shown.position }
    private var isFound: Bool { model.foundSentence == sentence.index }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if shown.startsTurn, !sentence.label.isEmpty {
                SpeakerHeading(model: model, sentence: sentence)
                    .padding(EdgeInsets(top: 14, leading: 64, bottom: 2, trailing: 0))
            }
            HStack(alignment: .top, spacing: 0) {
                Button {
                    model.play(from: sentence)
                } label: {
                    Text(sentence.time)
                        .font(.system(size: 13))
                        .monospacedDigit()
                        .foregroundStyle(Theme.sub)
                        .padding(.leading, 10)
                        .padding(.top, 5)
                        .frame(width: 64, alignment: .leading)
                        .frame(minHeight: 26, alignment: .top)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help("从这里播放")
                if let edit = model.sentenceEdit, edit.index == sentence.index {
                    SentenceEditor(model: model)
                } else {
                    text
                    pen
                }
            }
            .padding(.vertical, 4)
            .padding(.trailing, 8)
            .rounded(isActive || isFound ? Theme.fill : .clear, 12)
            .onHover { isHovered = $0 }
        }
        .contextMenu {
            Button("从这里播放") { model.play(from: sentence) }
            Button("复制这句") { app.copy(sentence.text, what: "这句话") }
            if model.detail.canEdit { Button("修改…") { model.editSentence(sentence) } }
        }
    }

    private var text: some View {
        let parts = sentence.parts.isEmpty ? [RichPart(text: sentence.text, fix: nil)] : sentence.parts
        return RichText(parts: parts, fix: model.fixWord)
            .frame(maxWidth: .infinity, minHeight: 26, alignment: .leading)
    }

    private var pen: some View {
        Button("修改这一句", systemImage: "pencil") { model.editSentence(sentence) }
            .labelStyle(.iconOnly)
            .buttonStyle(.plain)
            .font(.system(size: 13))
            .foregroundStyle(Theme.sub)
            .frame(width: 28, height: 26)
            .contentShape(.rect)
            .opacity(isHovered && model.detail.canEdit ? 1 : 0)
            .disabled(!model.detail.canEdit)
            .help(sentence.edited ? "修改这一句（改过）" : "修改这一句")
    }
}

/// Saved with Return or by clicking elsewhere; Escape leaves it as it was.
private struct SentenceEditor: View {
    @Bindable var model: RecordingModel
    @FocusState private var isFocused: Bool

    var body: some View {
        TextField(
            "留空会删除这句话",
            text: Binding(get: { model.sentenceEdit?.text ?? "" }, set: { model.sentenceEdit?.text = $0 }),
            axis: .vertical
        )
        .textFieldStyle(.plain)
        .reading()
        .focused($isFocused)
        .onAppear { isFocused = true }
        .onSubmit { model.saveSentence() }
        .onExitCommand { model.cancelSentenceEdit() }
        .onChange(of: isFocused) { _, focused in if !focused { model.saveSentence() } }
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .rounded(Theme.fill2, 8)
        .padding(.leading, -10)
        .padding(.vertical, -4)
        .frame(maxWidth: .infinity)
    }
}
