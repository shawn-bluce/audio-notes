//! Domain types shared across crates. Field names are the on-disk JSON names
//! (library protocol v1), so do not rename them casually.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One recognized sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Utterance {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Speaker id as returned by the ASR service (opaque string, e.g. "1").
    #[serde(default)]
    pub speaker: String,
    pub text: String,
}

/// One to-do from a summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ActionItem {
    pub task: String,
    /// "" when unclear.
    pub owner: String,
    /// As said, plus a date in brackets when known; "" when none.
    pub due: String,
    /// The user ("我") has to do or follow it up.
    pub mine: bool,
    /// Where it was said, as the transcript writes it ("2:01"); "" when
    /// unknown.
    pub at: String,
}

/// What one summarization produces (the model's JSON answer). Missing lists
/// deserialize as empty lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Summary {
    pub title: String,
    /// Paragraphs separated by a blank line.
    pub summary: String,
    /// A short heading for each paragraph of `summary`, in order. Empty in
    /// summaries written before headings existed.
    pub headings: Vec<String>,
    pub key_points: Vec<String>,
    pub conclusions: Vec<String>,
    pub action_items: Vec<ActionItem>,
    pub attention: Vec<String>,
}

/// User's proofreading of speakers: names, which speaker is the user, and
/// speakers merged into another one (the ASR split one person in two).
///
/// Everything is keyed by ASR speaker ids, so the recognized utterances are
/// never modified and [`Speakers::reset`] / [`Speakers::reset_all`] restore
/// exactly what the ASR returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Speakers {
    /// speaker id -> name. Empty names are not stored.
    pub names: BTreeMap<String, String>,
    /// Speaker id of the user ("我"), if any.
    pub me: Option<String>,
    /// Merged speaker id -> the speaker it now counts as. Kept flat: a
    /// target is never itself merged.
    pub merges: BTreeMap<String, String>,
}

/// How to take a merge of two speakers back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeUndo {
    pub from: String,
    pub into: String,
    /// `from`'s name before.
    pub name: Option<String>,
    pub was_me: bool,
    /// Who was merged into `from` before.
    pub moved: Vec<String>,
}

/// How to take the renaming of a person in one recording back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameUndo {
    /// Speaker ids with their names before.
    pub names: Vec<(String, String)>,
    pub merges: Vec<MergeUndo>,
}

/// Per-sentence corrections: utterance index -> corrected text. An empty
/// string means the sentence was deleted. The original utterances are never
/// modified.
pub type Overrides = BTreeMap<usize, String>;

/// Where a recording came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Recorded in the app.
    #[default]
    Recorded,
    /// An audio file the user imported.
    Imported,
}

impl Source {
    /// How the source is shown to the user: "录制" or "导入".
    pub fn label(self) -> &'static str {
        match self {
            Source::Recorded => "录制",
            Source::Imported => "导入",
        }
    }
}

impl ActionItem {
    /// The owner worth showing: trimmed, and `None` when it is empty or just
    /// names the user ("你" or "我"), since "我的" already says that.
    pub fn display_owner(&self) -> Option<&str> {
        match self.owner.trim() {
            "" | "你" | "我" => None,
            owner => Some(owner),
        }
    }

    /// The due date, trimmed; `None` when there is none.
    pub fn display_due(&self) -> Option<&str> {
        Some(self.due.trim()).filter(|d| !d.is_empty())
    }

    /// Where it was said, in ms from the start of the recording.
    pub fn at_ms(&self) -> Option<i64> {
        crate::textfmt::parse_clock(&self.at)
    }
}

