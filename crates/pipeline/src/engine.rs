//! The scheduler and its steps.
//!
//! All state lives in each recording's `job.json`; nothing is kept in memory
//! except which steps are currently in flight. The scheduler thread looks at
//! the library index, refreshes heartbeats of stages this Mac holds, and
//! hands every due step (ASR submit, ASR query, LLM call) to a short-lived
//! worker thread. A worker makes the network call and commits the outcome
//! in a [`Library::transaction`] that first re-reads `job.json` and drops the
//! outcome unless the stage is still active, held by this Mac and on the same
//! `run_id` (the run_id guard). Tests drive the same logic synchronously.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use an_core::summary_input::build_input;
use an_core::{SummaryTemplate, TranscriptView, template, validate};
use an_services::asr::{AsrError, QueryOutcome, Transcript};
use an_services::llm::{LlmError, SummaryOutcome};
use an_store::download::ensure_local;
use an_store::{
    DeviceInfo, Holder, JobFile, Library, Recording, Stage, StageState, StoreError, SummaryFile,
    TranscriptFile, Txn,
};
use chrono::{DateTime, TimeDelta, Utc};

use crate::rules::{
    self, HEARTBEAT_EVERY, NO_ASR_KEY, NO_LLM_KEY, StageView, stage_view, summary_rules,
    transcription_rules, utterances_have_text,
};
use crate::services::Services;

/// Waits between ASR submit attempts after retryable failures; once they
/// run out the stage fails.
pub const ASR_RETRY_DELAYS: [TimeDelta; 4] = [
    TimeDelta::seconds(10),
    TimeDelta::seconds(30),
    TimeDelta::minutes(2),
    TimeDelta::minutes(10),
];
/// Waits between LLM attempts after retryable failures.
pub const LLM_RETRY_DELAYS: [TimeDelta; 3] = [
    TimeDelta::seconds(10),
    TimeDelta::minutes(1),
    TimeDelta::minutes(5),
];
/// Waits before an outcome that could not be written (disk full, no
/// permission) is written again; the last one repeats.
const SAVE_RETRY_DELAYS: [TimeDelta; 4] = ASR_RETRY_DELAYS;
/// A submitted ASR task not finished after this fails.
pub const ASR_MAX_PROCESSING: TimeDelta = TimeDelta::hours(6);
/// How long to wait for iCloud to download evicted audio before submitting.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Upper bound on the scheduler's sleep (also covers heartbeats).
const MAX_SLEEP: Duration = Duration::from_secs(30);
/// Lower bound, so a persistent error can't become a busy loop.
const MIN_SLEEP: Duration = Duration::from_millis(200);

/// The code of a submit whose task id is known already. Doubao's table lists
/// it as "请求参数缺失必需字段 / 字段值无效 / 重复请求".
const REPEATED_REQUEST: &str = "45000001";
/// Shown when a step ended in a bug.
const PANICKED: &str = "程序内部出错，请重试。详情见日志";

/// Wait between ASR queries, by time since submission (the Go app's
/// boundaries): 3 s for the first minute, 10 s until 10 minutes, then 30 s.
pub fn poll_interval(elapsed: TimeDelta) -> TimeDelta {
    if elapsed < TimeDelta::minutes(1) {
        TimeDelta::seconds(3)
    } else if elapsed < TimeDelta::minutes(10) {
        TimeDelta::seconds(10)
    } else {
        TimeDelta::seconds(30)
    }
}

/// The two stages the pipeline runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageKind {
    Transcription,
    Summary,
}

impl StageKind {
    fn of(self, job: &JobFile) -> &Stage {
        match self {
            StageKind::Transcription => &job.transcription,
            StageKind::Summary => &job.summary,
        }
    }
    fn of_mut(self, job: &mut JobFile) -> &mut Stage {
        match self {
            StageKind::Transcription => &mut job.transcription,
            StageKind::Summary => &mut job.summary,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Submit,
    Query,
    Summarize,
}

/// How a stage run ended on this Mac. Only final outcomes: a failure that
/// will be retried automatically is not one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageEnd {
    /// Speech recognition finished. `speech` is false when nothing was said;
    /// `summary_started` when automation started the AI summary right away.
    TranscriptionDone { speech: bool, summary_started: bool },
    /// The AI summary was written.
    SummaryDone,
    /// The stage failed for good (no automatic retry left).
    Failed { error: String },
}

/// A stage run of recording `id` that ended on this Mac, published by
/// [`Pipeline::subscribe`] once its result is committed. Results discarded
/// by the run_id guard, other Macs' work and stages found finished at
/// startup never produce one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageEvent {
    pub id: String,
    pub stage: StageKind,
    pub end: StageEnd,
}

/// "全部识别": how far this Mac is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueProgress {
    /// Which one is being recognized, from 1.
    pub current: usize,
    pub total: usize,
}

/// One unit of work for a worker.
struct Step {
    kind: StepKind,
    rec: Arc<Recording>,
    run_id: String,
}

impl Step {
    fn stage(&self) -> StageKind {
        match self.kind {
            StepKind::Submit | StepKind::Query => StageKind::Transcription,
            StepKind::Summarize => StageKind::Summary,
        }
    }
    fn key(&self) -> FlightKey {
        (self.rec.id.clone(), self.stage(), self.run_id.clone())
    }
}

/// In-flight steps are keyed per run, so a manual rerun does not have to wait
/// for a stale call of the previous run (whose result will be discarded).
type FlightKey = (String, StageKind, String);

enum Msg {
    Wake,
    Shutdown,
}

