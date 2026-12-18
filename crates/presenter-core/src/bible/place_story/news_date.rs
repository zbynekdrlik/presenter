//! #1089: a news item's date as a Slovak reader reads it. The web search's
//! pages write dates their own way ("March 1, 2026", "2025-10-29",
//! "29.10.2025"); the sheet showed them as written, side by side (live on SNV,
//! 18.12.2026). A date not understood stays as written.

use super::tidy;

/// The Slovak month names (nominative), January first.
const SLOVAK_MONTHS: [&str; 12] = [
    "január",
    "február",
    "marec",
    "apríl",
    "máj",
    "jún",
    "júl",
    "august",
    "september",
    "október",
    "november",
    "december",
];

/// The English month names a page may write, January first.
const ENGLISH_MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A year, and the month and day when the page names them.
type NewsDate = (u16, Option<u8>, Option<u8>);

/// "1. 3. 2026", "marec 2026", "2026", or the date as written.
pub fn news_date_label(raw: &str) -> String {
    let text = tidy(raw);
    match parse_news_date(&text) {
        Some((year, Some(month), Some(day))) => format!("{day}. {month}. {year}"),
        Some((year, Some(month), None)) => {
            format!("{} {year}", SLOVAK_MONTHS[usize::from(month) - 1])
        }
        Some((year, None, _)) => year.to_string(),
        None => text,
    }
}

fn parse_news_date(text: &str) -> Option<NewsDate> {
    let found = iso_date(text).or_else(|| written_date(text))?;
    real_day(found).then_some(found)
}

/// "March 1, 2026", "1 March 2026", "29. 10. 2025", "March 2026".
fn written_date(text: &str) -> Option<NewsDate> {
    // A slash date stays as written: 3/4/2025 is March or April by the page's country.
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == '.')
        .filter(|token| !token.is_empty())
        .collect();
    match tokens.as_slice() {
        [first, second, third] => {
            let year = year(third)?;
            if let Some(month) = english_month(first) {
                Some((year, Some(month), Some(day(second)?)))
            } else if let Some(month) = english_month(second) {
                Some((year, Some(month), Some(day(first)?)))
            } else {
                Some((year, Some(month_number(second)?), Some(day(first)?)))
            }
        }
        [month, year_text] => Some((year(year_text)?, Some(english_month(month)?), None)),
        _ => None,
    }
}

/// `2025-10-29` (a time after it ignored, any other words not), `2025-10`, `2025`.
fn iso_date(text: &str) -> Option<NewsDate> {
    let mut parts = text.splitn(3, '-');
    let year = year(parts.next()?)?;
    let Some(month) = parts.next() else {
        return Some((year, None, None));
    };
    if month.len() != 2 {
        return None;
    }
    let month = month_number(month)?;
    let Some(rest) = parts.next() else {
        return Some((year, Some(month), None));
    };
    let day = day(rest.get(..2)?)?;
    let after = rest.get(2..)?;
    let time_follows = after
        .strip_prefix(['T', ' '])
        .is_some_and(|time| time.get(..2).is_some_and(digits) && time.get(2..3) == Some(":"));
    (after.is_empty() || time_follows).then_some((year, Some(month), Some(day)))
}

/// A day the month has (29 February only in a leap year).
fn real_day((year, month, day): NewsDate) -> bool {
    let (Some(month), Some(day)) = (month, day) else {
        return true;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= days
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn year(text: &str) -> Option<u16> {
    (text.len() == 4 && digits(text))
        .then(|| text.parse().ok())
        .flatten()
        .filter(|year| *year >= 1000)
}

fn month_number(text: &str) -> Option<u8> {
    (text.len() <= 2 && digits(text))
        .then(|| text.parse().ok())
        .flatten()
        .filter(|month| (1..=12).contains(month))
}

/// 1-31, an English ordinal ending allowed ("1st").
fn day(text: &str) -> Option<u8> {
    let number = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|end| text.strip_suffix(end))
        .unwrap_or(text);
    (number.len() <= 2 && digits(number))
        .then(|| number.parse().ok())
        .flatten()
        .filter(|day| (1..=31).contains(day))
}

/// "March", "Mar", "Sept" (three letters at least).
fn english_month(text: &str) -> Option<u8> {
    let lower = text.to_ascii_lowercase();
    if lower.len() < 3 {
        return None;
    }
    ENGLISH_MONTHS
        .iter()
        .position(|name| name.starts_with(&lower))
        .and_then(|at| u8::try_from(at + 1).ok())
}

#[cfg(test)]
mod tests {
    use super::news_date_label;

    #[test]
    fn the_pages_ways_of_writing_a_date_read_as_one_slovak_date() {
        assert_eq!(news_date_label("March 1, 2026"), "1. 3. 2026");
        assert_eq!(news_date_label("2025-10-29"), "29. 10. 2025");
        assert_eq!(news_date_label("2025-10-29T08:30:00Z"), "29. 10. 2025");
        assert_eq!(news_date_label("29.10.2025"), "29. 10. 2025");
        assert_eq!(news_date_label("29. 10. 2025"), "29. 10. 2025");
        assert_eq!(news_date_label("1 March 2026"), "1. 3. 2026");
        assert_eq!(news_date_label("1st March 2026"), "1. 3. 2026");
        assert_eq!(news_date_label("Sept. 3, 2024"), "3. 9. 2024");
        assert_eq!(news_date_label(" Mar 1,  2026 "), "1. 3. 2026");
        assert_eq!(news_date_label("2025-10-29 08:30"), "29. 10. 2025");
        assert_eq!(news_date_label("29. 2. 2024"), "29. 2. 2024");
    }

    #[test]
    fn an_impossible_day_or_words_after_a_date_stay_as_written() {
        assert_eq!(news_date_label("2025-02-30"), "2025-02-30");
        assert_eq!(news_date_label("31. 4. 2025"), "31. 4. 2025");
        assert_eq!(news_date_label("February 29, 2025"), "February 29, 2025");
        assert_eq!(
            news_date_label("2025-10-29 (aktualizované)"),
            "2025-10-29 (aktualizované)"
        );
        assert_eq!(news_date_label("2025-10-29Tmorning"), "2025-10-29Tmorning");
    }

    #[test]
    fn a_month_or_a_year_alone_stays_that_precise() {
        assert_eq!(news_date_label("2025-10"), "október 2025");
        assert_eq!(news_date_label("March 2026"), "marec 2026");
        assert_eq!(news_date_label("2025"), "2025");
    }

    #[test]
    fn a_date_not_understood_stays_as_written() {
        assert_eq!(news_date_label("3/4/2025"), "3/4/2025");
        assert_eq!(news_date_label("jar 2025"), "jar 2025");
        assert_eq!(news_date_label("2025-13-01"), "2025-13-01");
        assert_eq!(news_date_label("32. 1. 2025"), "32. 1. 2025");
        assert_eq!(news_date_label("Ma 1, 2026"), "Ma 1, 2026");
        assert_eq!(news_date_label("2025-10-291"), "2025-10-291");
        assert_eq!(news_date_label(""), "");
    }
}
