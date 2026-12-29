//! Records with everything ready to display, and reads that build them.

use std::sync::Arc;

use an_core::SummaryTemplate;
use an_core::search::{MatchField, SearchDoc, Snippet};
use an_pipeline::{Pipeline, StageKind, StageView};
use an_store::{Recording, StageState};

use crate::transcript::Transcript;
use crate::{AppCore, AppError, AppResult};

/// Which system color a status uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Tone {
    Muted,
    Active,
    Good,
    Warning,
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusText {
    pub text: String,
    pub tone: Tone,
}

/// A recording in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecordingRow {
    pub id: String,
    pub title: String,
    /// `11-06 14:30` this year, else `2025-11-06`.
    pub when: String,
    /// `12:34`
    pub duration: String,
    pub tags: Vec<String>,
    /// The most important thing to know; `None` when all is well.
    pub status: Option<StatusText>,
    pub has_summary: bool,
    /// Rerunning recognition would delete a transcript or a summary.
    pub has_results: bool,
    /// A stage is queued or running (deleting abandons it).
    pub active: bool,
    pub transcription_action: StageAction,
    pub summary_action: StageAction,
}

/// A menu item that starts a stage.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StageAction {
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagCount {
    pub tag: String,
    pub count: u32,
}

/// The status row of a processing stage.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StageInfo {
    pub status: String,
    pub tone: Tone,
    /// Queued or running on this Mac.
    pub busy_here: bool,
    pub button: String,
    pub button_enabled: bool,
    /// Never ran or failed: the button is the obvious next step.
    pub button_prominent: bool,
    /// The error, or why the stage can't be started.
    pub note: Option<String>,
    pub note_is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ActionInfo {
    pub task: String,
    pub mine: bool,
    /// "负责人：…  ·  截止：…"; "" when neither is known.
    pub meta: String,
}

/// A summary, with the section names of the template it was written with.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SummaryInfo {
    /// Only when it differs from the recording's title.
    pub title: Option<String>,
    pub paragraphs: Vec<String>,
    pub attention_label: String,
    pub attention: Vec<String>,
    pub conclusions_label: String,
    pub conclusions: Vec<String>,
    pub actions_label: String,
    /// The user's own first.
    pub actions: Vec<ActionInfo>,
    pub key_points_label: String,
    pub key_points: Vec<String>,
    pub footer: String,
}

