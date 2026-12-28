//! The reading plan's pure half (#1067): today's day, the labels, the order
//! the day is read aloud in. No DOM. The plan itself is the server's
//! `GET /bible/study/plans/{id}` (`presenter_core::bible::reading_plan`).

use chrono::{Datelike, NaiveDate, Weekday};
use presenter_api::study::audio::{PlaceAsk, VerseSpan};
use presenter_core::bible::reading_plan::{
    BoundDay, BoundPassage, BoundPlan, PassageChapter, PlanWeek,
};

/// The plan the study page offers (the owner's chronological Gospels).
pub const PLAN_ID: &str = "evanjelia-chronologicky";

/// localStorage: a day read aloud goes on with the next day (owner 10.12.2026).
pub const KEY_PLAN_CONTINUE: &str = "study.planContinue";

/// localStorage: the day whose reading aloud was started last (#1171).
pub const KEY_PLAN_READ: &str = "study.planRead";

/// `<plan>:<day>`: names a day being read aloud, and the day kept as read last.
pub fn reading_key(plan: &str, day: u16) -> String {
    format!("{plan}:{day}")
}

/// The day read last, of this plan only.
pub fn parse_plan_read(stored: Option<&str>, plan: &str) -> Option<u16> {
    let (of, day) = stored?.rsplit_once(':')?;
    (of == plan).then(|| day.parse().ok()).flatten()
}

/// The stored switch: on only when it was turned on (`"1"`), off by default —
/// a day read aloud stops at its end unless the reader asked for more.
pub fn parse_plan_continue(stored: Option<&str>) -> bool {
    stored == Some("1")
}

/// The day read aloud after `day` ends: the next day of the plan while the
/// switch is on; `None` = the reading stops (switch off, the plan's last day).
pub fn next_listen_day(plan: &BoundPlan, day: u16, enabled: bool) -> Option<u16> {
    if !enabled {
        return None;
    }
    step_day(plan, day, 1)
}

/// One piece of a list's read-aloud (a plan day, a bookmark folder #1070):
/// verses of one chapter of one passage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayItem {
    /// The passage's index in the list (its heading).
    pub passage: usize,
    pub translation: String,
    pub book: String,
    pub chapter: u16,
    pub from: u16,
    pub to: u16,
    /// What the voice says before it (#1171): a chapter's first piece says the
    /// verses of them all, the pieces after it follow without a word.
    pub place: Option<PlaceAsk>,
}

impl PlayItem {
    /// The piece read from `verse` on. Whoever starts inside it knows where.
    pub fn read_from(&mut self, verse: u16) {
        if self.from != verse {
            self.from = verse;
            self.place = None;
        }
    }
}

/// The plan's day for `today`, when the plan covers it.
pub fn today_day(plan: &BoundPlan, today: NaiveDate) -> Option<u16> {
    plan.days
        .iter()
        .find(|day| day.date == today)
        .map(|day| day.day)
}

pub fn find_day(plan: &BoundPlan, day: u16) -> Option<&BoundDay> {
    plan.days.iter().find(|candidate| candidate.day == day)
}

/// The day before (`-1`) or after (`1`), if the plan has it.
pub fn step_day(plan: &BoundPlan, day: u16, direction: i32) -> Option<u16> {
    let next = i32::from(day) + direction;
    let next = u16::try_from(next).ok()?;
    find_day(plan, next).map(|found| found.day)
}

pub fn week_of(plan: &BoundPlan, day: u16) -> Option<&PlanWeek> {
    plan.weeks
        .iter()
        .find(|week| (week.first_day..=week.last_day).contains(&day))
}

fn weekday(date: NaiveDate) -> &'static str {
    match date.weekday() {
        Weekday::Mon => "po",
        Weekday::Tue => "ut",
        Weekday::Wed => "st",
        Weekday::Thu => "št",
        Weekday::Fri => "pi",
        Weekday::Sat => "so",
        Weekday::Sun => "ne",
    }
}

/// `pi 1. 1.`
pub fn date_label(date: NaiveDate) -> String {
    format!("{} {}. {}.", weekday(date), date.day(), date.month())
}

