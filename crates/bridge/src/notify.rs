//! What a system notification for a finished stage says. Posting it (and
//! asking for permission) is Swift's job.

use an_pipeline::{StageEnd, StageEvent, StageKind};

/// What to show when a notification is clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NotifyTarget {
    Summary,
    Transcript,
    /// The status card of the stage that failed.
    Stage,
}

/// A notification about one recording. Never contains transcript or summary
/// text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StageNotice {
    pub recording: String,
    /// `{recording}:{stage}`: a newer notification for the same recording
    /// and stage replaces the older one.
    pub identifier: String,
    pub target: NotifyTarget,
    /// The recording's current title.
    pub title: String,
    pub body: String,
}

/// Longest failure reason shown, in chars.
const MAX_ERROR_CHARS: usize = 80;

pub(crate) fn content(ev: &StageEvent, title: String) -> StageNotice {
    let (stage, what) = match ev.stage {
        StageKind::Transcription => ("transcription", "语音识别"),
        StageKind::Summary => ("summary", "AI 总结"),
    };
    let (target, body) = match &ev.end {
        StageEnd::TranscriptionDone { speech: false, .. } => (
            NotifyTarget::Transcript,
            "语音识别完成，但没有识别到说话内容。".to_string(),
        ),
        StageEnd::TranscriptionDone {
            summary_started: true,
            ..
        } => (
            NotifyTarget::Transcript,
            "语音识别已完成，正在生成 AI 总结。".to_string(),
        ),
        StageEnd::TranscriptionDone { .. } => (
            NotifyTarget::Transcript,
            "语音识别已完成，点击查看转写。".to_string(),
        ),
        StageEnd::SummaryDone => (
            NotifyTarget::Summary,
            "AI 总结已生成，点击查看。".to_string(),
        ),
        StageEnd::Failed { error } => (
            NotifyTarget::Stage,
            format!("{what}失败：{}", truncate(error.trim(), MAX_ERROR_CHARS)),
        ),
    };
    StageNotice {
        recording: ev.id.clone(),
        identifier: format!("{}:{stage}", ev.id),
        target,
        title,
        body,
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(stage: StageKind, end: StageEnd) -> StageNotice {
        let ev = StageEvent {
            id: "20261108-101500-abc123".into(),
            stage,
            end,
        };
        content(&ev, "周会".into())
    }

    #[test]
    fn content_per_outcome() {
        let t = StageKind::Transcription;
        let done = |speech, summary_started| StageEnd::TranscriptionDone {
            speech,
            summary_started,
        };
        let n = notice(t, done(true, false));
        assert_eq!(n.identifier, "20261108-101500-abc123:transcription");
        assert_eq!(n.target, NotifyTarget::Transcript);
        assert_eq!(n.title, "周会");
        assert_eq!(n.body, "语音识别已完成，点击查看转写。");
        assert_eq!(
            notice(t, done(true, true)).body,
            "语音识别已完成，正在生成 AI 总结。"
        );
        assert_eq!(
            notice(t, done(false, false)).body,
            "语音识别完成，但没有识别到说话内容。"
        );
        let n = notice(StageKind::Summary, StageEnd::SummaryDone);
        assert_eq!(n.identifier, "20261108-101500-abc123:summary");
        assert_eq!(n.target, NotifyTarget::Summary);
        assert_eq!(n.body, "AI 总结已生成，点击查看。");
        let failed = |e: &str| StageEnd::Failed { error: e.into() };
        let n = notice(t, failed("请先在设置里填写语音识别（豆包）API Key"));
        assert_eq!(n.target, NotifyTarget::Stage);
        assert_eq!(
            n.body,
            "语音识别失败：请先在设置里填写语音识别（豆包）API Key"
        );
        assert_eq!(
            notice(StageKind::Summary, failed(" 余额不足 ")).body,
            "AI 总结失败：余额不足"
        );
    }

    #[test]
    fn long_errors_are_truncated() {
        let long = "错".repeat(200);
        let body = notice(StageKind::Summary, StageEnd::Failed { error: long }).body;
        let reason = body.strip_prefix("AI 总结失败：").unwrap();
        assert_eq!(reason.chars().count(), MAX_ERROR_CHARS);
        assert!(reason.ends_with('…'));
    }
}
