//! Records with everything ready to display, and reads that build them.

use std::sync::Arc;

use an_core::search::{MatchField, Snippet};
use an_core::{Suggester, SummaryTemplate};
use an_pipeline::{Pipeline, StageView};
use an_store::Recording;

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
    /// "16:37 的录音" until it has a real one.
    pub title: String,
    /// "今天 11:25", "12 月 23 日 17:25"; without the time when the title says
    /// it.
    pub when: String,
    /// The heading it belongs under: "今天", "上周", "11 月"…
    pub group: String,
    /// `12:34`
    pub duration: String,
    pub tags: Vec<String>,
    /// The most important thing to know; `None` when all is well.
    pub status: Option<StatusText>,
    pub has_summary: bool,
    /// Recognizing again would replace a transcript or a summary.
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
    /// Why it is not enabled.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagCount {
    pub tag: String,
    pub count: u32,
}

/// How a step of the progress is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StepLook {
    Done,
    /// Being worked on.
    Current,
    Waiting,
    /// Failed or interrupted.
    Failed,
}

/// One of 录音 → 识别 → 总结.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StepInfo {
    pub name: String,
    pub state: String,
    pub look: StepLook,
}

/// What the button under the progress does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NextStep {
    RecognizeAndSummarize,
    /// Only recognition: there is no DeepSeek key.
    Recognize,
    Summarize,
}

/// How far a recording is, and how to go on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProgressInfo {
    pub steps: Vec<StepInfo>,
    /// Something runs or waits: nothing to start.
    pub busy: bool,
    pub next: NextStep,
    pub button: String,
    pub button_enabled: bool,
    /// The error, or why the next step can't be started.
    pub note: Option<String>,
    pub note_is_error: bool,
}

/// A piece of text; `fix` is the hotword it probably should be.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RichPart {
    pub text: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ActionInfo {
    /// For [`AppCore::set_todo`].
    pub index: u32,
    pub task: Vec<RichPart>,
    /// "负责人：…  ·  截止：…"; "" when neither is known.
    pub meta: String,
    pub done: bool,
    /// Where it was said.
    pub at_ms: Option<u64>,
    /// `at_ms` as `m:ss`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SectionInfo {
    pub name: String,
    /// Paragraphs, or the items of a list.
    pub items: Vec<Vec<RichPart>>,
}

/// A summary, with the section names of the template it was written with.
/// Empty parts are not shown.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SummaryInfo {
    /// For [`AppCore::set_todo`].
    pub run: String,
    pub mine_label: String,
    pub mine: Vec<ActionInfo>,
    pub attention: SectionInfo,
    pub paragraphs: Vec<SectionInfo>,
    pub conclusions: SectionInfo,
    pub others_label: String,
    pub others: Vec<ActionInfo>,
    pub key_points: SectionInfo,
    pub footer: String,
}

/// A misheard word the user corrected.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FixInfo {
    pub wrong: String,
    pub right: String,
}

/// The line above the list: how many recordings were never recognized, or how
/// far the queue is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueueInfo {
    pub text: String,
    pub can_start: bool,
    /// Some are still waiting.
    pub can_stop: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RerunInfo {
    pub text: String,
    pub is_error: bool,
    /// It is over (see [`AppCore::dismiss_failed_rerun`]).
    pub can_dismiss: bool,
}

