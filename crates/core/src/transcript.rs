//! The transcript as the user sees it: the recognized utterances with the
//! user's per-sentence corrections ([`Overrides`]) applied, speakers numbered
//! "说话人 1, 2, …" by first appearance and labelled per [`Speakers::label`].
//!
//! Every consumer (transcript view, "copy full text", search, export and the
//! summary input) goes through [`TranscriptView`], so they all agree on which
//! sentences exist and what each speaker is called:
//!
//! - a sentence's effective text is its override if there is one, else the
//!   recognized text, trimmed;
//! - a sentence whose effective text is blank is deleted: it is not shown,
//!   copied, searched, exported or summarized, and does not number a speaker;
//! - speakers with an empty id get no number and no label.

use std::collections::HashMap;

use crate::model::{Overrides, Speakers, Utterance};
use crate::textfmt;

/// One visible (non-blank) sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    /// Index into the original utterances (the key used by [`Overrides`]).
    pub index: usize,
    pub start_ms: i64,
    pub end_ms: i64,
    /// ASR speaker id; "" when the ASR gave none.
    pub speaker: String,
    /// Effective text, trimmed and never empty.
    pub text: String,
    /// The user corrected this sentence.
    pub edited: bool,
    /// The speaker differs from the previous visible sentence's (always true
    /// for the first). Where the view shows a speaker chip, if it has a label.
    pub turn_start: bool,
}

/// The effective transcript, with speaker numbering and labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptView {
    sentences: Vec<Sentence>,
    /// Speaker ids in order of first appearance.
    speaker_ids: Vec<String>,
    /// Speaker id -> 1-based number.
    numbers: HashMap<String, usize>,
    speakers: Speakers,
}

impl TranscriptView {
    /// Applies `overrides` to `utterances` and numbers the speakers.
    /// Overrides for indexes past the end are ignored.
    pub fn new(utterances: &[Utterance], speakers: &Speakers, overrides: &Overrides) -> Self {
        let mut view = TranscriptView {
            speakers: speakers.clone(),
            ..Default::default()
        };
        let mut prev: Option<&str> = None;
        for (index, u) in utterances.iter().enumerate() {
            let override_text = overrides.get(&index);
            let text = override_text.unwrap_or(&u.text).trim();
            if text.is_empty() {
                continue;
            }
            if !u.speaker.is_empty() && !view.numbers.contains_key(&u.speaker) {
                view.speaker_ids.push(u.speaker.clone());
                view.numbers
                    .insert(u.speaker.clone(), view.speaker_ids.len());
            }
            view.sentences.push(Sentence {
                index,
                start_ms: u.start_ms,
                end_ms: u.end_ms,
                speaker: u.speaker.clone(),
                text: text.to_owned(),
                edited: override_text.is_some(),
                turn_start: prev != Some(u.speaker.as_str()),
            });
            prev = Some(u.speaker.as_str());
        }
        view
    }

    /// The visible sentences, in order.
    pub fn sentences(&self) -> &[Sentence] {
        &self.sentences
    }

    /// No visible sentence (no speech, or everything deleted).
    pub fn is_empty(&self) -> bool {
        self.sentences.is_empty()
    }

    /// The speakers this view was built with.
    pub fn speakers(&self) -> &Speakers {
        &self.speakers
    }

    /// Speaker ids in order of first appearance among visible sentences.
    pub fn speaker_ids(&self) -> &[String] {
        &self.speaker_ids
    }

    /// A speaker's 1-based display number; `None` for "" or a speaker with
    /// no visible sentence.
    pub fn number(&self, speaker: &str) -> Option<usize> {
        self.numbers.get(speaker).copied()
    }

    /// A 0-based index for picking a speaker's colour (number - 1).
    pub fn color_index(&self, speaker: &str) -> Option<usize> {
        self.number(speaker).map(|n| n - 1)
    }

    /// A speaker's label ("我", "名字（我）", "名字", "说话人 N"); `None`
    /// for a speaker without a number.
    pub fn label(&self, speaker: &str) -> Option<String> {
        self.number(speaker)
            .map(|n| self.speakers.label(speaker, n))
    }

