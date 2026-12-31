//! Pipeline tests: fake services, a fake clock and temp-dir libraries. Most
//! tests drive the scheduler inline (`Pipeline::run_due`) for determinism;
//! two exercise the real scheduler thread.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use an_core::{Summary, SummaryTemplate, Utterance};
use an_services::asr::{AsrError, QueryOutcome, Transcript};
use an_services::llm::{LlmError, SummaryOutcome};
use an_store::{
    DeviceInfo, EditsFile, Holder, JobFile, Library, LibraryPaths, Meta, Recording, Settings,
    Stage, StageState, TranscriptData,
};
use chrono::{DateTime, FixedOffset, TimeDelta, TimeZone, Utc};
use serde_json::json;

use crate::*;

// ----- fakes -----

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct FakeAsr {
    submits: Mutex<VecDeque<Result<(), AsrError>>>,
    queries: Mutex<VecDeque<Result<QueryOutcome, AsrError>>>,
    /// "submit <task> [hotwords]" / "query <task>".
    calls: Mutex<Vec<String>>,
    /// Runs at the start of the next call.
    hook: Mutex<Option<Hook>>,
    /// When set, submit blocks until a message arrives.
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl FakeAsr {
    fn push_submit(&self, r: Result<(), AsrError>) {
        self.submits.lock().unwrap().push_back(r);
    }
    fn push_query(&self, r: Result<QueryOutcome, AsrError>) {
        self.queries.lock().unwrap().push_back(r);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }
    fn run_hook(&self) {
        let hook = self.hook.lock().unwrap().take();
        if let Some(h) = hook {
            h();
        }
    }
}

impl AsrService for FakeAsr {
    fn submit(
        &self,
        key: &str,
        task_id: &str,
        audio: &Path,
        hotwords: &[String],
    ) -> Result<(), AsrError> {
        assert_eq!(key, "asr-key");
        assert!(audio.is_file());
        self.run_hook();
        let gate = self.gate.lock().unwrap().take();
        self.calls
            .lock()
            .unwrap()
            .push(format!("submit {task_id} {hotwords:?}"));
        if let Some(g) = gate {
            let _ = g.recv();
        }
        self.submits.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
    fn query(&self, key: &str, task_id: &str) -> Result<QueryOutcome, AsrError> {
        assert_eq!(key, "asr-key");
        self.run_hook();
        self.calls.lock().unwrap().push(format!("query {task_id}"));
        self.queries
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(QueryOutcome::Pending))
    }
}

#[derive(Default)]
struct FakeLlm {
    results: Mutex<VecDeque<Result<SummaryOutcome, LlmError>>>,
    /// (model, effort, input) of every call.
    calls: Mutex<Vec<(String, String, String)>>,
    /// The template of every call.
    templates: Mutex<Vec<SummaryTemplate>>,
    hook: Mutex<Option<Hook>>,
}

impl FakeLlm {
    fn push(&self, r: Result<SummaryOutcome, LlmError>) {
        self.results.lock().unwrap().push_back(r);
    }
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
    fn last_template(&self) -> Option<SummaryTemplate> {
        self.templates.lock().unwrap().last().copied()
    }
}

impl LlmService for FakeLlm {
    fn summarize(
        &self,
        key: &str,
        model: &str,
        effort: &str,
        template: SummaryTemplate,
        input: &str,
    ) -> Result<SummaryOutcome, LlmError> {
        assert_eq!(key, "llm-key");
        self.templates.lock().unwrap().push(template);
        let hook = self.hook.lock().unwrap().take();
        if let Some(h) = hook {
            h();
        }
        self.calls
            .lock()
            .unwrap()
            .push((model.into(), effort.into(), input.into()));
        self.results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(summary_outcome("Q4 预算评审")))
    }
}

struct FakeKeys(Mutex<(Option<String>, Option<String>)>);

impl FakeKeys {
    fn both() -> Arc<FakeKeys> {
        Arc::new(FakeKeys(Mutex::new((
            Some("asr-key".into()),
            Some("llm-key".into()),
        ))))
    }
    fn set(&self, asr: Option<&str>, llm: Option<&str>) {
        *self.0.lock().unwrap() = (asr.map(Into::into), llm.map(Into::into));
    }
}

impl Keys for FakeKeys {
    fn asr(&self) -> Option<String> {
        self.0.lock().unwrap().0.clone()
    }
    fn llm(&self) -> Option<String> {
        self.0.lock().unwrap().1.clone()
    }
}

struct FakeClock(Mutex<DateTime<Utc>>);

impl FakeClock {
    fn new() -> Arc<FakeClock> {
        Arc::new(FakeClock(Mutex::new(
            Utc.with_ymd_and_hms(2026, 11, 6, 6, 30, 0).unwrap(),
        )))
    }
    fn advance(&self, d: TimeDelta) {
        *self.0.lock().unwrap() += d;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

fn summary_outcome(title: &str) -> SummaryOutcome {
    SummaryOutcome {
        summary: Summary {
            title: title.into(),
            summary: "正文".into(),
            ..Default::default()
        },
        model: "deepseek-flash".into(),
        raw: json!({}),
    }
}

fn speech() -> QueryOutcome {
    QueryOutcome::Done(Transcript {
        utterances: vec![
            Utterance {
                start_ms: 0,
                end_ms: 1500,
                speaker: "1".into(),
                text: "下周一交方案。".into(),
            },
            Utterance {
                start_ms: 1500,
                end_ms: 3000,
                speaker: "2".into(),
                text: "好的。".into(),
            },
        ],
        text: "下周一交方案。好的。".into(),
        duration_ms: Some(3000),
        raw: json!({"result": {"text": "下周一交方案。好的。"}}),
    })
}

fn net_err() -> AsrError {
    AsrError::Network("connection reset".into())
}

fn auth_err() -> AsrError {
    AsrError::Api {
        http_status: 401,
        code: Some("45000010".into()),
        message: "invalid key".into(),
    }
}

// ----- environment -----

struct Mac {
    lib: Arc<Library>,
    p: Pipeline,
    asr: Arc<FakeAsr>,
    llm: Arc<FakeLlm>,
    keys: Arc<FakeKeys>,
    clock: Arc<FakeClock>,
}

fn device(id: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
    }
}

fn services(
    asr: &Arc<FakeAsr>,
    llm: &Arc<FakeLlm>,
    keys: &Arc<FakeKeys>,
    clock: &Arc<FakeClock>,
) -> Services {
    Services {
        asr: asr.clone(),
        llm: llm.clone(),
        keys: keys.clone(),
        clock: clock.clone(),
    }
}

impl Mac {
    fn open(root: &Path, dev: DeviceInfo, clock: Arc<FakeClock>) -> Mac {
        let lib = Library::open(LibraryPaths::new(root), dev).unwrap();
        let (asr, llm, keys) = (
            Arc::new(FakeAsr::default()),
            Arc::new(FakeLlm::default()),
            FakeKeys::both(),
        );
        let p = Pipeline::manual(lib.clone(), services(&asr, &llm, &keys, &clock));
        Mac {
            lib,
            p,
            asr,
            llm,
            keys,
            clock,
        }
    }

    fn rec(&self, id: &str) -> Arc<Recording> {
        self.lib.get(id).expect("recording")
    }

    fn job(&self, id: &str) -> JobFile {
        self.rec(id).job.clone()
    }

    fn view(&self, id: &str, kind: StageKind) -> StageView {
        let job = self.job(id);
        self.p.stage_view(match kind {
            StageKind::Transcription => &job.transcription,
            StageKind::Summary => &job.summary,
        })
    }

    fn add_recording(&self) -> String {
        let src = self.lib.paths().root.join("src.m4a");
        std::fs::write(&src, b"fake audio").unwrap();
        let created: DateTime<FixedOffset> = FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 6, 14, 30, 0)
            .unwrap();
        let meta = Meta {
            title: "录音 2026-11-06 14:30".into(),
            created_at: created,
            duration_ms: 0,
            ..Default::default()
        };
        self.lib.create_recording(&src, "m4a", meta, true).unwrap()
    }

    fn set_settings(&self, auto_transcribe: bool, auto_summarize: bool) {
        self.lib
            .update_settings(|s| {
                *s = Settings {
                    auto_transcribe,
                    auto_summarize,
                    ..Default::default()
                }
            })
            .unwrap();
    }

