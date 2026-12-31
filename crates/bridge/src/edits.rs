//! Everything the user can change: titles, tags, proofreading, stages,
//! settings, keys, hotwords. All of these write files and are blocking.

use std::path::Path;
use std::time::Duration;

use an_core::api::{DEFAULT_MODEL, EFFORTS};
use an_core::{Speakers, SummaryTemplate};
use an_store::{EditsFile, Library, Settings, StoreError};

use crate::keys::KeyKind;
use crate::views::full_title;
use crate::{AppCore, AppError, AppResult};

/// What the hotword field finds, or could add.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HotwordLookup {
    pub matches: Vec<String>,
    /// What to tell the user.
    pub info: String,
    pub can_add: bool,
}

/// Live validation of the hotwords editor.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HotwordsCheck {
    pub count: u32,
    /// Why the text can't be saved.
    pub error: Option<String>,
}

impl AppCore {
    /// Runs a library write; a failure reads "`what`失败：…".
    fn write(
        &self,
        what: &str,
        f: impl FnOnce(&Library) -> Result<(), StoreError>,
    ) -> AppResult<()> {
        let (lib, _) = self.inner.ready()?;
        f(&lib).map_err(|e| {
            log::warn!("{what} failed: {e}");
            AppError::new(format!("{what}失败：{e}"))
        })
    }

    /// Changes the proofreading of `id`, unless its transcript was redone
    /// since `run`: the edit would apply to other sentences and speakers.
    fn write_edits(
        &self,
        id: &str,
        run: &str,
        what: &str,
        f: impl FnOnce(&mut EditsFile),
    ) -> AppResult<()> {
        self.write(what, |lib| {
            lib.update_edits(id, |e| {
                if e.transcript_run != run {
                    return Err("转写已经更新，请重新修改".into());
                }
                f(e);
                Ok(())
            })
        })
    }

    fn write_speakers(
        &self,
        id: &str,
        run: &str,
        what: &str,
        f: impl FnOnce(&mut Speakers),
    ) -> AppResult<()> {
        self.write_edits(id, run, what, |e| {
            let mut speakers = e.speakers();
            f(&mut speakers);
            e.set_speakers(speakers);
        })
    }

    fn write_fixes(
        &self,
        id: &str,
        run: &str,
        f: impl FnOnce(&mut an_core::Fixes),
    ) -> AppResult<()> {
        self.write_edits(id, run, "修改", |e| f(&mut e.fixes))
    }

    fn write_settings(&self, f: impl FnOnce(&mut Settings)) -> AppResult<()> {
        self.write("保存设置", |lib| lib.update_settings(f))
    }
}

#[uniffi::export]
impl AppCore {
    // ----- title & tags -----

    /// Renames by hand: the AI never overwrites this title. Nothing happens
    /// when the title did not change.
    pub fn rename(&self, id: String, title: String) -> AppResult<()> {
        if self
            .rec(&id)
            .is_some_and(|r| full_title(&r) == title.trim())
        {
            return Ok(());
        }
        let title = an_core::validate::title(&title)
            .map_err(|e| AppError::new(format!("标题未保存：{e}")))?;
        self.write("改标题", |lib| {
            lib.update_meta(&id, |m| {
                m.title = title;
                m.title_manual = true;
                Ok(())
            })
        })
    }

    pub fn add_tag(&self, id: String, tag: String) -> AppResult<()> {
        self.write("添加标签", |lib| {
            lib.update_meta(&id, |m| {
                m.tags = an_core::tags::add_tag(&m.tags, &tag).map_err(|e| e.to_string())?;
                Ok(())
            })
        })
    }

    pub fn remove_tag(&self, id: String, tag: String) -> AppResult<()> {
        self.write("删除标签", |lib| {
            lib.update_meta(&id, |m| {
                m.tags = an_core::tags::remove_tag(&m.tags, &tag);
                Ok(())
            })
        })
    }

    // ----- stages -----

