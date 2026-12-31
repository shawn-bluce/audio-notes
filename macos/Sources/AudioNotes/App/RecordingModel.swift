import AudioNotesCore
import Observation

enum DetailTab: Hashable { case summary, transcript }

/// The selected recording: its content and the state of its view.
@MainActor @Observable
final class RecordingModel {
    let id: String
    @ObservationIgnored private unowned let app: AppModel

    private(set) var detail: RecordingDetail
    private(set) var sentences: [SentenceInfo] = []
    private(set) var speakers: [SpeakerInfo] = []

    var tab = DetailTab.summary
    /// There is something to read; otherwise only the progress is shown.
    var isNote: Bool { detail.summary != nil || detail.transcript != nil }

    // Choices for the next summary.
    var template: String
    var context: String
    /// The choices for doing it again.
    var showsSummaryOptions = false { didSet { rerunsAll = false } }
    /// Recognize again too, not only summarize.
    var rerunsAll = false

    // Edits in progress.
    var titleDraft: String?
    var sentenceEdit: SentenceEdit?
    var speakerEdit: SpeakerEdit?

    struct SentenceEdit: Equatable {
        let index: UInt32
        let run: String
        var text: String
    }
    struct SpeakerEdit: Equatable {
        let speaker: String
        /// The sentence whose heading it was opened from; nil for the list
        /// of speakers.
        let sentence: UInt32?
        let run: String
        var text: String
        /// Who it could be.
        var suggestions: PeopleSuggestions
        /// The suggestion that Return takes, instead of the text.
        var choice: Int?
    }

    /// A sentence on screen.
    struct ShownSentence {
        /// In `sentences`.
        let position: Int
        let sentence: SentenceInfo
        /// Under the speaker's name.
        let startsTurn: Bool
    }

    // Only one speaker's sentences, stepped through one by one.
    private(set) var focusedSpeaker: String?
    /// Play only the focused speaker.
    var focusOnly = false { didSet { followFocus() } }
    /// Position of the sentence being played.
    private(set) var activeSentence: Int?
    /// Sentence to scroll to once the transcript shows; the view resets it.
    var scrollTarget: UInt32?
    /// Sentence found by the search, marked until something is played.
    private(set) var foundSentence: UInt32?

    init?(id: String, app: AppModel) {
        guard let detail = app.core.recording(id: id) else { return nil }
        self.id = id
        self.app = app
        self.detail = detail
        template = detail.summaryTemplate
        context = detail.summaryContext
        readTranscript()
        playerMoved()
    }

    /// Re-reads the recording; false when it is gone.
    func reload() -> Bool {
        guard let new = app.core.recording(id: id) else { return false }
        // Choices not made here follow the library.
        if template == detail.summaryTemplate { template = new.summaryTemplate }
        if context == detail.summaryContext { context = new.summaryContext }
        detail = new
        readTranscript()
        return true
    }

    private func readTranscript() {
        let sentences = detail.transcript?.sentences() ?? []
        let speakers = detail.transcript?.speakers() ?? []
        if sentences != self.sentences { self.sentences = sentences }
        if speakers != self.speakers { self.speakers = speakers }
        // Drop edits that belong to an older transcript.
        let run = detail.canEdit ? detail.transcript?.runId() : nil
        if let edit = sentenceEdit, edit.run != run { sentenceEdit = nil }
        if let edit = speakerEdit, edit.run != run { speakerEdit = nil }
        // The focused speaker may have been merged away.
        if let focusedSpeaker, !speakers.contains(where: { $0.id == focusedSpeaker }) {
            self.focusedSpeaker = nil
        }
        playerMoved()
    }

    private var run: String { detail.transcript?.runId() ?? "" }

    // MARK: Title and tags

    func startTitleEdit() { titleDraft = detail.title }

    func saveTitle() {
        guard let title = titleDraft else { return }
        titleDraft = nil
        write { try $0.rename(id: $1, title: title) }
    }

    func addTag(_ tag: String) {
        guard !tag.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        write { try $0.addTag(id: $1, tag: tag) }
    }

    func removeTag(_ tag: String) { write { try $0.removeTag(id: $1, tag: tag) } }