impl Summary {
    /// Body paragraphs: the text split on blank lines, each trimmed, empty
    /// ones dropped.
    pub fn paragraphs(&self) -> Vec<&str> {
        let mut out = Vec::new();
        let mut start: Option<usize> = None;
        let mut end = 0;
        let text = self.summary.as_str();
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let blank = line.trim().is_empty();
            if blank {
                if let Some(s) = start.take() {
                    out.push(text[s..end].trim());
                }
            } else {
                start.get_or_insert(offset);
                end = offset + line.len();
            }
            offset += line.len();
        }
        if let Some(s) = start {
            out.push(text[s..end].trim());
        }
        out
    }

    /// The paragraphs with their headings. The headings are used only when
    /// there is exactly one for every paragraph.
    pub fn sections(&self) -> Vec<(Option<&str>, &str)> {
        let paragraphs = self.paragraphs();
        let named = self.headings.len() == paragraphs.len()
            && self.headings.iter().all(|h| !h.trim().is_empty());
        paragraphs
            .into_iter()
            .enumerate()
            .map(|(i, p)| (named.then(|| self.headings[i].trim()), p))
            .collect()
    }

    /// The to-dos in display order, each with its index in `action_items`:
    /// the user's own first, otherwise as given.
    pub fn action_items_mine_first(&self) -> Vec<(usize, &ActionItem)> {
        let (mut mine, others): (Vec<_>, Vec<_>) = self
            .action_items
            .iter()
            .enumerate()
            .partition(|(_, a)| a.mine);
        mine.extend(others);
        mine
    }

    /// Changes every text shown to the user (not the times).
    pub fn map_text(&mut self, f: impl Fn(&str) -> String) {
        let items = self
            .action_items
            .iter_mut()
            .flat_map(|a| [&mut a.task, &mut a.owner, &mut a.due]);
        for text in [&mut self.title, &mut self.summary]
            .into_iter()
            .chain(&mut self.headings)
            .chain(&mut self.key_points)
            .chain(&mut self.conclusions)
            .chain(&mut self.attention)
            .chain(items)
        {
            *text = f(text);
        }
    }
}

impl Speakers {
    /// Whether `speaker` is the one marked as the user.
    pub fn is_me(&self, speaker: &str) -> bool {
        !speaker.is_empty() && self.me.as_deref() == Some(speaker)
    }

    /// The name given to `speaker`, if any (blank names count as none).
    pub fn name(&self, speaker: &str) -> Option<&str> {
        self.names
            .get(speaker)
            .map(|n| n.trim())
            .filter(|n| !n.is_empty())
    }

    /// Sets or clears (`None`) a speaker's name. Validate it first with
    /// [`crate::validate::speaker_name`].
    pub fn set_name(&mut self, speaker: &str, name: Option<String>) {
        match name.filter(|n| !n.trim().is_empty()) {
            Some(n) => {
                self.names.insert(speaker.to_owned(), n);
            }
            None => {
                self.names.remove(speaker);
            }
        }
    }

    /// Marks `speaker` as the user (replacing any previous one), or nobody.
    pub fn set_me(&mut self, speaker: Option<&str>) {
        self.me = speaker.filter(|s| !s.is_empty()).map(str::to_owned);
    }

    /// The speaker `speaker` counts as after merges (itself if not merged).
    pub fn resolve<'a>(&'a self, speaker: &'a str) -> &'a str {
        let mut cur = speaker;
        // Bounded walk: tolerate chains or cycles from a hand-edited file.
        for _ in 0..8 {
            match self.merges.get(cur) {
                Some(next) if next != cur && !next.is_empty() => cur = next,
                _ => break,
            }
        }
        cur
    }

    /// Speaker ids merged into `speaker` (resolved first), sorted.
    pub fn merged_into(&self, speaker: &str) -> Vec<&str> {
        let root = self.resolve(speaker);
        self.merges
            .keys()
            .filter(|k| k.as_str() != root && self.resolve(k) == root)
            .map(String::as_str)
            .collect()
    }

    /// Merges `from` into `into` (both resolved first): from now on every
    /// sentence of `from`, and of anyone already merged into it, counts as
    /// `into`. `from`'s own name is dropped; if `from` was "我", `into`
    /// becomes "我". Returns false (and changes nothing) when they already
    /// are the same speaker or either id is empty.
    pub fn merge(&mut self, from: &str, into: &str) -> bool {
        let from = self.resolve(from).to_owned();
        let into = self.resolve(into).to_owned();
        if from.is_empty() || into.is_empty() || from == into {
            return false;
        }
        for target in self.merges.values_mut() {
            if *target == from {
                *target = into.clone();
            }
        }
        self.merges.insert(from.clone(), into.clone());
        self.names.remove(&from);
        if self.me.as_deref() == Some(from.as_str()) {
            self.me = Some(into);
        }
        true
    }