    /// Runs transcription to completion with `outcome` (submit, then the
    /// first query 3 s later).
    fn transcribe(&self, id: &str, outcome: QueryOutcome) {
        self.asr.push_query(Ok(outcome));
        self.p.run_transcription(id).unwrap();
        assert_eq!(self.p.run_due(), 1);
        self.clock.advance(TimeDelta::seconds(3));
        assert_eq!(self.p.run_due(), 1);
        assert_eq!(self.job(id).transcription.state, StageState::Done);
    }
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn one_mac() -> (tempfile::TempDir, Mac) {
    let dir = tmp();
    let mac = Mac::open(dir.path(), device("dev-a", "Mac A"), FakeClock::new());
    (dir, mac)
}

fn summary_path(mac: &Mac, id: &str) -> PathBuf {
    mac.lib.paths().recording(id).join("summary.json")
}

// ----- pure rules -----

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 6, 6, 30, 0).unwrap()
}

fn me() -> DeviceInfo {
    device("dev-a", "Mac A")
}

fn stage(state: StageState, holder: &str, hb_ago_secs: i64) -> Stage {
    Stage {
        state,
        run_id: "r1".into(),
        holder: Some(Holder {
            device_id: holder.into(),
            device_name: format!("Mac {holder}"),
        }),
        heartbeat_at: Some(now() - TimeDelta::seconds(hb_ago_secs)),
        ..Default::default()
    }
}

fn done() -> Stage {
    Stage {
        state: StageState::Done,
        run_id: "r1".into(),
        ..Default::default()
    }
}

fn rec_with(job: JobFile, utterances: &[&str], edits: EditsFile) -> Recording {
    let utts = utterances
        .iter()
        .enumerate()
        .map(|(i, t)| Utterance {
            start_ms: i as i64 * 1000,
            end_ms: 0,
            speaker: "1".into(),
            text: (*t).into(),
        })
        .collect();
    let transcript = (job.transcription.state == StageState::Done).then(|| {
        Arc::new(TranscriptData {
            run_id: "r1".into(),
            utterances: utts,
            text: String::new(),
        })
    });
    Recording {
        id: "x".into(),
        dir: PathBuf::new(),
        meta: Meta::default(),
        job,
        audio: None,
        transcript,
        edits,
        summary: None,
        corrupt: Vec::new(),
    }
}

#[test]
fn view_heartbeat_rule() {
    let me = me();
    assert_eq!(stage_view(&Stage::default(), &me, now()), StageView::Idle);
    assert_eq!(stage_view(&done(), &me, now()), StageView::Done);
    let failed = Stage {
        state: StageState::Failed,
        error: "坏了".into(),
        ..Default::default()
    };
    assert_eq!(
        stage_view(&failed, &me, now()),
        StageView::Failed("坏了".into())
    );
    // Exactly 5 minutes old is still fresh; one second more is interrupted.
    assert_eq!(
        stage_view(&stage(StageState::Running, "b", 300), &me, now()),
        StageView::Running {
            here: false,
            device_name: "Mac b".into()
        }
    );
    assert_eq!(
        stage_view(&stage(StageState::Running, "b", 301), &me, now()),
        StageView::Interrupted {
            device_name: "Mac b".into()
        }
    );
    assert_eq!(
        stage_view(&stage(StageState::Queued, "b", 10), &me, now()),
        StageView::Queued {
            here: false,
            device_name: "Mac b".into()
        }
    );
    // Our own stage is ours however old the heartbeat (resumed on start).
    assert_eq!(
        stage_view(&stage(StageState::Running, "dev-a", 86_400), &me, now()),
        StageView::Running {
            here: true,
            device_name: "Mac dev-a".into()
        }
    );
    let no_holder = Stage {
        state: StageState::Running,
        ..Default::default()
    };
    assert!(matches!(
        stage_view(&no_holder, &me, now()),
        StageView::Interrupted { .. }
    ));
    assert_eq!(
        StageView::Interrupted {
            device_name: "Mac A".into()
        }
        .label(),
        "已中断（Mac A）"
    );
    assert_eq!(
        StageView::Running {
            here: false,
            device_name: "Mac A".into()
        }
        .label(),
        "正在 Mac A 上进行"
    );
}

