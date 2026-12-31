//! Checks and normalization for everything the user types: recording titles,
//! speaker names, sentence corrections, the summary background note and
//! hotwords (tags live in [`crate::tags`]). Each function returns the value
//! to store, or a [`ValidationError`] whose `Display` is the Chinese message
//! to show.
//!
//! Lengths count Unicode scalar values (`char`s), so a CJK title gets the
//! same length the message promises. "Control characters" are the Unicode
//! `Cc` category (`char::is_control`), which includes line breaks and tabs.

use std::collections::HashSet;
use std::fmt;

/// Longest recording title.
pub const MAX_TITLE_CHARS: usize = 200;
/// Longest tag.
pub const MAX_TAG_CHARS: usize = 32;
/// Most tags on one recording.
pub const MAX_TAGS: usize = 20;
/// Longest speaker name.
pub const MAX_SPEAKER_NAME_CHARS: usize = 32;
/// Longest corrected sentence.
pub const MAX_UTTERANCE_CHARS: usize = 2000;
/// Longest summary background note.
pub const MAX_SUMMARY_CONTEXT_CHARS: usize = 1000;
/// Longest hotword.
pub const MAX_HOTWORD_CHARS: usize = 50;
/// Most hotwords (the ASR API's cap).
pub const MAX_HOTWORDS: usize = 5000;

/// What a [`ValidationError`] is about; `Display` is its Chinese name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Title,
    Tag,
    SpeakerName,
    Utterance,
    SummaryContext,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Field::Title => "标题",
            Field::Tag => "标签",
            Field::SpeakerName => "说话人名字",
            Field::Utterance => "句子",
            Field::SummaryContext => "背景说明",
        })
    }
}

/// Why a value was rejected. `Display` gives the message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// Blank where a value is required.
    Empty(Field),
    /// Longer than `max` characters.
    TooLong { field: Field, max: usize },
    /// Contains a line break where one line is required.
    MultiLine(Field),
    /// Contains another control character (tab, BEL, …).
    ControlChar(Field),
    /// A recording would get more than `max` tags.
    TooManyTags { max: usize },
    /// Hotword on 1-based `line` is longer than `max` characters.
    HotwordTooLong { line: usize, max: usize },
    /// Hotword on 1-based `line` contains a control character.
    HotwordControlChar { line: usize },
    /// `count` distinct hotwords, more than `max`.
    TooManyHotwords { count: usize, max: usize },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationError::Empty(field) => write!(f, "{field}不能为空"),
            ValidationError::TooLong { field, max } => write!(f, "{field}最多 {max} 个字符"),
            ValidationError::MultiLine(field) => write!(f, "{field}只能有一行"),
            ValidationError::ControlChar(field) => write!(f, "{field}不能包含控制字符"),
            ValidationError::TooManyTags { max } => write!(f, "每条录音最多 {max} 个标签"),
            ValidationError::HotwordTooLong { line, max } => {
                write!(f, "第 {line} 行的热词超过 {max} 个字符")
            }
            ValidationError::HotwordControlChar { line } => {
                write!(f, "第 {line} 行的热词包含控制字符")
            }
            ValidationError::TooManyHotwords { count, max } => {
                write!(f, "热词最多 {max} 个，现在有 {count} 个")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

pub(crate) fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Checks a one-line value: at most `max` chars, no line break, no other
/// control character.
pub(crate) fn check_line(s: &str, field: Field, max: usize) -> Result<(), ValidationError> {
    if char_len(s) > max {
        return Err(ValidationError::TooLong { field, max });
    }
    if s.contains(['\n', '\r']) {
        return Err(ValidationError::MultiLine(field));
    }
    if s.chars().any(char::is_control) {
        return Err(ValidationError::ControlChar(field));
    }
    Ok(())
}

/// A recording title: trimmed, 1–200 chars, one line, no control chars.
pub fn title(raw: &str) -> Result<String, ValidationError> {
    let t = raw.trim();
    if t.is_empty() {
        return Err(ValidationError::Empty(Field::Title));
    }
    check_line(t, Field::Title, MAX_TITLE_CHARS)?;
    Ok(t.to_owned())
}

/// Cuts a title to [`MAX_TITLE_CHARS`] after trimming, for titles that come
/// from elsewhere (an AI summary, a file name) rather than from the user.
pub fn clamp_title(raw: &str) -> String {
    raw.trim()
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// A speaker name: trimmed, at most 32 chars, one line. `Ok(None)` (blank)
/// clears the name, so the speaker shows as "说话人 N" again.
pub fn speaker_name(raw: &str) -> Result<Option<String>, ValidationError> {
    let name = raw.trim();
    if name.is_empty() {
        return Ok(None);
    }
    check_line(name, Field::SpeakerName, MAX_SPEAKER_NAME_CHARS)?;
    Ok(Some(name.to_owned()))
}

/// Names of people, one per line, checked like speaker names; blank lines
/// and repeats (ignoring case) dropped.
pub fn people(text: &str) -> Result<Vec<String>, ValidationError> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for line in text.split(['\n', '\r']) {
        if let Some(name) = speaker_name(line)?
            && seen.insert(crate::people::key(&name))
        {
            names.push(name);
        }
    }
    Ok(names)
}

/// A corrected sentence: trimmed, at most 2000 chars, one line. An empty
/// result means the sentence is deleted.
pub fn utterance_text(raw: &str) -> Result<String, ValidationError> {
    let text = raw.trim();
    check_line(text, Field::Utterance, MAX_UTTERANCE_CHARS)?;
    Ok(text.to_owned())
}

/// The summary background note: line endings normalized to `\n`, trimmed,
/// at most 1000 chars; line breaks and tabs allowed, other control
/// characters not. Empty means no note.
pub fn summary_context(raw: &str) -> Result<String, ValidationError> {
    let note = raw.replace("\r\n", "\n").replace('\r', "\n");
    let note = note.trim();
    if char_len(note) > MAX_SUMMARY_CONTEXT_CHARS {
        return Err(ValidationError::TooLong {
            field: Field::SummaryContext,
            max: MAX_SUMMARY_CONTEXT_CHARS,
        });
    }
    if note
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ValidationError::ControlChar(Field::SummaryContext));
    }
    Ok(note.to_owned())
}

