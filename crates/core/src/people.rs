//! The people who take part in recordings: those the user added, and everyone
//! a speaker was named after. A person is their name: the same name, whatever
//! its case, is the same person.

use std::collections::{HashMap, HashSet};

use pinyin::ToPinyinMulti;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    /// In how many recordings.
    pub recordings: usize,
    /// Added by hand.
    pub listed: bool,
}

/// What makes two names the same person.
pub fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Everyone, those in most recordings first, otherwise in the order of
/// `listed`. `used` has the names in each recording. A name is spelled as in
/// `listed`, or else as it was first found.
pub fn people<'a, N>(listed: &'a [String], used: impl IntoIterator<Item = N>) -> Vec<Person>
where
    N: IntoIterator<Item = &'a str>,
{
    let mut all: Vec<Person> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut add = |name: &str, listed, recordings| {
        let key = key(name);
        if key.is_empty() {
            return;
        }
        let i = *at.entry(key).or_insert_with(|| {
            all.push(Person {
                name: name.trim().to_owned(),
                recordings: 0,
                listed,
            });
            all.len() - 1
        });
        all[i].recordings += recordings;
    };
    for name in listed {
        add(name, true, 0);
    }
    for names in used {
        let mut here = HashSet::new();
        for name in names {
            if here.insert(key(name)) {
                add(name, false, 1);
            }
        }
    }
    all.sort_by_key(|p| std::cmp::Reverse(p.recordings));
    all
}

/// How well a name answers a search; the lowest is best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    Exact,
    /// The name starts with the text.
    Start,
    /// The text is somewhere in the name.
    Inside,
    /// Only the pinyin fits, from the start of the name.
    SoundStart,
    SoundInside,
}

impl Match {
    pub fn is_literal(self) -> bool {
        self <= Match::Inside
    }
}

/// Matches a name by its characters or their pinyin, in full or only the
/// first letters: "老张" is found by "张", "laozhang", "lz" and "lzhang".
pub fn find(name: &str, query: &str) -> Option<Match> {
    let (name, query) = (key(name), key(query));
    if name == query {
        return Some(Match::Exact);
    }
    match name.find(&query) {
        Some(0) => return Some(Match::Start),
        Some(_) => return Some(Match::Inside),
        None => {}
    }
    let query: String = query.chars().filter(|c| !c.is_whitespace()).collect();
    let chars: Vec<char> = name.chars().filter(|c| !c.is_whitespace()).collect();
    (0..chars.len())
        .find(|i| sounds_like(&chars[*i..], &query))
        .map(|i| {
            if i == 0 {
                Match::SoundStart
            } else {
                Match::SoundInside
            }
        })
}

fn sounds_like(chars: &[char], query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let Some((&c, rest)) = chars.split_first() else {
        return false;
    };
    // The character itself, for "老z".
    if let Some(query) = query.strip_prefix(c)
        && sounds_like(rest, query)
    {
        return true;
    }
    let Some(readings) = c.to_pinyin_multi() else {
        return false;
    };
    readings.into_iter().any(|p| {
        // 吕 is typed "lv".
        let sound = p.plain().replace('ü', "v");
        let first = sound.chars().next();
        sound.starts_with(query)
            || query
                .strip_prefix(sound.as_str())
                .is_some_and(|query| sounds_like(rest, query))
            || first
                .and_then(|first| query.strip_prefix(first))
                .is_some_and(|query| sounds_like(rest, query))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_name_is_the_same_person() {
        let listed = ["小李".to_string(), "Fox".into(), "新人".into()];
        let got = people(
            &listed,
            [vec!["老张", "fox"], vec!["老张", " 老张 ", "FOX"]],
        );
        let got: Vec<_> = got
            .iter()
            .map(|p| (p.name.as_str(), p.recordings, p.listed))
            .collect();
        assert_eq!(
            got,
            [
                ("Fox", 2, true),
                ("老张", 2, false),
                ("小李", 0, true),
                ("新人", 0, true)
            ]
        );
    }

    #[test]
    fn found_by_characters_and_pinyin() {
        assert_eq!(find("老张", " 老张 "), Some(Match::Exact));
        assert_eq!(find("Fox Li", "fox"), Some(Match::Start));
        assert_eq!(find("老张", "张"), Some(Match::Inside));
        for q in [
            "l",
            "lz",
            "lao",
            "laoz",
            "laozhang",
            "lzhang",
            "老z",
            "lao zhang",
        ] {
            assert_eq!(find("老张", q), Some(Match::SoundStart), "{q}");
        }
        assert_eq!(find("老张", "zhang"), Some(Match::SoundInside));
        // Both readings of a surname.
        assert!(find("曾敏", "zengmin").is_some() && find("单洁", "shanj").is_some());
        assert!(find("吕布", "lvbu").is_some());
        assert_eq!(find("Fox 李", "foxl"), Some(Match::SoundStart));
        for q in ["zl", "laozhangs", "x", "李"] {
            assert_eq!(find("老张", q), None, "{q}");
        }
        assert_eq!(find("老张", ""), Some(Match::Start));
    }
}
