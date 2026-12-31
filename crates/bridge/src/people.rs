//! The people in recordings (参会人), and naming speakers after them. The
//! same name is the same person.

use an_core::people::{self, Match, Person};
use an_core::{RenameUndo, validate};
use std::sync::Arc;

use crate::{AppCore, AppError, AppResult};

/// Suggestions shown while a speaker is being named.
const MAX_SUGGESTIONS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PersonInfo {
    pub name: String,
    pub recordings: u32,
    /// Added by hand and in no recording; the others are there because a
    /// speaker has their name.
    pub can_remove: bool,
}

/// What the field on the people page finds, or could add.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PeopleLookup {
    pub matches: Vec<PersonInfo>,
    pub info: String,
    pub can_add: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PersonSuggestion {
    pub name: String,
    /// Already a speaker of this recording: choosing them merges the two.
    pub merges: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PeopleSuggestions {
    pub people: Vec<PersonSuggestion>,
    /// The text only fits by its pinyin ("lz"), so it is a search and not a
    /// name to keep.
    pub is_search: bool,
}

/// A speaker became the same person as another one of the recording.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpeakerMerge {
    /// Whom they were merged into, as shown.
    pub label: String,
    pub from: String,
    pub into: String,
    pub name: Option<String>,
    pub was_me: bool,
    pub moved: Vec<String>,
}

/// One person was merged into another; needed to take it back.
#[derive(uniffi::Object)]
pub struct PeopleMerge {
    from: String,
    into: String,
    /// Recording, transcription run and what changed there.
    changed: Vec<(String, String, RenameUndo)>,
    /// Recordings that could not be changed, with the reason.
    failed: Vec<String>,
    /// Where `from` was in the list of people added by hand.
    listed_at: Option<usize>,
}

#[uniffi::export]
impl PeopleMerge {
    /// What to tell the user.
    pub fn message(&self) -> String {
        let mut text = format!("“{}”已合并到“{}”", self.from, self.into);
        if !self.changed.is_empty() {
            text += &format!("，改了 {} 条录音", self.changed.len());
        }
        if let Some(reason) = self.failed.first() {
            text += &format!("；{} 条没有改：{reason}", self.failed.len());
        }
        text
    }

    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
    }
}

/// The best matches first; equally good ones stay in order.
fn find(all: Vec<Person>, query: &str) -> Vec<(Match, Person)> {
    let mut found: Vec<_> = all
        .into_iter()
        .filter_map(|p| Some((people::find(&p.name, query)?, p)))
        .collect();
    found.sort_by_key(|(m, _)| *m);
    found
}

impl AppCore {
    fn all_people(&self) -> Vec<Person> {
        let Ok((lib, _)) = self.inner.ready() else {
            return Vec::new();
        };
        let recs = lib.list();
        let used = recs
            .iter()
            .map(|r| r.edits.speaker_names.values().map(String::as_str));
        people::people(&lib.people(), used)
    }

    /// The name as it is spelled elsewhere, unless only the spelling is being
    /// changed.
    fn spelling(&self, name: String, current: Option<&str>) -> String {
        let key = people::key(&name);
        if current.is_some_and(|c| people::key(c) == key) {
            return name;
        }
        self.all_people()
            .into_iter()
            .find(|p| people::key(&p.name) == key)
            .map_or(name, |p| p.name)
    }
}

#[uniffi::export]
impl AppCore {
    /// Everyone, those in most recordings first.
    pub fn people(&self) -> Vec<PersonInfo> {
        self.all_people().into_iter().map(info).collect()
    }