    /// Starts (or reruns) speech recognition. A rerun that succeeds replaces
    /// proofreading and the summary.
    pub fn run_transcription(&self, id: String) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        pipeline.run_transcription(&id).map_err(AppError::new)
    }

    /// Starts (or reruns) the AI summary with a template id and an optional
    /// background note.
    pub fn run_summary(&self, id: String, context: String, template: String) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        pipeline
            .run_summary(
                &id,
                &context,
                SummaryTemplate::from_id_or_default(&template),
            )
            .map_err(AppError::new)
    }

    /// Speech recognition and, once it succeeded, the AI summary.
    pub fn run_both(&self, id: String, context: String, template: String) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        let template = SummaryTemplate::from_id_or_default(&template);
        pipeline
            .run_both(&id, &context, template)
            .map_err(AppError::new)
    }

    /// Forgets that a rerun failed.
    pub fn dismiss_failed_rerun(&self, id: String) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        pipeline.dismiss_failed_rerun(&id).map_err(AppError::new)
    }

    /// Queues every recording that was never recognized.
    pub fn recognize_all(&self) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        pipeline.queue_transcriptions().map_err(AppError::new)?;
        Ok(())
    }

    /// Takes back what is still waiting in the queue.
    pub fn stop_queue(&self) -> AppResult<()> {
        let (_, pipeline) = self.inner.ready()?;
        pipeline.cancel_queued();
        Ok(())
    }

    /// Deletes the recording on every Mac.
    pub fn delete(&self, id: String) -> AppResult<()> {
        self.write("删除", |lib| lib.delete(&id))
    }

    // ----- proofreading -----

    /// Replaces a sentence; empty text deletes it, the recognized text
    /// removes the correction.
    pub fn set_sentence(&self, id: String, run: String, index: u32, text: String) -> AppResult<()> {
        let index = index as usize;
        let text = an_core::validate::utterance_text(&text)
            .map_err(|e| AppError::new(format!("未保存：{e}")))?;
        // As it would be shown without this correction.
        let original = self.rec(&id).and_then(|r| {
            let t = r.transcript.as_ref()?;
            let text = t.utterances.get(index)?.text.trim();
            Some(an_core::fix::apply(text, &r.edits.fixes))
        });
        self.write_edits(&id, &run, "修改句子", |e| {
            if original.as_deref() == Some(text.as_str()) {
                e.overrides.remove(&index);
            } else {
                e.overrides.insert(index, text);
            }
        })
    }

    /// Replaces `wrong` with `right` in this recording's transcript, summary
    /// and AI title. The recognized text is kept.
    pub fn fix_word(&self, id: String, run: String, wrong: String, right: String) -> AppResult<()> {
        self.write_fixes(&id, &run, |fixes| {
            fixes.insert(wrong, right);
        })
    }

    pub fn undo_fix(&self, id: String, run: String, wrong: String) -> AppResult<()> {
        self.write_fixes(&id, &run, |fixes| {
            fixes.remove(&wrong);
        })
    }

    /// Checks a to-do of summary run `run` on or off.
    pub fn set_todo(&self, id: String, run: String, index: u32, done: bool) -> AppResult<()> {
        self.write("保存待办", |lib| {
            lib.update_edits(&id, |e| {
                e.set_todo(&run, index as usize, done);
                Ok(())
            })
        })
    }

    /// Names a speaker (`None` restores "说话人 N"). Validate the name with
    /// [`crate::Transcript::check_name`] first.
    pub fn set_speaker_name(
        &self,
        id: String,
        run: String,
        speaker: String,
        name: Option<String>,
    ) -> AppResult<()> {
        self.write_speakers(&id, &run, "命名说话人", |s| s.set_name(&speaker, name))
    }

    /// Marks the speaker as "我", or unmarks them if they already are.
    pub fn toggle_me(&self, id: String, run: String, speaker: String) -> AppResult<()> {
        self.write_speakers(&id, &run, "标记“我”", |s| {
            let me = (!s.is_me(&speaker)).then_some(speaker.as_str());
            s.set_me(me);
        })
    }

    /// From now on `from` counts as `into`.
    pub fn merge_speakers(
        &self,
        id: String,
        run: String,
        from: String,
        into: String,
    ) -> AppResult<()> {
        self.write_speakers(&id, &run, "合并说话人", |s| {
            s.merge(&from, &into);
        })
    }

    /// Clears the speaker's name, "我" and merges.
    pub fn reset_speaker(&self, id: String, run: String, speaker: String) -> AppResult<()> {
        self.write_speakers(&id, &run, "还原说话人", |s| s.reset(&speaker))
    }

    pub fn reset_all_speakers(&self, id: String, run: String) -> AppResult<()> {
        self.write_speakers(&id, &run, "还原说话人", Speakers::reset_all)
    }

    // ----- audio -----

    /// Makes sure the recording's audio is on this Mac (downloads it from
    /// iCloud if needed, up to 10 minutes) and returns its path.
    pub fn local_audio(&self, id: String) -> AppResult<String> {
        let audio = self
            .rec(&id)
            .and_then(|r| r.audio.clone())
            .ok_or_else(|| AppError::new("找不到音频文件（可能还在从 iCloud 同步）"))?;
        an_store::download::ensure_local(Path::new(&audio), Duration::from_secs(600))
            .map_err(AppError::new)?;
        Ok(audio.display().to_string())
    }

    // ----- hotwords -----

    pub fn hotwords(&self) -> Vec<String> {
        self.inner
            .ready()
            .map(|(lib, _)| lib.hotwords())
            .unwrap_or_default()
    }

    /// What to show for the text in the hotword field. Not blocking.
    pub fn hotword_lookup(&self, query: String) -> HotwordLookup {
        let words = self.hotwords();
        let query = query.trim();
        let folded = query.to_lowercase();
        let known = words.iter().any(|w| w.to_lowercase() == folded);
        let total = words.len();
        let matches: Vec<String> = words
            .into_iter()
            .filter(|w| w.to_lowercase().contains(&folded))
            .collect();
        let error = an_core::validate::hotwords(query).err();
        let info = match (&error, matches.len()) {
            _ if query.is_empty() => format!("{total} 个热词"),
            (Some(e), _) => e.to_string(),
            _ if known => "已经有这个词了".into(),
            (_, 0) => "没有这个词，按回车添加".into(),
            (_, n) => format!("找到 {n} 个相近的，按回车添加“{query}”"),
        };
        HotwordLookup {
            matches,
            info,
            can_add: !query.is_empty() && !known && error.is_none(),
        }
    }

    /// Adds words (one per line) in front of the others and returns how many
    /// were new.
    pub fn add_hotwords(&self, text: String) -> AppResult<u32> {
        let old = self.hotwords();
        let known: std::collections::HashSet<String> =
            old.iter().map(|w| w.to_lowercase()).collect();
        let fail = |e| AppError::new(format!("热词未保存：{e}"));
        let new: Vec<String> = an_core::validate::hotwords(&text.replace('\r', "\n"))
            .map_err(fail)?
            .into_iter()
            .filter(|w| !known.contains(&w.to_lowercase()))
            .collect();
        let added = new.len() as u32;
        if added > 0 {
            let all: Vec<String> = new.into_iter().chain(old).collect();
            // Checks the number of words.
            let all = an_core::validate::hotwords(&all.join("\n")).map_err(fail)?;
            self.write("保存热词", |lib| lib.set_hotwords(&all))?;
        }
        Ok(added)
    }

    /// Returns where it was, for [`Self::restore_hotword`].
    pub fn remove_hotword(&self, word: String) -> AppResult<u32> {
        let mut words = self.hotwords();
        let Some(at) = words.iter().position(|w| *w == word) else {
            return Ok(0);
        };
        words.remove(at);
        self.write("删除热词", |lib| lib.set_hotwords(&words))?;
        Ok(at as u32)
    }

    pub fn restore_hotword(&self, word: String, at: u32) -> AppResult<()> {
        let mut words = self.hotwords();
        if !words.contains(&word) {
            words.insert((at as usize).min(words.len()), word);
            self.write("恢复热词", |lib| lib.set_hotwords(&words))?;
        }
        Ok(())
    }

    /// Validates editor text (one word per line). Not blocking.
    pub fn check_hotwords(&self, text: String) -> HotwordsCheck {
        match an_core::validate::hotwords(&text) {
            Ok(words) => HotwordsCheck {
                count: words.len() as u32,
                error: None,
            },
            Err(e) => HotwordsCheck {
                count: text.lines().filter(|l| !l.trim().is_empty()).count() as u32,
                error: Some(e.to_string()),
            },
        }
    }

    /// Saves the editor text and returns the normalized list.
    pub fn save_hotwords(&self, text: String) -> AppResult<Vec<String>> {
        let words = an_core::validate::hotwords(&text)
            .map_err(|e| AppError::new(format!("热词未保存：{e}")))?;
        self.write("保存热词", |lib| lib.set_hotwords(&words))?;
        Ok(words)
    }

    // ----- settings (synced) -----

    pub fn set_auto_transcribe(&self, on: bool) -> AppResult<()> {
        self.write_settings(|s| s.auto_transcribe = on)
    }

    pub fn set_auto_summarize(&self, on: bool) -> AppResult<()> {
        self.write_settings(|s| s.auto_summarize = on)
    }

    /// An empty name restores the default model.
    pub fn set_model(&self, model: String) -> AppResult<()> {
        let model = match model.trim() {
            "" => DEFAULT_MODEL,
            m => m,
        };
        if model.chars().count() > 100 || model.chars().any(char::is_control) {
            return Err(AppError::new("模型名不合法"));
        }
        self.write_settings(|s| s.model = model.to_string())
    }

    pub fn set_effort(&self, effort: String) -> AppResult<()> {
        if !EFFORTS.contains(&effort.as_str()) {
            return Err(AppError::new("推理强度不合法"));
        }
        self.write_settings(|s| s.effort = effort)
    }

    pub fn set_default_template(&self, template: String) -> AppResult<()> {
        let id = SummaryTemplate::from_id_or_default(&template).id();
        self.write_settings(|s| s.default_template = id.to_string())
    }

    // ----- API keys (only on this Mac) -----

    /// Whether a key is saved. The key itself never goes to the interface.
    pub fn has_api_key(&self, kind: KeyKind) -> bool {
        self.inner.keys.get().is_some_and(|k| k.get(kind).is_some())
    }

    /// Saves a key, or clears it when empty. Returns what to tell the user.
    pub fn set_api_key(&self, kind: KeyKind, value: String) -> AppResult<String> {
        let keys = self
            .inner
            .keys
            .get()
            .ok_or_else(|| AppError::new("API Key 还在读取，请稍后再试"))?;
        keys.set(kind, &value).map_err(AppError::new)?;
        if let Ok((_, pipeline)) = self.inner.ready() {
            pipeline.wake();
        }
        Ok(if value.trim().is_empty() {
            format!("已清除 {} API Key", kind.label())
        } else {
            format!("已保存 {} API Key", kind.label())
        })
    }
}
