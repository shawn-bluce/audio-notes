//! What each tool answers: recordings in, Chinese text for the model out.
//! Nothing here touches the disk. `Err` is a message for the model as well.

use std::fmt::Write;
use std::sync::Arc;

use an_core::export::{ExportNote, markdown};
use an_core::search::{self, SearchDoc};
use an_core::textfmt::{clock, date_time_with_weekday, one_line};
use an_core::{Sentence, TranscriptView};
use an_store::{DeviceInfo, Recording, Stage, StageView, stage_view};
use chrono::{NaiveDate, Utc};
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

type Answer = Result<String, String>;
type Recordings = [Arc<Recording>];

const LIST_LIMIT: usize = 50;
const MAX_LIST_LIMIT: usize = 200;
const SEARCH_LIMIT: usize = 10;
/// Matching sentences shown per found recording.
const SENTENCES_PER_HIT: usize = 5;
/// Longer sentences are cut around the match in search results.
const MAX_SENTENCE_CHARS: usize = 160;
/// About one transcript page: well below what clients accept as one answer
/// (Claude Code: 25,000 tokens; a Chinese character is about one).
const PAGE_CHARS: usize = 12_000;

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {
    /// 开始日期（含），格式 YYYY-MM-DD，按本机时区。
    pub from: Option<String>,
    /// 结束日期（含），格式 YYYY-MM-DD，按本机时区。
    pub to: Option<String>,
    /// 只看带这个标签的录音。
    pub tag: Option<String>,
    /// 最多返回多少条，默认 50，最大 200。
    pub limit: Option<usize>,
    /// 跳过前面多少条，用于翻页，默认 0。
    pub offset: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchParams {
    /// 关键词，用空格分开；每个词都要在同一条录音里出现（标题、标签、总结或转写），不区分大小写。
    pub query: String,
    /// 开始日期（含），格式 YYYY-MM-DD，按本机时区。
    pub from: Option<String>,
    /// 结束日期（含），格式 YYYY-MM-DD，按本机时区。
    pub to: Option<String>,
    /// 只搜带这个标签的录音。
    pub tag: Option<String>,
    /// 最多返回多少条录音，默认 10，最大 50。
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordingParams {
    /// 录音编号，例如 20261106-143012-a1b2c3，来自 list_recordings 或 search_recordings。
    pub id: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranscriptParams {
    /// 录音编号，例如 20261106-143012-a1b2c3，来自 list_recordings 或 search_recordings。
    pub id: String,
    /// 只看这个说话人的话，写转写里显示的名字，例如“我”“老张”“说话人 2”。
    pub speaker: Option<String>,
    /// 从录音的这个时间开始，格式 m:ss 或 h:mm:ss。
    pub start: Option<String>,
    /// 到录音的这个时间为止，格式 m:ss 或 h:mm:ss。
    pub end: Option<String>,
    /// 跳过符合条件的前多少句，用于翻页，默认 0。
    pub offset: Option<usize>,
}

pub fn list(recs: &Recordings, p: &ListParams) -> Answer {
    let found = filter(recs, p.from.as_deref(), p.to.as_deref(), p.tag.as_deref())?;
    let offset = p.offset.unwrap_or(0);
    let limit = p.limit.unwrap_or(LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
    let page: Vec<_> = found.iter().skip(offset).take(limit).collect();
    let mut out = if found.is_empty() {
        "没有符合条件的录音。\n".to_string()
    } else if page.is_empty() {
        format!("共 {} 条录音，offset={offset} 之后没有了。\n", found.len())
    } else {
        format!(
            "共 {} 条录音，从新到旧，这里是第 {}–{} 条。\n",
            found.len(),
            offset + 1,
            offset + page.len()
        )
    };
    if offset == 0 {
        let tags = an_core::tags::tag_counts(recs.iter().map(|r| r.meta.tags.as_slice()));
        if !tags.is_empty() {
            let tags: Vec<_> = tags.iter().map(|(t, n)| format!("{t}（{n}）")).collect();
            let _ = writeln!(out, "全部标签：{}", tags.join("、"));
        }
    }
    for rec in &page {
        let _ = write!(out, "\n{}", heading(rec));
        let _ = writeln!(out, "  {}", status(rec));
    }
    if offset + page.len() < found.len() && !page.is_empty() {
        let _ = writeln!(out, "\n还有更多：用 offset={} 继续。", offset + page.len());
    }
    Ok(out)
}

pub fn search(recs: &Recordings, p: &SearchParams) -> Answer {
    let terms = search::terms(&p.query);
    if terms.is_empty() {
        return Err("请提供关键词 query。只想按日期或标签查找时，用 list_recordings。".into());
    }
    let recs = filter(recs, p.from.as_deref(), p.to.as_deref(), p.tag.as_deref())?;
    let views: Vec<_> = recs
        .iter()
        .map(|r| r.transcript_view().unwrap_or_default())
        .collect();
    let texts: Vec<_> = views.iter().map(TranscriptView::plain_text).collect();
    let docs = recs.iter().zip(&texts).map(|(r, text)| SearchDoc {
        id: &r.id,
        title: &r.meta.title,
        tags: &r.meta.tags,
        created_at: r.meta.created_at,
        summary: r.summary.as_ref().map(|s| &s.summary),
        transcript: text,
    });
    let hits = search::search(&p.query, docs).map_err(|e| e.to_string())?;
    if hits.is_empty() {
        return Ok(
            "没有找到。每个关键词都要在同一条录音里出现，可以减少关键词或换个说法再试。\n".into(),
        );
    }
    let limit = p
        .limit
        .unwrap_or(SEARCH_LIMIT)
        .clamp(1, search::MAX_RESULTS);
    let more = if hits.len() == search::MAX_RESULTS {
        "至少"
    } else {
        ""
    };
    let mut out = format!(
        "找到{more} {} 条录音，最相关的在前，这里是前 {} 条。\n",
        hits.len(),
        hits.len().min(limit)
    );
    for hit in hits.iter().take(limit) {
        let Some(at) = recs.iter().position(|r| r.id == hit.id) else {
            continue;
        };
        let fields: Vec<_> = hit.fields.iter().map(|f| f.label()).collect();
        let _ = write!(out, "\n{}", heading(recs[at]));
        let _ = writeln!(out, "  命中：{}", fields.join("、"));
        if let Some(s) = &hit.summary_snippet {
            let _ = writeln!(out, "  总结：{}", s.text);
        }
        let (sentences, rest) = matching(&views[at], &terms);
        for s in sentences {
            let text = if s.text.chars().count() > MAX_SENTENCE_CHARS {
                search::snippet(&s.text, &terms, MAX_SENTENCE_CHARS / 2).map(|s| s.text)
            } else {
                None
            };
            let text = text.unwrap_or_else(|| one_line(&s.text));
            let _ = writeln!(out, "  {}", line(&views[at], s, &text));
        }
        if rest > 0 {
            let _ = writeln!(out, "  （转写里还有 {rest} 句匹配）");
        }
    }
    Ok(out)
}

pub fn recording(rec: &Recording) -> Answer {
    let view = rec.transcript_view();
    let mut out = markdown(&ExportNote {
        title: &rec.meta.title,
        recorded_at: rec.created_local().fixed_offset(),
        duration_ms: rec.meta.duration_ms as i64,
        source: rec.meta.source,
        tags: &rec.meta.tags,
        context: &rec.meta.summary_context,
        summary: rec
            .summary
            .as_ref()
            .map(|s| (&s.summary, s.model.as_str(), s.template())),
        done: rec.todos_done(),
        transcript: None,
    });
    let _ = write!(
        out,
        "\n## 状态\n\n- 录音编号：{}\n- 语音识别：{}\n",
        rec.id,
        stage(&rec.job.transcription, rec.transcript.is_some())
    );
    if let Some(v) = &view {
        let _ = writeln!(out, "- 转写：{}", extent(v));
    }
    let _ = writeln!(
        out,
        "- AI 总结：{}",
        stage(&rec.job.summary, rec.summary.is_some())
    );
    for problem in problems(rec) {
        let _ = writeln!(out, "- {problem}");
    }
    Ok(out)
}

pub fn transcript(rec: &Recording, p: &TranscriptParams) -> Answer {
    let title = one_line(&rec.meta.title);
    let Some(view) = rec.transcript_view() else {
        let mut why = format!(
            "《{title}》还没有转写。语音识别：{}。",
            stage(&rec.job.transcription, false)
        );
        for problem in problems(rec) {
            why.push_str(&problem);
        }
        return Err(why);
    };
    if view.is_empty() {
        return Ok(format!("《{title}》没有识别到语音。\n"));
    }
    let speaker = p
        .speaker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| find_speaker(&view, s))
        .transpose()?;
    let start = position(p.start.as_deref())?;
    let end = position(p.end.as_deref())?;
    let found: Vec<_> = view
        .sentences()
        .iter()
        .filter(|s| speaker.is_none_or(|id| s.speaker == id))
        .filter(|s| start.is_none_or(|ms| s.end_ms > ms))
        // The shown times drop the fraction of a second: include all of it.
        .filter(|s| end.is_none_or(|ms| s.start_ms < ms + 1000))
        .collect();

    let mut out = format!("《{title}》的转写：{}。\n", extent(&view));
    let offset = p.offset.unwrap_or(0);
    let mut body = String::new();
    let mut chars = 0;
    let mut shown = 0;
    for s in found.iter().skip(offset) {
        let line = line(&view, s, &one_line(&s.text));
        chars += line.chars().count() + 1;
        if shown > 0 && chars > PAGE_CHARS {
            break;
        }
        body.push_str(&line);
        body.push('\n');
        shown += 1;
    }
    if shown == 0 {
        let _ = writeln!(
            out,
            "符合条件的有 {} 句，offset={offset} 之后没有了。",
            found.len()
        );
        return Ok(out);
    }
    let next = offset + shown;
    let _ = write!(
        out,
        "符合条件的有 {} 句，这里是第 {}–{next} 句。\n\n{body}",
        found.len(),
        offset + 1
    );
    if next < found.len() {
        let _ = writeln!(out, "\n还没有读完：用 offset={next} 继续。");
    }
    Ok(out)
}

fn filter<'a>(
    recs: &'a Recordings,
    from: Option<&str>,
    to: Option<&str>,
    tag: Option<&str>,
) -> Result<Vec<&'a Arc<Recording>>, String> {
    let from = date(from)?;
    let to = date(to)?;
    let tag = tag.map(str::trim).filter(|t| !t.is_empty());
    let tag = tag.map(search::fold);
    Ok(recs
        .iter()
        .filter(|r| {
            let day = r.created_local().date_naive();
            from.is_none_or(|d| day >= d)
                && to.is_none_or(|d| day <= d)
                && tag
                    .as_ref()
                    .is_none_or(|t| r.meta.tags.iter().any(|own| search::fold(own) == *t))
        })
        .collect())
}

fn date(s: Option<&str>) -> Result<Option<NaiveDate>, String> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map(Some)
        .map_err(|_| format!("日期“{s}”无效，格式是 YYYY-MM-DD，例如 2026-11-06。"))
}

