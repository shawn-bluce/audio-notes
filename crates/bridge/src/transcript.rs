//! The effective transcript of one recording, as shown and navigated.

use std::sync::Arc;

use an_core::{Suggester, TranscriptView};
use an_store::Recording;

use crate::views::{RichPart, rich};
use crate::{AppError, AppResult};

/// One visible sentence. Positions used by [`Transcript`]'s methods are
/// indexes into [`Transcript::sentences`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SentenceInfo {
    /// Index of the original utterance: the stable id used for edits.
    pub index: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    /// `m:ss` of the start.
    pub time: String,
    /// Speaker id after merges; "" when unknown.
    pub speaker: String,
    /// The speaker's label; "" when unknown.
    pub label: String,
    pub color_index: u32,
    pub text: String,
    /// `text` split at words that probably should be a hotword; empty when
    /// there are none.
    pub parts: Vec<RichPart>,
    /// The user corrected this sentence.
    pub edited: bool,
    /// The speaker differs from the previous sentence's.
    pub turn_start: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpeakerInfo {
    pub id: String,
    /// "我", "名字（我）", "名字" or "说话人 N".
    pub label: String,
    /// The name given by the user; "" when none.
    pub name: String,
    pub color_index: u32,
    pub is_me: bool,
    /// Named, "我" or merged: there is something to restore.
    pub marked: bool,
    /// How many other speakers were merged into this one.
    pub merged: u32,
}

/// The playhead has reached sentence `reached` of the speaker's `total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct SpeakerProgress {
    pub reached: u32,
    pub total: u32,
}

/// A validated speaker name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NameCheck {
    /// `None` clears the name.
    pub name: Option<String>,
    /// Another speaker already shown under this name: offer to merge.
    pub conflict: Option<SpeakerInfo>,
}

/// An immutable snapshot; a new one comes with every
/// [`crate::RecordingDetail`].
#[derive(uniffi::Object)]
pub struct Transcript {
    run_id: String,
    view: TranscriptView,
    suggester: Suggester,
}

impl Transcript {
    pub(crate) fn of(rec: &Recording, suggester: Suggester) -> Option<Arc<Transcript>> {
        Some(Arc::new(Transcript {
            run_id: rec.transcript.as_ref()?.run_id.clone(),
            view: rec.transcript_view()?,
            suggester,
        }))
    }

    fn speaker(&self, id: &str) -> SpeakerInfo {
        let s = self.view.speakers();
        SpeakerInfo {
            id: id.to_string(),
            label: self.view.label(id).unwrap_or_default(),
            name: s.name(id).unwrap_or_default().to_string(),
            color_index: self.view.color_index(id).unwrap_or(0) as u32,
            is_me: s.is_me(id),
            marked: s.is_marked(id),
            merged: s.merged_into(id).len() as u32,
        }
    }
}

#[uniffi::export]
impl Transcript {
    /// The transcription run this belongs to. Pass it to edits so they are
    /// refused if the transcript was redone meanwhile.
    pub fn run_id(&self) -> String {
        self.run_id.clone()
    }

    pub fn sentences(&self) -> Vec<SentenceInfo> {
        self.view
            .sentences()
            .iter()
            .map(|s| SentenceInfo {
                index: s.index as u32,
                start_ms: s.start_ms.max(0) as u64,
                end_ms: s.end_ms.max(0) as u64,
                time: an_core::textfmt::clock(s.start_ms.max(0)),
                speaker: s.speaker.clone(),
                label: self.view.label(&s.speaker).unwrap_or_default(),
                color_index: self.view.color_index(&s.speaker).unwrap_or(0) as u32,
                text: s.text.clone(),
                parts: Some(rich(&s.text, &self.suggester))
                    .filter(|p| p.iter().any(|p| p.fix.is_some()))
                    .unwrap_or_default(),
                edited: s.edited,
                turn_start: s.turn_start,
            })
            .collect()
    }

    /// In order of first appearance.
    pub fn speakers(&self) -> Vec<SpeakerInfo> {
        self.view
            .speaker_ids()
            .iter()
            .map(|id| self.speaker(id))
            .collect()
    }

    /// Nothing about the speakers was changed by the user.
    pub fn speakers_untouched(&self) -> bool {
        self.view.speakers().is_default()
    }

    /// `[m:ss] 标签: 文字` lines.
    pub fn full_text(&self) -> String {
        self.view.full_text()
    }

    /// Position of the sentence being spoken at `ms`.
    pub fn active_sentence(&self, ms: u64) -> Option<u32> {
        self.view.active_sentence(ms as i64).map(|p| p as u32)
    }

    /// Position of the speaker's next sentence after `ms` (`None`: nothing
    /// is playing, so their first).
    pub fn next_of(&self, speaker: String, ms: Option<u64>) -> Option<u32> {
        self.view
            .next_of(&speaker, ms.map(|m| m as i64))
            .map(|p| p as u32)
    }

    /// Position of the speaker's previous sentence (or the current one, when
    /// well into it).
    pub fn previous_of(&self, speaker: String, ms: u64) -> Option<u32> {
        self.view.prev_of(&speaker, ms as i64).map(|p| p as u32)
    }

    pub fn progress_of(&self, speaker: String, ms: Option<u64>) -> SpeakerProgress {
        let (k, n) = self.view.progress_of(&speaker, ms.map(|m| m as i64));
        SpeakerProgress {
            reached: k as u32,
            total: n as u32,
        }
    }

    /// Whether `ms` is inside one of the speaker's sentences, or less than
    /// `lead_ms` before one.
    pub fn in_turn_of(&self, speaker: String, ms: u64, lead_ms: u64) -> bool {
        self.view.in_turn_of(&speaker, ms as i64, lead_ms as i64)
    }

    /// Validates a name typed for `speaker` and looks for another speaker
    /// already shown under it (by name or label, e.g. "我", "说话人 2").
    pub fn check_name(&self, speaker: String, raw: String) -> AppResult<NameCheck> {
        let name = an_core::validate::speaker_name(&raw)
            .map_err(|e| AppError::new(format!("未保存：{e}")))?;
        let this = self.view.speakers().resolve(&speaker);
        let conflict = name.as_deref().and_then(|name| {
            self.view
                .speaker_ids()
                .iter()
                .filter(|other| *other != this)
                .find(|other| {
                    self.view.speakers().name(other) == Some(name)
                        || self.view.label(other).as_deref() == Some(name)
                })
                .map(|other| self.speaker(other))
        });
        Ok(NameCheck { name, conflict })
    }
}