/// Everything about one recording.
#[derive(Clone, uniffi::Record)]
pub struct RecordingDetail {
    pub id: String,
    /// "12 月 21 日 16:37 的录音" until it has a real one.
    pub title: String,
    /// Date (unless the title is the date), duration, source.
    pub facts: Vec<String>,
    pub tags: Vec<String>,
    pub folder: String,
    pub duration_ms: u64,
    pub corrupt: Vec<String>,
    pub progress: ProgressInfo,
    /// A rerun is under way or led nowhere, and what is shown is older.
    pub rerun: Option<RerunInfo>,
    pub transcription_action: StageAction,
    pub summary_action: StageAction,
    /// `None` without a sentence to show.
    pub transcript: Option<Arc<Transcript>>,
    /// Proofreading is possible (recognized, and not being redone).
    pub can_edit: bool,
    pub summary: Option<SummaryInfo>,
    pub fixes: Vec<FixInfo>,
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
    /// The sentence that matches best, if the transcript does.
    pub sentence: Option<u32>,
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
    an_core::api::EFFORTS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

#[uniffi::export]
pub fn default_model() -> String {
    an_core::api::DEFAULT_MODEL.into()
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

    /// `None` when there is nothing to recognize.
    pub fn queue(&self) -> Option<QueueInfo> {
        let (lib, pipeline) = self.inner.ready().ok()?;
        if let Some(q) = pipeline.queue_progress() {
            return Some(QueueInfo {
                text: format!("正在识别 {} / {}", q.current, q.total),
                can_start: false,
                can_stop: q.current < q.total,
            });
        }
        let recs = lib.list();
        let n = recs
            .iter()
            .filter(|r| an_pipeline::never_transcribed(r))
            .count();
        (n > 0).then(|| QueueInfo {
            text: format!("{n} 条未识别"),
            can_start: true,
            can_stop: false,
        })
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
        let suggester = Suggester::new(&lib.hotwords());
        let template = lib.settings().default_template;
        Some(detail(&rec, &pipeline, &template, suggester))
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

/// "16:37 的录音", when nobody named it yet.
fn time_name(rec: &Recording) -> Option<String> {
    let time = rec.created_local().format("%H:%M");
    rec.is_untitled().then(|| format!("{time} 的录音"))
}

fn day(rec: &Recording) -> String {
    let today = chrono::Local::now().date_naive();
    an_core::day::day(rec.created_local().date_naive(), today)
}

fn day_and_time(rec: &Recording) -> String {
    format!("{} {}", day(rec), rec.created_local().format("%H:%M"))
}

/// The title where the date is not next to it.
pub(crate) fn full_title(rec: &Recording) -> String {
    match time_name(rec) {
        Some(name) => format!("{} {name}", day(rec)),
        None => rec.meta.title.clone(),
    }
}

/// The title in the list, and the date that goes with it.
fn title_and_when(rec: &Recording) -> (String, String) {
    match time_name(rec) {
        Some(name) => (name, day(rec)),
        None => (rec.meta.title.clone(), day_and_time(rec)),
    }
}

/// The button or menu item for a stage: `labels` while it runs, when it ran
/// before, and for the first time.
fn stage_action(
    view: &StageView,
    has_result: bool,
    check: Result<(), String>,
    labels: [&str; 3],
) -> StageAction {
    let label = if view.is_active() {
        labels[0]
    } else if has_result || !matches!(view, StageView::Idle) {
        labels[1]
    } else {
        labels[2]
    };
    StageAction {
        label: label.into(),
        enabled: check.is_ok(),
        reason: check.err(),
    }
}

fn row(rec: &Recording, pipeline: &Pipeline) -> RecordingRow {
    let asr = pipeline.stage_view(&rec.job.transcription);
    let sum = pipeline.stage_view(&rec.job.summary);
    let (title, when) = title_and_when(rec);
    RecordingRow {
        id: rec.id.clone(),
        title,
        when,
        group: an_core::day::group(
            rec.created_local().date_naive(),
            chrono::Local::now().date_naive(),
        ),
        duration: clock(rec.meta.duration_ms),
        tags: rec.meta.tags.clone(),
        status: row_status(rec, &asr, &sum),
        has_summary: rec.summary.is_some(),
        has_results: has_results(rec),
        active: is_active(rec),
        transcription_action: stage_action(
            &asr,
            rec.transcript.is_some(),
            pipeline.check_transcription(rec),
            ["识别中", "重新识别", "开始识别"],
        ),
        summary_action: stage_action(
            &sum,
            rec.summary.is_some(),
            pipeline.check_summary(rec),
            ["总结中", "重跑…", "开始总结…"],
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
    } else if matches!(asr, V::Queued { .. }) {
        ("排队中".into(), Tone::Muted)
    } else if asr.is_active() {
        ("识别中".into(), Tone::Active)
    } else if sum.is_active() {
        ("总结中".into(), Tone::Active)
    } else if matches!(asr, V::Failed(_)) {
        ("识别失败".into(), Tone::Bad)
    } else if matches!(sum, V::Failed(_)) {
        ("总结失败".into(), Tone::Bad)
    } else if matches!(asr, V::Idle) {
        ("未识别".into(), Tone::Muted)
    } else if matches!(sum, V::Idle) {
        ("未总结".into(), Tone::Muted)
    } else {
        return None;
    };
    Some(StatusText { text, tone })
}

/// The state of a stage that is not simply done.
fn step(name: &str, running: &str, failed: &str, view: &StageView) -> StepInfo {
    use StageView as V;
    let (state, look) = match view {
        V::Idle => ("未开始".into(), StepLook::Waiting),
        V::Queued { here: true, .. } => ("排队中".into(), StepLook::Waiting),
        V::Running { here: true, .. } => (running.into(), StepLook::Current),
        V::Queued { .. } | V::Running { .. } => (view.label(), StepLook::Current),
        V::Interrupted { .. } => (view.label(), StepLook::Failed),
        V::Done => ("已完成".into(), StepLook::Done),
        V::Failed(_) => (failed.into(), StepLook::Failed),
    };
    StepInfo {
        name: name.into(),
        state,
        look,
    }
}

fn progress(rec: &Recording, pipeline: &Pipeline) -> ProgressInfo {
    use StageView as V;
    let asr = pipeline.stage_view(&rec.job.transcription);
    let sum = pipeline.stage_view(&rec.job.summary);
    let mut recorded = StepInfo {
        name: "录音".into(),
        state: "已完成".into(),
        look: StepLook::Done,
    };
    if rec.audio.is_none() {
        recorded.state = "等待 iCloud 同步".into();
        recorded.look = StepLook::Waiting;
    }
    let mut recognized = step("识别", "识别中", "识别失败", &asr);
    let mut summarized = step("总结", "总结中", "总结失败", &sum);
    let speech = an_pipeline::has_text(rec);
    // Also when a rerun failed: there still is a transcript to work with.
    let recognized_before = speech && !asr.is_active();
    if recognized_before {
        recognized.state = "已完成".into();
        recognized.look = StepLook::Done;
    }
    if matches!(asr, V::Done) && rec.transcript.is_none() {
        recognized.state = "等待 iCloud 同步".into();
        recognized.look = StepLook::Waiting;
    } else if matches!(asr, V::Done) && !speech {
        recognized.state = "没有人声".into();
    }
    if matches!(sum, V::Done) && rec.summary.is_none() {
        summarized.state = "等待 iCloud 同步".into();
        summarized.look = StepLook::Waiting;
    } else if asr.is_active() && matches!(sum, V::Queued { .. }) {
        // It is the recognition that is being waited for, not a queue.
        summarized.state = "未开始".into();
        summarized.look = StepLook::Waiting;
    }

    let next = if recognized_before {
        NextStep::Summarize
    } else if pipeline.has_llm_key() {
        NextStep::RecognizeAndSummarize
    } else {
        NextStep::Recognize
    };
    let (view, check) = match next {
        NextStep::Summarize => (&sum, pipeline.check_summary(rec)),
        _ => (&asr, pipeline.check_transcription(rec)),
    };
    let button = match (next, view) {
        (_, V::Failed(_) | V::Interrupted { .. }) => "重试",
        (NextStep::Summarize, _) => "开始总结",
        (_, V::Done) => "重新识别",
        (NextStep::RecognizeAndSummarize, _) => "识别并总结",
        (NextStep::Recognize, _) => "开始识别",
    };
    let (note, note_is_error) = match (view, &check) {
        (V::Failed(e), _) => (Some(e.clone()), true),
        (v, Err(reason)) if !v.is_active() => (Some(reason.clone()), false),
        (V::Done, _) if next != NextStep::Summarize => {
            (Some("没有识别到说话内容。".to_string()), false)
        }
        (V::Idle, _) if next == NextStep::Recognize => (
            Some("还没有填写 DeepSeek API Key，只识别，不总结。".to_string()),
            false,
        ),
        _ => (None, false),
    };
    ProgressInfo {
        steps: vec![recorded, recognized, summarized],
        busy: asr.is_active() || sum.is_active(),
        next,
        button: button.into(),
        button_enabled: check.is_ok(),
        note,
        note_is_error,
    }
}

fn rerun(rec: &Recording, pipeline: &Pipeline) -> Option<RerunInfo> {
    use StageView as V;
    let of = |stage: &an_store::Stage, has: bool, what: &str, old: &str| {
        let info = |text, is_error, can_dismiss| RerunInfo {
            text,
            is_error,
            can_dismiss,
        };
        if !has {
            return None;
        }
        match pipeline.stage_view(stage) {
            V::Idle | V::Done => None,
            V::Failed(e) => Some(info(
                format!("重新{what}失败，下面还是{old}。{e}"),
                true,
                true,
            )),
            v @ V::Interrupted { .. } => Some(info(
                format!("重新{what}{}，下面还是{old}。", v.label()),
                true,
                true,
            )),
            V::Queued { here: true, .. } | V::Running { here: true, .. } => Some(info(
                format!("正在重新{what}，成功后会替换{old}。"),
                false,
                false,
            )),
            v => Some(info(
                format!("重新{what}{}，成功后会替换{old}。", v.label()),
                false,
                false,
            )),
        }
    };
    of(
        &rec.job.transcription,
        rec.transcript.is_some(),
        "识别",
        "原来的转写和总结",
    )
    .or_else(|| {
        of(
            &rec.job.summary,
            rec.summary.is_some(),
            "总结",
            "原来的总结",
        )
    })
}

fn detail(
    rec: &Recording,
    pipeline: &Pipeline,
    default_template: &str,
    suggester: Suggester,
) -> RecordingDetail {
    let (duration, source) = (clock(rec.meta.duration_ms), rec.meta.source.label());
    let mut facts = if rec.is_untitled() {
        // The title already says when.
        vec![format!("{source}，{duration}")]
    } else {
        vec![day_and_time(rec), duration, source.to_string()]
    };
    if rec.meta.recovered {
        facts.push("已恢复".into());
    }
    let action = |stage: &an_store::Stage, has, check, labels| {
        stage_action(&pipeline.stage_view(stage), has, check, labels)
    };
    RecordingDetail {
        id: rec.id.clone(),
        title: full_title(rec),
        facts,
        tags: rec.meta.tags.clone(),
        folder: rec.dir.display().to_string(),
        duration_ms: rec.meta.duration_ms,
        corrupt: rec
            .corrupt
            .iter()
            .map(|c| format!("数据损坏：{}（{}）", c.path.display(), c.error))
            .collect(),
        progress: progress(rec, pipeline),
        rerun: rerun(rec, pipeline),
        transcription_action: action(
            &rec.job.transcription,
            rec.transcript.is_some(),
            pipeline.check_transcription(rec),
            ["识别中", "重新识别", "开始识别"],
        ),
        summary_action: action(
            &rec.job.summary,
            rec.summary.is_some(),
            pipeline.check_summary(rec),
            ["总结中", "重跑", "开始总结"],
        ),
        summary: summary_info(rec, &suggester),
        fixes: rec
            .edits
            .fixes
            .iter()
            .map(|(wrong, right)| FixInfo {
                wrong: wrong.clone(),
                right: right.clone(),
            })
            .collect(),
        // A transcript without a visible sentence means that nothing was said.
        transcript: Transcript::of(rec, suggester).filter(|t| !t.sentences().is_empty()),
        can_edit: rec.transcript.is_some()
            && !pipeline.stage_view(&rec.job.transcription).is_active(),
        summary_context: rec.meta.summary_context.clone(),
        summary_template: an_core::template::resolve(&rec.meta.summary_template, default_template)
            .id()
            .into(),
    }
}

/// Splits `text` at the parts that probably should be a hotword.
pub(crate) fn rich(text: &str, suggester: &Suggester) -> Vec<RichPart> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut push = |text: &str, fix: Option<&str>| {
        if !text.is_empty() {
            out.push(RichPart {
                text: text.to_string(),
                fix: fix.map(String::from),
            });
        }
    };
    for (range, word) in suggester.find(text) {
        push(&text[at..range.start], None);
        push(&text[range.clone()], Some(word));
        at = range.end;
    }
    push(&text[at..], None);
    out
}

fn summary_info(rec: &Recording, suggester: &Suggester) -> Option<SummaryInfo> {
    let file = rec.summary.as_ref()?;
    let s = &file.summary;
    let template = file.template();
    let labels = template.labels();
    let section = |name: &str, items: &[String]| SectionInfo {
        name: name.into(),
        items: items.iter().map(|t| rich(t, suggester)).collect(),
    };
    let view = rec.transcript_view().unwrap_or_default();
    // The model writes whole seconds; go to the start of that sentence.
    let at_ms = |a: &an_core::ActionItem| {
        let at = a.at_ms()?;
        let known = rec.meta.duration_ms == 0 || at < rec.meta.duration_ms as i64;
        let start = view
            .sentences()
            .iter()
            .map(|s| s.start_ms)
            .find(|start| start / 1000 == at / 1000);
        known.then(|| start.unwrap_or(at) as u64)
    };
    let (mine, others): (Vec<_>, Vec<_>) = s
        .action_items
        .iter()
        .enumerate()
        .map(|(index, a)| {
            let at_ms = at_ms(a);
            let info = ActionInfo {
                index: index as u32,
                task: rich(&a.task, suggester),
                meta: action_meta(a).join("  ·  "),
                done: rec.todos_done().contains(&index),
                at_ms,
                time: at_ms.map(clock).unwrap_or_default(),
            };
            (a.mine, info)
        })
        .partition(|(mine, _)| *mine);
    let info = |v: Vec<(bool, ActionInfo)>| v.into_iter().map(|(_, a)| a).collect();

    // Paragraphs without headings go under one, together.
    let mut paragraphs: Vec<SectionInfo> = Vec::new();
    for (heading, text) in s.sections() {
        match (heading, paragraphs.last_mut()) {
            (None, Some(last)) => last.items.push(rich(text, suggester)),
            (heading, _) => paragraphs.push(SectionInfo {
                name: heading.unwrap_or("概述").into(),
                items: vec![rich(text, suggester)],
            }),
        }
    }

    let mut footer = if file.model.trim().is_empty() {
        format!("按「{}」模板生成", template.name())
    } else {
        format!("由 {} 按「{}」模板生成", file.model, template.name())
    };
    let title = s.title.trim();
    if !title.is_empty() && title != rec.meta.title.trim() {
        footer.push_str(&format!("，AI 起的标题：{title}"));
    }
    Some(SummaryInfo {
        run: file.run_id.clone(),
        mine_label: match template {
            SummaryTemplate::Meeting => "你要做的",
            _ => labels.actions,
        }
        .into(),
        mine: info(mine),
        attention: section(labels.attention, &s.attention),
        paragraphs,
        conclusions: section(labels.conclusions, &s.conclusions),
        others_label: "别人要做的".into(),
        others: info(others),
        key_points: section(labels.key_points, &s.key_points),
        footer,
    })
}

fn action_meta(a: &an_core::ActionItem) -> Vec<String> {
    let owner = a.display_owner().map(|o| format!("负责人：{o}"));
    let due = a.display_due().map(|d| format!("截止：{d}"));
    owner.into_iter().chain(due).collect()
}

/// The summary as plain text: same sections, names and order as on screen.
fn summary_text(rec: &Recording) -> Option<String> {
    let info = summary_info(rec, &Suggester::default())?;
    let plain = |parts: &[RichPart]| parts.iter().map(|p| p.text.as_str()).collect::<String>();
    let mut out = format!("{}\n\n", full_title(rec));
    let mut section = |name: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            out.push_str(&format!("{name}\n{}\n\n", lines.join("\n")));
        }
    };
    let todos = |items: &[ActionInfo]| -> Vec<String> {
        items
            .iter()
            .map(|a| {
                let check = if a.done { "[x]" } else { "[ ]" };
                let meta = a.meta.replace("  ·  ", "，");
                let meta = if meta.is_empty() {
                    meta
                } else {
                    format!("（{meta}）")
                };
                format!("- {check} {}{meta}", plain(&a.task))
            })
            .collect()
    };
    let list = |s: &SectionInfo| -> Vec<String> {
        s.items.iter().map(|i| format!("- {}", plain(i))).collect()
    };
    section(&info.mine_label, todos(&info.mine));
    section(&info.attention.name, list(&info.attention));
    for p in &info.paragraphs {
        section(&p.name, p.items.iter().map(|i| plain(i)).collect());
    }
    section(&info.conclusions.name, list(&info.conclusions));
    section(&info.others_label, todos(&info.others));
    section(&info.key_points.name, list(&info.key_points));
    out.push_str(&info.footer);
    out.push('\n');
    Some(out)
}

fn markdown(rec: &Recording) -> MarkdownFile {
    let view = rec.transcript_view();
    let note = rec.export_note(view.as_ref());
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
    let docs = recs.iter().zip(&texts).map(|(r, t)| r.search_doc(t));
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let terms = an_core::search::terms(query);
    let hits = an_core::search::search(query, docs).map_err(|e| AppError::new(e.to_string()))?;
    Ok(hits
        .into_iter()
        .filter_map(|hit| {
            let rec = recs.iter().find(|r| r.id == hit.id)?;
            // Tags count as title; say so when the title has none of the words.
            let named = rec.meta.title.to_lowercase();
            let in_title = words.iter().any(|w| named.contains(w.as_str()));
            let label = |f: &MatchField| match f {
                MatchField::Title if !in_title => "标签",
                f => f.label(),
            };
            let fields: Vec<&str> = hit.fields.iter().map(label).collect();
            let (title, when) = title_and_when(rec);
            Some(SearchHit {
                title,
                when,
                fields: fields.join("、"),
                show_transcript: hit.fields == [MatchField::Transcript] || rec.summary.is_none(),
                sentence: rec
                    .transcript_view()
                    .and_then(|v| an_core::search::best_sentence(&v, &terms))
                    .map(|i| i as u32),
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