/// `m:ss` or `h:mm:ss` as milliseconds.
fn position(s: Option<&str>) -> Result<Option<i64>, String> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let parts: Option<Vec<i64>> = s
        .split(':')
        .map(|p| p.parse::<u32>().ok().map(i64::from))
        .collect();
    let seconds = match parts.as_deref() {
        Some([m, s]) if *s < 60 => m * 60 + s,
        Some([h, m, s]) if *m < 60 && *s < 60 => h * 3600 + m * 60 + s,
        _ => {
            return Err(format!(
                "时间“{s}”无效，格式是 m:ss 或 h:mm:ss，例如 12:30。"
            ));
        }
    };
    Ok(Some(seconds * 1000))
}

/// The id of the speaker shown as `name` ("名字（我）" also answers to its
/// two parts).
fn find_speaker<'a>(view: &'a TranscriptView, name: &str) -> Result<&'a str, String> {
    let speakers = view.speakers();
    let is = |id: &&String| {
        view.label(id).as_deref() == Some(name)
            || speakers.name(id) == Some(name)
            || (name == "我" && speakers.is_me(id))
    };
    view.speaker_ids()
        .iter()
        .find(is)
        .map(String::as_str)
        .ok_or_else(|| {
            let labels = view.labels();
            if labels.is_empty() {
                "这条录音没有区分说话人。".into()
            } else {
                format!(
                    "没有叫“{name}”的说话人。这条录音里有：{}。",
                    labels.join("、")
                )
            }
        })
}