#[test]
fn rule_active_stage_cannot_start_again() {
    let me = me();
    let here = rec_with(
        JobFile {
            transcription: stage(StageState::Running, "dev-a", 0),
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert_eq!(
        check_transcription(&here, true, &me, now()).unwrap_err(),
        "语音识别正在进行中"
    );
    let there = rec_with(
        JobFile {
            transcription: stage(StageState::Running, "b", 60),
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert_eq!(
        check_transcription(&there, true, &me, now()).unwrap_err(),
        "语音识别正在 Mac b 上进行"
    );
    let sum = rec_with(
        JobFile {
            transcription: done(),
            summary: stage(StageState::Queued, "dev-a", 0),
        },
        &["话"],
        Default::default(),
    );
    assert_eq!(
        check_summary(&sum, true, &me, now()).unwrap_err(),
        "AI 总结正在进行中"
    );
}

#[test]
fn rule_summary_needs_done_nonempty_transcript() {
    let me = me();
    let idle = rec_with(JobFile::default(), &[], Default::default());
    assert_eq!(
        check_summary(&idle, true, &me, now()).unwrap_err(),
        "请先完成语音识别"
    );
    let running = rec_with(
        JobFile {
            transcription: stage(StageState::Running, "dev-a", 0),
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert_eq!(
        check_summary(&running, true, &me, now()).unwrap_err(),
        "语音识别还没有完成"
    );
    let failed = rec_with(
        JobFile {
            transcription: Stage {
                state: StageState::Failed,
                ..Default::default()
            },
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert_eq!(
        check_summary(&failed, true, &me, now()).unwrap_err(),
        "请先完成语音识别"
    );
    // Silence: done, but nothing to summarize.
    let silent = rec_with(
        JobFile {
            transcription: done(),
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert_eq!(
        check_summary(&silent, true, &me, now()).unwrap_err(),
        "没有可总结的文字"
    );
    // Every sentence deleted by the user's edits counts as empty too.
    let mut edits = EditsFile {
        transcript_run: "r1".into(),
        ..Default::default()
    };
    edits.overrides.insert(0, String::new());
    let deleted = rec_with(
        JobFile {
            transcription: done(),
            ..Default::default()
        },
        &["你好"],
        edits,
    );
    assert_eq!(
        check_summary(&deleted, true, &me, now()).unwrap_err(),
        "没有可总结的文字"
    );
    let ok = rec_with(
        JobFile {
            transcription: done(),
            ..Default::default()
        },
        &["你好"],
        Default::default(),
    );
    assert!(check_summary(&ok, true, &me, now()).is_ok());
}

#[test]
fn rule_no_transcription_rerun_while_summary_active() {
    let me = me();
    let here = rec_with(
        JobFile {
            transcription: done(),
            summary: stage(StageState::Running, "dev-a", 0),
        },
        &["话"],
        Default::default(),
    );
    assert_eq!(
        check_transcription(&here, true, &me, now()).unwrap_err(),
        "AI 总结正在进行中，完成后才能重跑语音识别"
    );
    let there = rec_with(
        JobFile {
            transcription: done(),
            summary: stage(StageState::Queued, "b", 0),
        },
        &["话"],
        Default::default(),
    );
    assert_eq!(
        check_transcription(&there, true, &me, now()).unwrap_err(),
        "AI 总结正在 Mac b 上进行，完成后才能重跑语音识别"
    );
    // A summary interrupted on another Mac does not block.
    let stale = rec_with(
        JobFile {
            transcription: done(),
            summary: stage(StageState::Running, "b", 600),
        },
        &["话"],
        Default::default(),
    );
    assert!(check_transcription(&stale, true, &me, now()).is_ok());
}

#[test]
fn rule_missing_key() {
    let me = me();
    let r = rec_with(
        JobFile {
            transcription: done(),
            ..Default::default()
        },
        &["你好"],
        Default::default(),
    );
    assert!(
        check_transcription(&r, false, &me, now())
            .unwrap_err()
            .contains("请先在设置里填写")
    );
    assert_eq!(
        check_summary(&r, false, &me, now()).unwrap_err(),
        "请先在设置里填写 DeepSeek API Key"
    );
}

#[test]
fn rule_interrupted_stage_can_be_rerun() {
    let me = me();
    let r = rec_with(
        JobFile {
            transcription: stage(StageState::Running, "b", 600),
            ..Default::default()
        },
        &[],
        Default::default(),
    );
    assert!(check_transcription(&r, true, &me, now()).is_ok());
    let s = rec_with(
        JobFile {
            transcription: done(),
            summary: stage(StageState::Running, "b", 600),
        },
        &["话"],
        Default::default(),
    );
    assert!(check_summary(&s, true, &me, now()).is_ok());
}

#[test]
fn missing_key_refused_by_pipeline() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.keys.set(None, None);
    assert!(
        mac.p
            .run_transcription(&id)
            .unwrap_err()
            .contains("API Key")
    );
    assert_eq!(mac.job(&id).transcription.state, StageState::Idle);
    assert!(mac.p.check_transcription(&mac.rec(&id)).is_err());
}

/// Recognized, proofread and summarized.
fn finished(mac: &Mac) -> String {
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.lib
        .update_edits(&id, |e| {
            e.speaker_names.insert("1".into(), "老张".into());
            Ok(())
        })
        .unwrap();
    mac.p
        .run_summary(&id, "讨论鲲穹项目", SummaryTemplate::Meeting)
        .unwrap();
    assert_eq!(mac.p.run_due(), 1);
    assert!(mac.rec(&id).summary.is_some());
    id
}

/// Transcript, names and summary are all there.
fn assert_complete(mac: &Mac, id: &str) {
    let rec = mac.rec(id);
    assert!(rec.transcript.is_some());
    assert_eq!(rec.edits.speaker_names["1"], "老张");
    assert!(rec.summary.is_some());
}

#[test]
fn recognizing_again_replaces_everything_once_it_succeeds() {
    let (_d, mac) = one_mac();
    let id = finished(&mac);
    mac.asr.push_query(Ok(speech()));
    mac.p.run_transcription(&id).unwrap();
    assert_complete(&mac, &id);
    assert!(mac.lib.update_edits(&id, |_| Ok(())).is_err());
    mac.p.run_due();
    assert_complete(&mac, &id);

    mac.clock.advance(TimeDelta::seconds(3));
    mac.p.run_due();
    let rec = mac.rec(&id);
    assert_eq!(rec.job.transcription.state, StageState::Done);
    assert!(rec.transcript.is_some());
    assert_eq!(rec.edits, EditsFile::default());
    assert_eq!(rec.job.summary, Stage::default());
    assert!(rec.summary.is_none() && !summary_path(&mac, &id).exists());
    assert_eq!(rec.meta.summary_context, "讨论鲲穹项目");
}

#[test]
fn failed_recognition_keeps_what_was_there() {
    let (_d, mac) = one_mac();
    let id = finished(&mac);
    for both in [false, true] {
        mac.asr.push_submit(Err(auth_err()));
        if both {
            mac.p.run_both(&id, "", SummaryTemplate::Memo).unwrap();
        } else {
            mac.p.run_transcription(&id).unwrap();
        }
        mac.p.run_due();
        assert_eq!(mac.job(&id).transcription.state, StageState::Failed);
        assert_complete(&mac, &id);
    }
    // The transcript can be worked with, and the failure put away.
    mac.lib.update_edits(&id, |_| Ok(())).unwrap();
    mac.p.run_summary(&id, "", SummaryTemplate::Memo).unwrap();
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Done);
    mac.p.dismiss_failed_rerun(&id).unwrap();
    assert_eq!(mac.job(&id).transcription.state, StageState::Done);
    assert_complete(&mac, &id);
}

#[test]
fn failed_summary_keeps_the_old_one() {
    let (_d, mac) = one_mac();
    let id = finished(&mac);
    let old = mac.rec(&id).summary.clone();
    // Failing twice does not lose it either.
    for _ in 0..2 {
        mac.llm.push(Err(LlmError::Api {
            http_status: 402,
            message: String::new(),
        }));
        mac.p.run_summary(&id, "", SummaryTemplate::Memo).unwrap();
        assert_eq!(mac.rec(&id).summary, old);
        mac.p.run_due();
        assert_eq!(mac.job(&id).summary.state, StageState::Failed);
        assert_eq!(mac.rec(&id).summary, old);
    }
}

#[test]
fn hotwords_reach_the_summary() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.lib.set_hotwords(&["鲲穹".into()]).unwrap();
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    mac.p.run_due();
    let input = mac.llm.calls.lock().unwrap()[0].2.clone();
    assert!(input.contains("热词：鲲穹\n"), "{input}");
}

// ----- transcription -----

#[test]
fn transcription_success() {
    let (_d, mac) = one_mac();
    mac.lib
        .set_hotwords(&["鲲穹".into(), "栖梧".into()])
        .unwrap();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    let job = mac.job(&id);
    let t = &job.transcription;
    assert_eq!(t.state, StageState::Running);
    assert_eq!(
        t.holder,
        Some(Holder {
            device_id: "dev-a".into(),
            device_name: "Mac A".into()
        })
    );
    assert_eq!(t.heartbeat_at, Some(mac.clock.now()));
    assert!(!t.run_id.is_empty() && t.task_id.is_empty());
    assert_eq!(
        mac.view(&id, StageKind::Transcription),
        StageView::Running {
            here: true,
            device_name: "Mac A".into()
        }
    );
    // Already running: refused.
    assert_eq!(
        mac.p.run_transcription(&id).unwrap_err(),
        "语音识别正在进行中"
    );

    assert_eq!(mac.p.run_due(), 1);
    let calls = mac.asr.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].ends_with(r#"["鲲穹", "栖梧"]"#), "{calls:?}");
    let job = mac.job(&id);
    assert_eq!(job.transcription.submitted_at, Some(mac.clock.now()));
    assert_eq!(
        job.transcription.next_at,
        Some(mac.clock.now() + TimeDelta::seconds(3))
    );
    let task = job.transcription.task_id.clone();
    assert_eq!(task.len(), 36);
    assert_eq!(calls[0], format!("submit {task} [\"鲲穹\", \"栖梧\"]"));

    // Not due yet.
    mac.clock.advance(TimeDelta::seconds(2));
    assert_eq!(mac.p.run_due(), 0);
    mac.clock.advance(TimeDelta::seconds(1));
    mac.asr.push_query(Ok(QueryOutcome::Pending));
    mac.asr.push_query(Ok(speech()));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).transcription.state, StageState::Running);
    mac.clock.advance(TimeDelta::seconds(3));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(
        mac.asr.calls()[1..],
        [format!("query {task}"), format!("query {task}")]
    );

    let rec = mac.rec(&id);
    assert_eq!(rec.job.transcription.state, StageState::Done);
    assert!(rec.job.transcription.error.is_empty());
    let tr = rec.transcript.as_ref().unwrap();
    assert_eq!(tr.utterances.len(), 2);
    assert_eq!(tr.text, "下周一交方案。好的。");
    let file = mac.lib.read_transcript_file(&id).unwrap().unwrap();
    assert_eq!(file.raw["result"]["text"], "下周一交方案。好的。");
    // The ASR's duration fills in an unknown one.
    assert_eq!(rec.meta.duration_ms, 3000);
    // Automation off: no summary.
    assert_eq!(rec.job.summary.state, StageState::Idle);
    assert_eq!(mac.p.run_due(), 0);
}

#[test]
fn transcription_silence_is_empty_success() {
    let (_d, mac) = one_mac();
    mac.set_settings(false, true);
    let id = mac
        .lib
        .create_recording(
            &{
                let p = mac.lib.paths().root.join("s.wav");
                std::fs::write(&p, b"x").unwrap();
                p
            },
            "wav",
            Meta::default(),
            false,
        )
        .unwrap();
    mac.transcribe(
        &id,
        QueryOutcome::Silent {
            raw: json!({"code": 20000003}),
        },
    );
    let rec = mac.rec(&id);
    let tr = rec.transcript.as_ref().unwrap();
    assert!(tr.utterances.is_empty());
    assert!(!has_text(&rec));
    // auto_summarize on, but empty transcripts are not summarized.
    assert_eq!(rec.job.summary.state, StageState::Idle);
    assert_eq!(
        mac.p
            .run_summary(&id, "", SummaryTemplate::Meeting)
            .unwrap_err(),
        "没有可总结的文字"
    );
}

#[test]
fn submit_retryable_then_success() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.asr.push_submit(Err(net_err()));
    mac.asr.push_submit(Err(net_err()));
    mac.p.run_transcription(&id).unwrap();
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!((t.state, t.attempts), (StageState::Running, 1));
    assert_eq!(t.next_at, Some(mac.clock.now() + TimeDelta::seconds(10)));
    assert_eq!(t.submitted_at, None);
    assert!(mac.view(&id, StageKind::Transcription).is_active());

    mac.clock.advance(TimeDelta::seconds(9));
    assert_eq!(mac.p.run_due(), 0);
    mac.clock.advance(TimeDelta::seconds(1));
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.attempts, 2);
    assert_eq!(t.next_at, Some(mac.clock.now() + TimeDelta::seconds(30)));

    mac.clock.advance(TimeDelta::seconds(30));
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert!(!t.task_id.is_empty());
    assert!(t.error.is_empty());
    // It was not clear whether a task had arrived: always the same id.
    let calls = mac.asr.calls();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|c| c.contains(&t.task_id)), "{calls:?}");

    mac.clock.advance(TimeDelta::seconds(3));
    mac.asr.push_query(Ok(speech()));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).transcription.state, StageState::Done);
}

