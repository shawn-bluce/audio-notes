//! Pure rules: how a stage looks from this Mac ([`stage_view`], the simplified
//! lease of design D6) and whether a stage may be started
//! ([`check_transcription`] / [`check_summary`], spec "运行规则"). Refusals are
//! Chinese sentences meant to be shown as-is.

use an_core::{Overrides, Speakers, TranscriptView, Utterance};
use an_store::{DeviceInfo, JobFile, Recording, Stage, StageState};
use chrono::{DateTime, TimeDelta, Utc};

/// A stage held by another Mac whose heartbeat is older than this is shown as
/// interrupted (and never executed automatically).
pub const HEARTBEAT_STALE: TimeDelta = TimeDelta::minutes(5);
/// How often the holder refreshes `heartbeat_at` while a stage is active.
pub const HEARTBEAT_EVERY: TimeDelta = TimeDelta::seconds(30);

/// How a stage looks from this Mac.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageView {
    /// 未开始.
    Idle,
    /// Waiting to run. `here`: this Mac holds it.
    Queued {
        here: bool,
        device_name: String,
    },
    /// 进行中. `here`: on this Mac; otherwise "正在 <device_name> 上进行".
    Running {
        here: bool,
        device_name: String,
    },
    /// Held by another Mac whose heartbeat stopped >5 minutes ago:
    /// "已中断（<device_name>）". Only a manual rerun restarts it.
    Interrupted {
        device_name: String,
    },
    Done,
    /// 失败, with the readable error.
    Failed(String),
}

impl StageView {
    /// Queued or running (here or on a live Mac): can't be started again.
    pub fn is_active(&self) -> bool {
        matches!(self, StageView::Queued { .. } | StageView::Running { .. })
    }

    /// Short Chinese status for the UI.
    pub fn label(&self) -> String {
        match self {
            StageView::Idle => "未开始".into(),
            StageView::Queued { here: true, .. } => "排队中".into(),
            StageView::Running { here: true, .. } => "进行中".into(),
            StageView::Queued { device_name, .. } | StageView::Running { device_name, .. } => {
                format!("正在 {device_name} 上进行")
            }
            StageView::Interrupted { device_name } => format!("已中断（{device_name}）"),
            StageView::Done => "成功".into(),
            StageView::Failed(_) => "失败".into(),
        }
    }
}

/// Classifies `stage` for this Mac (`me`) at `now`. A stage this Mac holds is
/// always "here", however old its heartbeat: the scheduler resumes it.
pub fn stage_view(stage: &Stage, me: &DeviceInfo, now: DateTime<Utc>) -> StageView {
    match stage.state {
        StageState::Idle => return StageView::Idle,
        StageState::Done => return StageView::Done,
        StageState::Failed => return StageView::Failed(stage.error.clone()),
        StageState::Queued | StageState::Running => {}
    }
    let Some(holder) = &stage.holder else {
        return StageView::Interrupted {
            device_name: "未知设备".into(),
        };
    };
    let device_name = if holder.device_name.trim().is_empty() {
        "另一台 Mac".to_string()
    } else {
        holder.device_name.clone()
    };
    let here = holder.device_id == me.id;
    let fresh = stage
        .heartbeat_at
        .is_some_and(|hb| now - hb <= HEARTBEAT_STALE);
    if !here && !fresh {
        return StageView::Interrupted { device_name };
    }
    if stage.state == StageState::Queued {
        StageView::Queued { here, device_name }
    } else {
        StageView::Running { here, device_name }
    }
}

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

/// The recording's effective transcript (edits applied) has at least one
/// sentence.
pub fn has_text(rec: &Recording) -> bool {
    rec.transcript.as_ref().is_some_and(|t| {
        !TranscriptView::new(&t.utterances, &rec.edits.speakers(), &rec.edits.overrides).is_empty()
    })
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
        return Err("请先在设置里填写语音识别（豆包）API Key".into());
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
        return Err("请先在设置里填写 DeepSeek API Key".into());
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
        _ => return Err("请先完成语音识别".into()),
    }
    if !has_text {
        return Err("没有可总结的文字".into());
    }
    Ok(())
}
