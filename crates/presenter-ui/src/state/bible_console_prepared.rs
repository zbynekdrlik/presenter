//! "Pripravené kazateľom" (#851 H1, spec §8.1): today's sermons as the verse
//! console shows them. A row plays its STORED slides: the text the preacher
//! wrote, never a fresh `/bible/resolve` of the whole verse. The preacher's own
//! words and the empty slides between topics have their rows too (#1150). No
//! `web_sys` here — host-tested with `cargo test --lib`.

use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::sermons::{Sermon, SermonSlide};
use presenter_core::{BiblePresentationId, BibleSlideId};

use crate::state::bible_grid::without_translation_code;
use crate::state::sermon_list::counted;

/// A row's text is cut here (spec §8.1).
const DETAIL_CHARS: usize = 80;

/// The slides of one place in a row, of own words or empty ones: a tap
/// previews the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedItem {
    pub label: String,
    pub detail: String,
    /// Index of the row's first slide in `PreparedSermon::slides`.
    pub first_slide: usize,
    /// Empty slides: shown, they take the verse off the wall.
    pub is_gap: bool,
}

/// A sermon of today: its rows and all its slides in the prepared order.
#[derive(Debug, Clone)]
pub struct PreparedSermon {
    pub id: BiblePresentationId,
    pub title: String,
    pub revision: i64,
    pub rows: Vec<PreparedItem>,
    pub slides: Vec<BibleSlide>,
}

impl PreparedSermon {
    /// The console's preview key: a new revision is a new preview.
    pub fn preview_key(&self) -> String {
        format!("prepared:{}:{}", self.id, self.revision)
    }
}

/// What the console has chosen: `index` into the sermon's slides.
#[derive(Debug, Clone)]
pub struct PreparedPick {
    pub sermon: PreparedSermon,
    pub index: usize,
}

impl PreparedPick {
    pub fn key(&self) -> String {
        self.sermon.preview_key()
    }

    pub fn slide_id(&self) -> Option<BibleSlideId> {
        self.sermon.slides.get(self.index).map(|slide| slide.id)
    }

    /// The same place in today's fresh list: the same slide, or the place it
    /// held when the preacher removed it; `None` when the sermon is gone or
    /// has no slides left.
    pub fn refreshed(&self, sermons: &[PreparedSermon]) -> Option<Self> {
        let sermon = sermons.iter().find(|s| s.id == self.sermon.id)?.clone();
        let last = sermon.slides.len().checked_sub(1)?;
        let held = self.slide_id();
        let index = sermon
            .slides
            .iter()
            .position(|slide| Some(slide.id) == held)
            .unwrap_or_else(|| self.index.min(last));
        Some(Self { sermon, index })
    }
}

fn stored_slide(slide: &SermonSlide, order: usize) -> BibleSlide {
    BibleSlide {
        id: slide.id,
        order: u32::try_from(order).unwrap_or(u32::MAX),
        bible_main: slide.main_text.clone(),
        bible_translation: slide.secondary_text.clone(),
        metadata: None,
        bible_main_reference: slide.main_reference.clone(),
        bible_translation_reference: slide.secondary_reference.clone(),
    }
}

/// What makes neighbouring slides one row.
#[derive(PartialEq, Eq)]
enum Run {
    Place(usize),
    Own,
    Empty,
}

fn run_of(slide: &SermonSlide, stored: &BibleSlide) -> Run {
    match slide.place {
        _ if stored.is_empty() => Run::Empty,
        Some(place) => Run::Place(place),
        None => Run::Own,
    }
}

/// `prázdna snímka`, `2 prázdne snímky`.
fn gap_label(slides: usize) -> String {
    if slides == 1 {
        return EMPTY_SLIDE.to_string();
    }
    counted(slides, EMPTY_SLIDE, "prázdne snímky", "prázdnych snímok")
}

/// How the operator's page calls a slide with nothing on it.
pub const EMPTY_SLIDE: &str = "prázdna snímka";

/// What the next step is called: its reference, else its own words.
pub fn slide_name(slide: &BibleSlide) -> String {
    if slide.is_empty() {
        return EMPTY_SLIDE.to_string();
    }
    if !slide.bible_main_reference.is_empty() {
        return slide.bible_main_reference.clone();
    }
    first_words(&slide.bible_main, NAME_CHARS)
}

