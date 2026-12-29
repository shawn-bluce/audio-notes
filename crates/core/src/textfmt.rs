//! Small pieces of Chinese text written the same way everywhere (the
//! summary input, the Markdown export, the transcript view): a timestamp
//! with its weekday, a clock position, a length in minutes, a field kept on
//! one line.
//!
//! Date functions take any `DateTime<Tz>` and format it in *its own* zone;
//! callers convert to local time first (`dt.with_timezone(&chrono::Local)`).

use std::fmt::Display;

use chrono::{DateTime, Datelike, TimeZone};

const WEEKDAYS: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];

/// `t` to the minute: "2026-11-02 15:30".
pub fn date_time<Tz: TimeZone>(t: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    t.format("%Y-%m-%d %H:%M").to_string()
}

/// `t`'s weekday in Chinese ("星期一"), so a reader (or the model) can turn
/// "下周一" into a date.
pub fn weekday<Tz: TimeZone>(t: &DateTime<Tz>) -> &'static str {
    WEEKDAYS[t.weekday().num_days_from_sunday() as usize]
}

/// "2026-11-02 15:30（星期一）".
pub fn date_time_with_weekday<Tz: TimeZone>(t: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    format!("{}（{}）", date_time(t), weekday(t))
}

/// A position or length in a recording: "m:ss", or "h:mm:ss" from an hour
/// on. Negative values count as 0.
pub fn clock(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The position written by [`clock`] ("m:ss" or "h:mm:ss", brackets and
/// spaces around it ignored), in ms.
pub fn parse_clock(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s
        .trim_matches(|c: char| c.is_whitespace() || "[]【】".contains(c))
        .split(':')
        .collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut total = 0i64;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: i64 = p.parse().ok()?;
        if i > 0 && n >= 60 {
            return None;
        }
        total = total * 60 + n;
    }
    Some(total * 1000)
}

/// A length rounded to the nearest minute.
pub fn minutes(ms: i64) -> i64 {
    (ms + 30_000) / 60_000
}

/// Collapses every run of whitespace, line breaks included, to one space and
/// trims the ends, so a field cannot break a line-based layout.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, Utc};

    #[test]
    fn parses_clocks() {
        assert_eq!(parse_clock("2:01"), Some(121_000));
        assert_eq!(parse_clock(" [0:00] "), Some(0));
        assert_eq!(parse_clock("1:02:03"), Some(3_723_000));
        assert_eq!(parse_clock("75:10"), Some(4_510_000));
        for bad in [
            "", "12", "2:75", "a:10", "1:2:3:4", "-1:00", "2:", "约 2:01",
        ] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
        for ms in [0, 61_000, 3_600_000, 7_384_000] {
            assert_eq!(parse_clock(&clock(ms)), Some(ms));
        }
    }

    // Ported from Go textfmt_test.go.
    #[test]
    fn textfmt() {
        let at = Utc.with_ymd_and_hms(2026, 11, 2, 15, 30, 59).unwrap();
        assert_eq!(
            format!("{} {}", date_time(&at), weekday(&at)),
            "2026-11-02 15:30 星期一"
        );
        assert_eq!(date_time_with_weekday(&at), "2026-11-02 15:30（星期一）");
        for (ms, want) in [
            (0, "0:00"),
            (61_999, "1:01"),
            (3_600_000, "1:00:00"),
            (3_725_000, "1:02:05"),
        ] {
            assert_eq!(clock(ms), want, "clock({ms})");
        }
        for (ms, want) in [(29_999, 0), (30_000, 1), (89_999, 1), (90_000, 2)] {
            assert_eq!(minutes(ms), want, "minutes({ms})");
        }
        assert_eq!(one_line("  a\n\tb  c "), "a b c");
    }

    #[test]
    fn formats_in_the_datetimes_own_zone() {
        // 2026-11-01 23:30 UTC is already Monday 07:30 in UTC+8.
        let utc = Utc.with_ymd_and_hms(2026, 11, 1, 23, 30, 0).unwrap();
        let cst = utc.with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap());
        assert_eq!(date_time_with_weekday(&utc), "2026-11-01 23:30（星期日）");
        assert_eq!(date_time_with_weekday(&cst), "2026-11-02 07:30（星期一）");
    }

    #[test]
    fn clock_edges() {
        assert_eq!(clock(-5), "0:00");
        assert_eq!(clock(59_999), "0:59");
        assert_eq!(clock(600_000), "10:00");
        assert_eq!(clock(3_599_999), "59:59");
        assert_eq!(clock(36_000_000), "10:00:00");
    }
}