/// Everything about one recording.
#[derive(Clone, uniffi::Record)]
pub struct RecordingDetail {
    pub id: String,
    pub title: String,
    /// Date, duration, source.
    pub facts: Vec<String>,
    pub tags: Vec<String>,
    pub folder: String,
    pub duration_ms: u64,
    pub corrupt: Vec<String>,
    pub has_results: bool,
    pub active: bool,
    pub transcription: StageInfo,
    pub summarization: StageInfo,
    pub transcript: Option<Arc<Transcript>>,
    /// What to show while there is no transcript.
    pub transcript_placeholder: String,
    /// Proofreading is possible (the transcription is finished).
    pub can_edit: bool,
    pub summary: Option<SummaryInfo>,
    pub summary_placeholder: String,
    /// For the summary dialog: the note and template used last.
    pub summary_context: String,
    pub summary_template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextPart {
    pub text: String,
    pub highlighted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub when: String,
    /// "标题、转写"
    pub fields: String,
    /// Open the transcript tab rather than the summary.
    pub show_transcript: bool,
    pub snippets: Vec<Vec<TextPart>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsInfo {
    pub auto_transcribe: bool,
    pub auto_summarize: bool,
    pub model: String,
    pub effort: String,
    pub default_template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MarkdownFile {
    pub name: String,
    pub text: String,
}

/// All summary templates, in display order.
#[uniffi::export]
pub fn summary_templates() -> Vec<TemplateInfo> {
    SummaryTemplate::ALL
        .into_iter()
        .map(|t| TemplateInfo {
            id: t.id().into(),
            name: t.name().into(),
            description: t.description().into(),
        })
        .collect()
}

/// All reasoning efforts, weakest first.
#[uniffi::export]
pub fn efforts() -> Vec<String> {
    an_store::EFFORTS.iter().map(|e| e.to_string()).collect()
}

#[uniffi::export]
pub fn default_model() -> String {
    an_store::DEFAULT_MODEL.into()
}

/// `12:34` / `1:02:03`.
#[uniffi::export]
pub fn clock(ms: u64) -> String {
    an_core::textfmt::clock(ms as i64)
}

/// Longest background note for a summary, in characters.
#[uniffi::export]
pub fn max_summary_context() -> u32 {
    an_core::validate::MAX_SUMMARY_CONTEXT_CHARS as u32
}

#[uniffi::export]
impl AppCore {
    /// All recordings, newest first.
    pub fn recordings(&self) -> Vec<RecordingRow> {
        let Ok((lib, pipeline)) = self.inner.ready() else {
            return Vec::new();
        };
        lib.list().iter().map(|r| row(r, &pipeline)).collect()
    }

    /// Tags in use, most used first.
    pub fn tag_counts(&self) -> Vec<TagCount> {
        self.all_tags()
            .into_iter()
            .map(|(tag, n)| TagCount {
                tag,
                count: n as u32,
            })
            .collect()
    }

    /// Existing tags matching what the user typed that the recording does
    /// not have yet; none for an empty query.
    pub fn tag_suggestions(&self, id: String, query: String) -> Vec<String> {
        let q = query.trim().to_lowercase();
        let Some(rec) = self.rec(&id).filter(|_| !q.is_empty()) else {
            return Vec::new();
        };
        self.all_tags()
            .into_iter()
            .map(|(t, _)| t)
            .filter(|t| !an_core::tags::has_tag(&rec.meta.tags, t))
            .filter(|t| t.to_lowercase().contains(&q))
            .take(8)
            .collect()
    }

    /// `None` when the recording does not exist (any more).
    pub fn recording(&self, id: String) -> Option<RecordingDetail> {
        let (lib, pipeline) = self.inner.ready().ok()?;
        let rec = lib.get(&id)?;
        Some(detail(&rec, &pipeline, &lib.settings().default_template))
    }

    /// Keyword search over titles, summaries and transcripts. Blocking.
    pub fn search(&self, query: String) -> AppResult<Vec<SearchHit>> {
        let (lib, _) = self.inner.ready()?;
        let recs = lib.list();
        search_all(&query, &recs)
    }

    /// The summary as plain text, in display order.
    pub fn summary_text(&self, id: String) -> Option<String> {
        summary_text(&*self.rec(&id)?)
    }

    /// Markdown export of one recording and its default file name.
    pub fn markdown(&self, id: String) -> Option<MarkdownFile> {
        Some(markdown(&*self.rec(&id)?))
    }

    /// The synced settings (defaults until the library is open).
    pub fn settings(&self) -> SettingsInfo {
        let s = self
            .inner
            .ready()
            .map(|(lib, _)| lib.settings())
            .unwrap_or_default();
        SettingsInfo {
            auto_transcribe: s.auto_transcribe,
            auto_summarize: s.auto_summarize,
            model: s.model,
            effort: s.effort,
            default_template: SummaryTemplate::from_id_or_default(&s.default_template)
                .id()
                .into(),
        }
    }
}

impl AppCore {
    fn all_tags(&self) -> Vec<(String, usize)> {
        let recs = self
            .inner
            .ready()
            .map(|(lib, _)| lib.list())
            .unwrap_or_default();
        an_core::tags::tag_counts(recs.iter().map(|r| r.meta.tags.as_slice()))
    }
}

fn has_results(rec: &Recording) -> bool {
    rec.transcript.is_some() || rec.summary.is_some()
}

fn is_active(rec: &Recording) -> bool {
    rec.job.transcription.state.is_active() || rec.job.summary.state.is_active()
}

fn short_when(rec: &Recording) -> String {
    let t = rec.created_local();
    let this_year = chrono::Local::now().format("%Y").to_string();
    if t.format("%Y").to_string() == this_year {
        t.format("%m-%d %H:%M").to_string()
    } else {
        t.format("%Y-%m-%d").to_string()
    }
}

fn row(rec: &Recording, pipeline: &Pipeline) -> RecordingRow {
    let asr = pipeline.stage_view(&rec.job.transcription);
    let sum = pipeline.stage_view(&rec.job.summary);
    let action = |view: &StageView, has: bool, ready: bool, labels: [&str; 3]| {
        let label = if view.is_active() {
            labels[0]
        } else if has || !matches!(view, StageView::Idle) {
            labels[1]
        } else {
            labels[2]
        };
        StageAction {
            label: label.into(),
            enabled: !view.is_active() && ready,
        }
    };
    RecordingRow {
        id: rec.id.clone(),
        title: rec.meta.title.clone(),
        when: short_when(rec),
        duration: clock(rec.meta.duration_ms),
        tags: rec.meta.tags.clone(),
        status: row_status(rec, &asr, &sum),
        has_summary: rec.summary.is_some(),
        has_results: has_results(rec),
        active: is_active(rec),
        transcription_action: action(
            &asr,
            rec.transcript.is_some(),
            pipeline.check_transcription(rec).is_ok(),
            ["语音识别进行中…", "重新识别", "开始识别"],
        ),
        summary_action: action(
            &sum,
            rec.summary.is_some(),
            pipeline.check_summary(rec).is_ok(),
            ["AI 总结进行中…", "重新总结", "生成总结"],
        ),
    }
}

/// One short status, most important first; nothing when all is well.
fn row_status(rec: &Recording, asr: &StageView, sum: &StageView) -> Option<StatusText> {
    use StageView as V;
    let elsewhere = [asr, sum].into_iter().find_map(|v| match v {
        V::Running {
            here: false,
            device_name,
        }
        | V::Queued {
            here: false,
            device_name,
        } => Some(format!("在 {device_name} 上进行")),
        V::Interrupted { .. } => Some("已中断".into()),
        _ => None,
    });
    let (text, tone) = if rec.is_corrupt() {
        ("数据损坏".to_string(), Tone::Bad)
    } else if let Some(t) = elsewhere {
        (t, Tone::Warning)
    } else if asr.is_active() {
        ("识别中…".into(), Tone::Active)
    } else if sum.is_active() {
        ("总结中…".into(), Tone::Active)
    } else if matches!(asr, V::Failed(_)) {
        ("识别失败".into(), Tone::Bad)
    } else if matches!(sum, V::Failed(_)) {
        ("总结失败".into(), Tone::Bad)
    } else if matches!(asr, V::Idle) {
        ("未识别".into(), Tone::Muted)
    } else {
        return None;
    };
    Some(StatusText { text, tone })
}

fn stage_info(
    kind: StageKind,
    view: &StageView,
    check: Result<(), String>,
    has_result: bool,
) -> StageInfo {
    use StageView as V;
    let is_summary = kind == StageKind::Summary;
    let (button, tone) = match view {
        V::Idle if is_summary => ("生成总结", Tone::Muted),
        V::Idle => ("开始识别", Tone::Muted),
        V::Queued { .. } | V::Running { .. } => ("进行中…", Tone::Active),
        V::Interrupted { .. } => ("重跑", Tone::Warning),
        V::Done if is_summary => ("重新总结", Tone::Good),
        V::Done => ("重跑", Tone::Good),
        V::Failed(_) => ("重试", Tone::Bad),
    };
    let status = if matches!(view, V::Done) && !has_result {
        "成功（等待 iCloud 同步结果…）".into()
    } else {
        view.label()
    };
    let (note, note_is_error) = match (view, &check) {
        (V::Failed(e), _) => (Some(e.clone()), true),
        (v, Err(reason)) if !v.is_active() => (Some(reason.clone()), false),
        _ => (None, false),
    };
    StageInfo {
        status,
        tone,
        busy_here: matches!(
            view,
            V::Running { here: true, .. } | V::Queued { here: true, .. }
        ),
        button: button.into(),
        button_enabled: check.is_ok() && !view.is_active(),
        button_prominent: matches!(view, V::Idle | V::Failed(_)),
        note,
        note_is_error,
    }
}

fn detail(rec: &Recording, pipeline: &Pipeline, default_template: &str) -> RecordingDetail {
    use StageView as V;
    let asr = pipeline.stage_view(&rec.job.transcription);
    let sum = pipeline.stage_view(&rec.job.summary);
    let mut facts = vec![
        an_core::textfmt::date_time_with_weekday(&rec.created_local()),
        clock(rec.meta.duration_ms),
        rec.meta.source.label().to_string(),
    ];
    if rec.meta.recovered {
        facts.push("已恢复".into());
    }
    let transcript_placeholder = match &asr {
        _ if rec.transcript.is_some() => "没有识别到语音",
        V::Idle => "还没有转写。点上方的“开始识别”。",
        V::Queued { .. } | V::Running { .. } => "语音识别进行中…",
        V::Done => "正在等待 iCloud 同步转写结果…",
        V::Interrupted { .. } => "语音识别已中断，可以重跑。",
        V::Failed(_) => "语音识别失败。",
    };
    let summary_placeholder = match &sum {
        V::Idle => "还没有总结。语音识别完成后点上方的“生成总结”。",
        V::Queued { .. } | V::Running { .. } => "AI 总结进行中…",
        V::Done => "正在等待 iCloud 同步总结…",
        V::Interrupted { .. } => "AI 总结已中断，可以重跑。",
        V::Failed(_) => "AI 总结失败。",
    };
    RecordingDetail {
        id: rec.id.clone(),
        title: rec.meta.title.clone(),
        facts,
        tags: rec.meta.tags.clone(),
        folder: rec.dir.display().to_string(),
        duration_ms: rec.meta.duration_ms,
        corrupt: rec
            .corrupt
            .iter()
            .map(|c| format!("数据损坏：{}（{}）", c.path.display(), c.error))
            .collect(),
        has_results: has_results(rec),
        active: is_active(rec),
        transcription: stage_info(
            StageKind::Transcription,
            &asr,
            pipeline.check_transcription(rec),
            rec.transcript.is_some(),
        ),
        summarization: stage_info(
            StageKind::Summary,
            &sum,
            pipeline.check_summary(rec),
            rec.summary.is_some(),
        ),
        // A transcript without a visible sentence is shown as "nothing said".
        transcript: Transcript::of(rec).filter(|t| !t.sentences().is_empty()),
        transcript_placeholder: transcript_placeholder.into(),
        can_edit: rec.job.transcription.state == StageState::Done,
        summary: summary_info(rec),
        summary_placeholder: summary_placeholder.into(),
        summary_context: rec.meta.summary_context.clone(),
        summary_template: an_core::template::resolve(&rec.meta.summary_template, default_template)
            .id()
            .into(),
    }
}

fn summary_info(rec: &Recording) -> Option<SummaryInfo> {
    let file = rec.summary.as_ref()?;
    let s = &file.summary;
    let template = file.template();
    let labels = template.labels();
    let title = s.title.trim();
    Some(SummaryInfo {
        title: (!title.is_empty() && title != rec.meta.title.trim()).then(|| title.to_string()),
        paragraphs: s.paragraphs().into_iter().map(String::from).collect(),
        attention_label: labels.attention.into(),
        attention: s.attention.clone(),
        conclusions_label: labels.conclusions.into(),
        conclusions: s.conclusions.clone(),
        actions_label: labels.actions.into(),
        actions: s
            .action_items_mine_first()
            .into_iter()
            .map(|a| ActionInfo {
                task: a.task.clone(),
                mine: a.mine,
                meta: action_meta(a).join("  ·  "),
            })
            .collect(),
        key_points_label: labels.key_points.into(),
        key_points: s.key_points.clone(),
        footer: if file.model.trim().is_empty() {
            format!("按「{}」模板生成", template.name())
        } else {
            format!("由 {} 按「{}」模板生成", file.model, template.name())
        },
    })
}

fn action_meta(a: &an_core::ActionItem) -> Vec<String> {
    let owner = a.display_owner().map(|o| format!("负责人：{o}"));
    let due = a.display_due().map(|d| format!("截止：{d}"));
    owner.into_iter().chain(due).collect()
}

/// The summary view as plain text: same sections, names and order.
fn summary_text(rec: &Recording) -> Option<String> {
    let file = rec.summary.as_ref()?;
    let s = &file.summary;
    let info = summary_info(rec)?;
    let mut out = format!("{}\n\n", s.title);
    for p in &info.paragraphs {
        out.push_str(p);
        out.push_str("\n\n");
    }
    let todos: Vec<String> = s
        .action_items_mine_first()
        .into_iter()
        .map(|a| {
            let mut extra = action_meta(a);
            if a.mine {
                extra.insert(0, "我的".into());
            }
            if extra.is_empty() {
                a.task.clone()
            } else {
                format!("{}（{}）", a.task, extra.join("，"))
            }
        })
        .collect();
    for (label, items) in [
        (&info.attention_label, &info.attention),
        (&info.conclusions_label, &info.conclusions),
        (&info.actions_label, &todos),
        (&info.key_points_label, &info.key_points),
    ] {
        if items.is_empty() {
            continue;
        }
        out.push_str(label);
        out.push('\n');
        for i in items {
            out.push_str(&format!("- {i}\n"));
        }
        out.push('\n');
    }
    out.push_str(&info.footer);
    out.push('\n');
    Some(out)
}

fn markdown(rec: &Recording) -> MarkdownFile {
    let view = rec.transcript_view();
    let note = an_core::export::ExportNote {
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
        transcript: view.as_ref(),
    };
    MarkdownFile {
        name: an_core::export::default_file_name(&note.recorded_at, &rec.meta.title),
        text: an_core::export::markdown(&note),
    }
}

fn search_all(query: &str, recs: &[Arc<Recording>]) -> AppResult<Vec<SearchHit>> {
    let texts: Vec<String> = recs
        .iter()
        .map(|r| {
            r.transcript_view()
                .map(|v| v.plain_text())
                .unwrap_or_default()
        })
        .collect();
    let docs = recs.iter().zip(&texts).map(|(r, t)| SearchDoc {
        id: &r.id,
        title: &r.meta.title,
        tags: &r.meta.tags,
        created_at: r.meta.created_at,
        summary: r.summary.as_ref().map(|s| &s.summary),
        transcript: t,
    });
    let hits = an_core::search::search(query, docs).map_err(|e| AppError::new(e.to_string()))?;
    Ok(hits
        .into_iter()
        .filter_map(|hit| {
            let rec = recs.iter().find(|r| r.id == hit.id)?;
            let fields: Vec<&str> = hit.fields.iter().map(|f| f.label()).collect();
            Some(SearchHit {
                title: rec.meta.title.clone(),
                when: short_when(rec),
                fields: fields.join("、"),
                show_transcript: hit.fields == [MatchField::Transcript] || rec.summary.is_none(),
                snippets: [&hit.summary_snippet, &hit.transcript_snippet]
                    .into_iter()
                    .flatten()
                    .map(parts)
                    .collect(),
                id: hit.id,
            })
        })
        .collect())
}

/// Splits a snippet at its highlights.
fn parts(s: &Snippet) -> Vec<TextPart> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut push = |range: std::ops::Range<usize>, highlighted| {
        if let Some(text) = s.text.get(range).filter(|t| !t.is_empty()) {
            out.push(TextPart {
                text: text.to_string(),
                highlighted,
            });
        }
    };
    for h in &s.highlights {
        push(at..h.start, false);
        push(h.clone(), true);
        at = h.end;
    }
    push(at..s.text.len(), false);
    out
}