fn api_err(code: &str) -> AsrError {
    AsrError::Api {
        http_status: 200,
        code: Some(code.into()),
        message: String::new(),
    }
}

#[test]
fn lost_answer_does_not_start_a_second_task() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.asr.push_submit(Err(net_err()));
    mac.asr.push_submit(Err(api_err("45000001")));
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(10));
    mac.p.run_due();
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Running);
    assert!(t.submitted_at.is_some());
    mac.clock.advance(TimeDelta::seconds(3));
    mac.asr.push_query(Ok(speech()));
    mac.p.run_due();
    assert_eq!(mac.job(&id).transcription.state, StageState::Done);
    assert_eq!(mac.asr.calls()[2], format!("query {}", t.task_id));
}

#[test]
fn refused_task_is_sent_with_a_new_id() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.asr.push_submit(Err(api_err("55000031")));
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    assert!(mac.job(&id).transcription.task_id.is_empty());
    mac.clock.advance(TimeDelta::seconds(10));
    mac.p.run_due();
    let calls = mac.asr.calls();
    assert_ne!(calls[0], calls[1]);
    // The same code on a first attempt is a bad request.
    let other = mac.add_recording();
    mac.asr.push_submit(Err(api_err("45000001")));
    mac.p.run_transcription(&other).unwrap();
    mac.p.run_due();
    assert_eq!(mac.job(&other).transcription.state, StageState::Failed);
}

#[test]
fn quit_during_submit_sends_the_same_task_again() {
    let dir = tmp();
    let clock = FakeClock::new();
    let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock.clone());
    let id = a.add_recording();
    a.p.run_transcription(&id).unwrap();
    // What is on the disk while the audio is being uploaded.
    let job = dir.path().join("recordings").join(&id).join("job.json");
    let (from, copy) = (job.clone(), dir.path().join("copy"));
    let to = copy.clone();
    *a.asr.hook.lock().unwrap() = Some(Box::new(move || {
        std::fs::copy(from, to).unwrap();
    }));
    a.p.run_due();
    std::fs::copy(copy, job).unwrap();
    let b = Mac::open(dir.path(), device("dev-a", "Mac A"), clock);
    b.p.run_due();
    assert_eq!(a.asr.calls(), b.asr.calls());
}

#[test]
fn submit_retries_run_out() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    for _ in 0..5 {
        mac.asr.push_submit(Err(net_err()));
    }
    mac.p.run_transcription(&id).unwrap();
    for delay in [10, 30, 120, 600] {
        assert_eq!(mac.p.run_due(), 1);
        assert_eq!(mac.job(&id).transcription.state, StageState::Running);
        mac.clock.advance(TimeDelta::seconds(delay));
    }
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Failed);
    assert_eq!(t.error, net_err().to_string());
    assert_eq!(mac.asr.count("submit"), 5);
}

#[test]
fn submit_permanent_failure() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.asr.push_submit(Err(auth_err()));
    mac.p.run_transcription(&id).unwrap();
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Failed);
    assert!(t.error.contains("鉴权失败"), "{}", t.error);
    assert_eq!(
        mac.view(&id, StageKind::Transcription),
        StageView::Failed(auth_err().to_string())
    );
    // A failed stage can be rerun.
    assert!(mac.p.run_transcription(&id).is_ok());
}

#[test]
fn query_permanent_failure_and_retryable_keeps_polling() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(3));
    mac.asr.push_query(Err(net_err()));
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Running);
    assert_eq!(t.next_at, Some(mac.clock.now() + TimeDelta::seconds(3)));
    mac.clock.advance(TimeDelta::seconds(3));
    mac.asr.push_query(Err(AsrError::Api {
        http_status: 200,
        code: Some("45000001".into()),
        message: "bad".into(),
    }));
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Failed);
    assert!(t.error.contains("45000001"));
}

#[test]
fn missing_audio_fails() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    for e in std::fs::read_dir(mac.lib.paths().recording(&id)).unwrap() {
        let p = e.unwrap().path();
        if p.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("audio.")
        {
            std::fs::remove_file(p).unwrap();
        }
    }
    mac.lib.reload(&id);
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Failed);
    assert_eq!(t.error, "找不到音频文件");
    assert_eq!(mac.asr.count(""), 0);
}

#[test]
fn poll_cadence() {
    assert_eq!(poll_interval(TimeDelta::zero()), TimeDelta::seconds(3));
    assert_eq!(poll_interval(TimeDelta::seconds(59)), TimeDelta::seconds(3));
    assert_eq!(
        poll_interval(TimeDelta::seconds(60)),
        TimeDelta::seconds(10)
    );
    assert_eq!(
        poll_interval(TimeDelta::seconds(599)),
        TimeDelta::seconds(10)
    );
    assert_eq!(
        poll_interval(TimeDelta::minutes(10)),
        TimeDelta::seconds(30)
    );

    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    let submitted = mac.clock.now();
    let mut gaps = Vec::new();
    while mac.clock.now() - submitted < TimeDelta::minutes(11) {
        let next = mac.job(&id).transcription.next_at.unwrap();
        gaps.push((next - mac.clock.now()).num_seconds());
        *mac.clock.0.lock().unwrap() = next;
        assert_eq!(mac.p.run_due(), 1);
    }
    // 3 s until a minute has passed, then 10 s, then 30 s.
    assert!(gaps[..20].iter().all(|g| *g == 3), "{gaps:?}");
    assert_eq!(gaps[20], 10);
    assert_eq!(*gaps.last().unwrap(), 30);
}

#[test]
fn poll_timeout_after_6h() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::hours(6));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).transcription.state, StageState::Running);
    mac.clock.advance(TimeDelta::seconds(30));
    assert_eq!(mac.p.run_due(), 1);
    let t = mac.job(&id).transcription;
    assert_eq!(t.state, StageState::Failed);
    assert_eq!(t.error, "识别超时：6 小时内没有完成");
}

// ----- summary -----

#[test]
fn summary_success_retitles_and_uses_context_and_edits() {
    let (_d, mac) = one_mac();
    mac.lib
        .update_settings(|s| {
            *s = Settings {
                model: "deepseek-pro".into(),
                effort: "high".into(),
                ..Default::default()
            }
        })
        .unwrap();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.lib
        .update_edits(&id, |e| {
            e.speaker_names.insert("2".into(), "老张".into());
            e.me = "1".into();
            Ok(())
        })
        .unwrap();
    let too_long = "长".repeat(1001);
    assert!(
        mac.p
            .run_summary(&id, &too_long, SummaryTemplate::Meeting)
            .unwrap_err()
            .contains("1000")
    );
    assert_eq!(mac.job(&id).summary.state, StageState::Idle);

    mac.p
        .run_summary(&id, "  讨论鲲穹项目\r\n第二行 ", SummaryTemplate::Meeting)
        .unwrap();
    assert_eq!(mac.rec(&id).meta.summary_context, "讨论鲲穹项目\n第二行");
    assert_eq!(
        mac.p
            .run_summary(&id, "", SummaryTemplate::Meeting)
            .unwrap_err(),
        "AI 总结正在进行中"
    );
    assert_eq!(
        mac.p.run_transcription(&id).unwrap_err(),
        "AI 总结正在进行中，完成后才能重跑语音识别"
    );

    mac.llm.push(Ok(summary_outcome("  Q4 预算评审\n第二行  ")));
    assert_eq!(mac.p.run_due(), 1);
    let (model, effort, input) = mac.llm.calls.lock().unwrap()[0].clone();
    assert_eq!((model.as_str(), effort.as_str()), ("deepseek-pro", "high"));
    assert!(input.contains("录音时间：2026-11-06"), "{input}");
    assert!(input.contains("讨论鲲穹项目\n第二行"), "{input}");
    assert!(input.contains("老张"), "{input}");
    assert!(input.contains("我"), "{input}");

    let rec = mac.rec(&id);
    assert_eq!(rec.job.summary.state, StageState::Done);
    let s = rec.summary.as_ref().unwrap();
    assert_eq!(s.transcript_run, rec.job.transcription.run_id);
    assert_eq!(s.run_id, rec.job.summary.run_id);
    assert_eq!(s.model, "deepseek-flash");
    assert_eq!(s.created_at, Some(mac.clock.now()));
    assert_eq!(rec.meta.title, "Q4 预算评审 第二行");
}

