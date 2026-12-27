//! The sermon list's pure half (#851 spec §7.6): dates, counts and the split
//! into upcoming and older. Today always comes from the server, never the phone.

use chrono::{Datelike, NaiveDate, Weekday};
use presenter_api::bible::sermons::SermonRow;

/// "Staršie" keeps this many rows.
const OLDER_ROWS: usize = 20;

/// `ne 19. 10.`
pub fn short_date(date: NaiveDate) -> String {
    let day = match date.weekday() {
        Weekday::Mon => "po",
        Weekday::Tue => "ut",
        Weekday::Wed => "st",
        Weekday::Thu => "št",
        Weekday::Fri => "pi",
        Weekday::Sat => "so",
        Weekday::Sun => "ne",
    };
    format!("{day} {}. {}.", date.day(), date.month())
}

/// `Kázeň · ne 19. 10.`: what tells a sermon among the prepared presentations.
pub fn sermon_badge(service: NaiveDate) -> String {
    format!("Kázeň · {}", short_date(service))
}

pub fn counted(count: usize, one: &str, few: &str, many: &str) -> String {
    let word = match count {
        1 => one,
        2..=4 => few,
        _ => many,
    };
    format!("{count} {word}")
}

/// `3 miesta · 4 slajdy`
pub fn count_text(places: usize, slides: usize) -> String {
    format!(
        "{} · {}",
        counted(places, "miesto", "miesta", "miest"),
        counted(slides, "slajd", "slajdy", "slajdov")
    )
}

/// Upcoming (`service_date ≥ today`, soonest first) and the last 20 older ones
/// (newest first).
pub fn split_sermons(sermons: &[SermonRow], today: NaiveDate) -> (Vec<SermonRow>, Vec<SermonRow>) {
    let (mut upcoming, mut older): (Vec<_>, Vec<_>) = sermons
        .iter()
        .cloned()
        .partition(|sermon| sermon.service_date >= today);
    upcoming.sort_by(|a, b| {
        a.service_date
            .cmp(&b.service_date)
            .then_with(|| a.title.cmp(&b.title))
    });
    older.sort_by(|a, b| {
        b.service_date
            .cmp(&a.service_date)
            .then_with(|| a.title.cmp(&b.title))
    });
    older.truncate(OLDER_ROWS);
    (upcoming, older)
}

/// The "Pridať do kázne" choice (#936): every upcoming sermon and the 20 newest
/// older ones, the newest service date first, so the sermon being prepared
/// sits right under "Nová kázeň".
pub fn add_choices(sermons: &[SermonRow], today: NaiveDate) -> Vec<SermonRow> {
    let (upcoming, older) = split_sermons(sermons, today);
    upcoming.into_iter().rev().chain(older).collect()
}

/// "Moje": only the sermons this Access e-mail wrote.
pub fn only_mine(sermons: &[SermonRow], email: &str) -> Vec<SermonRow> {
    sermons
        .iter()
        .filter(|sermon| sermon.author_email.as_deref() == Some(email))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_ids;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("a date")
    }

    fn sermon(title: &str, service_date: NaiveDate, author: Option<&str>) -> SermonRow {
        SermonRow {
            id: test_ids::presentation(title),
            title: title.to_string(),
            service_date,
            author_email: author.map(str::to_string),
            place_count: 0,
            slide_count: 0,
            updated_at: chrono::DateTime::default(),
            revision: 0,
        }
    }

    #[test]
    fn a_date_reads_as_the_weekday_day_and_month() {
        assert_eq!(short_date(date(2026, 10, 18)), "ne 18. 10.");
        assert_eq!(short_date(date(2026, 11, 2)), "po 2. 11.");
        assert_eq!(short_date(date(2026, 11, 5)), "št 5. 11.");
    }

    #[test]
    fn counts_follow_slovak_plurals() {
        assert_eq!(count_text(1, 1), "1 miesto · 1 slajd");
        assert_eq!(count_text(3, 4), "3 miesta · 4 slajdy");
        assert_eq!(count_text(5, 12), "5 miest · 12 slajdov");
        assert_eq!(count_text(0, 0), "0 miest · 0 slajdov");
    }

    #[test]
    fn today_is_upcoming_and_the_soonest_comes_first() {
        let today = date(2026, 11, 1);
        let list = [
            sermon("neskôr", date(2026, 11, 8), None),
            sermon("dnes", today, None),
            sermon("včera", date(2026, 10, 31), None),
            sermon("dávno", date(2026, 1, 1), None),
        ];
        let (upcoming, older) = split_sermons(&list, today);
        let titles = |rows: &[SermonRow]| rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&upcoming), ["dnes", "neskôr"]);
        assert_eq!(titles(&older), ["včera", "dávno"]);
    }

    #[test]
    fn older_keeps_the_newest_20() {
        let today = date(2026, 11, 1);
        let list: Vec<_> = (1..=25)
            .map(|day| sermon(&day.to_string(), date(2026, 1, day), None))
            .collect();
        let (_, older) = split_sermons(&list, today);
        assert_eq!(older.len(), 20);
        assert_eq!(older[0].title, "25");
        assert_eq!(older[19].title, "6");
    }

    #[test]
    fn the_add_choice_lists_the_newest_service_date_first() {
        let today = date(2026, 11, 12);
        let list = [
            sermon("včera", date(2026, 11, 8), None),
            sermon("nedeľa", date(2026, 11, 15), None),
            sermon("dávno", date(2026, 1, 1), None),
            sermon("o dva týždne", date(2026, 11, 22), None),
        ];
        let titles: Vec<_> = add_choices(&list, today)
            .into_iter()
            .map(|row| row.title)
            .collect();
        assert_eq!(titles, ["o dva týždne", "nedeľa", "včera", "dávno"]);
    }

    #[test]
    fn mine_needs_the_same_email() {
        let day = date(2026, 11, 1);
        let list = [
            sermon("moja", day, Some("a@b.sk")),
            sermon("cudzia", day, Some("c@d.sk")),
            sermon("bez autora", day, None),
        ];
        let mine = only_mine(&list, "a@b.sk");
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].title, "moja");
    }
}
