//! Natural-language dates for the `@` popup: words such as `tomorrow`,
//! `friday` or `in 2 weeks` and the day each one means.
//!
//! [`parse`] reads a whole typed date for the task form: those words, `next
//! monday`, `in five days` and `Dec 21`.
//!
//! Pure functions of the query and today's date, so they are tested here
//! without a UI. A weekday means its next occurrence, never today.

use chrono::{Datelike, Duration, Months, NaiveDate, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    pub label: String,
    pub date: NaiveDate,
}

const WEEKDAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
];

/// The phrases that begin with `query`, then a counted one such as `in 3 days`
/// when the query is one. An empty query lists the common ones.
pub fn suggest(query: &str, today: NaiveDate) -> Vec<Phrase> {
    let query = query.trim().to_lowercase();
    let mut all = vec![
        Phrase { label: "today".into(), date: today },
        Phrase { label: "tomorrow".into(), date: today + Duration::days(1) },
        Phrase { label: "yesterday".into(), date: today - Duration::days(1) },
        Phrase { label: "next week".into(), date: today + Duration::days(7) },
    ];
    if let Some(date) = today.checked_add_months(Months::new(1)) {
        all.push(Phrase { label: "next month".into(), date });
    }
    let mut days: Vec<Phrase> = WEEKDAYS
        .iter()
        .map(|(name, weekday)| {
            let ahead = (weekday.num_days_from_monday() + 6 - today.weekday().num_days_from_monday()) % 7 + 1;
            Phrase { label: (*name).to_owned(), date: today + Duration::days(i64::from(ahead)) }
        })
        .collect();
    days.sort_by_key(|p| p.date);
    all.extend(days);

    let mut found: Vec<Phrase> = all.into_iter().filter(|p| p.label.starts_with(&query)).collect();
    found.extend(counted(&query, today));
    found
}

/// The day a typed phrase means, or `None` when it is not a date. Accepts
/// `YYYY-MM-DD`, the words of [`suggest`] (`today`, `tomorrow`, `friday`,
/// `next monday`, `next week`), counts (`in 5 days`, `in five days`, `2w`) and
/// a month with a day (`Dec 21`, `21 December`, `dec 21st 2027`). A month and
/// day without a year mean their next occurrence, today included.
pub fn parse(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    let lower = text.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }
    if let Ok(date) = NaiveDate::parse_from_str(&lower, "%Y-%m-%d") {
        return Some(date);
    }
    let words: Vec<&str> = lower.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
    let words: Vec<&str> = match words.as_slice() {
        ["next" | "this" | "on", rest @ ..] if !rest.is_empty() && !matches!(rest, ["week"] | ["month"]) => rest.to_vec(),
        _ => words,
    };
    let phrase = words.join(" ");
    match phrase.as_str() {
        "today" | "tod" => return Some(today),
        "tomorrow" | "tmrw" | "tom" => return Some(today + Duration::days(1)),
        "yesterday" => return Some(today - Duration::days(1)),
        "next week" => return Some(today + Duration::days(7)),
        "next month" => return today.checked_add_months(Months::new(1)),
        _ => {}
    }
    if let [word] = words.as_slice() {
        // Whole names or three-letter forms, so `mon` and `thu` work but `m` does not.
        if let Some((_, weekday)) = WEEKDAYS.iter().find(|(name, _)| word.len() >= 3 && name.starts_with(word)) {
            let ahead = (weekday.num_days_from_monday() + 6 - today.weekday().num_days_from_monday()) % 7 + 1;
            return Some(today + Duration::days(i64::from(ahead)));
        }
    }
    if let Some(date) = counted_words(&words, today) {
        return Some(date);
    }
    month_day(&words, today)
}

const NUMBER_WORDS: [&str; 13] =
    ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];

/// A count such as `in five days` or `a week`; digits are left to [`counted`].
fn counted_words(words: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    let words = match words {
        ["in", rest @ ..] => rest,
        other => other,
    };
    let [count, unit] = words else {
        return counted(&words.join(""), today).map(|p| p.date);
    };
    let n = match *count {
        "a" | "an" => 1,
        word => match word.parse() {
            Ok(n) => n,
            Err(_) => NUMBER_WORDS.iter().position(|w| *w == word)? as u32,
        },
    };
    counted(&format!("{n} {unit}"), today).map(|p| p.date)
}

const MONTHS: [&str; 12] =
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month_number(word: &str) -> Option<u32> {
    let word = if word == "sept" { "sep" } else { word };
    if word.len() < 3 {
        return None;
    }
    MONTHS.iter().position(|m| m.starts_with(word)).map(|i| i as u32 + 1)
}

