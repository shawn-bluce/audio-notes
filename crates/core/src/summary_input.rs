//! The user message sent to the LLM for an AI summary: a few lines about the
//! recording, then the effective transcript. Byte-for-byte the format of the
//! Go app's `summarize.BuildInput`, plus a line of hotwords if there are any.
//!
//! The recording time (with weekday) lets the model turn "下周一" into a
//! date; the speaker line says up front who is "我", or that nobody is; the
//! user's background note is fenced with `<<<` / `>>>` so it cannot be
//! mistaken for the transcript.

use std::fmt::{Display, Write};

use chrono::{DateTime, TimeZone};

use crate::textfmt;
use crate::transcript::TranscriptView;

/// The most hotwords sent along. The newest come first in the list.
const MAX_HOTWORDS: usize = 300;

/// Builds the model input. `recorded_at` is formatted in its own zone, so
/// pass local time; `duration_ms` 0 means unknown; `note` is the background
/// note ("" for none).
pub fn build_input<Tz: TimeZone>(
    recorded_at: &DateTime<Tz>,
    duration_ms: i64,
    note: &str,
    hotwords: &[String],
    transcript: &TranscriptView,
) -> String
where
    Tz::Offset: Display,
{
    let mut b = String::new();
    // Writing to a String cannot fail.
    let _ = writeln!(
        b,
        "录音时间：{}",
        textfmt::date_time_with_weekday(recorded_at)
    );
    if duration_ms >= 60_000 {
        let _ = writeln!(b, "时长：约 {} 分钟", textfmt::minutes(duration_ms));
    } else if duration_ms > 0 {
        b.push_str("时长：不到 1 分钟\n");
    }
    let labels = transcript.labels();
    if !labels.is_empty() {
        let _ = writeln!(b, "说话人：{}", labels.join("、"));
    }
    if !transcript.has_me() {
        b.push_str("没有说话人被标为\"我\"。\n");
    }
    if !hotwords.is_empty() {
        let words = &hotwords[..hotwords.len().min(MAX_HOTWORDS)];
        let _ = writeln!(b, "热词：{}", words.join("、"));
    }
    let note = note.trim();
    if !note.is_empty() {
        let _ = writeln!(b, "背景说明（读者提供）：\n<<<\n{note}\n>>>");
    }
    b.push('\n');
    b.push_str(&transcript.full_text());
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Overrides, Speakers, Utterance};
    use chrono::FixedOffset;

    fn at() -> DateTime<FixedOffset> {
        // A Monday.
        FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 2, 15, 30, 0)
            .unwrap()
    }

    fn view(me: Option<&str>) -> TranscriptView {
        let utts = [
            Utterance {
                start_ms: 0,
                end_ms: 0,
                speaker: "1".into(),
                text: "甲。".into(),
            },
            Utterance {
                start_ms: 1000,
                end_ms: 0,
                speaker: "2".into(),
                text: "乙。".into(),
            },
        ];
        let sp = Speakers {
            me: me.map(str::to_owned),
            ..Default::default()
        };
        TranscriptView::new(&utts, &sp, &Overrides::new())
    }

    // Ported from Go TestBuildInputHeader.
    #[test]
    fn header() {
        let got = build_input(&at(), 185_000, "", &[], &view(Some("2")));
        let want = "录音时间：2026-11-02 15:30（星期一）\n时长：约 3 分钟\n说话人：说话人 1、我\n\n[0:00] 说话人 1: 甲。\n[0:01] 我: 乙。";
        assert_eq!(got, want);
        // Nobody marked as me (or a stale id): the model is told so.
        let got = build_input(&at(), 0, "", &[], &view(Some("9")));
        assert!(
            got.contains("没有说话人被标为\"我\"") && !got.contains("时长"),
            "{got}"
        );
        let got = build_input(&at(), 4000, "", &[], &view(None));
        assert!(
            got.contains("时长：不到 1 分钟") && !got.contains("背景说明"),
            "{got}"
        );
        // The user's note sits between the header and the transcript, fenced.
        let got = build_input(&at(), 185_000, " 周会\n讨论预算 ", &[], &view(Some("2")));
        let want = "录音时间：2026-11-02 15:30（星期一）\n时长：约 3 分钟\n说话人：说话人 1、我\n背景说明（读者提供）：\n<<<\n周会\n讨论预算\n>>>\n\n[0:00] 说话人 1: 甲。\n[0:01] 我: 乙。";
        assert_eq!(got, want);
    }

    #[test]
    fn hotwords() {
        let words: Vec<String> = (0..400).map(|i| format!("词{i}")).collect();
        let got = build_input(&at(), 0, "周会", &words[..2], &view(Some("2")));
        assert!(
            got.contains("说话人：说话人 1、我\n热词：词0、词1\n背景说明"),
            "{got}"
        );
        let got = build_input(&at(), 0, "", &words, &view(Some("2")));
        assert!(got.contains("、词299\n") && !got.contains("词300"));
    }

    // Go TestSummaryPromptUsesSpeakerNames / TestSummaryPromptMarksMe, plus
    // corrections: deleted sentences are not sent and do not number speakers.
    #[test]
    fn uses_names_me_and_corrections() {
        let utts = [
            Utterance {
                start_ms: 0,
                end_ms: 0,
                speaker: "9".into(),
                text: "删掉的。".into(),
            },
            Utterance {
                start_ms: 500,
                end_ms: 0,
                speaker: "1".into(),
                text: "你好。".into(),
            },
            Utterance {
                start_ms: 8000,
                end_ms: 0,
                speaker: "2".into(),
                text: "好的。".into(),
            },
            Utterance {
                start_ms: 9000,
                end_ms: 0,
                speaker: "".into(),
                text: "  ".into(),
            },
        ];
        let sp = Speakers {
            names: [("2".into(), "李四".into())].into(),
            me: Some("1".into()),
            ..Default::default()
        };
        let overrides: Overrides = [(0, String::new()), (1, "您好。".into())].into();
        let got = build_input(
            &at(),
            61_000,
            "",
            &[],
            &TranscriptView::new(&utts, &sp, &overrides),
        );
        assert_eq!(
            got,
            "录音时间：2026-11-02 15:30（星期一）\n时长：约 1 分钟\n说话人：我、李四\n\n[0:00] 我: 您好。\n[0:08] 李四: 好的。"
        );
    }

    #[test]
    fn no_speakers_at_all() {
        let utts = [Utterance {
            start_ms: 0,
            end_ms: 0,
            speaker: "".into(),
            text: "一".into(),
        }];
        let got = build_input(
            &at(),
            0,
            "",
            &[],
            &TranscriptView::new(&utts, &Speakers::default(), &Overrides::new()),
        );
        assert_eq!(
            got,
            "录音时间：2026-11-02 15:30（星期一）\n没有说话人被标为\"我\"。\n\n[0:00] 一"
        );
    }
}
