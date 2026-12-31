//! Keyword search over the in-memory library.
//!
//! A query is split on whitespace into at most 8 terms (repeats dropped,
//! ignoring case); a recording is found when every term occurs, ignoring
//! case, in its title (tags count as title), its summary (any part) or its
//! effective transcript. Each term scores its best field: title 3, summary
//! 2, transcript 1. Results are best first, newest first among equals, at
//! most 50, each with the fields that matched and highlighted snippets of
//! the summary and transcript.
//!
//! Case folding is done char by char (a char whose lowercase is several
//! chars is kept as is), so positions in the folded text are positions in
//! the original and highlight ranges stay valid for CJK and mixed case.

use std::fmt;
use std::ops::Range;

use chrono::{DateTime, FixedOffset};

use crate::model::Summary;
use crate::textfmt::one_line;
use crate::transcript::{Sentence, TranscriptView};

/// Longest query accepted, in chars.
pub const MAX_QUERY_CHARS: usize = 200;
/// Terms past this many are ignored.
pub const MAX_TERMS: usize = 8;
/// Most results returned.
pub const MAX_RESULTS: usize = 50;
/// Chars of context a snippet shows on either side of the match.
pub const SNIPPET_RADIUS: usize = 40;

/// One recording as search sees it. Borrowed, so building the list for a
/// search costs nothing.
#[derive(Debug, Clone, Copy)]
pub struct SearchDoc<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub tags: &'a [String],
    /// Orders equal scores, newest first.
    pub created_at: DateTime<FixedOffset>,
    /// The finished summary, if any.
    pub summary: Option<&'a Summary>,
    /// The effective (corrected) transcript text, e.g.
    /// [`crate::transcript::TranscriptView::plain_text`]; "" for none.
    pub transcript: &'a str,
}

/// Where a recording matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MatchField {
    /// The title or a tag.
    Title,
    Summary,
    Transcript,
}

impl MatchField {
    /// Points a term scores when this is the best field it occurs in.
    pub fn weight(self) -> u32 {
        match self {
            MatchField::Title => 3,
            MatchField::Summary => 2,
            MatchField::Transcript => 1,
        }
    }

    /// The field's Chinese name, for "命中：标题、总结".
    pub fn label(self) -> &'static str {
        match self {
            MatchField::Title => "标题",
            MatchField::Summary => "总结",
            MatchField::Transcript => "转写",
        }
    }
}

/// A one-line window of text around a match, with "…" where it was cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    /// Byte ranges into `text` where a term occurs; sorted, not
    /// overlapping, each on char boundaries.
    pub highlights: Vec<Range<usize>>,
}

/// One found recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    pub score: u32,
    /// The fields any term matched, in the order title, summary, transcript.
    pub fields: Vec<MatchField>,
    /// Set when the summary matched.
    pub summary_snippet: Option<Snippet>,
    /// Set when the transcript matched.
    pub transcript_snippet: Option<Snippet>,
}

/// Why a query was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    QueryTooLong { max: usize },
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchError::QueryTooLong { max } => write!(f, "搜索内容最多 {max} 个字符"),
        }
    }
}

impl std::error::Error for SearchError {}

/// Splits a query on whitespace, dropping repeats ignoring case (the first
/// spelling stays), at most [`MAX_TERMS`].
pub fn terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let key = word.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(word.to_owned());
        if out.len() == MAX_TERMS {
            break;
        }
    }
    out
}