    /// What to show for the text in the field on the people page.
    pub fn people_lookup(&self, query: String) -> PeopleLookup {
        let query = query.trim();
        let all = self.all_people();
        let total = all.len();
        let found = if query.is_empty() {
            all.into_iter().map(|p| (Match::Start, p)).collect()
        } else {
            find(all, query)
        };
        let known = found.iter().any(|(m, _)| *m == Match::Exact);
        let error = validate::people(query).err();
        PeopleLookup {
            info: match (&error, found.len()) {
                _ if query.is_empty() => format!("{total} 个人"),
                (Some(e), _) => e.to_string(),
                _ if known => "已经有这个人了".into(),
                (_, 0) => "没有这个人，按回车添加".into(),
                (_, n) => format!("找到 {n} 个，按回车添加“{query}”"),
            },
            can_add: !query.is_empty() && !known && error.is_none(),
            matches: found.into_iter().map(|(_, p)| info(p)).collect(),
        }
    }

    /// Adds people (one per line) in front of the others and returns how many
    /// were new.
    pub fn add_people(&self, text: String) -> AppResult<u32> {
        let known: Vec<String> = self
            .all_people()
            .iter()
            .map(|p| people::key(&p.name))
            .collect();
        let mut names: Vec<String> = validate::people(&text)
            .map_err(|e| AppError::new(format!("参会人未保存：{e}")))?
            .into_iter()
            .filter(|n| !known.contains(&people::key(n)))
            .collect();
        let added = names.len() as u32;
        if added > 0 {
            self.write("保存参会人", |lib| {
                names.extend(lib.people());
                lib.set_people(&names)
            })?;
        }
        Ok(added)
    }

    /// Returns where they were, for [`Self::restore_person`].
    pub fn remove_person(&self, name: String) -> AppResult<u32> {
        let mut at = 0;
        self.write("删除参会人", |lib| {
            let mut names = lib.people();
            if let Some(i) = names.iter().position(|n| *n == name) {
                names.remove(i);
                at = i as u32;
                lib.set_people(&names)?;
            }
            Ok(())
        })?;
        Ok(at)
    }

    pub fn restore_person(&self, name: String, at: u32) -> AppResult<()> {
        self.write("恢复参会人", |lib| {
            let mut names = lib.people();
            if !names.contains(&name) {
                names.insert((at as usize).min(names.len()), name);
                lib.set_people(&names)?;
            }
            Ok(())
        })
    }

    /// Whom `name` could be merged into, for the text typed so far.
    pub fn merge_targets(&self, name: String, query: String) -> Vec<PersonInfo> {
        let mut all = self.all_people();
        all.retain(|p| people::key(&p.name) != people::key(&name));
        let found = find(all, query.trim()).into_iter();
        found.take(MAX_SUGGESTIONS).map(|(_, p)| info(p)).collect()
    }

    /// `from` is the same person as `into`: speakers get that name in every
    /// recording, and are merged where both take part. Summaries stay as
    /// they were written. Recordings that cannot be changed now are skipped.
    pub fn merge_people(&self, from: String, into: String) -> AppResult<Arc<PeopleMerge>> {
        let (lib, _) = self.inner.ready()?;
        if people::key(&from) == people::key(&into) {
            return Err(AppError::new("不能合并到自己"));
        }
        let is_from = |name: &str| people::key(name) == people::key(&from);
        let (mut changed, mut failed) = (Vec::new(), Vec::new());
        for rec in lib.list() {
            if !rec.edits.speaker_names.values().any(|n| is_from(n)) {
                continue;
            }
            let run = rec.edits.transcript_run.clone();
            let mut undo = None;
            let written = self.write_speakers(&rec.id, &run, "合并参会人", |s| {
                undo = s.rename_person(&from, &into);
            });
            match (written, undo) {
                (Ok(()), Some(undo)) => changed.push((rec.id.clone(), run, undo)),
                (Ok(()), None) => {}
                (Err(AppError::Failed { reason }), _) => failed.push(reason),
            }
        }
        // Still needed while a recording has the name.
        let mut listed_at = None;
        if failed.is_empty() {
            let mut names = lib.people();
            listed_at = names.iter().position(|n| is_from(n));
            if let Some(at) = listed_at {
                names.remove(at);
                self.write("合并参会人", |lib| lib.set_people(&names))?;
            }
        }
        Ok(Arc::new(PeopleMerge {
            from,
            into,
            changed,
            failed,
            listed_at,
        }))
    }