    /// Whether some visible sentence is spoken by the speaker marked "我".
    pub fn has_me(&self) -> bool {
        self.speakers
            .me
            .as_deref()
            .is_some_and(|me| self.numbers.contains_key(me))
    }

    /// Labels of all numbered speakers, in order.
    pub fn labels(&self) -> Vec<String> {
        self.speaker_ids
            .iter()
            .filter_map(|id| self.label(id))
            .collect()
    }

    /// The visible sentence being spoken at `ms` (start inclusive, end
    /// exclusive), as a position in [`Self::sentences`]; `None` between
    /// sentences.
    pub fn active_sentence(&self, ms: i64) -> Option<usize> {
        self.sentences
            .iter()
            .position(|s| ms >= s.start_ms && ms < s.end_ms)
    }

    /// The whole transcript as `[m:ss] 标签: 文字` lines (no label for a
    /// sentence without a speaker). Used for "copy full text" and as the
    /// transcript part of the summary input.
    pub fn full_text(&self) -> String {
        let mut out = String::new();
        for s in &self.sentences {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push('[');
            out.push_str(&textfmt::clock(s.start_ms));
            out.push_str("] ");
            if let Some(label) = self.label(&s.speaker) {
                out.push_str(&label);
                out.push_str(": ");
            }
            out.push_str(&s.text);
        }
        out
    }