#[test]
fn summary_keeps_manual_title() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.lib
        .update_meta(&id, |m| {
            m.title = "我起的名字".into();
            m.title_manual = true;
            Ok(())
        })
        .unwrap();
    mac.transcribe(&id, speech());
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    mac.p.run_due();
    let rec = mac.rec(&id);
    assert_eq!(rec.job.summary.state, StageState::Done);
    assert_eq!(rec.summary.as_ref().unwrap().summary.title, "Q4 预算评审");
    assert_eq!(rec.meta.title, "我起的名字");
}

#[test]
fn summary_title_clamped_to_200() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.llm.push(Ok(summary_outcome(&"题".repeat(250))));
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    mac.p.run_due();
    assert_eq!(mac.rec(&id).meta.title.chars().count(), 200);
}

#[test]
fn summary_retryable_then_success_and_permanent_failure() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.llm.push(Err(LlmError::Api {
        http_status: 503,
        message: "busy".into(),
    }));
    mac.llm.push(Err(LlmError::Network("reset".into())));
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    assert_eq!(mac.p.run_due(), 1);
    let s = mac.job(&id).summary;
    assert_eq!((s.state, s.attempts), (StageState::Running, 1));
    assert_eq!(s.next_at, Some(mac.clock.now() + TimeDelta::seconds(10)));
    mac.clock.advance(TimeDelta::seconds(10));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(
        mac.job(&id).summary.next_at,
        Some(mac.clock.now() + TimeDelta::minutes(1))
    );
    mac.clock.advance(TimeDelta::seconds(59));
    assert_eq!(mac.p.run_due(), 0);
    mac.clock.advance(TimeDelta::seconds(1));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Done);
    assert_eq!(mac.llm.count(), 3);

    // Permanent: no balance fails at once with the API's message.
    mac.llm.push(Err(LlmError::Api {
        http_status: 402,
        message: "Insufficient Balance".into(),
    }));
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    assert_eq!(mac.p.run_due(), 1);
    let s = mac.job(&id).summary;
    assert_eq!(s.state, StageState::Failed);
    assert!(
        s.error.contains("余额不足") && s.error.contains("Insufficient Balance"),
        "{}",
        s.error
    );
}

#[test]
fn summary_retries_run_out() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    for _ in 0..4 {
        mac.llm.push(Err(LlmError::Api {
            http_status: 429,
            message: String::new(),
        }));
    }
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    for delay in [10, 60, 300] {
        assert_eq!(mac.p.run_due(), 1);
        mac.clock.advance(TimeDelta::seconds(delay));
    }
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Failed);
    assert_eq!(mac.llm.count(), 4);
}

#[test]
fn summary_discarded_when_transcription_rerun_meanwhile() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    // While the LLM call is in flight, the summary stage is reset (as a
    // transcription rerun on another Mac would): simulate by writing job.json.
    let lib = mac.lib.clone();
    let id2 = id.clone();
    *mac.llm.hook.lock().unwrap() = Some(Box::new(move || {
        lib.transaction(&id2, |t| {
            let mut job = t.read_job()?;
            job.summary = Stage::default();
            job.transcription.run_id = "other-run".into();
            t.write_job(&job)
        })
        .unwrap();
    }));
    mac.p.run_due();
    let rec = mac.rec(&id);
    assert!(!summary_path(&mac, &id).exists());
    assert_eq!(rec.job.summary.state, StageState::Idle);
    assert_eq!(rec.meta.title, "录音 2026-11-06 14:30");
}

// ----- results that cannot be written -----

fn set_writable(dir: &Path, on: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if on { 0o755 } else { 0o555 };
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn unwritable_result_is_kept_and_written_later() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    let dir = mac.lib.paths().recording(&id);
    set_writable(&dir, false);
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.p.run_due(), 0, "not again at once");
    mac.clock.advance(TimeDelta::seconds(10));
    assert_eq!(mac.p.run_due(), 1);
    mac.clock.advance(TimeDelta::seconds(29));
    assert_eq!(mac.p.run_due(), 0, "waits longer each time");
    assert_eq!(mac.job(&id).summary.state, StageState::Running);

    set_writable(&dir, true);
    mac.clock.advance(TimeDelta::seconds(1));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Done);
    assert!(mac.rec(&id).summary.is_some());
    assert_eq!(mac.llm.count(), 1, "paid for once");
}

#[test]
fn panic_in_a_step_fails_the_stage() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    let start = || mac.p.run_summary(&id, "", SummaryTemplate::Meeting);
    start().unwrap();
    // While it holds the recording's lock, which is worse.
    let (lib, id2) = (mac.lib.clone(), id.clone());
    *mac.llm.hook.lock().unwrap() = Some(Box::new(move || {
        let _: Result<(), _> = lib.transaction(&id2, |_| panic!("a bug"));
    }));
    assert_eq!(mac.p.run_due(), 1);
    let s = mac.job(&id).summary;
    assert_eq!(s.state, StageState::Failed);
    assert!(s.error.contains("内部出错"), "{}", s.error);
    start().unwrap();
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Done);
}

// ----- lease: two Macs sharing one library -----

fn two_macs() -> (tempfile::TempDir, Mac, Mac) {
    let dir = tmp();
    let clock = FakeClock::new();
    let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock.clone());
    let b = Mac::open(dir.path(), device("dev-b", "Mac B"), clock);
    (dir, a, b)
}

#[test]
fn other_macs_fresh_heartbeat_is_not_executed() {
    let (_d, a, b) = two_macs();
    let id = a.add_recording();
    b.lib.reload(&id);
    a.p.run_transcription(&id).unwrap();
    a.p.run_due();
    b.lib.reload(&id); // what the file watcher does
    b.clock.advance(TimeDelta::seconds(4 * 60));
    assert_eq!(b.p.run_due(), 0);
    assert_eq!(b.asr.count(""), 0);
    assert_eq!(
        b.view(&id, StageKind::Transcription),
        StageView::Running {
            here: false,
            device_name: "Mac A".into()
        }
    );
    assert_eq!(
        b.p.run_transcription(&id).unwrap_err(),
        "语音识别正在 Mac A 上进行"
    );
    // A, meanwhile, keeps its heartbeat fresh.
    assert!(a.p.run_due() >= 1);
    assert_eq!(a.job(&id).transcription.heartbeat_at, Some(a.clock.now()));
}

#[test]
fn stale_heartbeat_is_interrupted_and_late_result_discarded() {
    let (_d, a, b) = two_macs();
    let id = a.add_recording();
    a.p.run_transcription(&id).unwrap();
    a.p.run_due(); // submitted; then Mac A goes to sleep
    let a_run = a.job(&id).transcription.run_id;

    b.clock.advance(TimeDelta::minutes(10));
    b.lib.reload(&id);
    assert_eq!(
        b.view(&id, StageKind::Transcription),
        StageView::Interrupted {
            device_name: "Mac A".into()
        }
    );
    // Never taken over automatically.
    assert_eq!(b.p.run_due(), 0);
    assert_eq!(b.asr.count(""), 0);
    assert_eq!(b.job(&id).transcription.holder.unwrap().device_id, "dev-a");

    // Manual rerun on B takes over with a new run.
    b.p.run_transcription(&id).unwrap();
    let t = b.job(&id).transcription;
    assert_ne!(t.run_id, a_run);
    assert_eq!(t.holder.as_ref().unwrap().device_name, "Mac B");
    assert_eq!(b.p.run_due(), 1);
    assert_eq!(b.asr.count("submit"), 1);

    // A wakes up with its stale index and finishes its old task: discarded.
    a.asr.push_query(Ok(speech()));
    assert_eq!(a.p.run_due(), 1);
    assert_eq!(a.asr.count("query"), 1);
    assert!(a.lib.read_transcript_file(&id).unwrap().is_none());
    let job = a.job(&id); // the commit's transaction refreshed A's index
    assert_eq!(job.transcription.run_id, t.run_id);
    assert_eq!(job.transcription.state, StageState::Running);
    assert_eq!(
        a.view(&id, StageKind::Transcription),
        StageView::Running {
            here: false,
            device_name: "Mac B".into()
        }
    );
    assert_eq!(a.p.run_due(), 0);

    // B's result lands normally.
    b.clock.advance(TimeDelta::seconds(3));
    b.asr.push_query(Ok(speech()));
    assert_eq!(b.p.run_due(), 1);
    assert_eq!(b.job(&id).transcription.state, StageState::Done);
}

