//! AI summary scenario templates.
//!
//! Every template produces the same structured [`crate::Summary`]; a template
//! only changes the instructions sent to the model (in `an-services`) and the
//! names of the summary sections shown in the app and in exports. The library
//! stores templates by their stable English [`SummaryTemplate::id`]; anything
//! missing or unknown means [`SummaryTemplate::Meeting`].

/// A built-in summary template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SummaryTemplate {
    /// Meetings, calls, 1:1s. The original (production-proven) prompt.
    #[default]
    Meeting,
    /// The user dictating thoughts, a review or a plan.
    Memo,
    /// Job interviews, user interviews, research.
    Interview,
    /// Lectures, trainings, tech talks, podcasts.
    Lecture,
}

/// Section titles of a summary, in display order after the paragraphs:
/// attention, conclusions, action items, key points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionLabels {
    pub attention: &'static str,
    pub conclusions: &'static str,
    pub actions: &'static str,
    pub key_points: &'static str,
}

impl SummaryTemplate {
    /// All templates, in the order the UI lists them.
    pub const ALL: [SummaryTemplate; 4] = [
        SummaryTemplate::Meeting,
        SummaryTemplate::Memo,
        SummaryTemplate::Interview,
        SummaryTemplate::Lecture,
    ];

    /// Stable id stored in the library.
    pub fn id(self) -> &'static str {
        match self {
            SummaryTemplate::Meeting => "meeting",
            SummaryTemplate::Memo => "memo",
            SummaryTemplate::Interview => "interview",
            SummaryTemplate::Lecture => "lecture",
        }
    }

    /// The template with this id (surrounding whitespace ignored).
    pub fn from_id(id: &str) -> Option<SummaryTemplate> {
        let id = id.trim();
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// The template with this id; Meeting when empty or unknown.
    pub fn from_id_or_default(id: &str) -> SummaryTemplate {
        Self::from_id(id).unwrap_or_default()
    }

    /// Chinese display name.
    pub fn name(self) -> &'static str {
        match self {
            SummaryTemplate::Meeting => "会议",
            SummaryTemplate::Memo => "语音备忘",
            SummaryTemplate::Interview => "访谈",
            SummaryTemplate::Lecture => "课程分享",
        }
    }

    /// One-line description shown in the summary dialog.
    pub fn description(self) -> &'static str {
        match self {
            SummaryTemplate::Meeting => {
                "多人会议、通话、1:1：讨论了什么、定了什么、谁要做什么、哪些和你有关。"
            }
            SummaryTemplate::Memo => {
                "你自己口述的想法、复盘或计划：理清思路，列出想清楚的、没想清楚的和下一步。"
            }
            SummaryTemplate::Interview => {
                "面试、用户访谈、调研：对方的背景和观点、关键发现与原话、你的评估和要追问的点。"
            }
            SummaryTemplate::Lecture => {
                "讲座、培训、技术分享、播客：按主题整理知识点和核心观点，以及对你的启发。"
            }
        }
    }

    /// Summary section titles for this template.
    pub fn labels(self) -> SectionLabels {
        let (attention, conclusions, actions, key_points) = match self {
            SummaryTemplate::Meeting => ("值得你关注", "重要结论", "待办", "要点"),
            SummaryTemplate::Memo => ("还没想清楚的", "已经想清楚的", "下一步", "主要想法"),
            SummaryTemplate::Interview => ("需要追问", "评估与判断", "后续跟进", "关键发现"),
            SummaryTemplate::Lecture => ("对你的启发", "核心观点", "可以去做", "知识点"),
        };
        SectionLabels {
            attention,
            conclusions,
            actions,
            key_points,
        }
    }
}

/// The template a summary run uses: the recording's own choice when set
/// (Meeting if it is not a known id), otherwise the library default (Meeting
/// if that is not known either).
pub fn resolve(recording: &str, default: &str) -> SummaryTemplate {
    if recording.trim().is_empty() {
        SummaryTemplate::from_id_or_default(default)
    } else {
        SummaryTemplate::from_id_or_default(recording)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_are_lenient() {
        for t in SummaryTemplate::ALL {
            assert_eq!(SummaryTemplate::from_id(t.id()), Some(t));
        }
        assert_eq!(
            SummaryTemplate::from_id(" memo \n"),
            Some(SummaryTemplate::Memo)
        );
        assert_eq!(SummaryTemplate::from_id(""), None);
        assert_eq!(SummaryTemplate::from_id("podcast"), None);
        assert_eq!(SummaryTemplate::from_id("Memo"), None);
        assert_eq!(
            SummaryTemplate::from_id_or_default("podcast"),
            SummaryTemplate::Meeting
        );
    }

    #[test]
    fn resolve_rules() {
        use SummaryTemplate::*;
        assert_eq!(
            resolve("interview", "memo"),
            Interview,
            "the recording's choice wins"
        );
        assert_eq!(
            resolve("podcast", "memo"),
            Meeting,
            "an unknown choice is Meeting"
        );
        assert_eq!(resolve("", "lecture"), Lecture, "no choice: the default");
        assert_eq!(resolve("  ", "lecture"), Lecture);
        assert_eq!(
            resolve("", "extreme"),
            Meeting,
            "an unknown default is Meeting"
        );
        assert_eq!(resolve("", ""), Meeting);
    }

    #[test]
    fn meeting_labels_are_unchanged() {
        let l = SummaryTemplate::Meeting.labels();
        assert_eq!(
            (l.attention, l.conclusions, l.actions, l.key_points),
            ("值得你关注", "重要结论", "待办", "要点")
        );
    }

    #[test]
    fn names_and_labels_are_distinct() {
        let mut names: Vec<_> = SummaryTemplate::ALL.iter().map(|t| t.name()).collect();
        names.dedup();
        assert_eq!(names.len(), 4);
        for t in SummaryTemplate::ALL {
            assert!(!t.description().is_empty());
            let l = t.labels();
            let mut v = vec![l.attention, l.conclusions, l.actions, l.key_points];
            v.sort();
            v.dedup();
            assert_eq!(v.len(), 4, "{t:?}");
        }
    }
}