/// The sentences containing the most terms, in order, and how many more
/// contain any.
fn matching<'a>(view: &'a TranscriptView, terms: &[String]) -> (Vec<&'a Sentence>, usize) {
    let mut found: Vec<_> = view
        .sentences()
        .iter()
        .map(|s| {
            let n = terms
                .iter()
                .filter(|t| search::contains(&s.text, t))
                .count();
            (n, s)
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    let rest = found.len().saturating_sub(SENTENCES_PER_HIT);
    found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    found.truncate(SENTENCES_PER_HIT);
    found.sort_by_key(|(_, s)| s.index);
    (found.into_iter().map(|(_, s)| s).collect(), rest)
}

/// `[m:ss] 标签: 文字`, like the app's "copy full text".
fn line(view: &TranscriptView, s: &Sentence, text: &str) -> String {
    let time = clock(s.start_ms);
    match view.label(&s.speaker) {
        Some(label) => format!("[{time}] {label}: {text}"),
        None => format!("[{time}] {text}"),
    }
}

/// Two lines naming a recording.
fn heading(rec: &Recording) -> String {
    let mut out = format!(
        "- {}（编号 {}）\n  {}，时长 {}",
        one_line(&rec.meta.title),
        rec.id,
        date_time_with_weekday(&rec.created_local()),
        clock(rec.meta.duration_ms as i64)
    );
    if !rec.meta.tags.is_empty() {
        let _ = write!(out, "，标签：{}", rec.meta.tags.join("、"));
    }
    out.push('\n');
    out
}

fn status(rec: &Recording) -> String {
    let mut out = format!(
        "语音识别：{}；AI 总结：{}",
        stage(&rec.job.transcription, rec.transcript.is_some()),
        stage(&rec.job.summary, rec.summary.is_some())
    );
    if rec.is_corrupt() {
        out.push_str("；有文件损坏或无法读取");
    }
    out
}

fn stage(s: &Stage, has_result: bool) -> String {
    // This program is no Mac's app: whoever holds the stage is named.
    let nobody = DeviceInfo {
        id: String::new(),
        name: String::new(),
    };
    match stage_view(s, &nobody, Utc::now()) {
        StageView::Done if !has_result => "已完成，但这台 Mac 上还读不到结果".into(),
        StageView::Done => "已完成".into(),
        StageView::Failed(e) if !e.is_empty() => format!("失败（{}）", one_line(&e)),
        v => v.label(),
    }
}

/// "120 句，说话人：我（50 句）、老张（70 句）"
fn extent(view: &TranscriptView) -> String {
    let speakers: Vec<_> = view
        .speaker_ids()
        .iter()
        .filter_map(|id| Some((view.label(id)?, view.positions_of(id).len())))
        .map(|(label, n)| format!("{label}（{n} 句）"))
        .collect();
    let mut out = format!("共 {} 句", view.sentences().len());
    if !speakers.is_empty() {
        let _ = write!(out, "，说话人：{}", speakers.join("、"));
    }
    out
}

fn problems(rec: &Recording) -> Vec<String> {
    rec.corrupt
        .iter()
        .map(|c| {
            let name = c.path.file_name().unwrap_or_default().to_string_lossy();
            format!("文件 {name} 损坏或无法读取（{}）", c.error)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let ms = |s| position(Some(s));
        assert_eq!(ms("0:05"), Ok(Some(5_000)));
        assert_eq!(ms("75:00"), Ok(Some(4_500_000)));
        assert_eq!(ms("1:15:00"), Ok(Some(4_500_000)));
        assert_eq!(ms(" "), Ok(None));
        for bad in ["90", "1:60", "1:2:3:4", "a:10", "-1:00", "1:99:00"] {
            assert!(ms(bad).unwrap_err().contains("m:ss"), "{bad}");
        }
    }

    #[test]
    fn dates() {
        assert!(date(Some("2026-11-06")).unwrap().is_some());
        assert!(date(Some("11/06")).unwrap_err().contains("YYYY-MM-DD"));
    }
}
