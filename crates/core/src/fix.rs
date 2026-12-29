//! Hotwords the ASR (and then the summary) wrote with the wrong characters:
//! finding them by sound, and replacing them.
//!
//! [`Suggester`] marks text that sounds exactly like a hotword (tones
//! ignored) but is written differently. It only suggests. What the user
//! accepted is kept as [`Fixes`] and applied when a recording is read, so the
//! recognized text itself never changes and undoing is removing the entry.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use pinyin::ToPinyin;

/// Wrong text -> right text, applied everywhere in one recording.
pub type Fixes = BTreeMap<String, String>;

/// Shorter words sound like too many others; longer ones are not names.
const WORD_CHARS: std::ops::RangeInclusive<usize> = 2..=8;

/// Replaces every occurrence of a wrong text. At each position the longest
/// one wins, and replaced text is not looked at again.
pub fn apply(text: &str, fixes: &Fixes) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let hit = fixes
            .iter()
            .filter(|(wrong, _)| !wrong.is_empty() && rest.starts_with(wrong.as_str()))
            .max_by_key(|(wrong, _)| wrong.len());
        if let Some((wrong, right)) = hit {
            out.push_str(right);
            rest = &rest[wrong.len()..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

struct Word {
    text: String,
    /// Toneless pinyin of every character.
    sound: Vec<&'static str>,
}

/// Finds text that sounds like a hotword.
#[derive(Default)]
pub struct Suggester {
    /// Hotwords written only in Chinese characters, by their first syllable;
    /// longest first.
    by_first: HashMap<&'static str, Vec<Word>>,
    /// All hotwords by their first character, to leave right ones alone.
    by_char: HashMap<char, Vec<String>>,
}

fn sound(c: char) -> Option<&'static str> {
    c.to_pinyin().map(|p| p.plain())
}

impl Suggester {
    pub fn new(hotwords: &[String]) -> Suggester {
        let mut s = Suggester::default();
        for text in hotwords {
            let Some(first) = text.chars().next() else {
                continue;
            };
            s.by_char.entry(first).or_default().push(text.clone());
            let Some(sound) = text.chars().map(sound).collect::<Option<Vec<_>>>() else {
                continue;
            };
            if WORD_CHARS.contains(&sound.len()) {
                let text = text.clone();
                s.by_first
                    .entry(sound[0])
                    .or_default()
                    .push(Word { text, sound });
            }
        }
        for words in s.by_first.values_mut() {
            words.sort_by_key(|w| std::cmp::Reverse(w.sound.len()));
        }
        s
    }

    /// Byte ranges of `text` that probably should be a hotword, with that
    /// hotword; in order, not overlapping.
    pub fn find(&self, text: &str) -> Vec<(Range<usize>, &str)> {
        let mut out = Vec::new();
        if self.by_first.is_empty() {
            return out;
        }
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let end_of = |i: usize| chars.get(i).map_or(text.len(), |c| c.0);
        let mut i = 0;
        while i < chars.len() {
            let (at, c) = chars[i];
            let rest = &text[at..];
            // A hotword written right.
            let right = self
                .by_char
                .get(&c)
                .into_iter()
                .flatten()
                .filter(|w| rest.starts_with(w.as_str()))
                .map(|w| w.chars().count())
                .max();
            if let Some(n) = right {
                i += n;
                continue;
            }
            let word = sound(c)
                .and_then(|s| self.by_first.get(s))
                .into_iter()
                .flatten()
                .find(|w| {
                    i + w.sound.len() <= chars.len()
                        && w.sound
                            .iter()
                            .zip(&chars[i..])
                            .all(|(s, (_, c))| sound(*c) == Some(s))
                });
            match word {
                Some(w) => {
                    let next = i + w.sound.len();
                    out.push((at..end_of(next), w.text.as_str()));
                    i = next;
                }
                None => i += 1,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggester(words: &[&str]) -> Suggester {
        Suggester::new(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    fn found(words: &[&str], text: &str) -> Vec<(String, String)> {
        suggester(words)
            .find(text)
            .into_iter()
            .map(|(r, w)| (text[r].to_string(), w.to_string()))
            .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn finds_words_that_sound_the_same() {
        assert_eq!(
            found(
                &["祁砚", "鲲穹"],
                "祁燕说昆穹项目要延期，祁砚同意，昆穹继续。"
            ),
            [
                pair("祁燕", "祁砚"),
                pair("昆穹", "鲲穹"),
                pair("昆穹", "鲲穹")
            ]
        );
    }

    #[test]
    fn leaves_right_and_other_text_alone() {
        assert!(found(&["祁砚"], "祁砚和齐心。Qi yan").is_empty());
        // "栖梧" is a hotword too, so it is not a wrong "七五".
        assert!(found(&["七五", "栖梧"], "栖梧").is_empty());
        // One character, not only Chinese, or no hotwords.
        assert!(found(&["燕"], "砚").is_empty());
        assert!(found(&["Fox端"], "Fox段").is_empty());
        assert!(found(&[], "祁燕").is_empty());
        assert!(found(&["祁砚"], "").is_empty());
        assert!(found(&["祁砚"], "祁").is_empty());
    }

    #[test]
    fn longest_word_wins() {
        assert_eq!(
            found(&["祁砚", "祁砚项目"], "祁燕项目"),
            [pair("祁燕项目", "祁砚项目")]
        );
    }

    #[test]
    fn applies_and_undoes() {
        let mut fixes = Fixes::new();
        assert_eq!(apply("祁燕好", &fixes), "祁燕好");
        fixes.insert("祁燕".into(), "祁砚".into());
        fixes.insert("祁燕项目".into(), "祁砚专项".into());
        assert_eq!(apply("祁燕和祁燕项目", &fixes), "祁砚和祁砚专项");
        // No chain reaction.
        fixes.insert("祁砚".into(), "错".into());
        assert_eq!(apply("祁燕", &fixes), "祁砚");
    }
}