/// `Deň 5 · ut 5. 1.`
pub fn day_title(day: &BoundDay) -> String {
    format!("Deň {} · {}", day.day, date_label(day.date))
}

/// The passages of a day in one line, for the day list.
pub fn day_summary(day: &BoundDay) -> String {
    day.passages
        .iter()
        .map(|passage| passage.label.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Passages read aloud in their order (a plan day's, a bookmark folder's):
/// each passage's verses, chapter by chapter. A passage no installed
/// translation has is left out (the page says so).
pub fn play_items(passages: &[BoundPassage]) -> Vec<PlayItem> {
    passages
        .iter()
        .enumerate()
        .flat_map(|(index, passage)| {
            let source = passage.translation.clone().zip(passage.book_code.clone());
            let ranges = passage.chapters.iter().enumerate();
            ranges.filter_map(move |(at, range)| {
                let (translation, book) = source.clone()?;
                Some(PlayItem {
                    passage: index,
                    translation,
                    book,
                    chapter: range.chapter,
                    from: range.verse_start,
                    to: range.verse_end,
                    place: place_said(&passage.chapters, at),
                })
            })
        })
        .collect()
}

/// The place said before the range `at` of a passage: only where a chapter
/// begins, for all the ranges in it.
fn place_said(ranges: &[PassageChapter], at: usize) -> Option<PlaceAsk> {
    let chapter = ranges.get(at)?.chapter;
    if at > 0 && ranges[at - 1].chapter == chapter {
        return None;
    }
    let verses = ranges[at..]
        .iter()
        .take_while(|range| range.chapter == chapter)
        .map(|range| VerseSpan {
            from: range.verse_start,
            to: range.verse_end,
        })
        .collect();
    Some(PlaceAsk {
        verses,
        goes_on: at > 0,
    })
}

/// The items whose translation can be read aloud (`readable(code)`), in
/// order (#1070: a folder mixes translations; one the page cannot read, the
/// NLT, is skipped, never a reason to read nothing).
pub fn readable_items(items: &[PlayItem], mut readable: impl FnMut(&str) -> bool) -> Vec<PlayItem> {
    items
        .iter()
        .filter(|item| readable(&item.translation))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::bible::reading_plan::PassageChapter;

    #[test]
    fn unreadable_translations_are_skipped_in_order() {
        let plan = plan();
        let mut items = play_items(&plan.days[0].passages);
        items[1].translation = "eng-nlt".to_string();
        let kept = readable_items(&items, |code| code != "eng-nlt");
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].from, kept[0].to), (1, 5));
        assert!(readable_items(&items, |_| false).is_empty());
        assert_eq!(readable_items(&items, |_| true), items);
    }

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, day).unwrap()
    }

    fn passage(
        label: &str,
        translation: Option<&str>,
        chapters: &[(u16, u16, u16)],
    ) -> BoundPassage {
        BoundPassage {
            label: label.to_string(),
            translation: translation.map(str::to_string),
            book_code: translation.map(|_| "JHN".to_string()),
            chapters: chapters
                .iter()
                .map(|&(chapter, verse_start, verse_end)| PassageChapter {
                    chapter,
                    verse_start,
                    verse_end,
                })
                .collect(),
        }
    }

    fn plan() -> BoundPlan {
        BoundPlan {
            id: PLAN_ID.to_string(),
            title: "Evanjeliá".to_string(),
            translation: "slk-mil".to_string(),
            days: vec![
                BoundDay {
                    day: 1,
                    date: date(1),
                    passages: vec![
                        passage("Ján 1:1-5, 9-14", Some("slk-mil"), &[(1, 1, 5), (1, 9, 14)]),
                        passage("Skutky 1:3-12", None, &[]),
                    ],
                },
                BoundDay {
                    day: 2,
                    date: date(2),
                    passages: vec![passage(
                        "Ján 1:19-2:3",
                        Some("slk-mil"),
                        &[(1, 19, 51), (2, 1, 3)],
                    )],
                },
            ],
            weeks: vec![PlanWeek {
                week: 1,
                first_day: 1,
                last_day: 2,
                speaker: "A".to_string(),
                topic: "T".to_string(),
            }],
        }
    }

    #[test]
    fn today_is_found_only_inside_the_plan() {
        let plan = plan();
        assert_eq!(today_day(&plan, date(2)), Some(2));
        assert_eq!(today_day(&plan, date(3)), None);
        assert_eq!(
            today_day(&plan, NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()),
            None
        );
    }

    #[test]
    fn days_step_inside_the_plan_only() {
        let plan = plan();
        assert_eq!(step_day(&plan, 1, 1), Some(2));
        assert_eq!(step_day(&plan, 2, 1), None);
        assert_eq!(step_day(&plan, 1, -1), None);
        assert_eq!(week_of(&plan, 2).map(|week| week.week), Some(1));
        assert!(week_of(&plan, 9).is_none());
    }

    #[test]
    fn a_day_goes_on_with_the_next_only_when_switched_on_and_not_past_the_last() {
        let plan = plan();
        assert_eq!(next_listen_day(&plan, 1, true), Some(2));
        assert_eq!(next_listen_day(&plan, 1, false), None);
        assert_eq!(next_listen_day(&plan, 2, true), None, "the last day stops");
        assert_eq!(next_listen_day(&plan, 9, true), None, "no such day");
    }

    #[test]
    fn the_continue_switch_is_off_unless_turned_on() {
        assert!(parse_plan_continue(Some("1")));
        assert!(!parse_plan_continue(Some("0")));
        assert!(!parse_plan_continue(None));
        assert!(!parse_plan_continue(Some("true")));
    }

    #[test]
    fn labels_are_slovak() {
        let plan = plan();
        assert_eq!(date_label(date(1)), "pi 1. 1.");
        assert_eq!(date_label(date(3)), "ne 3. 1.");
        assert_eq!(day_title(&plan.days[1]), "Deň 2 · so 2. 1.");
        assert_eq!(
            day_summary(&plan.days[0]),
            "Ján 1:1-5, 9-14 · Skutky 1:3-12"
        );
    }

    #[test]
    fn the_day_is_read_range_by_range_and_skips_what_is_missing() {
        let plan = plan();
        let items = play_items(&plan.days[0].passages);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].from, items[0].to, items[1].from), (1, 5, 9));
        assert!(items.iter().all(|item| item.passage == 0));
        let cross = play_items(&plan.days[1].passages);
        assert_eq!(
            cross
                .iter()
                .map(|item| (item.chapter, item.from, item.to))
                .collect::<Vec<_>>(),
            [(1, 19, 51), (2, 1, 3)]
        );
        assert_eq!(cross[0].translation, "slk-mil");
        assert_eq!(cross[0].book, "JHN");
    }

    #[test]
    fn a_place_is_said_where_a_chapter_begins_for_all_its_verses() {
        let span = |from, to| VerseSpan { from, to };
        let plan = plan();
        let mut items = play_items(&plan.days[0].passages);
        let first = items[0].place.clone().expect("the passage begins");
        assert_eq!(first.verses, [span(1, 5), span(9, 14)]);
        assert!(!first.goes_on);
        assert_eq!(items[1].place, None, "the same chapter goes on");
        let cross = play_items(&plan.days[1].passages);
        let next = cross[1].place.as_ref().expect("the next chapter");
        assert_eq!(
            (next.verses.as_slice(), next.goes_on),
            (&[span(1, 3)][..], true)
        );

        // Read from its own first verse it says the place, from another it does not.
        items[0].read_from(1);
        assert_eq!(items[0].place, Some(first));
        items[0].read_from(3);
        assert_eq!((items[0].from, &items[0].place), (3, &None));
    }

    #[test]
    fn the_day_read_last_is_kept_for_its_plan() {
        let stored = reading_key(PLAN_ID, 12);
        assert_eq!(parse_plan_read(Some(&stored), PLAN_ID), Some(12));
        assert_eq!(parse_plan_read(Some(&stored), "another-plan"), None);
        for broken in [
            "",
            "12",
            "evanjelia-chronologicky:",
            "evanjelia-chronologicky:x",
        ] {
            assert_eq!(parse_plan_read(Some(broken), PLAN_ID), None, "{broken}");
        }
        assert_eq!(parse_plan_read(None, PLAN_ID), None);
    }
}