struct Inner {
    lib: Arc<Library>,
    services: Services,
    me: DeviceInfo,
    in_flight: Mutex<HashSet<FlightKey>>,
    /// Outcomes that could not be written yet. They were paid for: only the
    /// writing is tried again.
    unsaved: Mutex<HashMap<FlightKey, Unsaved>>,
    /// None for a pipeline driven by hand (tests).
    tx: Mutex<Option<mpsc::Sender<Msg>>>,
    stopped: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
    subscribers: Mutex<Vec<async_channel::Sender<StageEvent>>>,
    /// Recordings of the current "全部识别", finished ones included.
    batch: Mutex<HashSet<String>>,
}

/// Handle to the processing pipeline. Cheap to clone; all clones drive the
/// same scheduler.
#[derive(Clone)]
pub struct Pipeline {
    inner: Arc<Inner>,
}

impl Pipeline {
    /// Starts the scheduler thread. Stages this Mac was running when the app
    /// last quit are resumed (a submitted transcription is only queried,
    /// never resubmitted). Call once at startup, after the library is open.
    pub fn start(lib: Arc<Library>, services: Services) -> Pipeline {
        let (tx, rx) = mpsc::channel();
        let p = Pipeline::build(lib, services, Some(tx));
        let inner = p.inner.clone();
        let handle = std::thread::Builder::new()
            .name("pipeline-scheduler".into())
            .spawn(move || scheduler_loop(inner, rx))
            .expect("spawn pipeline scheduler");
        *p.inner.thread.lock().unwrap() = Some(handle);
        p
    }

    /// A pipeline without a scheduler thread, driven by [`Self::run_due`].
    #[cfg(test)]
    pub(crate) fn manual(lib: Arc<Library>, services: Services) -> Pipeline {
        Pipeline::build(lib, services, None)
    }

    fn build(lib: Arc<Library>, services: Services, tx: Option<mpsc::Sender<Msg>>) -> Pipeline {
        let me = lib.device().clone();
        Pipeline {
            inner: Arc::new(Inner {
                lib,
                services,
                me,
                in_flight: Mutex::new(HashSet::new()),
                unsaved: Mutex::new(HashMap::new()),
                tx: Mutex::new(tx),
                stopped: AtomicBool::new(false),
                thread: Mutex::new(None),
                subscribers: Mutex::new(Vec::new()),
                batch: Mutex::new(HashSet::new()),
            }),
        }
    }

    pub fn library(&self) -> &Arc<Library> {
        &self.inner.lib
    }

    /// This Mac's identity (the library's device).
    pub fn device(&self) -> &DeviceInfo {
        &self.inner.me
    }

    /// The injected clock's time (use it for [`Self::stage_view`]-style
    /// checks so tests and the app agree).
    pub fn now(&self) -> DateTime<Utc> {
        self.inner.services.clock.now()
    }

    /// How `stage` looks from this Mac right now. Time-dependent (a silent
    /// holder becomes "interrupted" after 5 minutes): re-evaluate it
    /// periodically, not only on library events.
    pub fn stage_view(&self, stage: &Stage) -> StageView {
        stage_view(stage, &self.inner.me, self.now())
    }

    /// Why speech recognition can't be started on `rec` now, if it can't.
    pub fn check_transcription(&self, rec: &Recording) -> Result<(), String> {
        rules::check_transcription(
            rec,
            self.inner.services.asr_key().is_some(),
            &self.inner.me,
            self.now(),
        )
    }

    pub fn has_llm_key(&self) -> bool {
        self.inner.services.llm_key().is_some()
    }

    /// Why the AI summary can't be started on `rec` now, if it can't.
    pub fn check_summary(&self, rec: &Recording) -> Result<(), String> {
        rules::check_summary(
            rec,
            self.inner.services.llm_key().is_some(),
            &self.inner.me,
            self.now(),
        )
    }

    /// Starts (or reruns) speech recognition on this Mac. When a rerun
    /// succeeds, its transcript replaces the old one, and the proofreading
    /// and summary that belonged to it are gone. Until then, and when it
    /// fails, everything stays. Taking over a
    /// stage interrupted on another Mac is just a rerun. On refusal returns
    /// the Chinese reason.
    pub fn run_transcription(&self, id: &str) -> Result<(), String> {
        let r = self.inner.start_transcription(id, None);
        if r.is_ok() {
            self.wake();
        }
        r
    }

    /// Speech recognition, then the AI summary as soon as it succeeds with
    /// something said. `context` and `template` as in [`Self::run_summary`].
    pub fn run_both(
        &self,
        id: &str,
        context: &str,
        template: SummaryTemplate,
    ) -> Result<(), String> {
        let r = self
            .inner
            .start_transcription(id, Some((context, template)));
        if r.is_ok() {
            self.wake();
        }
        r
    }

    /// Queues every recording that was never recognized. This Mac recognizes
    /// one queued recording at a time, newest first. Returns how many were
    /// queued, or the Chinese reason for none.
    pub fn queue_transcriptions(&self) -> Result<usize, String> {
        let r = self.inner.queue_transcriptions();
        if r.is_ok() {
            self.wake();
        }
        r
    }

    /// Takes back what is still waiting in the queue on this Mac.
    pub fn cancel_queued(&self) {
        self.inner.cancel_queued();
    }

    /// `None` when no queue is being worked on here.
    pub fn queue_progress(&self) -> Option<QueueProgress> {
        self.inner.queue_progress()
    }