#[test]
fn late_result_after_rerun_during_call_is_discarded() {
    // Same, but the rerun happens while A's query is in flight.
    let (_d, a, b) = two_macs();
    let id = a.add_recording();
    a.p.run_transcription(&id).unwrap();
    a.p.run_due();
    b.lib.reload(&id);
    b.clock.advance(TimeDelta::minutes(6));
    // B saw A's heartbeat as stale (iCloud delivered it late) and took over;
    // the takeover reaches A's disk while A's query is in flight.
    let blib = b.lib.clone();
    let id2 = id.clone();
    let now = b.clock.now();
    *a.asr.hook.lock().unwrap() = Some(Box::new(move || {
        blib.transaction(&id2, |t| {
            let mut job = t.read_job()?;
            job.transcription = Stage {
                state: StageState::Running,
                run_id: "b-run".into(),
                holder: Some(Holder {
                    device_id: "dev-b".into(),
                    device_name: "Mac B".into(),
                }),
                heartbeat_at: Some(now),
                ..Default::default()
            };
            t.write_job(&job)
        })
        .unwrap()
    }));
    a.asr.push_query(Ok(speech()));
    assert_eq!(a.p.run_due(), 1);
    assert!(a.lib.read_transcript_file(&id).unwrap().is_none());
    assert_eq!(a.job(&id).transcription.holder.unwrap().device_id, "dev-b");
}

#[test]
fn heartbeat_refreshed_every_30s() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    let started = mac.clock.now();
    mac.clock.advance(TimeDelta::seconds(29));
    mac.p.run_due();
    assert_eq!(mac.job(&id).transcription.heartbeat_at, Some(started));
    mac.clock.advance(TimeDelta::seconds(1));
    mac.p.run_due();
    assert_eq!(
        mac.job(&id).transcription.heartbeat_at,
        Some(mac.clock.now())
    );
}

#[test]
fn restart_resumes_with_same_task_id() {
    let dir = tmp();
    let clock = FakeClock::new();
    let (id, task) = {
        let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock.clone());
        let id = a.add_recording();
        a.p.run_transcription(&id).unwrap();
        a.p.run_due();
        (id.clone(), a.job(&id).transcription.task_id)
    };
    // The app quits for an hour, then starts again on the same Mac.
    clock.advance(TimeDelta::hours(1));
    let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock);
    assert_eq!(
        a.view(&id, StageKind::Transcription),
        StageView::Running {
            here: true,
            device_name: "Mac A".into()
        }
    );
    a.asr.push_query(Ok(speech()));
    assert_eq!(a.p.run_due(), 1);
    assert_eq!(a.asr.calls(), vec![format!("query {task}")]);
    assert_eq!(a.job(&id).transcription.state, StageState::Done);
}

#[test]
fn restart_reruns_summary() {
    let dir = tmp();
    let clock = FakeClock::new();
    let id = {
        let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock.clone());
        let id = a.add_recording();
        a.transcribe(&id, speech());
        a.p.run_summary(&id, "", SummaryTemplate::Meeting).unwrap();
        id
    };
    let a = Mac::open(dir.path(), device("dev-a", "Mac A"), clock);
    assert_eq!(a.p.run_due(), 1);
    assert_eq!(a.llm.count(), 1);
    assert_eq!(a.job(&id).summary.state, StageState::Done);
}

#[test]
fn deleted_recording_is_not_recreated() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(3));
    let lib = mac.lib.clone();
    let id2 = id.clone();
    *mac.asr.hook.lock().unwrap() = Some(Box::new(move || lib.delete(&id2).unwrap()));
    mac.asr.push_query(Ok(speech()));
    assert_eq!(mac.p.run_due(), 1);
    assert!(!mac.lib.paths().recording(&id).exists());
    assert!(mac.lib.get(&id).is_none());
    assert_eq!(mac.p.run_due(), 0);
    assert!(mac.p.run_transcription(&id).is_err());
}

// ----- automation -----

#[test]
fn automation_full_on_origin_mac() {
    let (_d, a, b) = two_macs();
    a.set_settings(true, true);
    b.lib.reload_settings();
    let id = a.add_recording();
    b.lib.reload(&id);
    // The recording synced to B: B never starts anything.
    b.p.on_recording_added(&id);
    assert_eq!(b.job(&id).transcription.state, StageState::Idle);

    a.p.on_recording_added(&id);
    assert_eq!(a.job(&id).transcription.state, StageState::Running);
    a.asr.push_query(Ok(speech()));
    a.p.run_due();
    a.clock.advance(TimeDelta::seconds(3));
    a.p.run_due();
    let job = a.job(&id);
    assert_eq!(job.transcription.state, StageState::Done);
    assert_eq!(job.summary.state, StageState::Running);
    assert_eq!(job.summary.holder.as_ref().unwrap().device_id, "dev-a");
    a.p.run_due();
    let rec = a.rec(&id);
    assert_eq!(rec.job.summary.state, StageState::Done);
    assert_eq!(rec.meta.title, "Q4 预算评审");
}

#[test]
fn automation_off_or_without_key_does_nothing() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.p.on_recording_added(&id);
    assert_eq!(mac.job(&id).transcription.state, StageState::Idle);
    mac.set_settings(true, true);
    mac.keys.set(None, Some("llm-key"));
    mac.p.on_recording_added(&id);
    assert_eq!(mac.job(&id).transcription.state, StageState::Idle);
    // Auto summary needs the DeepSeek key.
    mac.keys.set(Some("asr-key"), None);
    mac.p.on_recording_added(&id);
    mac.asr.push_query(Ok(speech()));
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(3));
    mac.p.run_due();
    let job = mac.job(&id);
    assert_eq!(job.transcription.state, StageState::Done);
    assert_eq!(job.summary.state, StageState::Idle);
}

#[test]
fn auto_summary_not_triggered_for_other_macs_recording() {
    // B transcribes A's recording by hand with auto_summarize on: B is not
    // the origin, so no automatic summary.
    let (_d, a, b) = two_macs();
    let id = a.add_recording();
    b.set_settings(false, true);
    b.lib.reload(&id);
    b.transcribe(&id, speech());
    assert_eq!(b.job(&id).summary.state, StageState::Idle);
    // And A's own transcription would trigger it.
    a.lib.reload_settings();
    a.lib.reload(&id);
    a.transcribe(&id, speech());
    assert_eq!(a.job(&id).summary.state, StageState::Running);
}

