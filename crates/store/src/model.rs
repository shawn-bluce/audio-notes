//! Library protocol v1: the JSON files inside `AudioNotes/`. These are shared
//! between Macs through iCloud, so every field is optional on read (unknown or
//! missing fields fall back to defaults) and names must stay stable.

use std::collections::{BTreeMap, BTreeSet};

use an_core::api::{DEFAULT_EFFORT, DEFAULT_MODEL, EFFORTS};
use an_core::{Fixes, Summary, SummaryTemplate, Utterance};
use chrono::{DateTime, FixedOffset, Utc};
use serde::{Deserialize, Serialize};

pub const LIBRARY_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryFile {
    pub version: u32,
}

pub use an_core::Source;

/// `meta.json`: user-editable facts about one recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub title: String,
    pub title_manual: bool,
    /// RFC3339 with the recording Mac's offset.
    pub created_at: DateTime<FixedOffset>,
    pub duration_ms: u64,
    pub source: Source,
    pub mime: String,
    pub tags: Vec<String>,
    pub summary_context: String,
    /// Summary template id chosen for this recording ("" = the library
    /// default). Unknown ids mean Meeting.
    pub summary_template: String,
    pub origin_device: String,
    /// Set when the recording was recovered from a crashed session.
    pub recovered: bool,
}

impl Default for Meta {
    fn default() -> Self {
        Meta {
            title: String::new(),
            title_manual: false,
            created_at: DateTime::<Utc>::UNIX_EPOCH.fixed_offset(),
            duration_ms: 0,
            source: Source::Recorded,
            mime: String::new(),
            tags: Vec::new(),
            summary_context: String::new(),
            summary_template: String::new(),
            origin_device: String::new(),
            recovered: false,
        }
    }
}

/// `transcript.json`: the result of one transcription run. Rewritten whole
/// on every run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TranscriptFile {
    pub run_id: String,
    pub utterances: Vec<Utterance>,
    pub text: String,
    /// The ASR service's full answer, verbatim.
    pub raw: serde_json::Value,
}

/// `edits.json`: proofreading. Only applies to the transcript run it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditsFile {
    pub transcript_run: String,
    pub speaker_names: BTreeMap<String, String>,
    /// Speaker id marked as the user, "" for none.
    pub me: String,
    /// Sentence index -> replacement text ("" deletes the sentence).
    pub overrides: BTreeMap<usize, String>,
    /// Merged speaker id -> the speaker it counts as (see
    /// [`an_core::Speakers::merges`]).
    pub speaker_merges: BTreeMap<String, String>,
    /// Misheard text -> the hotword it should be; applied to the transcript,
    /// the summary and the AI's title whenever the recording is read.
    pub fixes: Fixes,
    pub todos: TodosDone,
}

/// Which to-dos of one summary the user checked off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TodosDone {
    /// The summary run the indexes belong to.
    pub summary_run: String,
    /// Indexes into the summary's `action_items`.
    pub done: BTreeSet<usize>,
}

impl EditsFile {
    /// Checks a to-do of summary run `run` on or off. Marks that belong to
    /// another summary are dropped.
    pub fn set_todo(&mut self, run: &str, index: usize, done: bool) {
        if self.todos.summary_run != run {
            self.todos = TodosDone {
                summary_run: run.to_string(),
                done: BTreeSet::new(),
            };
        }
        if done {
            self.todos.done.insert(index);
        } else {
            self.todos.done.remove(&index);
        }
    }

    pub fn speakers(&self) -> an_core::Speakers {
        an_core::Speakers {
            names: self.speaker_names.clone(),
            me: if self.me.is_empty() {
                None
            } else {
                Some(self.me.clone())
            },
            merges: self.speaker_merges.clone(),
        }
    }

    /// Stores speakers changed with [`an_core::Speakers`]' methods.
    pub fn set_speakers(&mut self, speakers: an_core::Speakers) {
        self.speaker_names = speakers.names;
        self.me = speakers.me.unwrap_or_default();
        self.speaker_merges = speakers.merges;
    }
}

/// `summary.json`: one AI summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SummaryFile {
    #[serde(flatten)]
    pub summary: Summary,
    pub model: String,
    /// Transcription run this summary was made from.
    pub transcript_run: String,
    /// Summary run that produced it (guards against stale writes).
    pub run_id: String,
    pub created_at: Option<DateTime<Utc>>,
    /// Template id the summary was written with ("" = written before
    /// templates existed, i.e. Meeting).
    pub template: String,
}