    pub fn undo_merge_people(&self, merge: Arc<PeopleMerge>) -> AppResult<()> {
        if let Some(at) = merge.listed_at {
            self.restore_person(merge.from.clone(), at as u32)?;
        }
        let mut result = Ok(());
        for (id, run, undo) in &merge.changed {
            let undone = self.write_speakers(id, run, "撤销合并", |s| {
                s.undo_rename(undo, &merge.into);
            });
            // The others are still put back.
            result = result.and(undone);
        }
        result
    }

    /// Who `speaker` could be, for the text typed so far. Their present name
    /// is not a search: then the most frequent people are shown.
    pub fn suggest_people(&self, id: String, speaker: String, text: String) -> PeopleSuggestions {
        let rec = self.rec(&id);
        let view = rec.and_then(|r| r.transcript_view());
        let mut here = Vec::new();
        let mut current = String::new();
        if let Some(view) = &view {
            let this = view.speakers().resolve(&speaker);
            current = people::key(view.speakers().name(this).unwrap_or_default());
            here = view
                .speaker_ids()
                .iter()
                .filter(|s| *s != this)
                .filter_map(|s| view.speakers().name(s))
                .map(people::key)
                .collect();
        }
        let key = people::key(&text);
        let query = if key == current { "" } else { text.trim() };
        let mut all = self.all_people();
        all.retain(|p| people::key(&p.name) != current);
        let found = find(all, query);
        PeopleSuggestions {
            is_search: !query.is_empty()
                && !found.is_empty()
                && !found.iter().any(|(m, _)| m.is_literal()),
            people: found
                .into_iter()
                .take(MAX_SUGGESTIONS)
                .map(|(_, p)| PersonSuggestion {
                    merges: here.contains(&people::key(&p.name)),
                    name: p.name,
                })
                .collect(),
        }
    }

    /// Names a speaker; blank restores "说话人 N". When another speaker of the
    /// recording has this name (or is shown as it, like "我"), they are the
    /// same person and become one speaker.
    pub fn name_speaker(
        &self,
        id: String,
        run: String,
        speaker: String,
        name: String,
    ) -> AppResult<Option<SpeakerMerge>> {
        let name =
            validate::speaker_name(&name).map_err(|e| AppError::new(format!("未保存：{e}")))?;
        let view = self
            .rec(&id)
            .and_then(|r| r.transcript_view())
            .ok_or_else(|| AppError::new("转写不存在"))?;
        let this = view.speakers().resolve(&speaker).to_string();
        let name = name.map(|n| self.spelling(n, view.speakers().name(&this)));
        let same = name.as_deref().map(people::key).and_then(|key| {
            let is = |shown: Option<&str>| shown.is_some_and(|s| people::key(s) == key);
            view.speaker_ids()
                .iter()
                .filter(|other| **other != this)
                .find(|o| is(view.speakers().name(o)) || is(view.label(o).as_deref()))
        });
        let Some(into) = same else {
            self.write_speakers(&id, &run, "命名说话人", |s| s.set_name(&this, name))?;
            return Ok(None);
        };
        let mut undo = None;
        self.write_speakers(&id, &run, "合并说话人", |s| {
            undo = s.merge_undoably(&this, into);
        })?;
        Ok(undo.map(|u| SpeakerMerge {
            label: view.label(into).unwrap_or_default(),
            from: u.from,
            into: u.into,
            name: u.name,
            was_me: u.was_me,
            moved: u.moved,
        }))
    }

    pub fn undo_merge(&self, id: String, run: String, merge: SpeakerMerge) -> AppResult<()> {
        let undo = an_core::MergeUndo {
            from: merge.from,
            into: merge.into,
            name: merge.name,
            was_me: merge.was_me,
            moved: merge.moved,
        };
        self.write_speakers(&id, &run, "拆开说话人", |s| s.undo_merge(&undo))
    }
}

fn info(p: Person) -> PersonInfo {
    PersonInfo {
        can_remove: p.listed && p.recordings == 0,
        name: p.name,
        recordings: p.recordings as u32,
    }
}