/// A day of the month, with an ordinal suffix allowed (`21st`).
fn day_number(word: &str) -> Option<u32> {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[digits.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    digits.parse().ok().filter(|d| (1..=31).contains(d))
}

fn month_day(words: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    let (month, day, year) = match words {
        [a, b] | [a, b, _] => {
            let (month, day) = match (month_number(a), day_number(b)) {
                (Some(m), Some(d)) => (m, d),
                _ => (month_number(b)?, day_number(a)?),
            };
            let year = match words.get(2) {
                Some(y) => Some(y.parse::<i32>().ok().filter(|y| (1900..=9999).contains(y))?),
                None => None,
            };
            (month, day, year)
        }
        _ => return None,
    };
    if let Some(year) = year {
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    // A date that has passed this year means next year. Feb 29 looks ahead
    // to the next leap year.
    (today.year()..today.year() + 9).find_map(|y| NaiveDate::from_ymd_opt(y, month, day).filter(|d| *d >= today))
}

/// `in 3 days`, `2w`, `in 1 month`: a number and the start of a unit.
fn counted(query: &str, today: NaiveDate) -> Option<Phrase> {
    let rest = query.strip_prefix("in ").unwrap_or(query).trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let n: u32 = rest[..digits].parse().ok().filter(|n| (1..=3650).contains(n))?;
    let unit = rest[digits..].trim();
    if unit.is_empty() {
        return None;
    }
    let (singular, plural) = ["day", "week", "month"]
        .iter()
        .map(|s| (*s, format!("{s}s")))
        .find(|(_, plural)| plural.starts_with(unit))?;
    let date = match singular {
        "day" => today.checked_add_signed(Duration::days(i64::from(n)))?,
        "week" => today.checked_add_signed(Duration::weeks(i64::from(n)))?,
        _ => today.checked_add_months(Months::new(n))?,
    };
    let name = if n == 1 { singular.to_owned() } else { plural };
    Some(Phrase { label: format!("in {n} {name}"), date })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A Tuesday.
    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 24).unwrap()
    }

    fn first(query: &str) -> Option<(String, String)> {
        suggest(query, today()).into_iter().next().map(|p| (p.label, p.date.to_string()))
    }

    #[test]
    fn common_words_and_weekdays_are_found_by_prefix() {
        assert_eq!(first(""), Some(("today".into(), "2026-11-24".into())));
        assert_eq!(first("tom"), Some(("tomorrow".into(), "2026-11-25".into())));
        assert_eq!(first("next w"), Some(("next week".into(), "2026-12-01".into())));
        assert_eq!(first("fri"), Some(("friday".into(), "2026-11-27".into())));
        assert_eq!(first("tuesday"), Some(("tuesday".into(), "2026-12-01".into())), "a weekday is never today");
        assert_eq!(first("zzz"), None);
    }

    #[test]
    fn counted_dates_take_days_weeks_and_months() {
        assert_eq!(first("in 3 days"), Some(("in 3 days".into(), "2026-11-27".into())));
        assert_eq!(first("2w"), Some(("in 2 weeks".into(), "2026-12-08".into())));
        assert_eq!(first("in 1 mo"), Some(("in 1 month".into(), "2026-12-24".into())));
        assert_eq!(first("in 3"), None, "a number alone is not a date");
    }

    #[test]
    fn typed_dates_read_words_counts_and_month_days() {
        let read = |text: &str| parse(text, today()).map(|d| d.to_string());
        assert_eq!(read("2026-12-31"), Some("2026-12-31".into()));
        assert_eq!(read(" Tomorrow "), Some("2026-11-25".into()));
        assert_eq!(read("next monday"), Some("2026-11-30".into()));
        assert_eq!(read("this friday"), Some("2026-11-27".into()));
        assert_eq!(read("thu"), Some("2026-11-26".into()));
        assert_eq!(read("next week"), Some("2026-12-01".into()));
        assert_eq!(read("in five days"), Some("2026-11-29".into()));
        assert_eq!(read("in a week"), Some("2026-12-01".into()));
        assert_eq!(read("5 days"), Some("2026-11-29".into()));
        assert_eq!(read("2w"), Some("2026-12-08".into()));
        assert_eq!(read("Dec 21"), Some("2026-12-21".into()));
        assert_eq!(read("21 December"), Some("2026-12-21".into()));
        assert_eq!(read("dec 21st, 2027"), Some("2027-12-21".into()));
        assert_eq!(read("Nov 24"), Some("2026-11-24".into()), "today counts");
        assert_eq!(read("Nov 20"), Some("2027-11-20".into()), "a passed day means next year");
        assert_eq!(read("feb 30"), None);
        assert_eq!(read("m"), None);
        assert_eq!(read("soon"), None);
        assert_eq!(read(""), None);
    }
}
