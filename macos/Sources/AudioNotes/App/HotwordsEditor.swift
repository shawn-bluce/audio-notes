import AudioNotesCore
import Observation

/// The text of the hotwords editor and whether it differs from the library.
@MainActor @Observable
final class HotwordsEditor {
    var text = ""
    /// The list the text was loaded from (or last saved as).
    private(set) var saved: [String] = []

    /// Unsaved changes; whitespace-only differences don't count.
    var isDirty: Bool {
        let lines = text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        return lines != saved
    }

    func reset(to words: [String]) {
        saved = words
        text = words.joined(separator: "\n")
    }

    /// Picks up changes from other Macs while there are no local edits.
    func libraryChanged(_ words: [String]) {
        if words != saved, !isDirty { reset(to: words) }
    }

    func save(in app: AppModel) {
        guard isDirty else { return }
        let (core, text) = (app.core, text)
        Task {
            do {
                let words = try await inOrder { try core.saveHotwords(text: text) }
                // Keep anything typed while saving.
                if self.text == text { reset(to: words) } else { saved = words }
                app.show(.success, "已保存 \(words.count) 个热词")
            } catch {
                app.show(.error, error.reason)
            }
        }
    }
}