    /// The effective text alone, one sentence per line: what keyword search
    /// matches against.
    pub fn plain_text(&self) -> String {
        self.sentences
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(start_ms: i64, end_ms: i64, speaker: &str, text: &str) -> Utterance {
        Utterance {
            start_ms,
            end_ms,
            speaker: speaker.into(),
            text: text.into(),
        }
    }

    fn sp(names: &[(&str, &str)], me: Option<&str>) -> Speakers {
        Speakers {
            names: names
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            me: me.map(str::to_owned),
        }
    }

    fn view(utts: &[Utterance], speakers: &Speakers) -> TranscriptView {
        TranscriptView::new(utts, speakers, &Overrides::new())
    }

    /// web transcript.spec.ts fixture.
    fn utts() -> Vec<Utterance> {
        vec![
            u(980, 6780, "3", "大家好。"),
            u(8100, 14020, "1", "好的。"),
            u(15340, 21260, "3", "明白。"),
            u(62000, 63000, "", "（无说话人）"),
        ]
    }

    fn turns_with_label(v: &TranscriptView) -> Vec<usize> {
        v.sentences()
            .iter()
            .filter(|s| s.turn_start && v.label(&s.speaker).is_some())
            .map(|s| s.index)
            .collect()
    }

    // transcript.spec.ts: speakerOrder numbers by first appearance.
    #[test]
    fn numbers_speakers_by_first_appearance() {
        let v = view(&utts(), &Speakers::default());
        assert_eq!(v.speaker_ids(), ["3", "1"]);
        assert_eq!(v.number("3"), Some(1));
        assert_eq!(v.number("1"), Some(2));
        assert_eq!(v.number(""), None);
        assert_eq!(v.color_index("1"), Some(1));
    }

    // Spec scenario: ids 7, 3, 7 show as 说话人 1, 2, 1.
    #[test]
    fn spec_numbering_scenario() {
        let v = view(
            &[u(0, 1, "7", "a"), u(1, 2, "3", "b"), u(2, 3, "7", "c")],
            &Speakers::default(),
        );
        let labels: Vec<_> = v
            .sentences()
            .iter()
            .map(|s| v.label(&s.speaker).unwrap())
            .collect();
        assert_eq!(labels, ["说话人 1", "说话人 2", "说话人 1"]);
    }

    // transcript.spec.ts: blank sentences neither number a speaker nor show up.
    #[test]
    fn blank_sentences_are_skipped() {
        let edited = [
            u(0, 1, "9", "  "),
            u(2, 3, "4", "你好。"),
            u(4, 5, "9", "再见。"),
        ];
        let v = view(&edited, &Speakers::default());
        assert_eq!(v.speaker_ids(), ["4", "9"]);
        assert_eq!(turns_with_label(&v), [1, 2]);
        assert_eq!(
            turns_with_label(&view(&utts(), &Speakers::default())),
            [0, 1, 2]
        );
        assert_eq!(
            v.full_text(),
            "[0:00] 说话人 1: 你好。\n[0:00] 说话人 2: 再见。"
        );
    }

    // transcript.spec.ts: transcriptToText.
    #[test]
    fn full_text_one_timed_labelled_line_per_sentence() {
        assert_eq!(
            view(&utts(), &Speakers::default()).full_text(),
            "[0:00] 说话人 1: 大家好。\n[0:08] 说话人 2: 好的。\n[0:15] 说话人 1: 明白。\n[1:02] （无说话人）"
        );
        let v = view(&utts()[..2], &sp(&[("1", "李四")], None));
        assert_eq!(
            v.full_text(),
            "[0:00] 说话人 1: 大家好。\n[0:08] 李四: 好的。"
        );
    }

    // transcript.spec.ts: activeUtterance.
    #[test]
    fn active_sentence_under_playhead() {
        let v = view(&utts(), &Speakers::default());
        assert_eq!(v.active_sentence(9000), Some(1));
        assert_eq!(v.active_sentence(7000), None);
        assert_eq!(v.active_sentence(980), Some(0));
        assert_eq!(v.active_sentence(6780), None);
    }

    // Go TestTranscriptTextWithoutSpeakers.
    #[test]
    fn full_text_without_speakers() {
        let v = view(
            &[
                u(0, 0, "", "一"),
                u(61000, 0, "", ""),
                u(62000, 0, "", "二"),
            ],
            &Speakers::default(),
        );
        assert_eq!(v.full_text(), "[0:00] 一\n[1:02] 二");
    }

    // Go TestTranscriptTextUsesSpeakerNames: unnamed speakers keep the
    // numbering, which still counts the named ones.
    #[test]
    fn full_text_uses_speaker_names() {
        let v = view(
            &[u(0, 0, "7", "大家好。"), u(8000, 0, "2", "好的。")],
            &sp(&[("7", "张总")], None),
        );
        assert_eq!(
            v.full_text(),
            "[0:00] 张总: 大家好。\n[0:08] 说话人 2: 好的。"
        );
    }

    // Go TestTranscriptTextMarksMe.
    #[test]
    fn full_text_marks_me() {
        let utts = [
            u(0, 0, "7", "大家好。"),
            u(8000, 0, "2", "好的。"),
            u(9000, 0, "5", "收到。"),
        ];
        let v = view(&utts, &sp(&[("7", "张总"), ("5", "王五")], Some("2")));
        assert_eq!(
            v.full_text(),
            "[0:00] 张总: 大家好。\n[0:08] 我: 好的。\n[0:09] 王五: 收到。"
        );
        let v = view(&utts, &sp(&[("7", "张总")], Some("7")));
        assert!(v.full_text().starts_with("[0:00] 张总（我）: 大家好。"));
        assert!(v.has_me());
        assert!(!view(&utts, &sp(&[], Some("9"))).has_me());
    }

    #[test]
    fn overrides_correct_and_delete_sentences() {
        let utts = [
            u(0, 1000, "7", "我们用昆琼平台"),
            u(1000, 2000, "3", "嗯"),
            u(2000, 3000, "7", " 好 "),
        ];
        let overrides: Overrides = [
            (0, "我们用鲲穹平台".to_owned()),
            (1, String::new()),
            (99, "x".into()),
        ]
        .into();
        let v = TranscriptView::new(&utts, &Speakers::default(), &overrides);
        assert_eq!(v.sentences().len(), 2);
        assert_eq!(v.sentences()[0].text, "我们用鲲穹平台");
        assert!(v.sentences()[0].edited);
        assert_eq!(v.sentences()[1].text, "好");
        assert!(!v.sentences()[1].edited);
        // The deleted sentence's speaker gets no number, and the two
        // remaining sentences form one turn.
        assert_eq!(v.speaker_ids(), ["7"]);
        assert!(!v.sentences()[1].turn_start);
        assert_eq!(v.plain_text(), "我们用鲲穹平台\n好");
        assert_eq!(v.labels(), ["说话人 1"]);
        // Deleting everything leaves an empty transcript.
        let all: Overrides = (0..3).map(|i| (i, String::new())).collect();
        assert!(TranscriptView::new(&utts, &Speakers::default(), &all).is_empty());
    }
}