    /// Forgets a rerun that failed or was interrupted: what there was before
    /// it is simply done again.
    pub fn dismiss_failed_rerun(&self, id: &str) -> Result<(), String> {
        let (me, now) = (&self.inner.me, self.now());
        self.library()
            .transaction(id, |t| {
                let mut job = t.read_job()?;
                for stage in [&mut job.transcription, &mut job.summary] {
                    if !stage.kept_run.is_empty() && !stage_view(stage, me, now).is_active() {
                        *stage = stage.without_run();
                    }
                }
                t.write_job(&job)
            })
            .map_err(refusal)
    }

    /// Saves `context` (the optional background note, ≤1000 chars) and the
    /// chosen `template` on the recording and starts (or reruns) the AI
    /// summary on this Mac. On refusal returns the Chinese reason and changes
    /// nothing.
    pub fn run_summary(
        &self,
        id: &str,
        context: &str,
        template: SummaryTemplate,
    ) -> Result<(), String> {
        let r = self.inner.start_summary(id, context, template);
        if r.is_ok() {
            self.wake();
        }
        r
    }

    /// Automation hook: call after a recording was saved or imported on this
    /// Mac. Starts speech recognition when `auto_transcribe` is on, the
    /// recording originates from this Mac and an ASR key is configured.
    /// Never fails; reasons for not starting are only logged.
    pub fn on_recording_added(&self, id: &str) {
        let inner = &self.inner;
        if !inner.lib.settings().auto_transcribe {
            return;
        }
        let Some(rec) = inner.lib.get(id) else {
            return;
        };
        if rec.meta.origin_device != inner.me.id {
            return;
        }
        if inner.services.asr_key().is_none() {
            log::info!("auto transcription of {id} skipped: no ASR key");
            return;
        }
        match self.run_transcription(id) {
            Ok(()) => log::info!("auto transcription of {id} started"),
            Err(e) => log::info!("auto transcription of {id} not started: {e}"),
        }
    }

    /// Stage runs that end on this Mac from now on (see [`StageEvent`]).
    pub fn subscribe(&self) -> async_channel::Receiver<StageEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.inner.subscribers.lock().unwrap().push(tx);
        rx
    }

    /// Makes the scheduler look for work now.
    pub fn wake(&self) {
        if let Some(tx) = self.inner.tx.lock().unwrap().as_ref() {
            let _ = tx.send(Msg::Wake);
        }
    }

    /// Stops the scheduler thread (waits for it, not for in-flight workers:
    /// those finish their call and commit on their own). Active stages stay
    /// in job.json and resume at next start.
    pub fn shutdown(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        if let Some(tx) = self.inner.tx.lock().unwrap().take() {
            let _ = tx.send(Msg::Shutdown);
        }
        let handle = self.inner.thread.lock().unwrap().take();
        if let Some(h) = handle {
            let _ = h.join();
        }
    }

    /// One scheduler pass done inline: refresh heartbeats, then run every
    /// due step to completion on this thread. Returns how many steps ran.
    #[cfg(test)]
    pub(crate) fn run_due(&self) -> usize {
        self.inner.start_next_queued();
        let plan = self.inner.plan();
        self.inner.refresh_heartbeats(&plan.heartbeats);
        let n = plan.steps.len();
        for step in plan.steps {
            self.inner.execute_safely(&step);
        }
        n
    }
}

/// What one scheduler pass found.
struct Plan {
    heartbeats: Vec<(String, StageKind, String)>,
    steps: Vec<Step>,
    next_wake: Option<DateTime<Utc>>,
}

