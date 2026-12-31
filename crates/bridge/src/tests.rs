//! [`AppCore`] against a scratch library, with in-memory keys and
//! unreachable services.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use an_core::{ActionItem, Summary, Utterance};
use an_pipeline::{DeepSeekLlm, DoubaoAsr, StageEnd, StageEvent, StageKind};
use an_store::{Library, Meta, Stage, StageState, SummaryFile, TranscriptFile};

use crate::app::lock;
use crate::keys::KeyStore;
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
        let keys = Arc::new(KeyStore::for_test("a", "d"));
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
                    headings: vec![],
                    key_points: vec!["预算".into()],
                    conclusions: vec![],
                    action_items: vec![
                        ActionItem {
                            task: "报价".into(),
                            owner: "老张".into(),
                            due: "周五".into(),
                            mine: false,
                            ..Default::default()
                        },
                        ActionItem {
                            task: "出方案".into(),
                            owner: "你".into(),
                            due: String::new(),
                            mine: true,
                            ..Default::default()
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
fn a_second_app_on_the_same_data_does_nothing() {
    let first = app();
    let second = AppCore::build(Arc::new(Events::default()), first.dir.path().join("local"));
    second
        .inner
        .open(Ok(first.dir.path().join("lib")), |_| unreachable!());
    let LibraryState::Failed { reason } = second.library_state() else {
        panic!("opened twice");
    };
    assert!(reason.contains("正在运行"), "{reason}");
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
    assert!(d.facts[0].starts_with("今天 "), "{:?}", d.facts);
    assert_eq!(d.transcription_action.label, "重新识别");
    assert_eq!(d.summary_action.label, "重跑");
    assert_eq!((row.group.as_str(), &row.when), ("今天", &d.facts[0]));
    let s = d.summary.unwrap();
    // No headings: one section with both paragraphs.
    assert_eq!(s.paragraphs.len(), 1);
    assert_eq!(s.paragraphs[0].name, "概述");
    assert_eq!(s.paragraphs[0].items.len(), 2);
    assert_eq!(s.attention.name, "需要追问");
    assert_eq!((s.mine.len(), s.others.len()), (1, 1));
    assert_eq!(s.mine[0].task[0].text, "出方案");
    assert_eq!((s.mine[0].meta.as_str(), s.mine[0].index), ("", 1));
    assert_eq!(s.mine[0].at_ms, None);
    assert_eq!(s.others[0].meta, "负责人：老张  ·  截止：周五");
    assert_eq!(s.footer, "由 m 按「访谈」模板生成，AI 起的标题：AI 标题");
    assert!(a.core.recording("nope".into()).is_none());
}

#[test]
fn copied_summary_uses_the_sections_on_screen() {
    let a = app();
    let id = a.add("周会");
    assert_eq!(
        a.core.summary_text(id).unwrap(),
        "周会\n\n后续跟进\n- [ ] 出方案\n\n需要追问\n- 周五前给方案\n\n\
         概述\n第一段\n第二段\n\n\
         别人要做的\n- [ ] 报价（负责人：老张，截止：周五）\n\n\
         关键发现\n- 预算\n\n由 m 按「访谈」模板生成，AI 起的标题：AI 标题\n"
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
    assert!(!a.core.has_api_key(KeyKind::Asr));
    let t = a.detail(&id).transcription_action;
    assert!(!t.enabled && t.reason.unwrap().contains("API Key"));
    assert!(a.core.run_transcription(id).is_err());
    a.core.set_api_key(KeyKind::Asr, "k".into()).unwrap();
    assert!(a.core.has_api_key(KeyKind::Asr));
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
    let name = |speaker: &str, name: &str| {
        a.core
            .name_speaker(id.clone(), run(), speaker.into(), name.into())
    };
    let labels = || -> Vec<_> {
        let speakers = a.transcript(&id).speakers();
        speakers.into_iter().map(|s| s.label).collect()
    };
    assert!(name("1", &"长".repeat(99)).is_err());
    assert_eq!(name("1", " Fox ").unwrap(), None);
    a.core.toggle_me(id.clone(), run(), "2".into()).unwrap();
    assert_eq!(labels(), ["Fox", "我", "说话人 3"]);
    // Only the spelling changes; blank clears.
    assert_eq!(name("1", "fox").unwrap(), None);
    assert_eq!(labels()[0], "fox");
    name("1", " ").unwrap();
    assert_eq!(labels()[0], "说话人 1");
    name("1", "小明").unwrap();

    // Same name, or the label of someone else: the same person.
    let merge = name("3", "我").unwrap().unwrap();
    assert_eq!(merge.label, "我");
    assert_eq!(labels(), ["小明", "我"]);
    a.core.undo_merge(id.clone(), run(), merge).unwrap();
    assert_eq!(labels(), ["小明", "我", "说话人 3"]);
    assert_eq!(name("3", "小明").unwrap().unwrap().into, "1");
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
fn people_are_known_by_name() {
    let a = app();
    let (one, two) = (a.add("周会"), a.add("评审"));
    let name = |id: &str, speaker: &str, name: &str| {
        a.core
            .name_speaker(id.into(), "run1".into(), speaker.into(), name.into())
            .unwrap()
    };
    assert_eq!(a.core.add_people("Fox\n老张\r\n\nfox".into()), Ok(2));
    name(&one, "1", "老李");
    // Written as they are known.
    name(&one, "2", "FOX");
    name(&two, "1", "fox");
    let known = |a: &App| -> Vec<_> {
        let people = a.core.people().into_iter();
        people
            .map(|p| (p.name, p.recordings, p.can_remove))
            .collect()
    };
    assert_eq!(
        known(&a),
        [
            ("Fox".to_string(), 2, false),
            ("老李".into(), 1, false),
            ("老张".into(), 0, true)
        ]
    );
    // Nobody twice, neither from the list nor from a recording.
    assert_eq!(a.core.add_people("老李\n FOX".into()), Ok(0));

    let look = a.core.people_lookup("lz".into());
    assert_eq!((look.matches.len(), look.can_add), (1, true));
    assert!(!a.core.people_lookup("老张".into()).can_add);
    let at = a.core.remove_person("老张".into()).unwrap();
    assert_eq!(known(&a).len(), 2);
    a.core.restore_person("老张".into(), at).unwrap();
    assert_eq!(a.lib().people(), ["Fox", "老张"]);

    let suggest = |speaker: &str, text: &str| {
        let s = a
            .core
            .suggest_people(one.clone(), speaker.into(), text.into());
        let people = s.people.into_iter();
        let people: Vec<_> = people.map(|p| (p.name, p.merges)).collect();
        (people, s.is_search)
    };
    let (fox, li, zhang) = (
        ("Fox".to_string(), true),
        ("老李".to_string(), true),
        ("老张".to_string(), false),
    );
    let all = vec![fox.clone(), li.clone(), zhang.clone()];
    assert_eq!(suggest("3", ""), (all, false));
    assert_eq!(suggest("3", "laozh"), (vec![zhang.clone()], true));
    assert_eq!(suggest("3", "老"), (vec![li, zhang.clone()], false));
    assert_eq!(suggest("3", "新人"), (vec![], false));
    // Their own name is where the field starts, not a search.
    assert_eq!(suggest("1", "老李"), (vec![fox, zhang], false));
}

#[test]
fn people_can_be_merged() {
    let a = app();
    let (one, two, busy) = (a.add("周会"), a.add("评审"), a.add("面试"));
    let name = |id: &str, speaker: &str, name: &str| {
        a.core
            .name_speaker(id.into(), "run1".into(), speaker.into(), name.into())
            .unwrap()
    };
    a.core.add_people("小李\nZhang".into()).unwrap();
    name(&one, "1", "zhang");
    name(&two, "1", "老张");
    name(&two, "2", "Zhang");
    let labels = |id: &str| -> Vec<_> {
        let speakers = a.transcript(id).speakers();
        speakers.into_iter().map(|s| s.label).collect()
    };
    let merge = |from: &str, into: &str| a.core.merge_people(from.into(), into.into());
    let before = (a.core.people(), labels(&one), labels(&two));

    let targets = a.core.merge_targets("zhang".into(), "lz".into());
    assert_eq!(targets.len(), 1);
    assert_eq!(a.core.merge_targets("zhang".into(), "".into()).len(), 2);
    assert!(merge("Zhang", "zhang").is_err());

    let done = merge("Zhang", "老张").unwrap();
    assert_eq!(done.message(), "“Zhang”已合并到“老张”，改了 2 条录音");
    assert_eq!(labels(&one)[0], "老张");
    assert_eq!(labels(&two), ["老张", "说话人 3"]);
    assert_eq!(a.lib().people(), ["小李"]);
    assert_eq!(a.core.people().len(), 2);
    a.core.undo_merge_people(done).unwrap();
    assert_eq!((a.core.people(), labels(&one), labels(&two)), before);

    // One being recognized again is left out, and the person stays.
    name(&busy, "1", "Zhang");
    a.lib()
        .transaction(&busy, |t| {
            let mut job = t.read_job()?;
            job.transcription = Stage {
                state: StageState::Running,
                kept_run: "run1".into(),
                holder: Some(an_store::Holder {
                    device_id: a.lib().device().id.clone(),
                    device_name: "x".into(),
                }),
                next_at: Some(chrono::Utc::now() + chrono::TimeDelta::hours(1)),
                ..Default::default()
            };
            t.write_job(&job)
        })
        .unwrap();
    let done = merge("Zhang", "老张").unwrap();
    assert!(!done.is_complete());
    assert!(done.message().contains("1 条没有改"), "{}", done.message());
    assert_eq!(a.lib().people(), ["小李", "Zhang"]);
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
    let t = a.detail(&id).transcript.unwrap();
    let found = hits[0].sentence.unwrap();
    let found = t.sentences().into_iter().find(|s| s.index == found);
    assert!(found.unwrap().text.contains("再见"));
    // Found by a tag, which the title of the result does not show.
    assert_eq!(a.core.search("周会".into()).unwrap()[0].fields, "标题");
    a.core.add_tag(id, "季度".into()).unwrap();
    assert_eq!(a.core.search("季度".into()).unwrap()[0].fields, "标签");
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
fn hotwords_one_by_one() {
    let a = app();
    assert_eq!(a.core.add_hotwords("鲲穹\r\n\r\nFox\n鲲穹".into()), Ok(2));
    assert_eq!(a.core.add_hotwords(" 祁砚 \nfox".into()), Ok(1));
    assert_eq!(a.core.hotwords(), ["祁砚", "鲲穹", "Fox"]);
    let look = |q: &str| a.core.hotword_lookup(q.into());
    assert_eq!(look("").info, "3 个热词");
    assert_eq!((look("").matches.len(), look("").can_add), (3, false));
    assert_eq!(look("FOX").info, "已经有这个词了");
    assert_eq!(look("鲲").info, "找到 1 个相近的，按回车添加“鲲”");
    assert!(look("鲲").can_add && look("鲲").matches == ["鲲穹"]);
    assert_eq!(look("栖梧").info, "没有这个词，按回车添加");
    assert!(!look(&"长".repeat(51)).can_add);

    let at = a.core.remove_hotword("鲲穹".into()).unwrap();
    assert_eq!(a.core.hotwords(), ["祁砚", "Fox"]);
    a.core.restore_hotword("鲲穹".into(), at).unwrap();
    a.core.restore_hotword("鲲穹".into(), at).unwrap();
    assert_eq!(a.core.hotwords(), ["祁砚", "鲲穹", "Fox"]);
}

#[test]
fn misheard_hotwords_are_marked_and_fixed_everywhere() {
    let a = app();
    let id = a.add("和预蒜有关");
    a.core.add_hotwords("预算会\n同意\n方案".into()).unwrap();
    // The library's words are written right, so nothing is marked.
    let marked = |id: &str| -> Vec<String> {
        let sentences = a.transcript(id).sentences();
        let parts = sentences.iter().flat_map(|s| &s.parts);
        parts.filter_map(|p| p.fix.clone()).collect()
    };
    assert!(marked(&id).is_empty());
    a.core.save_hotwords("瑜算\n童意".into()).unwrap();
    assert_eq!(marked(&id), ["瑜算", "童意"]);
    let s = a.transcript(&id).sentences();
    let texts: Vec<_> = s[0].parts.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["预算", "偏紧。"]);
    assert!(s[2].parts.is_empty());

    let run = || "run1".to_string();
    a.core
        .fix_word(id.clone(), run(), "预算".into(), "瑜算".into())
        .unwrap();
    let d = a.detail(&id);
    assert_eq!(marked(&id), ["童意"]);
    assert_eq!(d.summary.unwrap().key_points.items[0][0].text, "瑜算");
    assert_eq!(d.fixes.len(), 1);
    assert!(
        a.core
            .markdown(id.clone())
            .unwrap()
            .text
            .contains("瑜算偏紧")
    );
    assert_eq!(a.core.search("瑜算".into()).unwrap().len(), 1);
    // Saving a sentence as shown is not a correction of its own.
    a.core
        .set_sentence(id.clone(), run(), 0, "瑜算偏紧。".into())
        .unwrap();
    assert!(!a.transcript(&id).sentences()[0].edited);
    let stale = a
        .core
        .fix_word(id.clone(), "old".into(), "a".into(), "b".into());
    assert!(reason(stale).contains("转写已经更新"));

    a.core.undo_fix(id.clone(), run(), "预算".into()).unwrap();
    assert_eq!(a.transcript(&id).sentences()[0].text, "预算偏紧。");
    assert!(a.detail(&id).fixes.is_empty());
}

#[test]
fn todos_can_be_checked_and_know_where_they_were_said() {
    let a = app();
    let id = a.add("周会");
    a.lib()
        .transaction(&id, |t| {
            let mut s = (**a.lib().get(&id).unwrap().summary.as_ref().unwrap()).clone();
            s.summary.headings = vec!["预算".into(), "时间".into()];
            s.summary.action_items[0].at = "0:04".into();
            // Later than the recording is long.
            s.summary.action_items[1].at = "9:00".into();
            t.write_summary(&s)
        })
        .unwrap();
    let s = a.detail(&id).summary.unwrap();
    let names: Vec<_> = s.paragraphs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["预算", "时间"]);
    assert_eq!(
        (s.others[0].at_ms, s.others[0].time.as_str()),
        (Some(4000), "0:04")
    );
    assert_eq!((s.mine[0].at_ms, s.mine[0].time.as_str()), (None, ""));

    assert!(!s.mine[0].done);
    let todo = |on| {
        a.core
            .set_todo(id.clone(), s.run.clone(), s.mine[0].index, on)
    };
    todo(true).unwrap();
    let now = a.detail(&id).summary.unwrap();
    assert!(now.mine[0].done && !now.others[0].done);
    assert!(
        a.core
            .markdown(id.clone())
            .unwrap()
            .text
            .contains("- [x] 出方案")
    );
    todo(false).unwrap();
    assert!(!a.detail(&id).summary.unwrap().mine[0].done);
}

/// A recording that was only saved.
fn add_raw(a: &App) -> String {
    let audio = a.dir.path().join("raw.m4a");
    std::fs::write(&audio, b"audio").unwrap();
    let at = chrono::Local::now().fixed_offset();
    let meta = Meta {
        title: an_store::time_title(&at),
        created_at: at,
        duration_ms: 1000,
        ..Default::default()
    };
    a.lib()
        .create_recording(&audio, "m4a", meta, false)
        .unwrap()
}

#[test]
fn progress_of_a_new_recording() {
    let a = app();
    let id = add_raw(&a);
    let d = a.detail(&id);
    assert!(d.title.starts_with("今天 ") && d.title.ends_with(" 的录音"));
    let row = &a.core.recordings()[0];
    assert_eq!(row.when, "今天");
    assert_eq!(row.status.as_ref().unwrap().text, "未识别");
    // Leaving the title field without a change does not name it.
    a.core.rename(id.clone(), d.title.clone()).unwrap();
    assert!(a.lib().get(&id).unwrap().is_untitled());

    let states = |p: &ProgressInfo| p.steps.iter().map(|s| s.state.clone()).collect::<Vec<_>>();
    let p = d.progress;
    assert_eq!(states(&p), ["已完成", "未开始", "未开始"]);
    assert_eq!(
        (p.button.as_str(), p.next),
        ("识别并总结", NextStep::RecognizeAndSummarize)
    );
    assert!(p.button_enabled && !p.busy && p.note.is_none());
    a.core.set_api_key(KeyKind::DeepSeek, "".into()).unwrap();
    let p = a.detail(&id).progress;
    assert_eq!(
        (p.button.as_str(), p.next),
        ("开始识别", NextStep::Recognize)
    );
    assert!(p.note.unwrap().contains("只识别"));

    // Recognized, not summarized: the transcript is there, the summary is next.
    let done = a.add("周会");
    a.lib()
        .transaction(&done, |t| {
            let mut job = t.read_job()?;
            job.summary = Stage {
                state: StageState::Failed,
                error: "余额不足".into(),
                ..Default::default()
            };
            t.write_job(&job)
        })
        .unwrap();
    a.core.set_api_key(KeyKind::DeepSeek, "k".into()).unwrap();
    let d = a.detail(&done);
    assert!(d.transcript.is_some() && d.summary.is_none());
    let p = d.progress;
    assert_eq!(states(&p), ["已完成", "已完成", "总结失败"]);
    assert_eq!((p.button.as_str(), p.next), ("重试", NextStep::Summarize));
    assert_eq!(
        (p.note.as_deref(), p.note_is_error),
        (Some("余额不足"), true)
    );
}

#[test]
fn a_failed_rerun_is_reported_above_the_old_results() {
    let a = app();
    let id = a.add("周会");
    assert_eq!(a.detail(&id).rerun, None);
    let set = |state, error: &str| {
        a.lib()
            .transaction(&id, |t| {
                let mut job = t.read_job()?;
                job.transcription = Stage {
                    state,
                    error: error.into(),
                    kept_run: "run1".into(),
                    holder: Some(an_store::Holder {
                        device_id: a.lib().device().id.clone(),
                        device_name: "x".into(),
                    }),
                    // Nothing runs it.
                    next_at: Some(chrono::Utc::now() + chrono::TimeDelta::hours(1)),
                    ..Default::default()
                };
                t.write_job(&job)
            })
            .unwrap();
        a.detail(&id)
    };
    let d = set(StageState::Running, "");
    let r = d.rerun.unwrap();
    assert!(!r.is_error && !r.can_dismiss, "{r:?}");
    assert!(d.transcript.is_some() && d.summary.is_some() && !d.can_edit);

    let d = set(StageState::Failed, "Key 无效");
    let r = d.rerun.unwrap();
    assert!(r.is_error && r.text.contains("Key 无效"), "{r:?}");
    assert!(d.can_edit && d.summary_action.enabled);
    assert_eq!(d.progress.next, NextStep::Summarize);
    a.core.dismiss_failed_rerun(id.clone()).unwrap();
    assert_eq!(a.detail(&id).rerun, None);
}

#[test]
fn the_queue_is_counted_and_reported() {
    let a = app();
    assert_eq!(a.core.queue(), None);
    assert!(a.core.recognize_all().is_err());
    a.add("周会");
    assert_eq!(a.core.queue(), None);
    add_raw(&a);
    let q = a.core.queue().unwrap();
    assert_eq!(
        (q.text.as_str(), q.can_start, q.can_stop),
        ("1 条未识别", true, false)
    );
    a.core.set_api_key(KeyKind::Asr, "".into()).unwrap();
    assert!(reason(a.core.recognize_all()).contains("API Key"));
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
    assert_eq!(rows[0].title, "14:30 的录音");
    assert!(!m4a.exists());
    assert!(!a.core.has_unsaved_audio());
    assert!(a.detail(&rows[0].id).facts.contains(&"已恢复".to_string()));
    assert_eq!(a.events.notices(), ["已恢复上次中断的录音"]);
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
