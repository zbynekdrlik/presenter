//! "Táto bohoslužba": the verses that were on the wall today, the same on every
//! device, because there is one wall (#850).

use chrono::NaiveDate;
use presenter_api::bible::wall::ShownVerse;

const MAX_SHOWN: usize = 20;

/// Newest first, one entry per passage (another translation's name for it is
/// the same entry), for one date.
#[derive(Debug, Default)]
pub(crate) struct Today {
    date: Option<NaiveDate>,
    verses: Vec<ShownVerse>,
}

impl Today {
    pub(crate) fn record(&mut self, today: NaiveDate, verse: ShownVerse) {
        if self.date != Some(today) {
            self.date = Some(today);
            self.verses.clear();
        }
        self.verses.retain(|held| !same_passage(held, &verse));
        self.verses.insert(0, verse);
        self.verses.truncate(MAX_SHOWN);
    }

    pub(crate) fn read(&self, today: NaiveDate) -> Vec<ShownVerse> {
        if self.date == Some(today) {
            self.verses.clone()
        } else {
            Vec::new()
        }
    }
}

fn same_passage(one: &ShownVerse, other: &ShownVerse) -> bool {
    one.book_code == other.book_code
        && one.chapter == other.chapter
        && one.verse_start == other.verse_start
        && one.verse_end == other.verse_end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(n: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, n).expect("a date")
    }

    fn verse(n: u16) -> ShownVerse {
        ShownVerse {
            label: format!("Žalm 23:{n}"),
            book: "Žalm".to_string(),
            book_code: "PSA".to_string(),
            book_number: 19,
            chapter: 23,
            verse_start: n,
            verse_end: n,
            translation_code: "slk-seb".to_string(),
        }
    }

    fn labels(list: &[ShownVerse]) -> Vec<&str> {
        list.iter().map(|v| v.label.as_str()).collect()
    }

    #[test]
    fn newest_comes_first_and_a_repeat_moves_up_without_a_second_entry() {
        let mut list = Today::default();
        list.record(day(8), verse(1));
        list.record(day(8), verse(2));
        list.record(day(8), verse(1));
        assert_eq!(labels(&list.read(day(8))), ["Žalm 23:1", "Žalm 23:2"]);
    }

    #[test]
    fn the_same_verse_in_another_translation_is_one_entry() {
        let mut list = Today::default();
        list.record(day(8), verse(1));
        let mut english = verse(1);
        english.label = "Psalms 23:1".to_string();
        english.translation_code = "eng-kjv".to_string();
        list.record(day(8), english);
        assert_eq!(labels(&list.read(day(8))), ["Psalms 23:1"]);
    }

    #[test]
    fn the_oldest_goes_past_twenty() {
        let mut list = Today::default();
        for n in 1..=21 {
            list.record(day(8), verse(n));
        }
        let held = list.read(day(8));
        assert_eq!(held.len(), 20);
        assert_eq!(held[0].label, "Žalm 23:21");
        assert_eq!(held[19].label, "Žalm 23:2");
    }

    #[test]
    fn another_date_reads_empty_and_a_new_show_starts_a_new_list() {
        let mut list = Today::default();
        list.record(day(8), verse(1));
        assert_eq!(list.read(day(9)), Vec::new());
        list.record(day(9), verse(2));
        assert_eq!(labels(&list.read(day(9))), ["Žalm 23:2"]);
        assert_eq!(list.read(day(8)), Vec::new());
    }
}