fn scheduler_loop(inner: Arc<Inner>, rx: mpsc::Receiver<Msg>) {
    log::info!("pipeline scheduler started on {}", inner.me.name);
    loop {
        if inner.stopped.load(Ordering::SeqCst) {
            break;
        }
        inner.start_next_queued();
        let plan = inner.plan();
        inner.refresh_heartbeats(&plan.heartbeats);
        for step in plan.steps {
            let key = step.key();
            if !inner.in_flight.lock().unwrap().insert(key.clone()) {
                continue;
            }
            let worker = inner.clone();
            let in_flight = key.clone();
            let spawned = std::thread::Builder::new()
                .name("pipeline-worker".into())
                .spawn(move || {
                    worker.execute_safely(&step);
                    worker.in_flight.lock().unwrap().remove(&key);
                    if let Some(tx) = worker.tx.lock().unwrap().as_ref() {
                        let _ = tx.send(Msg::Wake);
                    }
                });
            if let Err(e) = spawned {
                log::error!("spawn pipeline worker: {e}");
                inner.in_flight.lock().unwrap().remove(&in_flight);
            }
        }
        let now = inner.services.clock.now();
        let sleep = plan
            .next_wake
            .map(|t| (t - now).to_std().unwrap_or(Duration::ZERO))
            .unwrap_or(MAX_SLEEP)
            .clamp(MIN_SLEEP, MAX_SLEEP);
        match rx.recv_timeout(sleep) {
            Ok(Msg::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // Coalesce a burst of wakes into one pass.
        while let Ok(m) = rx.try_recv() {
            if let Msg::Shutdown = m {
                return;
            }
        }
    }
    log::info!("pipeline scheduler stopped");
}

/// A fresh run of a stage held by `me`. The result of `before` stays until
/// this run has one.
fn new_stage(me: &DeviceInfo, now: DateTime<Utc>, before: &Stage) -> Stage {
    Stage {
        state: StageState::Running,
        error: String::new(),
        run_id: new_id(),
        holder: Some(Holder {
            device_id: me.id.clone(),
            device_name: me.name.clone(),
        }),
        heartbeat_at: Some(now),
        attempts: 0,
        next_at: None,
        task_id: String::new(),
        submitted_at: None,
        kept_run: before.result_run().to_string(),
    }
}

/// Like [`new_stage`], but it waits for its turn.
fn queued_stage(me: &DeviceInfo, now: DateTime<Utc>, before: &Stage) -> Stage {
    Stage {
        state: StageState::Queued,
        ..new_stage(me, now, before)
    }
}

/// Recognition did not lead anywhere: a summary waiting for it won't come.
fn drop_waiting_summary(job: &mut JobFile) {
    if job.summary.state == StageState::Queued {
        job.summary = job.summary.without_run();
    }
}

/// Saves the summary choices on the recording, if they changed.
fn save_choices(t: &Txn, context: &str, template: SummaryTemplate) -> Result<(), StoreError> {
    let mut meta = t.read_meta()?;
    if meta.summary_context != context || meta.summary_template != template.id() {
        meta.summary_context = context.to_string();
        meta.summary_template = template.id().to_string();
        t.write_meta(&meta)?;
    }
    Ok(())
}

/// 16 random hex digits.
fn new_id() -> String {
    use rand::Rng;
    let b: [u8; 8] = rand::thread_rng().r#gen();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A random UUIDv4, the shape the ASR API recommends for its request id.
fn new_task_id() -> String {
    use rand::Rng;
    let mut b: [u8; 16] = rand::thread_rng().r#gen();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// The summary's title as a recording title: one line, trimmed, ≤200 chars.
fn retitle(raw: &str) -> String {
    let one_line = raw
        .split(char::is_control)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    validate::clamp_title(&one_line)
}

fn refusal(e: StoreError) -> String {
    match e {
        StoreError::Invalid(m) => m,
        e => e.to_string(),
    }
}

/// How a step ended, to be committed.
#[derive(Clone)]
enum Outcome {
    Fail(String),
    Submitted {
        task_id: String,
    },
    SubmitError(AsrError),
    /// The task id could not be saved, so nothing was sent.
    NotSubmitted(String),
    Polled(Result<QueryOutcome, AsrError>),
    Summarized {
        outcome: SummaryOutcome,
        transcript_run: String,
        template: SummaryTemplate,
    },
    SummaryError(LlmError),
}

/// An outcome waiting to be written.
struct Unsaved {
    outcome: Outcome,
    /// How often writing it failed.
    failures: usize,
    retry_at: DateTime<Utc>,
}

/// The step whose outcome is being committed, and how that ended its stage.
struct Ending<'a> {
    id: &'a str,
    kind: StageKind,
    run: &'a str,
    /// The stage as it was when the step started.
    task_id: &'a str,
    attempts: u32,
    now: DateTime<Utc>,
    /// Set inside the commit when the stage reaches a final state; only to
    /// be published when the commit actually happened.
    end: Cell<Option<StageEnd>>,
}

impl Ending<'_> {
    fn new(step: &Step, now: DateTime<Utc>) -> Ending<'_> {
        let stage = step.stage().of(&step.rec.job);
        Ending {
            id: &step.rec.id,
            kind: step.stage(),
            run: &step.run_id,
            task_id: &stage.task_id,
            attempts: stage.attempts,
            now,
            end: Cell::new(None),
        }
    }

    fn fail(&self, job: &mut JobFile, error: String) {
        log::warn!("{:?} of {} failed: {error}", self.kind, self.id);
        let s = self.kind.of_mut(job);
        s.state = StageState::Failed;
        s.error = error.clone();
        s.next_at = None;
        if self.kind == StageKind::Transcription {
            drop_waiting_summary(job);
        }
        self.end.set(Some(StageEnd::Failed { error }));
    }
}

fn set_done(s: &mut Stage) {
    s.state = StageState::Done;
    s.error.clear();
    s.next_at = None;
    s.kept_run.clear();
}

impl Inner {
    fn now(&self) -> DateTime<Utc> {
        self.services.clock.now()
    }

    fn holds(&self, stage: &Stage) -> bool {
        stage.state.is_active()
            && stage
                .holder
                .as_ref()
                .is_some_and(|h| h.device_id == self.me.id)
    }

    // ----- starting -----

    fn start_transcription(
        &self,
        id: &str,
        summarize: Option<(&str, SummaryTemplate)>,
    ) -> Result<(), String> {
        let now = self.now();
        let key = self.services.asr_key().is_some();
        let summarize = match summarize {
            Some(_) if self.services.llm_key().is_none() => {
                return Err(NO_LLM_KEY.into());
            }
            Some((context, template)) => {
                let context = validate::summary_context(context).map_err(|e| e.to_string())?;
                Some((context, template))
            }
            None => None,
        };
        self.lib
            .transaction(id, |t| {
                let mut job = t.read_job()?;
                transcription_rules(&job, key, &self.me, now).map_err(StoreError::Invalid)?;
                job.transcription = new_stage(&self.me, now, &job.transcription);
                if let Some((context, template)) = &summarize {
                    save_choices(t, context, *template)?;
                    job.summary = queued_stage(&self.me, now, &job.summary);
                } else if job.summary.state.is_active() {
                    // Interrupted on another Mac.
                    job.summary = job.summary.without_run();
                }
                t.write_job(&job)?;
                log::info!(
                    "transcription of {id} started, run {}",
                    job.transcription.run_id
                );
                Ok(())
            })
            .map_err(refusal)
    }

    fn start_summary(
        &self,
        id: &str,
        context: &str,
        template: SummaryTemplate,
    ) -> Result<(), String> {
        let context = validate::summary_context(context).map_err(|e| e.to_string())?;
        let now = self.now();
        let key = self.services.llm_key().is_some();
        self.lib
            .transaction(id, |t| {
                let mut job = t.read_job()?;
                let run = job.transcription.result_run();
                let text = match t.read_transcript()? {
                    Some(tr) if !run.is_empty() && tr.run_id == run => {
                        let edits = t.read_edits()?;
                        let edits = if edits.transcript_run == run {
                            edits
                        } else {
                            Default::default()
                        };
                        !TranscriptView::new(&tr.utterances, &edits.speakers(), &edits.overrides)
                            .is_empty()
                    }
                    _ => false,
                };
                summary_rules(&job, text, key, &self.me, now).map_err(StoreError::Invalid)?;
                save_choices(t, &context, template)?;
                job.summary = new_stage(&self.me, now, &job.summary);
                t.write_job(&job)?;
                log::info!("summary of {id} started, run {}", job.summary.run_id);
                Ok(())
            })
            .map_err(refusal)
    }

    // ----- the queue -----

    fn queue_transcriptions(&self) -> Result<usize, String> {
        if self.services.asr_key().is_none() {
            return Err(NO_ASR_KEY.into());
        }
        if self.queue_progress().is_none() {
            self.batch.lock().unwrap().clear();
        }
        let now = self.now();
        let mut queued = 0;
        for rec in self.lib.list() {
            if !rules::never_transcribed(&rec) {
                continue;
            }
            let r = self.lib.transaction(&rec.id, |t| {
                let mut job = t.read_job()?;
                if job.transcription.state != StageState::Idle {
                    return Ok(false);
                }
                transcription_rules(&job, true, &self.me, now).map_err(StoreError::Invalid)?;
                job.transcription = queued_stage(&self.me, now, &job.transcription);
                t.write_job(&job)?;
                Ok(true)
            });
            match r {
                Ok(true) => {
                    self.batch.lock().unwrap().insert(rec.id.clone());
                    queued += 1;
                }
                Ok(false) => {}
                Err(e) => log::warn!("transcription of {} not queued: {e}", rec.id),
            }
        }
        log::info!("{queued} transcriptions queued");
        if queued == 0 {
            return Err("没有可以识别的录音".into());
        }
        Ok(queued)
    }

    fn cancel_queued(&self) {
        for rec in self.lib.list() {
            if !self.is_queued(&rec) {
                continue;
            }
            let run = &rec.job.transcription.run_id;
            let r = self.commit(&rec.id, StageKind::Transcription, run, |_, job| {
                // It may have started meanwhile.
                if job.transcription.state == StageState::Queued {
                    job.transcription = job.transcription.without_run();
                }
                Ok(())
            });
            match r {
                Ok(_) => {
                    self.batch.lock().unwrap().remove(&rec.id);
                }
                Err(e) => log::warn!("cannot take {} out of the queue: {e}", rec.id),
            }
        }
    }

    fn is_queued(&self, rec: &Recording) -> bool {
        let stage = &rec.job.transcription;
        stage.state == StageState::Queued && self.holds(stage)
    }

    fn queue_progress(&self) -> Option<QueueProgress> {
        let mut batch = self.batch.lock().unwrap();
        let recs = self.lib.list();
        let waiting: Vec<_> = recs.iter().filter(|r| self.is_queued(r)).collect();
        // Left from before a restart.
        batch.extend(waiting.iter().map(|r| r.id.clone()));
        batch.retain(|id| recs.iter().any(|r| r.id == *id));
        let busy = recs
            .iter()
            .any(|r| batch.contains(&r.id) && self.holds(&r.job.transcription));
        busy.then(|| QueueProgress {
            current: (batch.len() - waiting.len()).max(1),
            total: batch.len(),
        })
    }

    /// Starts the newest queued recognition, unless one is running here.
    fn start_next_queued(&self) {
        let recs = self.lib.list();
        let running = recs.iter().any(|r| {
            let stage = &r.job.transcription;
            stage.state == StageState::Running && self.holds(stage)
        });
        if running {
            return;
        }
        let Some(rec) = recs.iter().find(|r| self.is_queued(r)) else {
            return;
        };
        let now = self.now();
        let run = &rec.job.transcription.run_id;
        let r = self.commit(&rec.id, StageKind::Transcription, run, |_, job| {
            job.transcription.state = StageState::Running;
            job.transcription.heartbeat_at = Some(now);
            log::info!("transcription of {} started from the queue", rec.id);
            Ok(())
        });
        if let Err(e) = r {
            log::warn!("cannot start queued {}: {e}", rec.id);
        }
    }

    // ----- scheduling -----

    fn plan(&self) -> Plan {
        let now = self.now();
        let in_flight = self.in_flight.lock().unwrap().clone();
        let mut unsaved = self.unsaved.lock().unwrap();
        let mut held = HashSet::new();
        let mut plan = Plan {
            heartbeats: Vec::new(),
            steps: Vec::new(),
            next_wake: None,
        };
        let wake_at = |t: DateTime<Utc>, plan: &mut Plan| {
            plan.next_wake = Some(plan.next_wake.map_or(t, |w| w.min(t)));
        };
        for rec in self.lib.list() {
            for kind in [StageKind::Transcription, StageKind::Summary] {
                let stage = kind.of(&rec.job);
                if !self.holds(stage) || stage.run_id.is_empty() {
                    continue;
                }
                let hb_due = stage.heartbeat_at.map_or(now, |hb| hb + HEARTBEAT_EVERY);
                if hb_due <= now {
                    plan.heartbeats
                        .push((rec.id.clone(), kind, stage.run_id.clone()));
                    wake_at(now + HEARTBEAT_EVERY, &mut plan);
                } else {
                    wake_at(hb_due, &mut plan);
                }
                // Waits for its turn (see `start_next_queued`), or for the
                // recognition it will summarize.
                let key = (rec.id.clone(), kind, stage.run_id.clone());
                held.insert(key.clone());
                let waits = match kind {
                    StageKind::Transcription => stage.state == StageState::Queued,
                    StageKind::Summary => {
                        stage.state == StageState::Queued && rec.job.transcription.state.is_active()
                    }
                };
                if waits || in_flight.contains(&key) {
                    continue;
                }
                let due = match unsaved.get(&key) {
                    Some(u) => u.retry_at,
                    None => stage.next_at.unwrap_or(now),
                };
                if due > now {
                    wake_at(due, &mut plan);
                    continue;
                }
                let step_kind = match kind {
                    StageKind::Transcription if stage.submitted_at.is_none() => StepKind::Submit,
                    StageKind::Transcription => StepKind::Query,
                    StageKind::Summary => StepKind::Summarize,
                };
                plan.steps.push(Step {
                    kind: step_kind,
                    rec: rec.clone(),
                    run_id: stage.run_id.clone(),
                });
            }
        }
        // Not those a worker is just putting back.
        unsaved.retain(|key, _| held.contains(key) || in_flight.contains(key));
        plan
    }

    fn refresh_heartbeats(&self, list: &[(String, StageKind, String)]) {
        for (id, kind, run_id) in list {
            let now = self.now();
            let r = self.commit(id, *kind, run_id, |_, job| {
                kind.of_mut(job).heartbeat_at = Some(now);
                Ok(())
            });
            if let Err(e) = r {
                log::warn!("heartbeat of {id}: {e}");
            }
        }
    }

    /// The run_id guard: inside a transaction, re-reads job.json and calls
    /// `f` only if stage `kind` is still active, held by this Mac and on
    /// `run_id`; then writes job.json. Returns whether `f` ran. A deleted
    /// recording (NotFound) is a silent discard: nothing is recreated.
    fn commit(
        &self,
        id: &str,
        kind: StageKind,
        run_id: &str,
        f: impl FnOnce(&Txn, &mut JobFile) -> Result<(), StoreError>,
    ) -> Result<bool, StoreError> {
        let r = self.lib.transaction(id, |t| {
            let mut job = t.read_job()?;
            let stage = kind.of(&job);
            if stage.run_id != run_id || !self.holds(stage) {
                log::info!("{kind:?} result for {id} run {run_id} is stale; discarded");
                return Ok(false);
            }
            f(t, &mut job)?;
            t.write_job(&job)?;
            Ok(true)
        });
        match r {
            Err(StoreError::NotFound) => {
                log::info!("{kind:?} result for {id}: recording deleted; discarded");
                Ok(false)
            }
            r => r,
        }
    }

    // ----- executing -----

    /// A bug in a step must not leave its stage "running" forever: it fails,
    /// so that it can be started again.
    fn execute_safely(&self, step: &Step) {
        if catch_unwind(AssertUnwindSafe(|| self.execute(step))).is_ok() {
            return;
        }
        log::error!("{:?} for {} panicked", step.kind, step.rec.id);
        let failed = catch_unwind(AssertUnwindSafe(|| {
            self.apply(step, Outcome::Fail(PANICKED.into()))
        }));
        match failed {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => log::error!("cannot mark {} as failed: {e}", step.rec.id),
            Err(_) => log::error!("cannot mark {} as failed: panicked again", step.rec.id),
        }
    }

    fn execute(&self, step: &Step) {
        let waiting = self.unsaved.lock().unwrap().remove(&step.key());
        let (outcome, failures) = match waiting {
            Some(u) => (u.outcome, u.failures),
            None => {
                let outcome = match step.kind {
                    StepKind::Submit => self.submit(step),
                    StepKind::Query => Some(self.query(step)),
                    StepKind::Summarize => Some(self.summarize(step)),
                };
                let Some(outcome) = outcome else { return };
                (outcome, 0)
            }
        };
        if let Err(e) = self.apply(step, outcome.clone()) {
            let delay = SAVE_RETRY_DELAYS[failures.min(SAVE_RETRY_DELAYS.len() - 1)];
            log::error!(
                "commit {:?} for {}: {e}; again in {delay}",
                step.kind,
                step.rec.id
            );
            let unsaved = Unsaved {
                outcome,
                failures: failures + 1,
                retry_at: self.now() + delay,
            };
            self.unsaved.lock().unwrap().insert(step.key(), unsaved);
        }
    }

    /// None when the run is no longer wanted.
    fn submit(&self, step: &Step) -> Option<Outcome> {
        let Some(audio) = step.rec.audio.clone() else {
            return Some(Outcome::Fail("找不到音频文件".into()));
        };
        if let Err(e) = ensure_local(&audio, DOWNLOAD_TIMEOUT) {
            let msg = if e.starts_with("音频") {
                e
            } else {
                format!("音频无法下载：{e}")
            };
            return Some(Outcome::Fail(msg));
        }
        let Some(key) = self.services.asr_key() else {
            return Some(Outcome::Fail(NO_ASR_KEY.into()));
        };
        // Saved before it is used: if the answer gets lost, the service sees
        // the same task again instead of a second one it bills as well.
        let known = &step.rec.job.transcription.task_id;
        let task_id = if known.is_empty() {
            let new = new_task_id();
            let saved = self.commit(&step.rec.id, step.stage(), &step.run_id, |_, job| {
                job.transcription.task_id = new.clone();
                Ok(())
            });
            match saved {
                Ok(true) => new,
                Ok(false) => return None,
                Err(e) => return Some(Outcome::NotSubmitted(e.to_string())),
            }
        } else {
            known.clone()
        };
        // The hotwords as they are now: an edit applies to the next
        // submission, retries included.
        let hotwords = self.lib.hotwords();
        let outcome = match self.services.asr.submit(&key, &task_id, &audio, &hotwords) {
            Ok(()) => {
                log::info!(
                    "transcription of {} submitted as {task_id} ({} hotwords)",
                    step.rec.id,
                    hotwords.len()
                );
                Outcome::Submitted { task_id }
            }
            // Bad parameters have the same code; then the query fails.
            Err(e) if !known.is_empty() && e.code() == Some(REPEATED_REQUEST) => {
                log::info!("{task_id} for {} had arrived before", step.rec.id);
                Outcome::Submitted { task_id }
            }
            Err(e) => Outcome::SubmitError(e),
        };
        Some(outcome)
    }

    fn query(&self, step: &Step) -> Outcome {
        let Some(key) = self.services.asr_key() else {
            return Outcome::Fail(NO_ASR_KEY.into());
        };
        Outcome::Polled(
            self.services
                .asr
                .query(&key, &step.rec.job.transcription.task_id),
        )
    }

    fn summarize(&self, step: &Step) -> Outcome {
        let rec = &step.rec;
        let tr = rec.transcript.as_ref();
        let view = rec.transcript_view().filter(|v| !v.is_empty());
        let (Some(tr), Some(view)) = (tr, view) else {
            return Outcome::Fail("没有可总结的文字".into());
        };
        let input = build_input(
            &rec.created_local(),
            i64::try_from(rec.meta.duration_ms).unwrap_or(i64::MAX),
            &rec.meta.summary_context,
            &self.lib.hotwords(),
            &view,
        );
        let Some(key) = self.services.llm_key() else {
            return Outcome::Fail(NO_LLM_KEY.into());
        };
        let settings = self.lib.settings();
        let template = template::resolve(&rec.meta.summary_template, &settings.default_template);
        match self
            .services
            .llm
            .summarize(&key, &settings.model, &settings.effort, template, &input)
        {
            Ok(outcome) => Outcome::Summarized {
                outcome,
                transcript_run: tr.run_id.clone(),
                template,
            },
            Err(e) => Outcome::SummaryError(e),
        }
    }

    /// Commits `outcome`, then publishes a [`StageEvent`] if the commit put
    /// the stage into a final state.
    fn apply(&self, step: &Step, outcome: Outcome) -> Result<bool, StoreError> {
        let ending = Ending::new(step, self.now());
        let r = self.commit_outcome(&ending, outcome);
        if let Ok(true) = r
            && let Some(end) = ending.end.take()
        {
            self.emit(StageEvent {
                id: step.rec.id.clone(),
                stage: step.stage(),
                end,
            });
        }
        r
    }

    fn emit(&self, ev: StageEvent) {
        log::debug!("stage event {ev:?}");
        self.subscribers
            .lock()
            .unwrap()
            .retain(|tx| tx.try_send(ev.clone()).is_ok());
    }

    fn commit_outcome(&self, c: &Ending, outcome: Outcome) -> Result<bool, StoreError> {
        match outcome {
            Outcome::Fail(msg) => self.fail(c, msg),
            Outcome::Submitted { task_id } => self.commit(c.id, c.kind, c.run, |_, job| {
                let s = &mut job.transcription;
                s.task_id = task_id;
                s.submitted_at = Some(c.now);
                s.next_at = Some(c.now + poll_interval(TimeDelta::zero()));
                s.error.clear();
                Ok(())
            }),
            Outcome::SubmitError(e) if e.is_retryable() => {
                // Without an answer of the API itself the task may have
                // arrived: keep its id. After a refusal it is over.
                let arrived = e.code().is_none();
                self.retry_or_fail(c, &ASR_RETRY_DELAYS, e.to_string(), |job| {
                    if !arrived {
                        job.transcription.task_id.clear();
                    }
                })
            }
            Outcome::NotSubmitted(e) => self.retry_or_fail(c, &ASR_RETRY_DELAYS, e, |_| ()),
            Outcome::SubmitError(e) => self.fail(c, e.to_string()),
            Outcome::Polled(Ok(QueryOutcome::Pending)) => self.poll_again(c, String::new()),
            Outcome::Polled(Ok(QueryOutcome::Done(t))) => self.finish_transcription(c, t),
            Outcome::Polled(Ok(QueryOutcome::Silent { raw })) => {
                let nothing_said = Transcript {
                    utterances: Vec::new(),
                    text: String::new(),
                    duration_ms: None,
                    raw,
                };
                self.finish_transcription(c, nothing_said)
            }
            Outcome::Polled(Err(e)) if e.is_retryable() => {
                log::warn!(
                    "transcription query of {} failed, will poll again: {e}",
                    c.id
                );
                self.poll_again(c, e.to_string())
            }
            Outcome::Polled(Err(e)) => self.fail(c, e.to_string()),
            Outcome::Summarized {
                outcome,
                transcript_run,
                template,
            } => self.finish_summary(c, outcome, transcript_run, template),
            Outcome::SummaryError(e) if e.is_retryable() => {
                self.retry_or_fail(c, &LLM_RETRY_DELAYS, e.to_string(), |_| ())
            }
            Outcome::SummaryError(e) => self.fail(c, e.to_string()),
        }
    }

    fn fail(&self, c: &Ending, error: String) -> Result<bool, StoreError> {
        self.commit(c.id, c.kind, c.run, |_, job| {
            c.fail(job, error);
            Ok(())
        })
    }

    /// Schedules the next attempt, unless `delays` are used up. `change` goes
    /// with it.
    fn retry_or_fail(
        &self,
        c: &Ending,
        delays: &[TimeDelta],
        error: String,
        change: impl FnOnce(&mut JobFile),
    ) -> Result<bool, StoreError> {
        let attempts = c.attempts;
        let Some(&delay) = delays.get(attempts as usize) else {
            return self.fail(c, error);
        };
        log::warn!("{:?} of {} failed, retry in {delay}: {error}", c.kind, c.id);
        self.commit(c.id, c.kind, c.run, |_, job| {
            let s = c.kind.of_mut(job);
            s.attempts = s.attempts.max(attempts) + 1;
            s.next_at = Some(c.now + delay);
            s.error = error;
            change(job);
            Ok(())
        })
    }

    /// The task is not finished, or (`error`) the query did not get through.
    fn poll_again(&self, c: &Ending, error: String) -> Result<bool, StoreError> {
        self.commit(c.id, c.kind, c.run, |_, job| {
            let s = &mut job.transcription;
            if s.task_id != c.task_id {
                return Ok(());
            }
            let elapsed = s.submitted_at.map_or(TimeDelta::zero(), |at| c.now - at);
            if elapsed > ASR_MAX_PROCESSING {
                c.fail(job, "识别超时：6 小时内没有完成".into());
            } else {
                s.next_at = Some(c.now + poll_interval(elapsed));
                s.error = error;
            }
            Ok(())
        })
    }

    fn finish_transcription(&self, c: &Ending, result: Transcript) -> Result<bool, StoreError> {
        self.commit(c.id, c.kind, c.run, |t, job| {
            if job.transcription.task_id != c.task_id {
                return Ok(());
            }
            let speech = utterances_have_text(&result.utterances);
            let n = result.utterances.len();
            t.write_transcript(&TranscriptFile {
                run_id: c.run.to_string(),
                utterances: result.utterances,
                text: result.text,
                raw: result.raw,
            })?;
            set_done(&mut job.transcription);
            // It described the old transcript.
            t.remove_summary()?;
            log::info!("transcription of {} done: {n} utterances", c.id);
            let mut meta = t.read_meta()?;
            if meta.duration_ms == 0
                && let Some(d) = result.duration_ms.filter(|d| *d > 0)
            {
                meta.duration_ms = d as u64;
                t.write_meta(&meta)?;
            }
            let summary_started =
                self.summarize_next(c.id, &meta.origin_device, speech, job, c.now);
            c.end.set(Some(StageEnd::TranscriptionDone {
                speech,
                summary_started,
            }));
            Ok(())
        })
    }

    /// Writes the summary, unless the transcript was redone meanwhile.
    fn finish_summary(
        &self,
        c: &Ending,
        outcome: SummaryOutcome,
        transcript_run: String,
        template: SummaryTemplate,
    ) -> Result<bool, StoreError> {
        let r = self.commit(c.id, c.kind, c.run, |t, job| {
            if job.transcription.result_run() != transcript_run {
                log::info!("summary of {} was for an old transcript; discarded", c.id);
                return Err(StoreError::Stale);
            }
            let title = retitle(&outcome.summary.title);
            t.write_summary(&SummaryFile {
                summary: outcome.summary,
                model: outcome.model,
                transcript_run,
                run_id: c.run.to_string(),
                created_at: Some(c.now),
                template: template.id().to_string(),
            })?;
            let mut meta = t.read_meta()?;
            if !meta.title_manual && !title.is_empty() && meta.title != title {
                meta.title = title;
                t.write_meta(&meta)?;
            }
            set_done(&mut job.summary);
            log::info!("summary of {} done ({})", c.id, template.id());
            c.end.set(Some(StageEnd::SummaryDone));
            Ok(())
        });
        match r {
            Err(StoreError::Stale) => Ok(false),
            r => r,
        }
    }

    /// After a successful transcription (inside its commit): starts the
    /// summary that was asked for with it, or by automation. Returns whether
    /// it started one.
    fn summarize_next(
        &self,
        id: &str,
        origin: &str,
        speech: bool,
        job: &mut JobFile,
        now: DateTime<Utc>,
    ) -> bool {
        let asked = job.summary.state == StageState::Queued && self.holds(&job.summary);
        if !asked {
            job.summary = Stage::default();
            return self.maybe_auto_summarize(id, origin, speech, job, now);
        }
        if !speech || self.services.llm_key().is_none() {
            log::info!("summary of {id} dropped: nothing said, or no DeepSeek key");
            job.summary = Stage::default();
            return false;
        }
        job.summary = new_stage(&self.me, now, &Stage::default());
        log::info!("summary of {id} started, run {}", job.summary.run_id);
        true
    }

    /// Automation after a successful transcription (inside its commit):
    /// start the summary when `auto_summarize` is on, the recording
    /// originates from this Mac, there is speech and a DeepSeek key. Returns
    /// whether it started one.
    fn maybe_auto_summarize(
        &self,
        id: &str,
        origin: &str,
        speech: bool,
        job: &mut JobFile,
        now: DateTime<Utc>,
    ) -> bool {
        if !self.lib.settings().auto_summarize || origin != self.me.id || !speech {
            return false;
        }
        if self.services.llm_key().is_none() {
            log::info!("auto summary of {id} skipped: no DeepSeek key");
            return false;
        }
        job.summary = new_stage(&self.me, now, &Stage::default());
        log::info!("auto summary of {id} started, run {}", job.summary.run_id);
        true
    }
}