    private func write(_ work: @escaping @Sendable (AppCore, String) throws -> Void) {
        app.write { [id] in try work($0, id) }
    }

    // MARK: Summary

    func toggleTodo(_ todo: ActionInfo) {
        guard let run = detail.summary?.run else { return }
        write { try $0.setTodo(id: $1, run: run, index: todo.index, done: !todo.done) }
    }

    // MARK: Misheard hotwords

    func fixWord(_ wrong: String, _ right: String) {
        let (id, run) = (id, run)
        app.write {
            try $0.fixWord(id: id, run: run, wrong: wrong, right: right)
        } then: { [app] in
            let undo = Notice.Action(title: "撤销") {
                app.write { try $0.undoFix(id: id, run: run, wrong: wrong) }
            }
            app.show(.info, "已全部改成“\(right)”", action: undo)
        }
    }

    func undoFix(_ wrong: String) {
        let run = run
        write { try $0.undoFix(id: $1, run: run, wrong: wrong) }
    }

    // MARK: Sentences

    var shownSentences: [ShownSentence] {
        var shown: [ShownSentence] = []
        for (i, s) in sentences.enumerated() where focusedSpeaker == nil || s.speaker == focusedSpeaker {
            let previous = shown.last?.sentence.speaker
            shown.append(ShownSentence(position: i, sentence: s, startsTurn: shown.isEmpty || previous != s.speaker))
        }
        return shown
    }

    func editSentence(_ s: SentenceInfo) {
        sentenceEdit = SentenceEdit(index: s.index, run: run, text: s.text)
    }

    func cancelSentenceEdit() { sentenceEdit = nil }

    func saveSentence() {
        guard let edit = sentenceEdit else { return }
        sentenceEdit = nil
        guard sentences.first(where: { $0.index == edit.index })?.text != edit.text else { return }
        write { try $0.setSentence(id: $1, run: edit.run, index: edit.index, text: edit.text) }
    }

    // MARK: Speakers

    func editSpeaker(_ s: SpeakerInfo, at sentence: UInt32? = nil) {
        guard detail.canEdit else { return }
        speakerEdit = SpeakerEdit(
            speaker: s.id, sentence: sentence, run: run, text: s.name,
            suggestions: app.core.suggestPeople(id: id, speaker: s.id, text: s.name))
    }

    func cancelSpeakerEdit() { speakerEdit = nil }

    func typeSpeakerName(_ text: String) {
        guard var edit = speakerEdit, edit.text != text else { return }
        edit.text = text
        edit.suggestions = app.core.suggestPeople(id: id, speaker: edit.speaker, text: text)
        // "lz" is nobody's name: take whom it finds.
        edit.choice = edit.suggestions.isSearch ? 0 : nil
        speakerEdit = edit
    }

    /// Up from the first suggestion is back to the text.
    func moveChoice(_ step: Int) {
        guard let edit = speakerEdit, !edit.suggestions.people.isEmpty else { return }
        let next = (edit.choice ?? -1) + step
        speakerEdit?.choice = next < 0 ? nil : min(next, edit.suggestions.people.count - 1)
    }

    /// Takes the chosen person, or else the typed name.
    func submitSpeakerName() {
        guard let edit = speakerEdit else { return }
        nameSpeaker(edit.choice.map { edit.suggestions.people[$0].name } ?? edit.text)
    }

    /// Leaving the editor keeps a typed name, but not what was only a search.
    func leaveSpeakerEdit() {
        guard let edit = speakerEdit else { return }
        if edit.suggestions.isSearch { cancelSpeakerEdit() } else { nameSpeaker(edit.text) }
    }