    /// Whether the user changed anything about `speaker` (resolved): a
    /// name, "我", or speakers merged into it.
    pub fn is_marked(&self, speaker: &str) -> bool {
        let root = self.resolve(speaker);
        self.name(root).is_some() || self.is_me(root) || !self.merged_into(root).is_empty()
    }

    /// Like [`Self::merge`], but tells how to take it back.
    pub fn merge_undoably(&mut self, from: &str, into: &str) -> Option<MergeUndo> {
        let from = self.resolve(from).to_owned();
        let undo = MergeUndo {
            into: self.resolve(into).to_owned(),
            name: self.name(&from).map(str::to_owned),
            was_me: self.is_me(&from),
            moved: self
                .merged_into(&from)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            from,
        };
        self.merge(&undo.from, &undo.into).then_some(undo)
    }

    /// Takes a merge back. What was changed since then stays.
    pub fn undo_merge(&mut self, undo: &MergeUndo) {
        if self.merges.remove(&undo.from).is_none() {
            return;
        }
        for id in &undo.moved {
            if self.merges.contains_key(id) {
                self.merges.insert(id.clone(), undo.from.clone());
            }
        }
        self.set_name(&undo.from, undo.name.clone());
        if undo.was_me && self.is_me(&undo.into) {
            self.set_me(Some(&undo.from));
        }
    }

    /// Everyone named `from` is now `into`, and one speaker with those who
    /// already were. None when nobody is named `from`.
    pub fn rename_person(&mut self, from: &str, into: &str) -> Option<RenameUndo> {
        use crate::people::key;
        let (old, new) = (key(from), key(into));
        let named = |s: &Self, key_: &str| -> Vec<String> {
            let is = |n: &str| key(n) == key_;
            let ids = s.names.iter().filter(|(_, n)| is(n));
            ids.map(|(id, _)| id.clone()).collect()
        };
        let from = named(self, &old);
        if old == new || from.is_empty() {
            return None;
        }
        let target = named(self, &new).into_iter().next();
        let mut undo = RenameUndo::default();
        for id in &from {
            let before = self.names.insert(id.clone(), into.to_owned());
            undo.names.push((id.clone(), before.unwrap_or_default()));
        }
        let target = target.unwrap_or_else(|| from[0].clone());
        for id in &from {
            undo.merges.extend(self.merge_undoably(id, &target));
        }
        Some(undo)
    }

    /// Takes [`Self::rename_person`] back. What was changed since then stays.
    pub fn undo_rename(&mut self, undo: &RenameUndo, into: &str) {
        for merge in undo.merges.iter().rev() {
            self.undo_merge(merge);
        }
        for (id, before) in &undo.names {
            if self.name(id) == Some(into) {
                self.set_name(id, Some(before.clone()));
            }
        }
    }

    /// Restores `speaker` (resolved) and everyone merged into it to what the
    /// ASR returned: no names, not "我", merges undone.
    pub fn reset(&mut self, speaker: &str) {
        let root = self.resolve(speaker).to_owned();
        for id in self
            .merged_into(&root)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        {
            self.merges.remove(&id);
            self.names.remove(&id);
            if self.me.as_deref() == Some(id.as_str()) {
                self.me = None;
            }
        }
        self.names.remove(&root);
        if self.me.as_deref() == Some(root.as_str()) {
            self.me = None;
        }
    }

    /// Restores every speaker to what the ASR returned.
    pub fn reset_all(&mut self) {
        *self = Speakers::default();
    }

    /// Nothing was changed: speakers are exactly as recognized.
    pub fn is_default(&self) -> bool {
        self.names.values().all(|n| n.trim().is_empty())
            && self.me.as_deref().is_none_or(str::is_empty)
            && self.merges.is_empty()
    }