impl SummaryFile {
    /// The template this summary was written with (Meeting when unknown).
    pub fn template(&self) -> SummaryTemplate {
        SummaryTemplate::from_id_or_default(&self.template)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StageState {
    #[default]
    Idle,
    Queued,
    Running,
    Done,
    Failed,
}

impl StageState {
    pub fn is_active(self) -> bool {
        matches!(self, StageState::Queued | StageState::Running)
    }
}

/// The Mac executing a stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Holder {
    pub device_id: String,
    pub device_name: String,
}

/// State of one processing stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Stage {
    pub state: StageState,
    pub error: String,
    pub run_id: String,
    pub holder: Option<Holder>,
    pub heartbeat_at: Option<DateTime<Utc>>,
    pub attempts: u32,
    pub next_at: Option<DateTime<Utc>>,
    /// ASR task id, saved before it is sent. The task is known to have
    /// arrived once `submitted_at` is set.
    pub task_id: String,
    pub submitted_at: Option<DateTime<Utc>>,
    /// While a rerun has no result yet: the run whose result is still there.
    pub kept_run: String,
}

impl Stage {
    /// The run whose result counts; "" for none. A rerun that is under way
    /// or failed does not take the earlier result away.
    pub fn result_run(&self) -> &str {
        if self.state == StageState::Done {
            &self.run_id
        } else {
            &self.kept_run
        }
    }

    /// The stage as it was before the current run.
    pub fn without_run(&self) -> Stage {
        match self.result_run() {
            "" => Stage::default(),
            run => Stage {
                state: StageState::Done,
                run_id: run.to_string(),
                ..Default::default()
            },
        }
    }
}

/// `job.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct JobFile {
    pub transcription: Stage,
    pub summary: Stage,
}

/// `settings.json`, shared by every Mac.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub auto_transcribe: bool,
    pub auto_summarize: bool,
    pub model: String,
    pub effort: String,
    /// Summary template id for recordings without their own choice (and for
    /// automatic summaries); always a known id.
    pub default_template: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_transcribe: false,
            auto_summarize: false,
            model: DEFAULT_MODEL.to_string(),
            effort: DEFAULT_EFFORT.to_string(),
            default_template: SummaryTemplate::Meeting.id().to_string(),
        }
    }
}