// ----- the real scheduler thread -----

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn scheduler_thread_runs_stages_one_step_at_a_time() {
    let dir = tmp();
    let clock = FakeClock::new();
    let lib = Library::open(LibraryPaths::new(dir.path()), device("dev-a", "Mac A")).unwrap();
    let (asr, llm, keys) = (
        Arc::new(FakeAsr::default()),
        Arc::new(FakeLlm::default()),
        FakeKeys::both(),
    );
    let (gate_tx, gate_rx) = std::sync::mpsc::channel();
    *asr.gate.lock().unwrap() = Some(gate_rx);
    let p = Pipeline::start(lib.clone(), services(&asr, &llm, &keys, &clock));
    let mac = Mac {
        lib: lib.clone(),
        p: p.clone(),
        asr: asr.clone(),
        llm,
        keys,
        clock: clock.clone(),
    };
    let id = mac.add_recording();
    p.run_transcription(&id).unwrap();

    wait_for("submit to start", || asr.count("submit") == 1);
    // While the submit is in flight, more passes don't start another one.
    for _ in 0..5 {
        p.wake();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(asr.count("submit"), 1);
    gate_tx.send(()).unwrap();
    wait_for("submitted", || {
        mac.job(&id).transcription.submitted_at.is_some()
    });

    asr.push_query(Ok(speech()));
    clock.advance(TimeDelta::seconds(3));
    p.wake();
    wait_for("transcription done", || {
        mac.job(&id).transcription.state == StageState::Done
    });

    p.run_summary(&id, "", SummaryTemplate::Meeting).unwrap();
    wait_for("summary done", || {
        mac.job(&id).summary.state == StageState::Done
    });
    assert_eq!(mac.rec(&id).meta.title, "Q4 预算评审");
    p.shutdown();
    assert_eq!(asr.count("submit"), 1);
    assert_eq!(asr.count("query"), 1);
}

// ----- summary templates -----

impl Mac {
    fn set_default_template(&self, auto: bool, template: &str) {
        self.lib
            .update_settings(|s| {
                *s = Settings {
                    auto_transcribe: auto,
                    auto_summarize: auto,
                    default_template: template.into(),
                    ..Default::default()
                }
            })
            .unwrap();
    }

    fn set_recording_template(&self, id: &str, template: &str) {
        self.lib
            .transaction(id, |t| {
                let mut meta = t.read_meta()?;
                meta.summary_template = template.into();
                t.write_meta(&meta)
            })
            .unwrap();
    }

    /// Automation from a new recording through to a finished summary.
    fn auto_run(&self, id: &str) {
        self.p.on_recording_added(id);
        self.asr.push_query(Ok(speech()));
        self.p.run_due();
        self.clock.advance(TimeDelta::seconds(3));
        self.p.run_due();
        self.p.run_due();
        assert_eq!(self.job(id).summary.state, StageState::Done);
    }
}

#[test]
fn template_saved_on_recording_used_and_kept_on_rerun() {
    let (_d, mac) = one_mac();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    mac.p
        .run_summary(&id, "面试后端", SummaryTemplate::Interview)
        .unwrap();
    assert_eq!(mac.rec(&id).meta.summary_template, "interview");
    mac.p.run_due();
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Interview));
    assert_eq!(mac.rec(&id).summary.as_ref().unwrap().template, "interview");

    // Changing only the template is saved too.
    mac.p
        .run_summary(&id, "面试后端", SummaryTemplate::Memo)
        .unwrap();
    assert_eq!(mac.rec(&id).meta.summary_template, "memo");
    mac.p.run_due();
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Memo));
    assert_eq!(mac.rec(&id).summary.as_ref().unwrap().template, "memo");

    // A transcription rerun keeps the choice (and the context).
    mac.p.run_transcription(&id).unwrap();
    let meta = &mac.rec(&id).meta;
    assert_eq!(
        (
            meta.summary_template.as_str(),
            meta.summary_context.as_str()
        ),
        ("memo", "面试后端")
    );
}

#[test]
fn template_resolution_for_automatic_summaries() {
    // No choice on the recording: the library default.
    let (_d, mac) = one_mac();
    mac.set_default_template(true, "lecture");
    let id = mac.add_recording();
    mac.auto_run(&id);
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Lecture));
    assert_eq!(mac.rec(&id).summary.as_ref().unwrap().template, "lecture");

    // The recording's own choice wins over the default.
    let id = mac.add_recording();
    mac.set_recording_template(&id, "memo");
    mac.auto_run(&id);
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Memo));

    // An id this version does not know means Meeting.
    let id = mac.add_recording();
    mac.set_recording_template(&id, "podcast");
    mac.auto_run(&id);
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Meeting));
    assert_eq!(mac.rec(&id).summary.as_ref().unwrap().template, "meeting");

    // So does an unknown default (it is normalized when settings are read).
    mac.set_default_template(true, "extreme");
    let id = mac.add_recording();
    mac.auto_run(&id);
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Meeting));
}

// ----- stage events -----

fn drain(rx: &async_channel::Receiver<StageEvent>) -> Vec<StageEvent> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn ev(id: &str, stage: StageKind, end: StageEnd) -> StageEvent {
    StageEvent {
        id: id.into(),
        stage,
        end,
    }
}

#[test]
fn events_for_finished_transcriptions() {
    let (_d, mac) = one_mac();
    let rx = mac.p.subscribe();
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    assert!(drain(&rx).is_empty(), "a submit is not an end");
    mac.clock.advance(TimeDelta::seconds(3));
    mac.p.run_due();
    assert!(drain(&rx).is_empty(), "still pending");
    mac.asr.push_query(Ok(speech()));
    mac.clock.advance(TimeDelta::seconds(3));
    mac.p.run_due();
    let done = StageEnd::TranscriptionDone {
        speech: true,
        summary_started: false,
    };
    assert_eq!(drain(&rx), [ev(&id, StageKind::Transcription, done)]);

    // Silence: done without speech.
    let id = mac.add_recording();
    mac.transcribe(&id, QueryOutcome::Silent { raw: json!({}) });
    let silent = StageEnd::TranscriptionDone {
        speech: false,
        summary_started: false,
    };
    assert_eq!(drain(&rx), [ev(&id, StageKind::Transcription, silent)]);
}

#[test]
fn events_for_failures_but_not_for_retries() {
    let (_d, mac) = one_mac();
    let rx = mac.p.subscribe();

    // A retryable submit error is retried: no event until the final result.
    let id = mac.add_recording();
    mac.asr.push_submit(Err(net_err()));
    mac.asr.push_submit(Err(auth_err()));
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    assert!(drain(&rx).is_empty());
    mac.clock.advance(TimeDelta::seconds(10));
    mac.p.run_due();
    let error = mac.job(&id).transcription.error;
    assert_eq!(
        drain(&rx),
        [ev(
            &id,
            StageKind::Transcription,
            StageEnd::Failed { error }
        )]
    );

    // Summary: two retryable errors, then success -> one SummaryDone.
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    drain(&rx);
    mac.llm.push(Err(LlmError::Api {
        http_status: 503,
        message: "busy".into(),
    }));
    mac.llm.push(Err(LlmError::Network("reset".into())));
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(10));
    mac.p.run_due();
    assert!(drain(&rx).is_empty(), "retries are silent");
    mac.clock.advance(TimeDelta::minutes(1));
    mac.p.run_due();
    assert_eq!(
        drain(&rx),
        [ev(&id, StageKind::Summary, StageEnd::SummaryDone)]
    );

    // A permanent summary error ends the stage at once.
    mac.llm.push(Err(LlmError::Api {
        http_status: 402,
        message: "Insufficient Balance".into(),
    }));
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    mac.p.run_due();
    let got = drain(&rx);
    assert_eq!(got.len(), 1);
    match &got[0].end {
        StageEnd::Failed { error } => assert!(error.contains("Insufficient Balance"), "{error}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn events_with_automatic_summary() {
    let (_d, mac) = one_mac();
    mac.set_settings(true, true);
    let rx = mac.p.subscribe();
    let id = mac.add_recording();
    mac.auto_run(&id);
    let started = StageEnd::TranscriptionDone {
        speech: true,
        summary_started: true,
    };
    assert_eq!(
        drain(&rx),
        [
            ev(&id, StageKind::Transcription, started),
            ev(&id, StageKind::Summary, StageEnd::SummaryDone)
        ]
    );
}

#[test]
fn no_events_for_discarded_results() {
    // A summary for a transcript replaced while the call was in flight.
    let (_d, mac) = one_mac();
    let rx = mac.p.subscribe();
    let id = mac.add_recording();
    mac.transcribe(&id, speech());
    drain(&rx);
    mac.p
        .run_summary(&id, "", SummaryTemplate::Meeting)
        .unwrap();
    let lib = mac.lib.clone();
    let id2 = id.clone();
    *mac.llm.hook.lock().unwrap() = Some(Box::new(move || {
        lib.transaction(&id2, |t| {
            let mut job = t.read_job()?;
            job.summary = Stage::default();
            job.transcription.run_id = "other-run".into();
            t.write_job(&job)
        })
        .unwrap();
    }));
    mac.p.run_due();
    assert!(drain(&rx).is_empty());

    // A recording deleted while its query was in flight.
    let id = mac.add_recording();
    mac.p.run_transcription(&id).unwrap();
    mac.p.run_due();
    mac.clock.advance(TimeDelta::seconds(3));
    let lib = mac.lib.clone();
    let id2 = id.clone();
    *mac.asr.hook.lock().unwrap() = Some(Box::new(move || lib.delete(&id2).unwrap()));
    mac.asr.push_query(Ok(speech()));
    mac.p.run_due();
    assert!(drain(&rx).is_empty());
}

#[test]
fn no_event_for_a_result_after_a_rerun_elsewhere() {
    let (_d, a, b) = two_macs();
    let rx = a.p.subscribe();
    let id = a.add_recording();
    a.p.run_transcription(&id).unwrap();
    a.p.run_due();
    b.lib.reload(&id);
    b.clock.advance(TimeDelta::minutes(6));
    let blib = b.lib.clone();
    let id2 = id.clone();
    let now = b.clock.now();
    *a.asr.hook.lock().unwrap() = Some(Box::new(move || {
        blib.transaction(&id2, |t| {
            let mut job = t.read_job()?;
            job.transcription = Stage {
                state: StageState::Running,
                run_id: "b-run".into(),
                holder: Some(Holder {
                    device_id: "dev-b".into(),
                    device_name: "Mac B".into(),
                }),
                heartbeat_at: Some(now),
                ..Default::default()
            };
            t.write_job(&job)
        })
        .unwrap()
    }));
    a.asr.push_query(Ok(speech()));
    a.p.run_due();
    assert!(drain(&rx).is_empty());
}

#[test]
fn events_only_on_the_mac_that_ran_the_stage() {
    let (_d, a, b) = two_macs();
    let (rx_a, rx_b) = (a.p.subscribe(), b.p.subscribe());
    let id = a.add_recording();
    a.transcribe(&id, speech());
    a.p.run_summary(&id, "", SummaryTemplate::Meeting).unwrap();
    a.p.run_due();
    assert_eq!(drain(&rx_a).len(), 2);

    // B sees the finished stages through the library (as after an iCloud
    // sync or a restart) but ran nothing itself.
    b.lib.reload(&id);
    assert_eq!(b.job(&id).summary.state, StageState::Done);
    assert_eq!(b.p.run_due(), 0);
    assert!(drain(&rx_b).is_empty());

    // A pipeline started on a library whose stages already ended: no events.
    let a2 = Pipeline::manual(a.lib.clone(), services(&a.asr, &a.llm, &a.keys, &a.clock));
    let rx_a2 = a2.subscribe();
    assert_eq!(a2.run_due(), 0);
    assert!(drain(&rx_a2).is_empty());
}

// ----- recognize and summarize in one go -----

#[test]
fn run_both_summarizes_after_recognition() {
    let (_tmp, mac) = one_mac();
    let id = mac.add_recording();
    mac.asr.push_query(Ok(speech()));
    mac.p
        .run_both(&id, " 周会 ", SummaryTemplate::Memo)
        .unwrap();
    assert_eq!(mac.job(&id).summary.state, StageState::Queued);
    assert_eq!(mac.rec(&id).meta.summary_context, "周会");
    // Only the recognition runs; the summary waits for it.
    assert_eq!(mac.p.run_due(), 1);
    mac.clock.advance(TimeDelta::seconds(3));
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.llm.count(), 0);
    let job = mac.job(&id);
    assert_eq!(job.transcription.state, StageState::Done);
    assert_eq!(job.summary.state, StageState::Running);
    assert_eq!(mac.p.run_due(), 1);
    assert_eq!(mac.job(&id).summary.state, StageState::Done);
    assert_eq!(mac.llm.last_template(), Some(SummaryTemplate::Memo));
}

