//! Markdown export of one recording: readable on its own and at home in any
//! notes app.
//!
//! Layout: an H1 title; a facts list (recording time with weekday,
//! duration, source, tags, background note; missing ones omitted); with a
//! summary, an "AI 总结" section (paragraphs under their headings, then the attention,
//! conclusions, action items -- task-list items with the user's own first --
//! and key points sections, titled as the summary's template names them, and
//! "由 <模型> 按「<模板>」模板生成"); with
//! a successful transcription, a "识别结果" section with a new paragraph,
//! headed `**[m:ss] 标签**`, at every change of speaker.

use std::collections::BTreeSet;
use std::fmt::Write;

use chrono::{DateTime, FixedOffset};

use crate::model::{Source, Summary};
use crate::template::SummaryTemplate;
use crate::textfmt::{self, one_line};
use crate::transcript::TranscriptView;

/// Longest title part of a default file name, in chars (keeps names well
/// inside the 255-byte limit; CJK is 3 bytes a char).
pub const MAX_FILE_TITLE_CHARS: usize = 60;

/// Everything one exported recording shows.
#[derive(Debug, Clone, Copy)]
pub struct ExportNote<'a> {
    pub title: &'a str,
    /// Formatted in its own zone: pass local time.
    pub recorded_at: DateTime<FixedOffset>,
    /// 0: unknown.
    pub duration_ms: i64,
    pub source: Source,
    pub tags: &'a [String],
    /// The background note for the AI summary; "" for none.
    pub context: &'a str,
    /// The finished summary, the model that wrote it and the template it
    /// was written with.
    pub summary: Option<(&'a Summary, &'a str, SummaryTemplate)>,
    /// Indexes of the action items the user checked off.
    pub done: &'a BTreeSet<usize>,
    /// `Some` when speech recognition succeeded (possibly with no speech).
    pub transcript: Option<&'a TranscriptView>,
}

/// Renders the note as Markdown.
pub fn markdown(n: &ExportNote<'_>) -> String {
    let mut b = String::new();
    // Writing to a String cannot fail.
    let _ = write!(b, "# {}\n\n", one_line(n.title));
    let _ = writeln!(
        b,
        "- 录音时间：{}",
        textfmt::date_time_with_weekday(&n.recorded_at)
    );
    if n.duration_ms > 0 {
        let _ = writeln!(b, "- 时长：{}", textfmt::clock(n.duration_ms));
    }
    let _ = writeln!(b, "- 来源：{}", n.source.label());
    if !n.tags.is_empty() {
        let _ = writeln!(b, "- 标签：{}", n.tags.join("、"));
    }
    let context = one_line(n.context);
    if !context.is_empty() {
        let _ = writeln!(b, "- 背景说明：{context}");
    }

    if let Some((s, model, template)) = n.summary {
        let labels = template.labels();
        b.push_str("\n## AI 总结\n");
        let sections = s.sections();
        if sections.iter().all(|(heading, _)| heading.is_none()) {
            let text = s.summary.trim();
            if !text.is_empty() {
                let _ = write!(b, "\n{text}\n");
            }
        } else {
            for (heading, text) in sections {
                let heading = one_line(heading.unwrap_or_default());
                let _ = write!(b, "\n### {heading}\n\n{text}\n");
            }
        }
        list(&mut b, labels.attention, &s.attention);
        list(&mut b, labels.conclusions, &s.conclusions);
        if !s.action_items.is_empty() {
            let _ = write!(b, "\n### {}\n\n", labels.actions);
            for (i, a) in s.action_items_mine_first() {
                let check = if n.done.contains(&i) { 'x' } else { ' ' };
                let _ = write!(b, "- [{check}] {}", one_line(&a.task));
                let mut meta = Vec::new();
                if a.mine {
                    meta.push("我的".to_owned());
                }
                if let Some(owner) = a.display_owner() {
                    meta.push(format!("负责人：{}", one_line(owner)));
                }
                if let Some(due) = a.display_due() {
                    meta.push(format!("截止：{}", one_line(due)));
                }
                if !meta.is_empty() {
                    let _ = write!(b, "（{}）", meta.join("，"));
                }
                b.push('\n');
            }
        }
        list(&mut b, labels.key_points, &s.key_points);
        let model = model.trim();
        if !model.is_empty() {
            let _ = write!(b, "\n*由 {model} 按「{}」模板生成*\n", template.name());
        }
    }

    if let Some(t) = n.transcript {
        b.push_str("\n## 识别结果\n");
        transcript(&mut b, t);
    }
    b
}

fn list(b: &mut String, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let _ = write!(b, "\n### {title}\n\n");
    for it in items {
        let _ = writeln!(b, "- {}", one_line(it));
    }
}