/// The hotword list from the editor's text, one word per line: each line
/// trimmed, blank lines and repeats dropped (the first occurrence is kept;
/// repeats are exact, case-sensitive). A word over 50 chars or containing a
/// control character is rejected with its 1-based line number, as is a list
/// of more than 5000 words.
pub fn hotwords(text: &str) -> Result<Vec<String>, ValidationError> {
    let mut words = Vec::new();
    let mut seen = HashSet::new();
    for (i, line) in text.split('\n').enumerate() {
        let word = line.trim();
        if word.is_empty() || seen.contains(word) {
            continue;
        }
        let line = i + 1;
        if char_len(word) > MAX_HOTWORD_CHARS {
            return Err(ValidationError::HotwordTooLong {
                line,
                max: MAX_HOTWORD_CHARS,
            });
        }
        if word.chars().any(char::is_control) {
            return Err(ValidationError::HotwordControlChar { line });
        }
        seen.insert(word);
        words.push(word.to_owned());
    }
    if words.len() > MAX_HOTWORDS {
        return Err(ValidationError::TooManyHotwords {
            count: words.len(),
            max: MAX_HOTWORDS,
        });
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(c: char, count: usize) -> String {
        std::iter::repeat_n(c, count).collect()
    }

    #[test]
    fn title_rules() {
        assert_eq!(title("  产品评审 ").unwrap(), "产品评审");
        assert_eq!(title(""), Err(ValidationError::Empty(Field::Title)));
        assert_eq!(title(" \t\n "), Err(ValidationError::Empty(Field::Title)));
        // 200 CJK chars fit; 201 do not (chars, not bytes).
        assert_eq!(title(&n('长', 200)).unwrap(), n('长', 200));
        assert_eq!(
            title(&n('长', 201)),
            Err(ValidationError::TooLong {
                field: Field::Title,
                max: 200
            })
        );
        // Surrounding whitespace does not count.
        assert!(title(&format!("  {}  ", n('a', 200))).is_ok());
        assert_eq!(title("a\nb"), Err(ValidationError::MultiLine(Field::Title)));
        assert_eq!(title("a\rb"), Err(ValidationError::MultiLine(Field::Title)));
        assert_eq!(
            title("a\tb"),
            Err(ValidationError::ControlChar(Field::Title))
        );
        assert_eq!(
            title("a\u{7}"),
            Err(ValidationError::ControlChar(Field::Title))
        );
        assert_eq!(title("").unwrap_err().to_string(), "标题不能为空");
        assert_eq!(
            title(&n('x', 201)).unwrap_err().to_string(),
            "标题最多 200 个字符"
        );
    }

    #[test]
    fn clamp_title_cuts_long_titles() {
        assert_eq!(clamp_title(&format!(" {} ", n('长', 250))), n('长', 200));
        assert_eq!(clamp_title(" Q4 预算评审 "), "Q4 预算评审");
    }

    #[test]
    fn speaker_name_rules() {
        assert_eq!(speaker_name("  老张 ").unwrap(), Some("老张".to_owned()));
        assert_eq!(speaker_name("   ").unwrap(), None);
        assert_eq!(speaker_name("").unwrap(), None);
        assert!(speaker_name(&n('名', 32)).is_ok());
        assert_eq!(
            speaker_name(&n('名', 33)),
            Err(ValidationError::TooLong {
                field: Field::SpeakerName,
                max: 32
            })
        );
        assert_eq!(
            speaker_name("老\n张"),
            Err(ValidationError::MultiLine(Field::SpeakerName))
        );
        assert_eq!(
            speaker_name("老\u{0}张"),
            Err(ValidationError::ControlChar(Field::SpeakerName))
        );
        assert_eq!(
            speaker_name("老\n张").unwrap_err().to_string(),
            "说话人名字只能有一行"
        );
    }

    #[test]
    fn utterance_rules() {
        assert_eq!(
            utterance_text(" 我们用鲲穹平台 ").unwrap(),
            "我们用鲲穹平台"
        );
        // Empty (after trimming) deletes the sentence.
        assert_eq!(utterance_text("  ").unwrap(), "");
        assert!(utterance_text(&n('字', 2000)).is_ok());
        assert_eq!(
            utterance_text(&n('字', 2001)),
            Err(ValidationError::TooLong {
                field: Field::Utterance,
                max: 2000
            })
        );
        assert_eq!(
            utterance_text("a\nb"),
            Err(ValidationError::MultiLine(Field::Utterance))
        );
        assert_eq!(
            utterance_text("a\u{1b}b"),
            Err(ValidationError::ControlChar(Field::Utterance))
        );
    }

    #[test]
    fn summary_context_rules() {
        assert_eq!(
            summary_context(" 周会\r\n讨论\t预算 \n").unwrap(),
            "周会\n讨论\t预算"
        );
        assert_eq!(summary_context("   ").unwrap(), "");
        assert!(summary_context(&n('说', 1000)).is_ok());
        // Newlines count as characters.
        assert!(summary_context(&format!("{}\n{}", n('说', 500), n('说', 499))).is_ok());
        assert_eq!(
            summary_context(&n('说', 1001)),
            Err(ValidationError::TooLong {
                field: Field::SummaryContext,
                max: 1000
            })
        );
        assert_eq!(
            summary_context("a\u{7}"),
            Err(ValidationError::ControlChar(Field::SummaryContext))
        );
        assert_eq!(
            summary_context(&n('说', 1001)).unwrap_err().to_string(),
            "背景说明最多 1000 个字符"
        );
    }

    // Spec scenario and Go TestHotwords.
    #[test]
    fn hotwords_normalized() {
        assert_eq!(hotwords("鲲穹\n栖梧\n\n鲲穹").unwrap(), ["鲲穹", "栖梧"]);
        assert_eq!(
            hotwords("  鲲穹 \n\nFluxora\r\n鲲穹\n蔺骁").unwrap(),
            ["鲲穹", "Fluxora", "蔺骁"]
        );
        // Repeats are exact: case differs, both stay.
        assert_eq!(hotwords("GPU\ngpu").unwrap(), ["GPU", "gpu"]);
        assert!(hotwords("").unwrap().is_empty());
        assert!(hotwords("\n \n").unwrap().is_empty());
    }

    #[test]
    fn hotwords_report_the_offending_line() {
        assert!(hotwords(&n('长', 50)).is_ok());
        let err = hotwords(&format!("a\n\nb\n{}", n('长', 51))).unwrap_err();
        assert_eq!(err, ValidationError::HotwordTooLong { line: 4, max: 50 });
        assert_eq!(err.to_string(), "第 4 行的热词超过 50 个字符");
        assert_eq!(
            hotwords("a\nb\tc"),
            Err(ValidationError::HotwordControlChar { line: 2 })
        );
        // A repeat of a valid word is skipped before checking.
        assert_eq!(hotwords("ok\n ok ").unwrap(), ["ok"]);
    }

    #[test]
    fn hotwords_count_limit() {
        let words = |count: usize| {
            (0..count)
                .map(|i| format!("w{i}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(hotwords(&words(5000)).unwrap().len(), 5000);
        // Repeats do not count towards the limit.
        assert_eq!(
            hotwords(&format!("{}\nw0\nw1", words(5000))).unwrap().len(),
            5000
        );
        let err = hotwords(&words(5001)).unwrap_err();
        assert_eq!(
            err,
            ValidationError::TooManyHotwords {
                count: 5001,
                max: 5000
            }
        );
        assert_eq!(err.to_string(), "热词最多 5000 个，现在有 5001 个");
    }

    #[test]
    fn people_one_per_line() {
        assert_eq!(people(" 老张 \n\nFox\r\nfox\n").unwrap(), ["老张", "Fox"]);
        assert!(people(&format!("老张\n{}", n('长', 33))).is_err());
    }
}