impl Settings {
    /// Lenient parse: anything missing or unrecognized falls back to its
    /// default (automation off), never failing the whole file.
    pub fn from_json(bytes: &[u8]) -> Settings {
        let mut s = Settings::default();
        let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(bytes)
        else {
            return s;
        };
        if let Some(serde_json::Value::Bool(b)) = map.get("auto_transcribe") {
            s.auto_transcribe = *b;
        }
        if let Some(serde_json::Value::Bool(b)) = map.get("auto_summarize") {
            s.auto_summarize = *b;
        }
        if let Some(serde_json::Value::String(m)) = map.get("model") {
            let m = m.trim();
            if !m.is_empty() && m.len() <= 100 && !m.chars().any(char::is_control) {
                s.model = m.to_string();
            }
        }
        if let Some(serde_json::Value::String(e)) = map.get("effort")
            && EFFORTS.contains(&e.as_str())
        {
            s.effort = e.clone();
        }
        if let Some(serde_json::Value::String(t)) = map.get("default_template")
            && let Some(t) = SummaryTemplate::from_id(t)
        {
            s.default_template = t.id().to_string();
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_on_garbage() {
        assert_eq!(Settings::from_json(b"not json"), Settings::default());
        assert_eq!(Settings::from_json(b"[]"), Settings::default());
    }

    #[test]
    fn settings_unknown_effort_falls_back() {
        let s = Settings::from_json(br#"{"effort":"extreme","auto_transcribe":true}"#);
        assert_eq!(s.effort, "low");
        assert!(s.auto_transcribe);
        assert!(!s.auto_summarize);
    }

    #[test]
    fn settings_wrong_types_fall_back() {
        let s = Settings::from_json(br#"{"auto_summarize":"yes","model":"","effort":"max"}"#);
        assert!(!s.auto_summarize);
        assert_eq!(s.model, DEFAULT_MODEL);
        assert_eq!(s.effort, "max");
    }

    #[test]
    fn settings_default_template() {
        assert_eq!(Settings::default().default_template, "meeting");
        let s = Settings::from_json(br#"{"default_template":"lecture"}"#);
        assert_eq!(s.default_template, "lecture");
        for junk in [
            r#"{"default_template":"podcast"}"#,
            r#"{"default_template":3}"#,
            "{}",
        ] {
            assert_eq!(
                Settings::from_json(junk.as_bytes()).default_template,
                "meeting",
                "{junk}"
            );
        }
        let round = Settings::from_json(&serde_json::to_vec(&s).unwrap());
        assert_eq!(round, s);
    }

    #[test]
    fn edits_speaker_merges_round_trip() {
        // Files written before merges existed parse with none.
        let old: EditsFile =
            serde_json::from_str(r#"{"transcript_run":"r","speaker_names":{"1":"小明"},"me":"1"}"#)
                .unwrap();
        assert!(old.speaker_merges.is_empty());
        let mut sp = old.speakers();
        sp.merge("2", "1");
        let mut e = old.clone();
        e.set_speakers(sp);
        assert_eq!(e.speaker_merges.get("2").map(String::as_str), Some("1"));
        assert_eq!(e.me, "1");
        let back: EditsFile = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        assert_eq!(back.speakers().resolve("2"), "1");
        let mut sp = back.speakers();
        sp.reset_all();
        e.set_speakers(sp);
        assert!(e.speaker_names.is_empty() && e.me.is_empty() && e.speaker_merges.is_empty());
        assert_eq!(e.transcript_run, "r");
    }

    #[test]
    fn todos_belong_to_one_summary() {
        let mut e: EditsFile = serde_json::from_str(r#"{"transcript_run":"r"}"#).unwrap();
        assert!(e.fixes.is_empty() && e.todos.done.is_empty());
        e.set_todo("s1", 2, true);
        e.set_todo("s1", 0, true);
        e.set_todo("s1", 2, false);
        assert_eq!(e.todos.done, BTreeSet::from([0]));
        let back: EditsFile = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        e.set_todo("s2", 1, true);
        assert_eq!(e.todos.done, BTreeSet::from([1]));
        assert_eq!(e.todos.summary_run, "s2");
    }

    #[test]
    fn template_fields_default_and_round_trip() {
        let m: Meta =
            serde_json::from_str(r#"{"title":"x","created_at":"2026-11-06T14:30:12+08:00"}"#)
                .unwrap();
        assert_eq!(m.summary_template, "");
        let m2 = Meta {
            summary_template: "memo".into(),
            ..m
        };
        let back: Meta = serde_json::from_str(&serde_json::to_string(&m2).unwrap()).unwrap();
        assert_eq!(back.summary_template, "memo");

        let old: SummaryFile = serde_json::from_str(r#"{"title":"t","model":"m"}"#).unwrap();
        assert_eq!(old.template, "");
        assert_eq!(old.template(), SummaryTemplate::Meeting);
        let unknown: SummaryFile = serde_json::from_str(r#"{"template":"podcast"}"#).unwrap();
        assert_eq!(unknown.template(), SummaryTemplate::Meeting);
        let new = SummaryFile {
            template: "interview".into(),
            ..old
        };
        let back: SummaryFile =
            serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.template(), SummaryTemplate::Interview);
    }

    #[test]
    fn meta_tolerates_missing_fields() {
        let m: Meta =
            serde_json::from_str(r#"{"title":"x","created_at":"2026-11-06T14:30:12+08:00"}"#)
                .unwrap();
        assert_eq!(m.title, "x");
        assert_eq!(m.source, Source::Recorded);
        assert!(m.tags.is_empty());
    }

    #[test]
    fn summary_file_flattens_summary() {
        let json = r#"{"title":"T","summary":"S","key_points":["a"],"model":"m","transcript_run":"r1","run_id":"s1"}"#;
        let f: SummaryFile = serde_json::from_str(json).unwrap();
        assert_eq!(f.summary.title, "T");
        assert_eq!(f.summary.key_points, vec!["a"]);
        assert!(f.summary.action_items.is_empty());
        assert_eq!(f.transcript_run, "r1");
        let back = serde_json::to_value(&f).unwrap();
        assert_eq!(back["title"], "T");
    }

    #[test]
    fn edits_overrides_roundtrip() {
        let mut e = EditsFile {
            transcript_run: "r".into(),
            ..Default::default()
        };
        e.overrides.insert(3, "fixed".into());
        let json = serde_json::to_string(&e).unwrap();
        let back: EditsFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.overrides.get(&3).map(String::as_str), Some("fixed"));
    }

    #[test]
    fn stage_state_lowercase() {
        let s = Stage {
            state: StageState::Running,
            ..Default::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["state"], "running");
    }
}