#[test]
fn run_both_drops_the_summary_when_there_is_nothing_to_summarize() {
    let (_tmp, mac) = one_mac();
    let silent = QueryOutcome::Silent { raw: json!({}) };
    for outcome in [Ok(silent), Err(auth_err())] {
        let id = mac.add_recording();
        mac.asr.push_query(outcome);
        mac.p.run_both(&id, "", SummaryTemplate::Meeting).unwrap();
        mac.p.run_due();
        mac.clock.advance(TimeDelta::seconds(3));
        mac.p.run_due();
        assert_eq!(mac.p.run_due(), 0);
        assert_eq!(mac.job(&id).summary, Stage::default());
        // Nothing keeps it from being tried again.
        assert!(mac.p.check_transcription(&mac.rec(&id)).is_ok());
    }
    let id = mac.add_recording();
    mac.asr.push_submit(Err(auth_err()));
    mac.p.run_both(&id, "", SummaryTemplate::Meeting).unwrap();
    mac.p.run_due();
    assert_eq!(mac.job(&id).summary, Stage::default());
    assert_eq!(mac.llm.count(), 0);
}

#[test]
fn run_both_needs_both_keys() {
    let (_tmp, mac) = one_mac();
    let id = mac.add_recording();
    mac.keys.set(Some("asr-key"), None);
    let e = mac.p.run_both(&id, "", SummaryTemplate::Meeting);
    assert!(e.unwrap_err().contains("DeepSeek"));
    mac.keys.set(None, Some("llm-key"));
    let e = mac.p.run_both(&id, "", SummaryTemplate::Meeting);
    assert!(e.unwrap_err().contains("豆包"));
    assert_eq!(mac.job(&id), JobFile::default());
}

// ----- the queue -----

fn progress(mac: &Mac) -> Option<(usize, usize)> {
    mac.p.queue_progress().map(|q| (q.current, q.total))
}

#[test]
fn queue_recognizes_one_at_a_time() {
    let (_tmp, mac) = one_mac();
    let recognized = mac.add_recording();
    mac.transcribe(&recognized, speech());
    let ids: Vec<_> = (0..3).map(|_| mac.add_recording()).collect();
    assert_eq!(progress(&mac), None);
    assert_eq!(mac.p.queue_transcriptions(), Ok(3));
    let state = |id: &String| mac.job(id).transcription.state;
    let count = |s: StageState| ids.iter().filter(|id| state(id) == s).count();
    assert_eq!(count(StageState::Queued), 3);
    let submits = mac.asr.count("submit");

    // The first fails for good: the next one starts all the same.
    mac.asr.push_submit(Err(auth_err()));
    mac.p.run_due();
    assert_eq!(count(StageState::Failed), 1);
    assert_eq!(count(StageState::Queued), 2);
    mac.p.run_due();
    assert_eq!(mac.asr.count("submit"), submits + 2);
    assert_eq!(count(StageState::Running), 1);
    assert_eq!(progress(&mac), Some((2, 3)));
    // Waiting ones do not lose their place to a restart, and are kept alive.
    mac.clock.advance(TimeDelta::minutes(6));
    mac.asr.push_query(Ok(speech()));
    mac.p.run_due();
    assert_eq!(count(StageState::Done), 1);
    let waiting = ids
        .iter()
        .find(|id| state(id) == StageState::Queued)
        .unwrap();
    assert_eq!(
        mac.job(waiting).transcription.heartbeat_at,
        Some(mac.p.now())
    );
    mac.p.run_due();
    assert_eq!(progress(&mac), Some((3, 3)));
    mac.clock.advance(TimeDelta::seconds(3));
    mac.asr.push_query(Ok(speech()));
    mac.p.run_due();
    assert_eq!(count(StageState::Done), 2);
    assert_eq!(progress(&mac), None);
    // Failed ones are not tried again by themselves.
    assert!(mac.p.queue_transcriptions().is_err());
}

#[test]
fn queue_waits_for_a_recognition_started_by_hand() {
    let (_tmp, mac) = one_mac();
    let (a, b) = (mac.add_recording(), mac.add_recording());
    mac.p.run_transcription(&a).unwrap();
    assert_eq!(mac.p.queue_transcriptions(), Ok(1));
    mac.p.run_due();
    assert_eq!(mac.job(&b).transcription.state, StageState::Queued);
    assert_eq!(mac.asr.count("submit"), 1);
}

#[test]
fn cancel_takes_back_only_what_waits() {
    let (_tmp, mac) = one_mac();
    let ids: Vec<_> = (0..3).map(|_| mac.add_recording()).collect();
    mac.p.queue_transcriptions().unwrap();
    mac.p.run_due();
    mac.p.cancel_queued();
    let states: Vec<_> = ids
        .iter()
        .map(|id| mac.job(id).transcription.state)
        .collect();
    let count = |s| states.iter().filter(|x| **x == s).count();
    assert_eq!(count(StageState::Running), 1);
    assert_eq!(count(StageState::Idle), 2);
    assert_eq!(progress(&mac), Some((1, 1)));
}

#[test]
fn queue_survives_a_restart() {
    let (tmp, mac) = one_mac();
    for _ in 0..2 {
        mac.add_recording();
    }
    mac.p.queue_transcriptions().unwrap();
    let again = Mac::open(tmp.path(), me(), mac.clock.clone());
    assert_eq!(progress(&again), Some((1, 2)));
    again.p.run_due();
    assert_eq!(again.asr.count("submit"), 1);
    // Not this Mac's queue.
    let other = Mac::open(tmp.path(), device("other", "另一台"), mac.clock.clone());
    assert_eq!(progress(&other), None);
    assert_eq!(other.p.run_due(), 0);
}