fn transcript(b: &mut String, t: &TranscriptView) {
    if t.is_empty() {
        b.push_str("\n（没有识别到语音）\n");
        return;
    }
    for s in t.sentences() {
        if s.turn_start {
            let label = t
                .label(&s.speaker)
                .map(|l| format!(" {l}"))
                .unwrap_or_default();
            let _ = write!(b, "\n**[{}]{label}**\n", textfmt::clock(s.start_ms));
        }
        b.push_str(&s.text);
        b.push('\n');
    }
}

/// The save dialog's default name: "2026-11-02 1530 标题.md". Characters
/// file systems reject (`/ \ : * ? " < > |` and control characters) become
/// spaces, whitespace runs collapse, leading/trailing dots and spaces go,
/// and the title part is cut to 60 chars.
pub fn default_file_name(recorded_at: &DateTime<FixedOffset>, title: &str) -> String {
    let replaced: String = title
        .chars()
        .map(|c| {
            if r#"/\:*?"<>|"#.contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = one_line(&replaced);
    let clean: String = clean
        .trim_matches(['.', ' '])
        .chars()
        .take(MAX_FILE_TITLE_CHARS)
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let mut name = recorded_at.format("%Y-%m-%d %H%M").to_string();
    if !clean.is_empty() {
        name.push(' ');
        name.push_str(clean);
    }
    name.push_str(".md");
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ActionItem, Overrides, Speakers, Utterance};
    use chrono::TimeZone;

    fn at() -> DateTime<FixedOffset> {
        // A Monday.
        FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 2, 15, 30, 0)
            .unwrap()
    }

    fn u(start_ms: i64, speaker: &str, text: &str) -> Utterance {
        Utterance {
            start_ms,
            end_ms: start_ms + 1000,
            speaker: speaker.into(),
            text: text.into(),
        }
    }

    fn bare<'a>(title: &'a str) -> ExportNote<'a> {
        ExportNote {
            title,
            recorded_at: at(),
            duration_ms: 0,
            source: Source::Recorded,
            tags: &[],
            context: "",
            summary: None,
            done: const { &BTreeSet::new() },
            transcript: None,
        }
    }

    #[test]
    fn headings_and_checked_items() {
        let summary = Summary {
            summary: "讨论了排期。\n\n定了日期。".into(),
            headings: vec!["排期".into(), "日期".into()],
            action_items: vec![
                ActionItem {
                    task: "压测".into(),
                    ..Default::default()
                },
                ActionItem {
                    task: "写方案".into(),
                    mine: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let done = BTreeSet::from([1]);
        let got = markdown(&ExportNote {
            summary: Some((&summary, "", SummaryTemplate::Meeting)),
            done: &done,
            ..bare("t")
        });
        assert!(
            got.ends_with(
                "\n## AI 总结\n\n### 排期\n\n讨论了排期。\n\n### 日期\n\n定了日期。\n\n\
                 ### 待办\n\n- [x] 写方案（我的）\n- [ ] 压测\n"
            ),
            "{got}"
        );
    }

    // Ported from Go TestMarkdownFull; the source line follows the spec
    // ("录制"/"导入").
    #[test]
    fn markdown_full() {
        let summary = Summary {
            summary: "讨论了排期。\n\n定了日期。".into(),
            key_points: vec!["先做转写".into()],
            conclusions: vec!["下周三上线".into()],
            attention: vec!["压测时间紧".into()],
            action_items: vec![
                ActionItem {
                    task: "压测".into(),
                    owner: "蔺骁".into(),
                    due: "周一前".into(),
                    mine: false,
                    ..Default::default()
                },
                // Padded: still the user, so no owner line.
                ActionItem {
                    task: "写方案".into(),
                    owner: " 你 ".into(),
                    due: "周五（11 月 6 日）".into(),
                    mine: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let utts = [
            u(0, "7", "大家好。"),
            u(2000, "7", "开始吧。"),
            u(5000, "2", "好的。"),
            u(9000, "2", " "),
        ];
        let speakers = Speakers {
            names: [("7".into(), "张总".into())].into(),
            me: Some("2".into()),
            ..Default::default()
        };
        let view = TranscriptView::new(&utts, &speakers, &Overrides::new());
        let got = markdown(&ExportNote {
            duration_ms: 185_000,
            context: "周会\n讨论排期",
            summary: Some((&summary, "deepseek-flash", SummaryTemplate::Meeting)),
            transcript: Some(&view),
            ..bare("Q4 规划")
        });
        let want = "# Q4 规划

- 录音时间：2026-11-02 15:30（星期一）
- 时长：3:05
- 来源：录制
- 背景说明：周会 讨论排期

## AI 总结

讨论了排期。

定了日期。

### 值得你关注

- 压测时间紧

### 重要结论

- 下周三上线

### 待办

- [ ] 写方案（我的，截止：周五（11 月 6 日））
- [ ] 压测（负责人：蔺骁，截止：周一前）

### 要点

- 先做转写

*由 deepseek-flash 按「会议」模板生成*

## 识别结果

**[0:00] 张总**
大家好。
开始吧。

**[0:05] 我**
好的。
";
        assert_eq!(got, want);
    }

    // Ported from Go TestMarkdownBare (source "导入" per the spec).
    #[test]
    fn markdown_bare() {
        let empty = TranscriptView::default();
        let got = markdown(&ExportNote {
            source: Source::Imported,
            transcript: Some(&empty),
            ..bare("x")
        });
        assert!(!got.contains("时长") && !got.contains("AI 总结"), "{got}");
        assert!(
            got.contains("- 来源：导入\n") && got.contains("（没有识别到语音）"),
            "{got}"
        );
        // Not transcribed yet: title and facts only.
        assert_eq!(
            markdown(&bare("x")),
            "# x\n\n- 录音时间：2026-11-02 15:30（星期一）\n- 来源：录制\n"
        );
    }

    // Go TestTagsAndListFilters: tags are exported.
    #[test]
    fn markdown_tags_and_corrections() {
        let tags = vec!["工作".to_owned(), "鲲穹 项目".to_owned(), "work".to_owned()];
        let utts = [
            u(0, "1", "我们用昆琼平台"),
            u(1000, "2", "嗯"),
            u(2000, "1", "好"),
            u(3000, "", "旁白"),
        ];
        let overrides: Overrides = [(0, "我们用鲲穹平台".into()), (1, String::new())].into();
        let view = TranscriptView::new(&utts, &Speakers::default(), &overrides);
        let got = markdown(&ExportNote {
            tags: &tags,
            transcript: Some(&view),
            ..bare("x")
        });
        assert!(got.contains("- 标签：工作、鲲穹 项目、work\n"), "{got}");
        // The deleted sentence is gone, so speaker 1 keeps talking; a
        // sentence without a speaker starts an unlabelled paragraph.
        assert!(
            got.ends_with(
                "## 识别结果\n\n**[0:00] 说话人 1**\n我们用鲲穹平台\n好\n\n**[0:03]**\n旁白\n"
            ),
            "{got}"
        );
    }

    #[test]
    fn markdown_summary_without_optional_parts() {
        let summary = Summary {
            summary: "只有正文。".into(),
            ..Default::default()
        };
        let got = markdown(&ExportNote {
            summary: Some((&summary, "", SummaryTemplate::Meeting)),
            ..bare("x")
        });
        assert!(got.ends_with("\n## AI 总结\n\n只有正文。\n"), "{got}");
    }

    #[test]
    fn markdown_uses_the_template_labels() {
        let summary = Summary {
            summary: "候选人背景。".into(),
            key_points: vec!["做过三年支付".into()],
            conclusions: vec!["基础扎实".into()],
            attention: vec!["追问离职原因".into()],
            action_items: vec![ActionItem {
                task: "约二面".into(),
                mine: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let got = markdown(&ExportNote {
            summary: Some((&summary, "deepseek-flash", SummaryTemplate::Interview)),
            ..bare("面试")
        });
        let titles: Vec<&str> = got.lines().filter(|l| l.starts_with("### ")).collect();
        assert_eq!(
            titles,
            [
                "### 需要追问",
                "### 评估与判断",
                "### 后续跟进",
                "### 关键发现"
            ]
        );
        assert!(
            got.ends_with("*由 deepseek-flash 按「访谈」模板生成*\n"),
            "{got}"
        );
    }

    // Go TestFileName, adapted: the spec replaces illegal characters with
    // spaces and collapses them.
    #[test]
    fn file_name() {
        assert_eq!(
            default_file_name(&at(), "A/B 测试复盘"),
            "2026-11-02 1530 A B 测试复盘.md"
        );
        assert_eq!(
            default_file_name(&at(), " a/b:c*?\"<>| \t"),
            "2026-11-02 1530 a b c.md"
        );
        let long: String = std::iter::repeat_n('长', 70).collect();
        let want: String = std::iter::repeat_n('长', 60).collect();
        assert_eq!(
            default_file_name(&at(), &long),
            format!("2026-11-02 1530 {want}.md")
        );
        assert_eq!(default_file_name(&at(), " .. "), "2026-11-02 1530.md");
        assert_eq!(
            default_file_name(&at(), ".hidden"),
            "2026-11-02 1530 hidden.md"
        );
        // Cutting at 60 does not leave a trailing space.
        let spaced = format!("{} x", "长".repeat(59));
        assert_eq!(
            default_file_name(&at(), &spaced),
            format!("2026-11-02 1530 {}.md", "长".repeat(59))
        );
    }
}
