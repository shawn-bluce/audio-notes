//! Everything the user can change: titles, tags, proofreading, stages,
//! settings, keys, hotwords. All of these write files and are blocking.

use std::path::Path;
use std::time::Duration;

use an_core::{Speakers, SummaryTemplate};
use an_store::{EFFORTS, Library, Settings, StoreError};

use crate::keychain::KeyKind;
use crate::{AppCore, AppError, AppResult};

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

    /// Changes the speakers of `id`, unless its transcript was redone since
    /// `run` (the edit would apply to different speakers).
    fn write_speakers(
        &self,
        id: &str,
        run: &str,
        what: &str,
        f: impl FnOnce(&mut Speakers),
    ) -> AppResult<()> {
        self.write(what, |lib| {
            lib.update_edits(id, |e| {
                if e.transcript_run != run {
                    return Err("转写已经更新，请重试".into());
                }
                let mut speakers = e.speakers();
                f(&mut speakers);
                e.set_speakers(speakers);
                Ok(())
            })
        })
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
        if self.rec(&id).is_some_and(|r| r.meta.title == title.trim()) {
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

    /// Starts (or reruns) speech recognition. A rerun deletes proofreading
    /// and the summary.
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
        let original = self.rec(&id).and_then(|r| {
            let t = r.transcript.as_ref()?;
            Some(t.utterances.get(index)?.text.trim().to_string())
        });
        self.write("修改句子", |lib| {
            lib.update_edits(&id, |e| {
                if e.transcript_run != run {
                    return Err("转写已经更新，请重新修改".into());
                }
                if original.as_deref() == Some(text.as_str()) {
                    e.overrides.remove(&index);
                } else {
                    e.overrides.insert(index, text);
                }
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
            "" => an_store::DEFAULT_MODEL,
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

    // ----- API keys (this Mac's Keychain) -----

    /// The saved key, for the Settings field; "" when none.
    pub fn api_key(&self, kind: KeyKind) -> String {
        self.inner
            .keys
            .get()
            .and_then(|k| k.get(kind))
            .unwrap_or_default()
    }

    /// Saves a key, or clears it when empty. Returns what to tell the user.
    pub fn set_api_key(&self, kind: KeyKind, value: String) -> AppResult<String> {
        let keys = self
            .inner
            .keys
            .get()
            .ok_or_else(|| AppError::new("钥匙串还在读取，请稍后再试"))?;
        keys.set(kind, &value).map_err(AppError::new)?;
        if let Ok((_, pipeline)) = self.inner.ready() {
            pipeline.wake();
        }
        Ok(if value.trim().is_empty() {
            format!("已清除 {} API Key", kind.label())
        } else {
            format!("已保存 {} API Key 到钥匙串", kind.label())
        })
    }
}