    /// How `speaker`, numbered `n` (1-based, by first appearance), is shown:
    /// the user as "我" ("名字（我）" when also named), a named speaker by
    /// name, anyone else as "说话人 N".
    pub fn label(&self, speaker: &str, n: usize) -> String {
        match (self.is_me(speaker), self.name(speaker)) {
            (true, Some(name)) => format!("{name}（我）"),
            (true, None) => "我".to_owned(),
            (false, Some(name)) => name.to_owned(),
            (false, None) => format!("说话人 {n}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_becomes_another_one() {
        // Only the name changes, then with the other one present.
        for names in [
            &[("1", "zhang"), ("2", "小李")][..],
            &[("1", "Zhang"), ("2", "老张"), ("3", "zhang")][..],
        ] {
            let mut s = speakers(names, Some("1"));
            let before = s.clone();
            let undo = s.rename_person("ZHANG", "老张").unwrap();
            let left: Vec<_> = s.names.values().filter(|n| *n == "老张").collect();
            assert_eq!(left.len(), 1);
            assert!(s.is_me(s.resolve("1")));
            assert_eq!(s.name(s.resolve("1")), Some("老张"));
            assert_eq!(s.rename_person("zhang", "老张"), None);
            s.undo_rename(&undo, "老张");
            assert_eq!(s, before);
        }
        let mut s = speakers(&[("1", "fox")], None);
        assert_eq!(s.rename_person("fox", "Fox"), None);
    }

    #[test]
    fn a_merge_can_be_taken_back() {
        let mut s = speakers(&[("1", "老张"), ("2", "小李")], Some("2"));
        s.merge("3", "2");
        let before = s.clone();
        let undo = s.merge_undoably("2", "1").unwrap();
        assert!(s.is_me("1") && s.resolve("3") == "1");
        assert_eq!(s.merge_undoably("3", "1"), None);
        s.undo_merge(&undo);
        assert_eq!(s, before);
        // Too late: they were restored meanwhile.
        s.reset_all();
        s.undo_merge(&undo);
        assert!(s.is_default());
    }

    fn speakers(names: &[(&str, &str)], me: Option<&str>) -> Speakers {
        Speakers {
            names: names
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            me: me.map(str::to_owned),
            ..Default::default()
        }
    }

    // Ported from web transcript.spec.ts "speakerLabel".
    #[test]
    fn labels_user_named_and_unnamed() {
        assert_eq!(speakers(&[], Some("1")).label("1", 2), "我");
        assert_eq!(
            speakers(&[("1", "李四")], Some("1")).label("1", 2),
            "李四（我）"
        );
        assert_eq!(speakers(&[("3", "张总")], Some("1")).label("3", 1), "张总");
        assert_eq!(speakers(&[], None).label("3", 1), "说话人 1");
        // A blank stored name is no name.
        assert_eq!(speakers(&[("3", " ")], None).label("3", 4), "说话人 4");
    }

    #[test]
    fn set_name_and_me() {
        let mut sp = Speakers::default();
        sp.set_name("1", Some("老张".into()));
        sp.set_name("2", Some("老李".into()));
        sp.set_name("2", None);
        assert_eq!(sp.names.len(), 1);
        sp.set_me(Some("1"));
        sp.set_me(Some("2"));
        assert!(sp.is_me("2") && !sp.is_me("1"));
        sp.set_me(None);
        assert_eq!(sp.me, None);
    }

    #[test]
    fn merge_resolves_and_moves_me() {
        let mut sp = speakers(&[("1", "小明"), ("2", "小明"), ("3", "老王")], Some("2"));
        assert!(sp.merge("2", "1"));
        assert_eq!(sp.resolve("2"), "1");
        assert_eq!(sp.resolve("1"), "1");
        assert_eq!(sp.resolve("9"), "9");
        assert_eq!(
            sp.name("2"),
            None,
            "the merged speaker's own name is dropped"
        );
        assert!(sp.is_me("1"), "\"我\" follows the merge");
        assert!(!sp.merge("2", "1"), "already merged");
        assert!(!sp.merge("1", "1"));
        assert!(!sp.merge("", "1"));
        assert_eq!(sp.merged_into("1"), ["2"]);
        assert_eq!(sp.merged_into("2"), ["2"], "resolved to its group first");
        // Merging the merged group again re-points everyone (kept flat).
        assert!(sp.merge("1", "3"));
        assert_eq!(sp.merges.get("2").map(String::as_str), Some("3"));
        assert_eq!(sp.merges.get("1").map(String::as_str), Some("3"));
        assert_eq!(sp.merged_into("3"), ["1", "2"]);
        assert!(sp.is_me("3"));
        assert_eq!(sp.name("1"), None);
        // Merging into a merged id targets its group.
        let mut sp = speakers(&[], None);
        sp.merge("2", "1");
        sp.merge("3", "2");
        assert_eq!(sp.merges.get("3").map(String::as_str), Some("1"));
    }

    #[test]
    fn resolve_tolerates_cycles() {
        let mut sp = Speakers::default();
        sp.merges.insert("1".into(), "2".into());
        sp.merges.insert("2".into(), "1".into());
        let r = sp.resolve("1");
        assert!(r == "1" || r == "2");
    }

    #[test]
    fn reset_one_speaker_and_all() {
        let mut sp = speakers(&[("1", "小明"), ("3", "老王")], Some("2"));
        sp.merge("2", "1");
        sp.merge("4", "3");
        assert!(sp.is_marked("1") && sp.is_marked("2") && sp.is_marked("3"));
        assert!(!sp.is_marked("5"));
        // Resetting via a merged id resets its whole group.
        sp.reset("2");
        assert_eq!(sp.name("1"), None);
        assert_eq!(sp.me, None);
        assert_eq!(sp.resolve("2"), "2");
        assert!(!sp.is_marked("1"));
        assert_eq!(sp.name("3"), Some("老王"), "other speakers are untouched");
        assert_eq!(sp.resolve("4"), "3");
        assert!(!sp.is_default());
        sp.reset_all();
        assert!(sp.is_default());
        assert!(speakers(&[("1", " ")], None).is_default());
        let mut only_merge = Speakers::default();
        only_merge.merge("2", "1");
        assert!(!only_merge.is_default());
        assert!(only_merge.is_marked("1"));
        assert!(!only_merge.is_default());
    }

    #[test]
    fn source_serde_and_label() {
        assert_eq!(
            serde_json::to_string(&Source::Imported).unwrap(),
            "\"imported\""
        );
        assert_eq!(
            serde_json::from_str::<Source>("\"recorded\"").unwrap(),
            Source::Recorded
        );
        assert_eq!(Source::Imported.label(), "导入");
    }

    #[test]
    fn action_items_order_and_owner() {
        let item = |task: &str, owner: &str, mine: bool| ActionItem {
            task: task.into(),
            owner: owner.into(),
            due: String::new(),
            mine,
            ..Default::default()
        };
        let s = Summary {
            action_items: vec![
                item("a", "老张", false),
                item("b", " 你 ", true),
                item("c", "我", false),
            ],
            ..Default::default()
        };
        let order: Vec<_> = s
            .action_items_mine_first()
            .iter()
            .map(|(_, a)| a.task.as_str())
            .collect();
        assert_eq!(order, ["b", "a", "c"]);
        assert_eq!(s.action_items[0].display_owner(), Some("老张"));
        assert_eq!(s.action_items[1].display_owner(), None);
        assert_eq!(s.action_items[2].display_owner(), None);
        assert_eq!(s.action_items[0].display_due(), None);
    }

    #[test]
    fn sections_need_one_heading_per_paragraph() {
        let mut s = Summary {
            summary: "一段。\n\n二段。".into(),
            headings: vec![" 预算 ".into(), "时间".into()],
            ..Default::default()
        };
        assert_eq!(
            s.sections(),
            [(Some("预算"), "一段。"), (Some("时间"), "二段。")]
        );
        s.headings.pop();
        assert_eq!(s.sections(), [(None, "一段。"), (None, "二段。")]);
        s.headings.push(" ".into());
        assert_eq!(s.sections()[0].0, None);
    }

    #[test]
    fn map_text_reaches_everything_shown() {
        let t = || "祁燕".to_string();
        let mut s = Summary {
            title: t(),
            summary: t(),
            headings: vec![t()],
            key_points: vec![t()],
            conclusions: vec![t()],
            action_items: vec![ActionItem {
                task: t(),
                owner: t(),
                due: t(),
                at: "0:01".into(),
                mine: true,
            }],
            attention: vec![t()],
        };
        s.map_text(|x| x.replace("祁燕", "祁砚"));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("祁燕"));
        assert_eq!(json.matches("祁砚").count(), 9);
        assert_eq!(s.action_items[0].at_ms(), Some(1000));
    }

    #[test]
    fn paragraphs_split_on_blank_lines() {
        let s = Summary {
            summary: "  一段。\n续行。\n\n \n二段。\n".into(),
            ..Default::default()
        };
        assert_eq!(s.paragraphs(), ["一段。\n续行。", "二段。"]);
        assert!(Summary::default().paragraphs().is_empty());
    }
}