fn fold_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// Lower-cases char by char: the result has exactly as many chars as `s`.
pub fn fold(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

/// Whether `text` contains `term`, ignoring case. An empty term never
/// matches.
pub fn contains(text: &str, term: &str) -> bool {
    !term.is_empty() && fold(text).contains(&fold(term))
}

/// A summary's every part as one text: headings, paragraphs, key points,
/// conclusions, to-dos ("事项（负责人，截止）") and things to watch.
pub fn summary_text(summary: &Summary) -> String {
    let mut parts: Vec<String> = summary.headings.clone();
    parts.push(summary.summary.clone());
    parts.extend(summary.key_points.iter().cloned());
    parts.extend(summary.conclusions.iter().cloned());
    for a in &summary.action_items {
        let who: Vec<&str> = [a.owner.trim(), a.due.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if who.is_empty() {
            parts.push(a.task.clone());
        } else {
            parts.push(format!("{}（{}）", a.task, who.join("，")));
        }
    }
    parts.extend(summary.attention.iter().cloned());
    parts.join("\n")
}

/// Char index of the earliest occurrence of any (folded) term in `folded`,
/// with that term's length in chars.
fn earliest(folded: &str, folded_terms: &[String]) -> Option<(usize, usize)> {
    let (byte, term) = folded_terms
        .iter()
        .filter(|t| !t.is_empty())
        .filter_map(|t| folded.find(t.as_str()).map(|i| (i, t)))
        .min_by_key(|(i, _)| *i)?;
    Some((folded[..byte].chars().count(), term.chars().count()))
}

/// Byte ranges in `text` where any term occurs (ignoring case), merged.
pub fn highlights(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text
        .char_indices()
        .map(|(i, c)| (i, fold_char(c)))
        .collect();
    let byte_at = |ci: usize| chars.get(ci).map_or(text.len(), |(b, _)| *b);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for term in terms {
        let t: Vec<char> = term.chars().map(fold_char).collect();
        if t.is_empty() || t.len() > chars.len() {
            continue;
        }
        for start in 0..=chars.len() - t.len() {
            if chars[start..start + t.len()]
                .iter()
                .map(|(_, c)| *c)
                .eq(t.iter().copied())
            {
                ranges.push(byte_at(start)..byte_at(start + t.len()));
            }
        }
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// A window of `text` around the earliest occurrence of any term, `radius`
/// chars either side, on one line, with "…" where it was cut and every term
/// highlighted; `None` when no term occurs.
pub fn snippet(text: &str, terms: &[String], radius: usize) -> Option<Snippet> {
    let folded_terms: Vec<String> = terms.iter().map(|t| fold(t)).collect();
    snippet_folded(text, &fold(text), terms, &folded_terms, radius)
}

fn snippet_folded(
    text: &str,
    folded: &str,
    terms: &[String],
    folded_terms: &[String],
    radius: usize,
) -> Option<Snippet> {
    let (at, len) = earliest(folded, folded_terms)?;
    let total = text.chars().count();
    let start = at.saturating_sub(radius);
    let end = (at + len + radius).min(total);
    let window: String = text.chars().skip(start).take(end - start).collect();
    let mut out = one_line(&window);
    if start > 0 {
        out.insert(0, '…');
    }
    if end < total {
        out.push('…');
    }
    let highlights = highlights(&out, terms);
    Some(Snippet {
        text: out,
        highlights,
    })
}

/// Index of the sentence with the most terms, the first among equals.
pub fn best_sentence(view: &TranscriptView, terms: &[String]) -> Option<usize> {
    let count = |s: &Sentence| terms.iter().filter(|t| contains(&s.text, t)).count();
    view.sentences()
        .iter()
        .map(|s| (count(s), s.index))
        .filter(|(n, _)| *n > 0)
        .max_by_key(|(n, index)| (*n, std::cmp::Reverse(*index)))
        .map(|(_, index)| index)
}

/// Runs a keyword search. An empty (or blank) query finds nothing; a query
/// over [`MAX_QUERY_CHARS`] is refused.
pub fn search<'a, I>(query: &str, docs: I) -> Result<Vec<Hit>, SearchError>
where
    I: IntoIterator<Item = SearchDoc<'a>>,
{
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(SearchError::QueryTooLong {
            max: MAX_QUERY_CHARS,
        });
    }
    let terms = terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let folded_terms: Vec<String> = terms.iter().map(|t| fold(t)).collect();

    struct Found<'a> {
        doc: SearchDoc<'a>,
        score: u32,
        fields: Vec<MatchField>,
        summary: Option<String>,
    }
    let mut found: Vec<Found<'a>> = Vec::new();
    for doc in docs {
        let mut title = fold(doc.title);
        for tag in doc.tags {
            title.push('\n');
            title.push_str(&fold(tag));
        }
        let summary = doc.summary.map(summary_text);
        let folded_summary = summary.as_deref().map(fold).unwrap_or_default();
        let transcript = fold(doc.transcript);

        let mut score = 0;
        let mut hit = [false; 3];
        let all = folded_terms.iter().all(|term| {
            let mut best = 0;
            for (i, (field, text)) in [
                (MatchField::Title, &title),
                (MatchField::Summary, &folded_summary),
                (MatchField::Transcript, &transcript),
            ]
            .into_iter()
            .enumerate()
            {
                if text.contains(term.as_str()) {
                    hit[i] = true;
                    best = best.max(field.weight());
                }
            }
            score += best;
            best > 0
        });
        if !all {
            continue;
        }
        let fields = [
            MatchField::Title,
            MatchField::Summary,
            MatchField::Transcript,
        ]
        .into_iter()
        .zip(hit)
        .filter_map(|(f, h)| h.then_some(f))
        .collect();
        found.push(Found {
            doc,
            score,
            fields,
            summary,
        });
    }

    found.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.doc.created_at.cmp(&a.doc.created_at))
    });
    found.truncate(MAX_RESULTS);

    Ok(found
        .into_iter()
        .map(|f| {
            let summary_snippet = match &f.summary {
                Some(text) if f.fields.contains(&MatchField::Summary) => {
                    snippet_folded(text, &fold(text), &terms, &folded_terms, SNIPPET_RADIUS)
                }
                _ => None,
            };
            let transcript_snippet = if f.fields.contains(&MatchField::Transcript) {
                snippet_folded(
                    f.doc.transcript,
                    &fold(f.doc.transcript),
                    &terms,
                    &folded_terms,
                    SNIPPET_RADIUS,
                )
            } else {
                None
            };
            Hit {
                id: f.doc.id.to_owned(),
                score: f.score,
                fields: f.fields,
                summary_snippet,
                transcript_snippet,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ActionItem;
    use chrono::TimeZone;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|t| t.to_string()).collect()
    }

    fn day(d: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, d, 10, 0, 0)
            .unwrap()
    }

    // Go TestTerms.
    #[test]
    fn terms_split_dedupe_cap() {
        assert_eq!(
            terms("  预算  Q4\tq4 预算 \u{3000}设计 "),
            ["预算", "Q4", "设计"]
        );
        assert_eq!(terms("a b c d e f g h i j ").len(), MAX_TERMS);
        assert!(terms("   ").is_empty());
    }

    #[test]
    fn fold_keeps_char_count() {
        // U+0130 lower-cases to two chars; it is kept as is.
        let s = "İK\u{212A}Ab鲲";
        assert_eq!(fold(s).chars().count(), s.chars().count());
        assert!(contains("DeepSeek 接入", "deepseek"));
        assert!(!contains("abc", ""));
    }

    // Go TestSnippet.
    #[test]
    fn snippet_window() {
        let text = "第一行很长很长的开场白。\n后来讨论了 DeepSeek 的接入方案，以及预算。";
        let got = snippet(text, &s(&["预算", "deepseek"]), 4).unwrap();
        assert_eq!(got.text, "…讨论了 DeepSeek 的接入…");
        assert_eq!(&got.text[got.highlights[0].clone()], "DeepSeek");
        assert_eq!(got.highlights.len(), 1);
        let got = snippet("预算", &s(&["预算"]), 10).unwrap();
        assert_eq!(got.text, "预算");
        assert_eq!(got.highlights, vec![0.."预算".len()]);
        assert_eq!(snippet("abc", &s(&["x"]), 10), None);
    }

    #[test]
    fn highlights_every_term_and_merge() {
        let text = "GPU 预算，gpu 预算表";
        let hl = highlights(text, &s(&["预算", "gpu", "预算表"]));
        let parts: Vec<&str> = hl.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(parts, ["GPU", "预算", "gpu", "预算表"]);
        // Overlapping matches merge.
        let hl = highlights("aaa", &s(&["aa"]));
        assert_eq!(hl, vec![0..3]);
        // Folding a multi-byte uppercase char keeps byte ranges on the original.
        let text = "x\u{212A}elvin";
        let hl = highlights(text, &s(&["kelvin"]));
        assert_eq!(&text[hl[0].clone()], "\u{212A}elvin");
    }

    struct Rec {
        id: &'static str,
        title: &'static str,
        tags: Vec<String>,
        created: u32,
        summary: Option<Summary>,
        transcript: String,
    }

    impl Rec {
        fn doc(&self) -> SearchDoc<'_> {
            SearchDoc {
                id: self.id,
                title: self.title,
                tags: &self.tags,
                created_at: day(self.created),
                summary: self.summary.as_ref(),
                transcript: &self.transcript,
            }
        }
    }

    /// Go server seedSearch: 1 with only a transcript, 2 summarized, 3 bare.
    fn seed() -> Vec<Rec> {
        vec![
            Rec {
                id: "3",
                title: "随手录",
                tags: vec![],
                created: 3,
                summary: None,
                transcript: String::new(),
            },
            Rec {
                id: "2",
                title: "DeepSeek 接入评审",
                tags: s(&["工作", "鲲穹 项目"]),
                created: 2,
                summary: Some(Summary {
                    title: "DeepSeek 接入评审".into(),
                    summary: "评审了 DeepSeek 的接入方案。".into(),
                    key_points: s(&["预算可控"]),
                    action_items: vec![ActionItem {
                        task: "写采购单".into(),
                        owner: "你".into(),
                        due: "周五".into(),
                        mine: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                }),
                transcript: "接入 deepseek 之后，总结质量不错。".into(),
            },
            Rec {
                id: "1",
                title: "周一例会",
                tags: vec![],
                created: 1,
                summary: None,
                transcript: "今天聊了预算，还有 GPU 的采购，50% 的折扣。".into(),
            },
        ]
    }

    fn run(recs: &[Rec], q: &str) -> Vec<Hit> {
        search(q, recs.iter().map(Rec::doc)).unwrap()
    }

    fn ids(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|h| h.id.as_str()).collect()
    }

    // Go TestKeywordSearch.
    #[test]
    fn keyword_search() {
        let recs = seed();
        // "预算": a key point of 2 (summary) beats the transcript of 1.
        let got = run(&recs, "预算");
        assert_eq!(ids(&got), ["2", "1"]);
        assert_eq!(got[0].fields, [MatchField::Summary]);
        assert!(got[0].summary_snippet.is_some() && got[0].transcript_snippet.is_none());
        assert_eq!(got[1].fields, [MatchField::Transcript]);
        let sn = got[1].transcript_snippet.as_ref().unwrap();
        assert!(sn.text.contains("预算"));
        assert_eq!(&sn.text[sn.highlights[0].clone()], "预算");
        // Case is ignored; title outweighs; snippets for each field that matched.
        let got = run(&recs, "DEEPSEEK");
        assert_eq!(ids(&got), ["2"]);
        assert_eq!(
            got[0].fields,
            [
                MatchField::Title,
                MatchField::Summary,
                MatchField::Transcript
            ]
        );
        assert_eq!(got[0].score, 3);
        let sn = got[0].transcript_snippet.as_ref().unwrap();
        assert!(sn.text.contains("deepseek"));
        assert_eq!(&sn.text[sn.highlights[0].clone()], "deepseek");
        // Every term must match (anywhere); action items are searched too.
        assert_eq!(ids(&run(&recs, "采购单 评审")), ["2"]);
        assert!(run(&recs, "预算 不存在的词").is_empty());
        // Wildcards are plain text; a blank query finds nothing.
        assert_eq!(ids(&run(&recs, "50%")), ["1"]);
        assert!(run(&recs, "_").is_empty());
        assert!(run(&recs, "   ").is_empty());
        assert!(run(&recs, "").is_empty());
        let long: String = std::iter::repeat_n('长', 201).collect();
        assert_eq!(
            search(&long, recs.iter().map(Rec::doc)),
            Err(SearchError::QueryTooLong { max: 200 })
        );
        let max: String = std::iter::repeat_n('长', 200).collect();
        assert!(search(&max, recs.iter().map(Rec::doc)).is_ok());
        // Tags count as the title (Go TestTagsAndListFilters).
        let got = run(&recs, "鲲穹 项目");
        assert_eq!(ids(&got), ["2"]);
        assert_eq!(got[0].fields, [MatchField::Title]);
        assert_eq!(got[0].score, 6);
    }

    // Go search.TestMatch, through search().
    #[test]
    fn best_field_scores() {
        let recs = vec![Rec {
            id: "a",
            title: "Q4 预算会",
            tags: vec![],
            created: 1,
            summary: Some(Summary {
                summary: "用 DeepSeek 做总结".into(),
                ..Default::default()
            }),
            transcript: "预算".into(),
        }];
        let got = run(&recs, "预算 deepseek");
        assert_eq!(got[0].score, 3 + 2);
        assert_eq!(
            got[0].fields,
            [
                MatchField::Title,
                MatchField::Summary,
                MatchField::Transcript
            ]
        );
        let only_transcript = vec![Rec {
            id: "b",
            title: "",
            tags: vec![],
            created: 1,
            summary: None,
            transcript: "预算 DeepSeek".into(),
        }];
        let got = run(&only_transcript, "预算 deepseek");
        assert_eq!(got[0].score, 2);
        assert_eq!(got[0].fields, [MatchField::Transcript]);
    }

    // Spec scenario: a title hit ranks above a transcript-only hit, ties go
    // to the newest.
    #[test]
    fn ordering() {
        let rec = |id, title, created, transcript: &str| Rec {
            id,
            title,
            tags: vec![],
            created,
            summary: None,
            transcript: transcript.into(),
        };
        let recs = vec![
            rec("old-transcript", "x", 1, "预算"),
            rec("new-transcript", "y", 5, "预算"),
            rec("title", "预算评审", 2, ""),
        ];
        assert_eq!(
            ids(&run(&recs, "预算")),
            ["title", "new-transcript", "old-transcript"]
        );
    }

    #[test]
    fn best_sentence_has_the_most_terms() {
        let utts = ["预算", "GPU 的预算", "gpu 预算表", "别的"].map(|t| crate::Utterance {
            text: t.into(),
            ..Default::default()
        });
        let overrides = [(1, "改过".to_string())].into();
        let view = |o| TranscriptView::new(&utts, &Default::default(), o);
        let plain = Default::default();
        assert_eq!(best_sentence(&view(&plain), &s(&["预算"])), Some(0));
        assert_eq!(best_sentence(&view(&plain), &s(&["预算", "GPU"])), Some(1));
        assert_eq!(
            best_sentence(&view(&overrides), &s(&["预算", "GPU"])),
            Some(2)
        );
        assert_eq!(best_sentence(&view(&plain), &s(&["没有"])), None);
    }

    #[test]
    fn at_most_fifty() {
        let recs: Vec<Rec> = (1..=60)
            .map(|i| Rec {
                id: "r",
                title: "周会",
                tags: vec![],
                created: i % 28 + 1,
                summary: None,
                transcript: String::new(),
            })
            .collect();
        assert_eq!(run(&recs, "周会").len(), MAX_RESULTS);
    }

    // Spec scenario: the transcript snippet around 鲲穹 highlights it.
    #[test]
    fn cjk_snippet_highlight() {
        let text = format!("{}我们用鲲穹平台做部署{}", "前".repeat(60), "后".repeat(60));
        let recs = vec![Rec {
            id: "a",
            title: "t",
            tags: vec![],
            created: 1,
            summary: None,
            transcript: text,
        }];
        let got = run(&recs, "鲲穹");
        let sn = got[0].transcript_snippet.as_ref().unwrap();
        assert!(sn.text.starts_with('…') && sn.text.ends_with('…'));
        assert_eq!(sn.text.chars().count(), 1 + 40 + 2 + 40 + 1);
        assert_eq!(sn.highlights.len(), 1);
        assert_eq!(&sn.text[sn.highlights[0].clone()], "鲲穹");
    }

    #[test]
    fn summary_text_flattens_every_part() {
        let s = Summary {
            summary: "正文".into(),
            key_points: s(&["要点"]),
            conclusions: s(&["结论"]),
            action_items: vec![
                ActionItem {
                    task: "甲".into(),
                    owner: "老张".into(),
                    due: " 周五 ".into(),
                    mine: false,
                    ..Default::default()
                },
                ActionItem {
                    task: "乙".into(),
                    ..Default::default()
                },
            ],
            attention: s(&["关注"]),
            ..Default::default()
        };
        assert_eq!(
            summary_text(&s),
            "正文\n要点\n结论\n甲（老张，周五）\n乙\n关注"
        );
    }
}
