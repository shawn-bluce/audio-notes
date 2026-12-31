//! Pure rules: whether a stage may be started ([`check_transcription`] /
//! [`check_summary`], spec "运行规则"). Refusals are Chinese sentences meant to
//! be shown as-is. How a stage looks from this Mac is [`stage_view`].

use an_core::{Overrides, Speakers, TranscriptView, Utterance};
use an_store::{DeviceInfo, JobFile, Recording, StageState};
pub use an_store::{HEARTBEAT_STALE, StageView, stage_view};
use chrono::{DateTime, TimeDelta, Utc};

/// How often the holder refreshes `heartbeat_at` while a stage is active.
pub const HEARTBEAT_EVERY: TimeDelta = TimeDelta::seconds(30);

pub(crate) const NO_ASR_KEY: &str = "请先在设置里填写语音识别（豆包）API Key";
pub(crate) const NO_LLM_KEY: &str = "请先在设置里填写 DeepSeek API Key";

/// Whether speech recognition may be started (or rerun) on `rec` now.
/// `asr_key`: a Volcengine key is configured.
pub fn check_transcription(
    rec: &Recording,
    asr_key: bool,
    me: &DeviceInfo,
    now: DateTime<Utc>,
) -> Result<(), String> {
    transcription_rules(&rec.job, asr_key, me, now)
}

/// Whether the AI summary may be started (or rerun) on `rec` now.
/// `llm_key`: a DeepSeek key is configured.
pub fn check_summary(
    rec: &Recording,
    llm_key: bool,
    me: &DeviceInfo,
    now: DateTime<Utc>,
) -> Result<(), String> {
    summary_rules(&rec.job, has_text(rec), llm_key, me, now)
}

/// Speech recognition never ran on `rec`, and could.
pub fn never_transcribed(rec: &Recording) -> bool {
    rec.job.transcription.state == StageState::Idle && rec.audio.is_some() && !rec.is_corrupt()
}

/// The recording's effective transcript (edits applied) has at least one
/// sentence.
pub fn has_text(rec: &Recording) -> bool {
    rec.transcript_view().is_some_and(|v| !v.is_empty())
}

pub(crate) fn utterances_have_text(utts: &[Utterance]) -> bool {
    !TranscriptView::new(utts, &Speakers::default(), &Overrides::default()).is_empty()
}

pub(crate) fn transcription_rules(
    job: &JobFile,
    asr_key: bool,
    me: &DeviceInfo,
    now: DateTime<Utc>,
) -> Result<(), String> {
    if !asr_key {
        return Err(NO_ASR_KEY.into());
    }
    match stage_view(&job.transcription, me, now) {
        StageView::Queued { here: true, .. } | StageView::Running { here: true, .. } => {
            return Err("语音识别正在进行中".into());
        }
        StageView::Queued { device_name, .. } | StageView::Running { device_name, .. } => {
            return Err(format!("语音识别正在 {device_name} 上进行"));
        }
        _ => {}
    }
    match stage_view(&job.summary, me, now) {
        StageView::Queued { here: true, .. } | StageView::Running { here: true, .. } => {
            Err("AI 总结正在进行中，完成后才能重跑语音识别".into())
        }
        StageView::Queued { device_name, .. } | StageView::Running { device_name, .. } => Err(
            format!("AI 总结正在 {device_name} 上进行，完成后才能重跑语音识别"),
        ),
        _ => Ok(()),
    }
}

pub(crate) fn summary_rules(
    job: &JobFile,
    has_text: bool,
    llm_key: bool,
    me: &DeviceInfo,
    now: DateTime<Utc>,
) -> Result<(), String> {
    if !llm_key {
        return Err(NO_LLM_KEY.into());
    }
    match stage_view(&job.summary, me, now) {
        StageView::Queued { here: true, .. } | StageView::Running { here: true, .. } => {
            return Err("AI 总结正在进行中".into());
        }
        StageView::Queued { device_name, .. } | StageView::Running { device_name, .. } => {
            return Err(format!("AI 总结正在 {device_name} 上进行"));
        }
        _ => {}
    }
    match stage_view(&job.transcription, me, now) {
        StageView::Done => {}
        v if v.is_active() => return Err("语音识别还没有完成".into()),
        // A rerun that led nowhere: there still is a transcript.
        _ if !job.transcription.result_run().is_empty() => {}
        _ => return Err("请先完成语音识别".into()),
    }
    if !has_text {
        return Err("没有可总结的文字".into());
    }
    Ok(())
}