    /// Ends the edit. A name that another speaker has makes them one person.
    func nameSpeaker(_ name: String) {
        guard let edit = speakerEdit else { return }
        speakerEdit = nil
        guard speakers.first(where: { $0.id == edit.speaker })?.name != name else { return }
        let (id, core) = (id, app.core)
        Task {
            do {
                let merge = try await inOrder {
                    try core.nameSpeaker(id: id, run: edit.run, speaker: edit.speaker, name: name)
                }
                guard let merge else { return }
                if focusedSpeaker == merge.from { focusedSpeaker = merge.into }
                let undo = Notice.Action(title: "撤销") { [app] in
                    app.write { try $0.undoMerge(id: id, run: edit.run, merge: merge) }
                }
                app.show(.info, "和“\(merge.label)”是同一个人，已合并", action: undo)
            } catch {
                app.show(.error, error.reason)
            }
        }
    }

    func toggleMe(_ speaker: String) {
        let run = run
        write { try $0.toggleMe(id: $1, run: run, speaker: speaker) }
    }

    func resetSpeaker(_ speaker: String) {
        let run = run
        write { try $0.resetSpeaker(id: $1, run: run, speaker: speaker) }
    }

    func askResetSpeakers() {
        let run = run
        app.confirmation = Confirmation(
            title: "把说话人还原成识别结果？",
            message: "清除所有名字、“我”的标记和合并，说话人恢复成语音识别返回的样子。句子的文字修改会保留。",
            action: "全部还原"
        ) { [weak self] in
            self?.write { try $0.resetAllSpeakers(id: $1, run: run) }
        }
    }

    // MARK: Playback

    private var player: Player { app.player }

    /// Playhead in ms, if this recording is loaded in the player.
    var playhead: UInt64? { player.current == id ? player.positionMs : nil }

    var durationMs: UInt64 {
        player.current == id && player.durationMs > 0 ? player.durationMs : detail.durationMs
    }

    func play(at ms: UInt64) {
        foundSentence = nil
        player.play(id, at: ms)
    }
    func play(from sentence: SentenceInfo) { play(at: sentence.startMs) }

    /// Called on every player tick.
    func playerMoved() {
        let active = playhead.flatMap { detail.transcript?.activeSentence(ms: $0) }.map(Int.init)
        if active != activeSentence { activeSentence = active }
        followFocus()
    }

    func toggleFocus(_ speaker: String) {
        focusedSpeaker = focusedSpeaker == speaker ? nil : speaker
        // Everybody is heard again.
        if focusedSpeaker == nil { focusOnly = false }
    }

    var canStepBack: Bool {
        guard let focusedSpeaker, let playhead else { return false }
        return detail.transcript?.previousOf(speaker: focusedSpeaker, ms: playhead) != nil
    }

    var canStepForward: Bool {
        guard let focusedSpeaker else { return false }
        return detail.transcript?.nextOf(speaker: focusedSpeaker, ms: playhead) != nil
    }

    var focusProgress: SpeakerProgress? {
        focusedSpeaker.flatMap { detail.transcript?.progressOf(speaker: $0, ms: playhead) }
    }

    /// Plays the focused speaker's next or previous sentence.
    func step(forward: Bool) {
        guard let focusedSpeaker, let transcript = detail.transcript else { return }
        let position =
            forward
            ? transcript.nextOf(speaker: focusedSpeaker, ms: playhead)
            : playhead.flatMap { transcript.previousOf(speaker: focusedSpeaker, ms: $0) }
        if let position { jump(to: sentences[Int(position)]) }
    }

    func showFound(_ sentence: UInt32?) {
        foundSentence = sentence
        scrollTarget = sentence
        // It may be somebody else's.
        if sentence != nil, let focusedSpeaker { toggleFocus(focusedSpeaker) }
    }

    func jump(to sentence: SentenceInfo) {
        if tab == .transcript { scrollTarget = sentence.index }
        play(from: sentence)
    }

    /// "Only play them": when playback leaves the focused speaker's
    /// sentences, jump to their next one, or pause after their last.
    private func followFocus() {
        guard focusOnly, let focusedSpeaker, player.isPlaying, let playhead,
            let transcript = detail.transcript,
            // A little lead, so a seek landing just before the start counts.
            !transcript.inTurnOf(speaker: focusedSpeaker, ms: playhead, leadMs: 300)
        else { return }
        if let next = transcript.nextOf(speaker: focusedSpeaker, ms: playhead) {
            jump(to: sentences[Int(next)])
        } else {
            player.pause()
        }
    }
}
