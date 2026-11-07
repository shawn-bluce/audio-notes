//! Recording tags: normalization, adding/removing on a recording's list,
//! and the usage counts the tag filter is ordered by.
//!
//! A tag is trimmed with inner whitespace runs collapsed to one space, at
//! most 32 chars. A recording's list keeps the user's order, holds at most
//! 20 tags, and has no repeats ignoring case (the first spelling wins).

use std::collections::{HashMap, HashSet};

use crate::textfmt::one_line;
use crate::validate::{Field, MAX_TAG_CHARS, MAX_TAGS, ValidationError, check_line};

/// One tag: trimmed, inner whitespace collapsed, 1–32 chars, no control
/// characters.
pub fn normalize_tag(raw: &str) -> Result<String, ValidationError> {
    let tag = one_line(raw);
    if tag.is_empty() {
        return Err(ValidationError::Empty(Field::Tag));
    }
    check_line(&tag, Field::Tag, MAX_TAG_CHARS)?;
    Ok(tag)
}

fn key(tag: &str) -> String {
    tag.to_lowercase()
}

/// A whole list (e.g. as loaded or pasted): each tag normalized, blanks and
/// case-insensitive repeats dropped (first spelling kept), order kept, at
/// most 20.
pub fn normalize_tags<S: AsRef<str>>(raw: &[S]) -> Result<Vec<String>, ValidationError> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for t in raw {
        let t = one_line(t.as_ref());
        if t.is_empty() || seen.contains(&key(&t)) {
            continue;
        }
        let t = normalize_tag(&t)?;
        seen.insert(key(&t));
        out.push(t);
    }
    if out.len() > MAX_TAGS {
        return Err(ValidationError::TooManyTags { max: MAX_TAGS });
    }
    Ok(out)
}

/// `tags` with `raw` appended. A tag already there (ignoring case) leaves
/// the list unchanged, keeping its first spelling.
pub fn add_tag(tags: &[String], raw: &str) -> Result<Vec<String>, ValidationError> {
    let tag = normalize_tag(raw)?;
    let mut out = tags.to_vec();
    if tags.iter().any(|t| key(t) == key(&tag)) {
        return Ok(out);
    }
    if tags.len() >= MAX_TAGS {
        return Err(ValidationError::TooManyTags { max: MAX_TAGS });
    }
    out.push(tag);
    Ok(out)
}

/// `tags` without `tag` (compared ignoring case).
pub fn remove_tag(tags: &[String], tag: &str) -> Vec<String> {
    let k = key(tag.trim());
    tags.iter().filter(|t| key(t) != k).cloned().collect()
}

/// Every tag in use with how many recordings carry it, most used first,
/// ties in alphabetical order. Tags are counted by exact spelling.
pub fn tag_counts<'a, I, L>(lists: I) -> Vec<(String, usize)>
where
    I: IntoIterator<Item = L>,
    L: IntoIterator<Item = &'a String>,
{
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for list in lists {
        for tag in list {
            *counts.entry(tag.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<_> = counts.into_iter().map(|(t, c)| (t.to_owned(), c)).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// Whether `tags` contains `tag` exactly (for the single-tag list filter).
pub fn has_tag(tags: &[String], tag: &str) -> bool {
    tags.iter().any(|t| t == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|t| t.to_string()).collect()
    }

    // Go TestTagsAndListFilters.
    #[test]
    fn normalize_list() {
        let got = normalize_tags(&["  工作 ", "鲲穹  项目", "工作", "work", "WORK"]).unwrap();
        assert_eq!(got, ["工作", "鲲穹 项目", "work"]);
        let long: String = std::iter::repeat_n('长', 33).collect();
        assert_eq!(
            normalize_tags(&[long.as_str()]),
            Err(ValidationError::TooLong {
                field: Field::Tag,
                max: 32
            })
        );
        assert_eq!(
            normalize_tags(&["a\u{7}"]),
            Err(ValidationError::ControlChar(Field::Tag))
        );
        let many: Vec<String> = (1..=21).map(|i| i.to_string()).collect();
        assert_eq!(
            normalize_tags(&many),
            Err(ValidationError::TooManyTags { max: 20 })
        );
        assert_eq!(normalize_tags(&many[..20]).unwrap().len(), 20);
        assert!(normalize_tags(&["", "  "]).unwrap().is_empty());
    }

    #[test]
    fn normalize_one() {
        assert_eq!(normalize_tag("  周会\t 复盘 ").unwrap(), "周会 复盘");
        assert_eq!(normalize_tag(" "), Err(ValidationError::Empty(Field::Tag)));
        let max: String = std::iter::repeat_n('标', 32).collect();
        assert_eq!(normalize_tag(&max).unwrap(), max);
        assert_eq!(
            normalize_tag(&format!("{max}x")).unwrap_err().to_string(),
            "标签最多 32 个字符"
        );
    }

    // Spec scenario: Meeting then meeting leaves one tag, Meeting.
    #[test]
    fn add_dedupes_ignoring_case() {
        let tags = add_tag(&[], "Meeting").unwrap();
        let tags = add_tag(&tags, " meeting ").unwrap();
        assert_eq!(tags, ["Meeting"]);
        let tags = add_tag(&tags, "周会").unwrap();
        assert_eq!(tags, ["Meeting", "周会"]);
        assert!(add_tag(&tags, "  ").is_err());
    }

    #[test]
    fn add_limit() {
        let full: Vec<String> = (1..=20).map(|i| i.to_string()).collect();
        assert_eq!(
            add_tag(&full, "21"),
            Err(ValidationError::TooManyTags { max: 20 })
        );
        // A repeat is still fine when full.
        assert_eq!(add_tag(&full, "20").unwrap(), full);
        assert_eq!(add_tag(&full[..19], "x").unwrap().len(), 20);
    }

    #[test]
    fn remove() {
        assert_eq!(remove_tag(&s(&["Meeting", "周会"]), "meeting"), ["周会"]);
    }

    #[test]
    fn counts_most_used_first() {
        let recs = [
            s(&["工作", "鲲穹 项目", "work"]),
            s(&["工作"]),
            s(&[]),
            s(&["b", "a"]),
        ];
        let got = tag_counts(recs.iter());
        let want: Vec<(String, usize)> = vec![
            ("工作".into(), 2),
            ("a".into(), 1),
            ("b".into(), 1),
            ("work".into(), 1),
            ("鲲穹 项目".into(), 1),
        ];
        assert_eq!(got, want);
        assert!(has_tag(&recs[0], "work") && !has_tag(&recs[0], "Work"));
    }
}
