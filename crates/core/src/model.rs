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
}

/// What one summarization produces (the model's JSON answer). Missing lists
/// deserialize as empty lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Summary {
    pub title: String,
    /// Paragraphs separated by a blank line.
    pub summary: String,
    pub key_points: Vec<String>,
    pub conclusions: Vec<String>,
    pub action_items: Vec<ActionItem>,
    pub attention: Vec<String>,
}

/// User's proofreading of speakers: names and which speaker is the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Speakers {
    /// speaker id -> name. Empty names are not stored.
    pub names: BTreeMap<String, String>,
    /// Speaker id of the user ("我"), if any.
    pub me: Option<String>,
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

    /// The to-dos in display order: the user's own first, otherwise as given.
    pub fn action_items_mine_first(&self) -> Vec<&ActionItem> {
        let (mut mine, others): (Vec<_>, Vec<_>) = self.action_items.iter().partition(|a| a.mine);
        mine.extend(others);
        mine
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

    fn speakers(names: &[(&str, &str)], me: Option<&str>) -> Speakers {
        Speakers {
            names: names
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            me: me.map(str::to_owned),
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
            .map(|a| a.task.as_str())
            .collect();
        assert_eq!(order, ["b", "a", "c"]);
        assert_eq!(s.action_items[0].display_owner(), Some("老张"));
        assert_eq!(s.action_items[1].display_owner(), None);
        assert_eq!(s.action_items[2].display_owner(), None);
        assert_eq!(s.action_items[0].display_due(), None);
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