const NAME_CHARS: usize = 24;

fn first_words(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit {
        return line;
    }
    let cut: String = line.chars().take(limit).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// The slides in their order, and a row for every run of them.
pub fn prepared_sermon(detail: &Sermon) -> PreparedSermon {
    let slides: Vec<BibleSlide> = detail
        .slides
        .iter()
        .enumerate()
        .map(|(order, slide)| stored_slide(slide, order))
        .collect();
    let mut rows = Vec::new();
    let mut first = 0;
    while first < slides.len() {
        let run = run_of(&detail.slides[first], &slides[first]);
        let length = detail.slides[first..]
            .iter()
            .zip(&slides[first..])
            .take_while(|(slide, stored)| run_of(slide, stored) == run)
            .count();
        let shown = &slides[first..first + length];
        let label = match run {
            Run::Empty => gap_label(length),
            Run::Own => "Vlastný text".to_string(),
            Run::Place(place) => row_label(detail, place, shown),
        };
        let texts: Vec<&str> = shown.iter().map(|slide| slide.bible_main.trim()).collect();
        rows.push(PreparedItem {
            label,
            detail: texts.join(" ").trim().chars().take(DETAIL_CHARS).collect(),
            first_slide: first,
            is_gap: run == Run::Empty,
        });
        first += length;
    }
    PreparedSermon {
        id: detail.id,
        title: detail.title.clone(),
        revision: detail.revision,
        rows,
        slides,
    }
}

/// The place's name; of a part of a place (an empty slide cuts it) the
/// reference of its first slide.
fn row_label(detail: &Sermon, place: usize, shown: &[BibleSlide]) -> String {
    let of_place = detail.slides.iter();
    let whole = of_place.filter(|slide| slide.place == Some(place)).count() == shown.len();
    let name = detail.places.get(place).filter(|_| whole);
    name.map_or_else(
        || without_translation_code(&shown[0].bible_main_reference).to_string(),
        |place| place.label.clone(),
    )
}

/// Today's sermons that have something to show; the section hides without any.
pub fn prepared_sermons(details: &[Sermon]) -> Vec<PreparedSermon> {
    details
        .iter()
        .map(prepared_sermon)
        .filter(|sermon| !sermon.rows.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_ids;
    use presenter_api::bible::sermons::SermonPlace;

    fn place(label: &str) -> SermonPlace {
        SermonPlace {
            label: label.to_string(),
            translation: Some("slk-seb".to_string()),
            book_code: "HEB".to_string(),
            chapter: 11,
            verse_start: 1,
            verse_end: 1,
            verse_before: None,
            verse_after: None,
            bible_text: true,
        }
    }

    fn slide(id: &str, place: Option<usize>) -> SermonSlide {
        SermonSlide {
            id: test_ids::slide(id),
            place,
            main_text: format!("text {id}"),
            main_reference: place.map(|_| format!("ref {id} (SEB)")).unwrap_or_default(),
            secondary_text: "second".to_string(),
            secondary_reference: "second ref".to_string(),
        }
    }

    fn empty(id: &str) -> SermonSlide {
        SermonSlide {
            id: test_ids::slide(id),
            place: None,
            main_text: String::new(),
            main_reference: String::new(),
            secondary_text: String::new(),
            secondary_reference: String::new(),
        }
    }

    fn detail(id: &str, revision: i64, slides: Vec<SermonSlide>) -> Sermon {
        Sermon {
            id: test_ids::presentation(id),
            title: format!("Kázeň {id}"),
            service_date: chrono::NaiveDate::default(),
            author_email: None,
            default_translation: "slk-seb".to_string(),
            secondary_translation: None,
            revision,
            text: String::new(),
            places: vec![place("Hebrejom 11:1-3"), place("Žalm 103:2")],
            slides,
            warnings: Vec::new(),
            secondary_missing: false,
        }
    }

    /// The slides of one place.
    fn of_place(ids: &[&str]) -> Vec<SermonSlide> {
        ids.iter().map(|id| slide(id, Some(0))).collect()
    }

    fn rows(sermon: &PreparedSermon) -> Vec<(&str, usize)> {
        let rows = sermon.rows.iter();
        rows.map(|row| (row.label.as_str(), row.first_slide))
            .collect()
    }

    #[test]
    fn neighbouring_slides_of_a_place_are_one_row() {
        let slides = vec![
            slide("s1", Some(0)),
            slide("s2", Some(0)),
            slide("s3", Some(1)),
        ];
        let sermon = prepared_sermon(&detail("a", 1, slides));
        assert_eq!(rows(&sermon), [("Hebrejom 11:1-3", 0), ("Žalm 103:2", 2)]);
        assert_eq!(sermon.rows[0].detail, "text s1 text s2");
        assert_eq!(sermon.slides[0].bible_main_reference, "ref s1 (SEB)");
        assert_eq!(sermon.slides[0].bible_translation, "second");
    }

    #[test]
    fn empty_slides_between_topics_are_a_gap() {
        let slides = vec![
            slide("s1", Some(0)),
            empty("e1"),
            slide("s2", Some(1)),
            empty("e2"),
            empty("e3"),
        ];
        let sermon = prepared_sermon(&detail("a", 1, slides));
        assert_eq!(
            rows(&sermon),
            [
                ("Hebrejom 11:1-3", 0),
                ("prázdna snímka", 1),
                ("Žalm 103:2", 2),
                ("2 prázdne snímky", 3),
            ]
        );
        let gaps: Vec<bool> = sermon.rows.iter().map(|row| row.is_gap).collect();
        assert_eq!(gaps, [false, true, false, true]);
    }

    #[test]
    fn a_place_cut_by_an_empty_slide_names_its_parts() {
        let slides = vec![slide("s1", Some(0)), empty("e"), slide("s2", Some(0))];
        let sermon = prepared_sermon(&detail("a", 1, slides));
        assert_eq!(
            rows(&sermon),
            [("ref s1", 0), ("prázdna snímka", 1), ("ref s2", 2)]
        );
    }

    #[test]
    fn own_words_have_a_row() {
        let sermon = prepared_sermon(&detail("a", 1, vec![slide("s1", None)]));
        assert_eq!(rows(&sermon), [("Vlastný text", 0)]);
        assert_eq!(sermon.rows[0].detail, "text s1");
        assert!(!sermon.rows[0].is_gap);
    }

    #[test]
    fn the_detail_is_cut_by_characters() {
        let long = SermonSlide {
            main_text: "ž".repeat(100),
            ..slide("s1", Some(0))
        };
        let sermon = prepared_sermon(&detail("a", 1, vec![long]));
        assert_eq!(sermon.rows[0].detail.chars().count(), 80);
    }

    #[test]
    fn the_next_step_is_named_by_its_reference_or_its_words() {
        let sermon = prepared_sermon(&detail(
            "a",
            1,
            vec![
                slide("s1", Some(0)),
                empty("e"),
                SermonSlide {
                    main_text: "Boh je\nverný aj vtedy, keď my nie sme".to_string(),
                    ..slide("s2", None)
                },
            ],
        ));
        let names: Vec<String> = sermon.slides.iter().map(slide_name).collect();
        assert_eq!(
            names,
            [
                "ref s1 (SEB)",
                "prázdna snímka",
                "Boh je verný aj vtedy, k\u{2026}"
            ]
        );
    }

    #[test]
    fn a_sermon_without_slides_is_not_listed() {
        let empty = detail("a", 1, Vec::new());
        let full = detail("b", 1, of_place(&["s1"]));
        let listed = prepared_sermons(&[empty, full]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "Kázeň b");
    }

    fn pick(index: usize) -> PreparedPick {
        PreparedPick {
            sermon: prepared_sermon(&detail("a", 1, of_place(&["s1", "s2", "s3"]))),
            index,
        }
    }

    #[test]
    fn a_refresh_follows_the_slide_to_its_new_place() {
        let fresh = prepared_sermons(&[detail("a", 2, of_place(&["s3", "s2", "s1"]))]);
        let held = pick(0).refreshed(&fresh).expect("still there");
        assert_eq!(held.index, 2);
        assert_ne!(held.key(), pick(0).key());
    }

    #[test]
    fn a_refresh_keeps_the_place_of_a_removed_slide() {
        let fresh = prepared_sermons(&[detail("a", 2, of_place(&["s1"]))]);
        assert_eq!(pick(2).refreshed(&fresh).expect("still there").index, 0);
    }

    #[test]
    fn a_refresh_lets_go_of_a_deleted_sermon() {
        assert!(pick(0).refreshed(&[]).is_none());
    }
}
