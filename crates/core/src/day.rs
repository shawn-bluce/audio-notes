//! Dates the way a person says them, relative to today: "今天", "12 月 23
//! 日", and the headings of a list grouped by date.

use chrono::{Datelike, NaiveDate, TimeDelta};

/// "今天", "昨天", "12 月 23 日", or with the year when it is another one.
pub fn day(date: NaiveDate, today: NaiveDate) -> String {
    let (m, d) = (date.month(), date.day());
    if date == today {
        "今天".into()
    } else if Some(date) == today.pred_opt() {
        "昨天".into()
    } else if date.year() == today.year() {
        format!("{m} 月 {d} 日")
    } else {
        format!("{} 年 {m} 月 {d} 日", date.year())
    }
}

/// The heading `date` belongs under in a list sorted by date. Weeks start on
/// Monday. A date in the future (another Mac's clock) counts as today.
pub fn group(date: NaiveDate, today: NaiveDate) -> String {
    let monday = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
    if date >= today {
        "今天".into()
    } else if Some(date) == today.pred_opt() {
        "昨天".into()
    } else if date >= monday {
        "本周".into()
    } else if date >= monday - TimeDelta::days(7) {
        "上周".into()
    } else if (date.year(), date.month()) == (today.year(), today.month()) {
        format!("{} 月早些时候", date.month())
    } else if date.year() == today.year() {
        format!("{} 月", date.month())
    } else {
        format!("{} 年 {} 月", date.year(), date.month())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn days() {
        let today = d(2027, 1, 1);
        assert_eq!(day(today, today), "今天");
        assert_eq!(day(d(2026, 12, 31), today), "昨天");
        assert_eq!(day(d(2026, 12, 30), today), "2026 年 12 月 30 日");
        assert_eq!(day(d(2027, 3, 5), today), "3 月 5 日");
    }

    #[test]
    fn groups() {
        // A Wednesday.
        let today = d(2026, 12, 30);
        for (date, want) in [
            (d(2026, 12, 31), "今天"),
            (d(2026, 12, 30), "今天"),
            (d(2026, 12, 29), "昨天"),
            (d(2026, 12, 28), "本周"),
            (d(2026, 12, 27), "上周"),
            (d(2026, 12, 21), "上周"),
            (d(2026, 12, 20), "12 月早些时候"),
            (d(2026, 11, 30), "11 月"),
            (d(2025, 12, 30), "2025 年 12 月"),
        ] {
            assert_eq!(group(date, today), want, "{date}");
        }
        // On a Monday, yesterday is still yesterday.
        assert_eq!(group(d(2026, 12, 27), d(2026, 12, 28)), "昨天");
    }
}
