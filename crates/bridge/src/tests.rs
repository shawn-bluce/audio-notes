//! [`AppCore`] against a scratch library, with in-memory keys and
//! unreachable services.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use an_core::{ActionItem, Summary, Utterance};
use an_pipeline::{DeepSeekLlm, DoubaoAsr, StageEnd, StageEvent, StageKind};
use an_store::{Library, Meta, Stage, StageState, SummaryFile, TranscriptFile};

use crate::app::lock;
use crate::keychain::KeyStore;
use crate::*;

#[derive(Default)]
struct Events(Mutex<Vec<AppEvent>>);

impl AppListener for Events {
    fn on_event(&self, event: AppEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn wait(&self, what: &str, f: impl Fn(&AppEvent) -> bool) -> AppEvent {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(e) = self.0.lock().unwrap().iter().find(|e| f(e)) {
                return e.clone();
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn notices(&self) -> Vec<String> {
        let g = self.0.lock().unwrap();
        g.iter()
            .filter_map(|e| match e {
                AppEvent::Notice { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}

struct App {
    core: Arc<AppCore>,
    events: Arc<Events>,
    dir: tempfile::TempDir,
}

const DEAD: &str = "http://127.0.0.1:9";

/// Not opened yet.
fn unopened() -> App {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("lib")).unwrap();
    let events = Arc::new(Events::default());
    let core = AppCore::build(events.clone(), dir.path().join("local"));
    App { core, events, dir }
}

fn app() -> App {
    let a = unopened();
    a.open();
    a
}

impl App {
    fn open(&self) {
        let keys = Arc::new(KeyStore::in_memory("a", "d"));
        assert!(self.core.inner.keys.set(keys).is_ok());
        self.core
            .inner
            .open(Ok(self.dir.path().join("lib")), |keys| {
                // Same wiring as the app, but nothing can reach the network.
                let mut s = an_pipeline::Services::production(Arc::new(TestKeys(keys)));
                s.asr = Arc::new(DoubaoAsr {
                    base_url: DEAD.into(),
                });
                s.llm = Arc::new(DeepSeekLlm {
                    base_url: DEAD.into(),
                });
                s
            });
    }

    fn lib(&self) -> Arc<Library> {
        self.core.inner.ready().unwrap().0
    }

    /// A recording with a finished transcript and an interview summary.
    fn add(&self, title: &str) -> String {
        let audio = self.dir.path().join("a.m4a");
        std::fs::write(&audio, b"audio").unwrap();
        let meta = Meta {
            title: title.into(),
            created_at: chrono::Local::now().fixed_offset(),
            duration_ms: 65_000,
            ..Default::default()
        };
        let lib = self.lib();
        let id = lib.create_recording(&audio, "m4a", meta, false).unwrap();
        let u = |start_ms, end_ms, speaker: &str, text: &str| Utterance {
            start_ms,
            end_ms,
            speaker: speaker.into(),
            text: text.into(),
        };
        lib.transaction(&id, |t| {
            let done = |run: &str| Stage {
                state: StageState::Done,
                run_id: run.into(),
                ..Default::default()
            };
            let mut job = t.read_job()?;
            job.transcription = done("run1");
            job.summary = done("sum1");
            t.write_job(&job)?;
            t.write_transcript(&TranscriptFile {
                run_id: "run1".into(),
                utterances: vec![
                    u(0, 1000, "1", "预算偏紧。"),
                    u(2000, 3000, "2", "我同意。"),
                    u(4000, 5000, "1", "那就这样。"),
                    u(6000, 7000, "3", "再见。"),
                ],
                ..Default::default()
            })?;
            t.write_summary(&SummaryFile {
                summary: Summary {
                    title: "AI 标题".into(),
                    summary: "第一段\n\n第二段".into(),
                    key_points: vec!["预算".into()],
                    conclusions: vec![],
                    action_items: vec![
                        ActionItem {
                            task: "报价".into(),
                            owner: "老张".into(),
                            due: "周五".into(),
                            mine: false,
                        },
                        ActionItem {
                            task: "出方案".into(),
                            owner: "你".into(),
                            due: String::new(),
                            mine: true,
                        },
                    ],
                    attention: vec!["周五前给方案".into()],
                },
                model: "m".into(),
                transcript_run: "run1".into(),
                run_id: "sum1".into(),
                template: "interview".into(),
                ..Default::default()
            })
        })
        .unwrap();
        id
    }

    fn detail(&self, id: &str) -> RecordingDetail {
        self.core.recording(id.into()).unwrap()
    }

    fn transcript(&self, id: &str) -> Arc<Transcript> {
        self.detail(id).transcript.unwrap()
    }
}

struct TestKeys(Arc<KeyStore>);
impl an_pipeline::Keys for TestKeys {
    fn asr(&self) -> Option<String> {
        self.0.get(KeyKind::Asr)
    }
    fn llm(&self) -> Option<String> {
        self.0.get(KeyKind::DeepSeek)
    }
}

fn reason(r: Result<(), AppError>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn opens_and_reports_state() {
    let a = unopened();
    assert_eq!(a.core.library_state(), LibraryState::Loading);
    assert!(a.core.recordings().is_empty());
    a.core.toggle_recording();
    assert_eq!(a.events.notices(), ["资料库还在载入，请稍后再试"]);
    assert_eq!(a.core.recorder_state(), RecorderState::Idle);
    a.open();
    assert_eq!(a.core.library_state(), LibraryState::Ready);
    a.events
        .wait("state", |e| matches!(e, AppEvent::LibraryState));
    a.add("周会");
    a.events
        .wait("change", |e| matches!(e, AppEvent::LibraryChanged));
}

#[test]
fn a_library_that_cannot_open_is_reported() {
    let a = unopened();
    a.core
        .inner
        .open(Err("iCloud 云盘不可用".into()), |_| unreachable!());
    assert_eq!(
        a.core.library_state(),
        LibraryState::Failed {
            reason: "iCloud 云盘不可用".into()
        }
    );
    a.core.toggle_recording();
    assert_eq!(a.events.notices(), ["无法录音：iCloud 云盘不可用"]);
    assert_eq!(
        reason(a.core.rename("x".into(), "y".into())),
        "资料库不可用"
    );
}

#[test]
fn rows_and_detail() {
    let a = app();
    let id = a.add("周会");
    let row = &a.core.recordings()[0];
    assert_eq!(
        (row.title.as_str(), row.duration.as_str()),
        ("周会", "1:05")
    );
    assert_eq!(row.status, None);
    assert!(row.has_summary && row.has_results && !row.active);
    assert_eq!(row.transcription_action.label, "重新识别");
    assert!(row.transcription_action.enabled && row.summary_action.enabled);

    let d = a.detail(&id);
    assert!(d.can_edit);
    assert_eq!(d.facts.len(), 3);
    assert_eq!(d.transcription.tone, Tone::Good);
    assert_eq!(d.transcription.button, "重跑");
    assert_eq!(d.summarization.button, "重新总结");
    let s = d.summary.unwrap();
    assert_eq!(s.title.as_deref(), Some("AI 标题"));
    assert_eq!(s.paragraphs, ["第一段", "第二段"]);
    assert_eq!(s.attention_label, "需要追问");
    assert_eq!(s.actions[0].task, "出方案");
    assert_eq!(s.actions[0].meta, "");
    assert_eq!(s.actions[1].meta, "负责人：老张  ·  截止：周五");
    assert_eq!(s.footer, "由 m 按「访谈」模板生成");
    assert!(a.core.recording("nope".into()).is_none());
}

#[test]
fn copied_summary_uses_the_sections_on_screen() {
    let a = app();
    let id = a.add("周会");
    assert_eq!(
        a.core.summary_text(id).unwrap(),
        "AI 标题\n\n第一段\n\n第二段\n\n需要追问\n- 周五前给方案\n\n\
         后续跟进\n- 出方案（我的）\n- 报价（负责人：老张，截止：周五）\n\n\
         关键发现\n- 预算\n\n由 m 按「访谈」模板生成\n"
    );
}

#[test]
fn missing_key_disables_the_stage_with_a_reason() {
    let a = app();
    let id = a.add("周会");
    assert_eq!(
        a.core.set_api_key(KeyKind::Asr, " ".into()).unwrap(),
        "已清除 豆包语音识别 API Key"
    );
    let t = a.detail(&id).transcription;
    assert!(!t.button_enabled && !t.note_is_error);
    assert!(t.note.unwrap().contains("API Key"));
    assert!(a.core.run_transcription(id).is_err());
    a.core.set_api_key(KeyKind::Asr, "k".into()).unwrap();
    assert_eq!(a.core.api_key(KeyKind::Asr), "k");
}

#[test]
fn titles_and_tags() {
    let a = app();
    let id = a.add("周会");
    a.core.rename(id.clone(), " 预算会 ".into()).unwrap();
    assert_eq!(a.detail(&id).title, "预算会");
    assert!(a.lib().get(&id).unwrap().meta.title_manual);
    assert!(reason(a.core.rename(id.clone(), "  ".into())).starts_with("标题未保存："));
    // Unchanged: not turned into a manual title.
    let other = a.add("别的");
    a.core.rename(other.clone(), "别的".into()).unwrap();
    assert!(!a.lib().get(&other).unwrap().meta.title_manual);

    a.core.add_tag(id.clone(), "预算".into()).unwrap();
    a.core.add_tag(other.clone(), "周会".into()).unwrap();
    assert_eq!(a.core.tag_suggestions(id.clone(), "周".into()), ["周会"]);
    assert!(a.core.tag_suggestions(id.clone(), "预".into()).is_empty());
    assert!(a.core.tag_suggestions(id.clone(), "".into()).is_empty());
    assert_eq!(a.core.tag_counts().len(), 2);
    a.core.remove_tag(id.clone(), "预算".into()).unwrap();
    assert!(a.detail(&id).tags.is_empty());
}

#[test]
fn sentences() {
    let a = app();
    let id = a.add("周会");
    let set = |i, text: &str| {
        a.core
            .set_sentence(id.clone(), "run1".into(), i, text.into())
    };
    set(1, "我不同意。").unwrap();
    let s = a.transcript(&id).sentences();
    assert!(s[1].edited && s[1].text == "我不同意。");
    // Typing the recognized text back removes the correction.
    set(1, "我同意。").unwrap();
    assert!(!a.transcript(&id).sentences()[1].edited);
    // Empty deletes the sentence; indexes of the others stay.
    set(1, "").unwrap();
    let s = a.transcript(&id).sentences();
    assert_eq!(s.iter().map(|s| s.index).collect::<Vec<_>>(), [0, 2, 3]);
    let stale = a.core.set_sentence(id, "old".into(), 0, "x".into());
    assert!(reason(stale).contains("转写已经更新"));
}

#[test]
fn speakers() {
    let a = app();
    let id = a.add("周会");
    let run = || "run1".to_string();
    let t = a.transcript(&id);
    assert!(t.speakers_untouched());
    let check = t.check_name("1".into(), " 小明 ".into()).unwrap();
    assert_eq!(
        (check.name.as_deref(), check.conflict),
        (Some("小明"), None)
    );
    assert_eq!(t.check_name("1".into(), " ".into()).unwrap().name, None);
    assert!(t.check_name("1".into(), "长".repeat(99)).is_err());

    a.core
        .set_speaker_name(id.clone(), run(), "1".into(), Some("小明".into()))
        .unwrap();
    a.core.toggle_me(id.clone(), run(), "2".into()).unwrap();
    let t = a.transcript(&id);
    let labels: Vec<_> = t.speakers().into_iter().map(|s| s.label).collect();
    assert_eq!(labels, ["小明", "我", "说话人 3"]);
    // Same name, or the label of someone else: offer to merge.
    let c = t.check_name("3".into(), "小明".into()).unwrap().conflict;
    assert_eq!(c.unwrap().id, "1");
    let c = t.check_name("3".into(), "我".into()).unwrap().conflict;
    assert_eq!(c.unwrap().id, "2");
    assert!(
        t.check_name("1".into(), "小明".into())
            .unwrap()
            .conflict
            .is_none()
    );

    a.core
        .merge_speakers(id.clone(), run(), "3".into(), "1".into())
        .unwrap();
    let s = a.transcript(&id).speakers();
    assert_eq!((s.len(), s[0].merged, s[0].marked), (2, 1, true));
    a.core.toggle_me(id.clone(), run(), "2".into()).unwrap();
    assert!(!a.transcript(&id).speakers()[1].is_me);
    a.core.reset_speaker(id.clone(), run(), "1".into()).unwrap();
    assert!(a.transcript(&id).speakers_untouched());
    let stale = a.core.reset_all_speakers(id, "old".into());
    assert!(reason(stale).contains("转写已经更新"));
}

#[test]
fn transcript_navigation() {
    let a = app();
    let id = a.add("周会");
    let t = a.transcript(&id);
    let one = || "1".to_string();
    assert_eq!(t.active_sentence(2500), Some(1));
    assert_eq!(t.active_sentence(1500), None);
    assert_eq!(t.next_of(one(), None), Some(0));
    assert_eq!(t.next_of(one(), Some(500)), Some(2));
    assert_eq!(t.previous_of(one(), 4100), Some(0));
    assert_eq!(t.next_of(one(), Some(4500)), None);
    let p = t.progress_of(one(), Some(4500));
    assert_eq!((p.reached, p.total), (2, 2));
    assert!(t.in_turn_of(one(), 3800, 300) && !t.in_turn_of(one(), 3000, 300));
    assert!(t.full_text().starts_with("[0:00] 说话人 1: 预算偏紧。\n"));
}

#[test]
fn search_hits() {
    let a = app();
    let id = a.add("周会");
    let hits = a.core.search("预算".into()).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, id);
    assert!(!hits[0].show_transcript);
    let marked = |s: &Vec<TextPart>| {
        s.iter()
            .filter(|p| p.highlighted)
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
    };
    assert!(hits[0].snippets.iter().all(|s| marked(s) == ["预算"]));
    let hits = a.core.search("再见".into()).unwrap();
    assert!(hits[0].show_transcript);
    let all: String = hits[0].snippets[0]
        .iter()
        .map(|p| p.text.as_str())
        .collect();
    assert!(all.contains("再见。"));
    assert!(a.core.search("没有的词".into()).unwrap().is_empty());
    assert!(a.core.search("长".repeat(500)).is_err());
}

#[test]
fn export_and_delete() {
    let a = app();
    let id = a.add("周会");
    let md = a.core.markdown(id.clone()).unwrap();
    assert!(md.name.ends_with("周会.md"), "{}", md.name);
    assert!(md.text.contains("周会") && md.text.contains("关键发现"));
    let path = a.core.local_audio(id.clone()).unwrap();
    assert!(Path::new(&path).is_file());
    a.core.delete(id.clone()).unwrap();
    assert!(a.core.recordings().is_empty());
    assert!(a.core.local_audio(id.clone()).is_err());
    assert!(reason(a.core.delete(id)).starts_with("删除失败："));
}

#[test]
fn settings_and_hotwords() {
    let a = app();
    a.core.set_auto_transcribe(true).unwrap();
    a.core.set_model("  ".into()).unwrap();
    a.core.set_effort("high".into()).unwrap();
    a.core.set_default_template("memo".into()).unwrap();
    assert!(a.core.set_effort("huge".into()).is_err());
    assert!(a.core.set_model("m".repeat(101)).is_err());
    let s = a.core.settings();
    assert!(s.auto_transcribe && !s.auto_summarize);
    assert_eq!(s.model, default_model());
    assert_eq!(
        (s.effort.as_str(), s.default_template.as_str()),
        ("high", "memo")
    );

    assert_eq!(a.core.check_hotwords("鲲穹\n\n祁砚".into()).count, 2);
    let bad = "长".repeat(51);
    assert!(a.core.check_hotwords(bad.clone()).error.is_some());
    assert!(a.core.save_hotwords(bad).is_err());
    let saved = a.core.save_hotwords(" 鲲穹 \n鲲穹\n祁砚\n".into()).unwrap();
    assert_eq!(saved, ["鲲穹", "祁砚"]);
    assert_eq!(a.core.hotwords(), saved);
}

#[test]
fn stage_end_becomes_a_notice_with_the_current_title() {
    let a = app();
    let id = a.add("周会");
    let end = |id: &str| StageEvent {
        id: id.into(),
        stage: StageKind::Summary,
        end: StageEnd::SummaryDone,
    };
    a.core.rename(id.clone(), "新标题".into()).unwrap();
    a.core.inner.stage_ended(&end("deleted"));
    a.core.inner.stage_ended(&end(&id));
    let ev = a
        .events
        .wait("notice", |e| matches!(e, AppEvent::StageEnded { .. }));
    let AppEvent::StageEnded { notice } = ev else {
        unreachable!()
    };
    assert_eq!((notice.title, notice.recording), ("新标题".into(), id));
}

#[test]
fn imports_report_each_file() {
    let a = app();
    let bad = a.dir.path().join("notes.txt");
    std::fs::write(&bad, "x").unwrap();
    a.core.import_files(vec![bad.display().to_string()]);
    a.events.wait("import error", |e| {
        matches!(e, AppEvent::Notice { kind: NoticeKind::Error, text } if text.starts_with("notes.txt 导入失败："))
    });
    assert!(a.core.recordings().is_empty());
}

#[test]
fn stranded_audio_is_recovered_when_the_library_opens() {
    let a = unopened();
    let journal = an_store::paths::journal_dir(&a.dir.path().join("local"));
    std::fs::create_dir_all(&journal).unwrap();
    let m4a = journal.join("20261106143012_20261106150000.m4a");
    std::fs::write(&m4a, b"audio").unwrap();
    a.open();
    let rows = a.core.recordings();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "录音 2026-11-06 14:30");
    assert!(!m4a.exists());
    assert!(!a.core.has_unsaved_audio());
    assert!(a.detail(&rows[0].id).facts.contains(&"已恢复".to_string()));
    assert_eq!(
        a.events.notices(),
        ["已恢复上次中断的录音：录音 2026-11-06 14:30"]
    );
}

#[test]
fn silent_channels_warn_once_and_can_be_dismissed() {
    let a = app();
    assert_eq!(a.core.silent_warning(), None);
    a.core.inner.warn_silent(true, false);
    a.core.inner.warn_silent(true, false);
    let wants = |a: &App| {
        lock(&a.events.0)
            .iter()
            .filter(|e| matches!(e, AppEvent::WantsWindow))
            .count()
    };
    assert_eq!(wants(&a), 1);
    let w = a.core.silent_warning().unwrap();
    assert!(w.text.contains("麦克风") && w.settings_url.contains("Privacy_Microphone"));
    a.core.inner.warn_silent(false, true);
    assert_eq!(wants(&a), 2);
    a.core.dismiss_silent_warning();
    assert_eq!(a.core.silent_warning(), None);
}

#[test]
fn quitting_waits_for_audio_being_saved() {
    let a = app();
    a.core.finish_for_quit(); // nothing in flight: returns at once
    lock(&a.core.inner.session).pending_ingests = 1;
    let inner = a.core.inner.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        lock(&inner.session).pending_ingests = 0;
        inner.saved.notify_all();
    });
    let start = Instant::now();
    a.core.finish_for_quit();
    assert!(start.elapsed() >= Duration::from_millis(90));
    t.join().unwrap();
    // Nothing can be recorded any more.
    a.core.toggle_recording();
    assert_eq!(a.core.recorder_state(), RecorderState::Idle);
}
