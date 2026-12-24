//! The pure half of the study page's bookmarks (#915, #951, #1110): what a row
//! says, the name a new bookmark is given, which verses the Záložky sheet's add
//! button keeps (#996), and which folder the sheet opens on. No `web_sys` here,
//! host-tested with `cargo test --lib`.

use presenter_core::bible::reading_plan::{BoundPassage, PassageChapter};
use presenter_core::bible::sermon::translation_short_code;

use crate::api::bookmarks::Bookmark;
use crate::api::sermons::SermonPassage;

use crate::state::study::{StudyRoute, StudyView};

/// The default folder (#952): the bookmarks with no folder, the list #915/#951
/// always had. The Záložky sheet opens on it once no other folder was used for
/// [`FOLDER_KEPT_MS`].
pub const DEFAULT_FOLDER_NAME: &str = "Kde som skončil";

/// How long the sheet opens again on the folder last used (#1110, owner
/// 23.12.2026): 4 hours from its last use, then on the default one.
pub const FOLDER_KEPT_MS: f64 = 4.0 * 60.0 * 60.0 * 1000.0;

/// The folder last used and when, as the browser keeps it: `<id or ->|<ms>`.
pub fn used_folder(folder: Option<i64>, now_ms: f64) -> String {
    match folder {
        Some(id) => format!("{id}|{now_ms:.0}"),
        None => format!("-|{now_ms:.0}"),
    }
}

/// The folder the sheet opens on; `None` = the default one.
pub fn folder_to_open(stored: Option<&str>, now_ms: f64) -> Option<i64> {
    let (id, used_ms) = stored?.split_once('|')?;
    let age = now_ms - used_ms.parse::<f64>().ok()?;
    // A clock set back leaves a time ahead of now: that is no old use.
    (age < FOLDER_KEPT_MS).then(|| id.parse().ok()).flatten()
}

/// The Záložky sheet's add button (#996): `+ Pridať Hebrejom 11:4`, or a plain
/// "+ Pridať miesto" while there is no place to add.
pub fn add_label(place: Option<&str>) -> String {
    match place {
        Some(place) => format!("+ Pridať {place}"),
        None => "+ Pridať miesto".to_string(),
    }
}

/// Why the add button is off (#996): no chapter is read (a search, a sermon),
/// or the one on screen is not the route's yet.
pub fn add_disabled_reason(reading_a_chapter: bool) -> &'static str {
    if reading_a_chapter {
        "Kapitola sa ešte načítava…"
    } else {
        "Záložku pridáš pri čítaní kapitoly."
    }
}

/// The notice after an add: the place, and the folder when it is not the
/// default one.
pub fn added_notice(place: &str, folder: Option<&str>) -> String {
    match folder {
        Some(folder) => format!("Záložka pridaná do „{folder}“: {place}"),
        None => format!("Záložka pridaná: {place}"),
    }
}

/// The question before a folder goes (owner: "zmazanie sa pýta, záložky v ňom
/// zmiznú"), naming how many bookmarks go with it.
pub fn folder_delete_question(name: &str, count: usize) -> String {
    let with = match count {
        0 => return format!("Zmazať priečinok „{name}“? Je prázdny."),
        1 => "aj s 1 záložkou".to_string(),
        _ => format!("aj s {count} záložkami"),
    };
    format!("Zmazať priečinok „{name}“ {with}? Záložky v ňom zmiznú.")
}

/// A folder the URL names that the reader no longer has (deleted elsewhere,
/// another reader's link): the sheet goes back to the default one.
pub fn folder_gone(folder: Option<i64>, held: &[i64]) -> bool {
    folder.is_some_and(|id| !held.contains(&id))
}

/// A new bookmark's stored name and a row's label: the place, `Hebrejom 11:4`
/// or `Hebrejom 11:4–6` (#951: the label IS the place, nothing is renamed).
pub fn offered_name(book: &str, chapter: u16, (verse, verse_end): (u16, u16)) -> String {
    if verse_end > verse {
        format!("{book} {chapter}:{verse}\u{2013}{verse_end}")
    } else {
        format!("{book} {chapter}:{verse}")
    }
}

/// A bookmark's label.
pub fn label(bookmark: &Bookmark) -> String {
    offered_name(&bookmark.book, bookmark.chapter, bookmark.verses())
}

/// The small tag after a row's place: its translation, and the one the text is
/// really from when that is another (the NLT has no text on the server).
pub fn row_tag(bookmark: &Bookmark) -> String {
    let own = translation_tag(&bookmark.translation);
    match bookmark.text_translation.as_deref() {
        Some(from) if from != bookmark.translation => {
            format!("{own} \u{b7} text {}", translation_tag(from))
        }
        _ => own,
    }
}

/// The reader's text as it is kept: `None` once it is the Bible's again, or
/// blank.
pub fn own_text(typed: &str, bible: Option<&str>) -> Option<String> {
    (!typed.trim().is_empty() && Some(typed) != bible).then(|| typed.to_string())
}

/// A saved place as a sermon's item (#1111), with the reader's own text. The
/// NLT has no text on the server, so its place goes in the translation the row
/// shows.
pub fn sermon_passage(bookmark: &Bookmark) -> SermonPassage {
    SermonPassage {
        translation: bookmark
            .text_translation
            .clone()
            .unwrap_or_else(|| bookmark.translation.clone()),
        book_code: bookmark.book_code.clone(),
        chapter: bookmark.chapter,
        verse_start: bookmark.verse,
        verse_end: bookmark.verse_end,
        text: bookmark.edited.clone(),
    }
}

/// The small translation tag after a row's place: `SEB`.
pub fn translation_tag(translation: &str) -> String {
    translation_short_code(translation).to_string()
}

/// The verses being read, as a bookmark keeps them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingPlace {
    pub translation: String,
    pub book: String,
    pub chapter: u16,
    pub verses: (u16, u16),
}

/// The verses being read: in the reader the selected ones, else the
/// verse at the top of the screen, else the chapter's first; in compare its
/// verse. Elsewhere (a search, a sermon) there is no place.
pub fn reading_place(
    route: &StudyRoute,
    translation: Option<&str>,
    in_view: Option<u16>,
) -> Option<ReadingPlace> {
    let translation = translation?.to_string();
    let (book, chapter, verses) = match &route.view {
        StudyView::Reader { book, chapter } => {
            let one = in_view.unwrap_or(1);
            (book, *chapter, route.verses.unwrap_or((one, one)))
        }
        StudyView::Compare {
            book,
            chapter,
            verse,
            ..
        } => (book, *chapter, (*verse, *verse)),
        _ => return None,
    };
    Some(ReadingPlace {
        translation,
        book: book.clone(),
        chapter,
        verses,
    })
}

/// Where a bookmark opens: the reader at its verses, highlighted.
pub fn open_route(bookmark: &Bookmark) -> StudyRoute {
    StudyRoute::reader(&bookmark.translation, &bookmark.book_code, bookmark.chapter)
        .with_verses(Some(bookmark.verses()))
}

/// A folder read like a plan day (#1070): one passage per bookmark, in the
/// folder's own order (top-first, as the sheet shows it), headed by its place
/// ("Hebrejom 11:4–6"), its verses in its own translation (the Bible's text:
/// the reader's own one is for the sheet).
pub fn folder_passages(bookmarks: &[Bookmark]) -> Vec<BoundPassage> {
    bookmarks
        .iter()
        .map(|bookmark| BoundPassage {
            label: label(bookmark),
            translation: Some(bookmark.translation.clone()),
            book_code: Some(bookmark.book_code.clone()),
            chapters: vec![PassageChapter {
                chapter: bookmark.chapter,
                verse_start: bookmark.verse,
                verse_end: bookmark.verse_end,
            }],
        })
        .collect()
}

/// The prefix every reading key of this folder starts with: `folder:<id>:`,
/// the default folder `folder:-:`.
pub fn folder_key_family(folder: Option<i64>) -> String {
    match folder {
        Some(id) => format!("folder:{id}:"),
        None => "folder:-:".to_string(),
    }
}

/// Names the folder AS READ being read aloud (the playlist's key): its family
/// followed by the bookmark ids and verses in order, so a folder changed in the
/// sheet (a delete, one more verse) is another list and an older reading never
/// marks the new one.
pub fn folder_reading_key(folder: Option<i64>, bookmarks: &[Bookmark]) -> String {
    let places: Vec<String> = bookmarks
        .iter()
        .map(|b| format!("{}.{}-{}", b.id, b.verse, b.verse_end))
        .collect();
    format!("{}{}", folder_key_family(folder), places.join(","))
}

/// The folder view's title: the folder's name, the default folder's own.
pub fn folder_title(folder: Option<i64>, name: Option<&str>) -> String {
    match (folder, name) {
        (None, _) => DEFAULT_FOLDER_NAME.to_string(),
        (Some(_), Some(name)) => name.to_string(),
        (Some(_), None) => "Priečinok".to_string(),
    }
}

/// How many places the folder view lists: `3 miesta`.
pub fn places_count(count: usize) -> String {
    match count {
        1 => "1 miesto".to_string(),
        2..=4 => format!("{count} miesta"),
        _ => format!("{count} miest"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::study::StudySheet;

    fn bookmark(id: i64, translation: &str, book: &str, chapter: u16, verse: u16) -> Bookmark {
        Bookmark {
            id,
            name: String::new(),
            translation: translation.to_string(),
            book_code: "HEB".to_string(),
            book: book.to_string(),
            chapter,
            verse,
            verse_end: verse,
            text: None,
            text_translation: None,
            verse_before: None,
            verse_after: None,
            edited: None,
        }
    }

    #[test]
    fn a_saved_place_goes_to_a_sermon_with_its_own_text() {
        let row = Bookmark {
            verse_end: 6,
            edited: Some("4 moje slová".to_string()),
            ..bookmark(7, "slk-seb", "Hebrejom", 11, 4)
        };
        let passage = sermon_passage(&row);
        assert_eq!(passage.translation, "slk-seb");
        assert_eq!((passage.verse_start, passage.verse_end), (4, 6));
        assert_eq!(passage.text.as_deref(), Some("4 moje slová"));
        let plain = Bookmark {
            text_translation: Some("eng-kjv".to_string()),
            ..bookmark(8, "eng-nlt", "Hebrews", 11, 4)
        };
        let passage = sermon_passage(&plain);
        assert_eq!(passage.translation, "eng-kjv", "the text the row shows");
        assert_eq!(passage.text, None);
    }

    #[test]
    fn a_folder_reads_its_bookmarks_in_order_one_verse_each() {
        let rows = [
            bookmark(7, "slk-seb", "Hebrejom", 11, 4),
            Bookmark {
                verse_end: 3,
                ..bookmark(3, "eng-kjv", "Hebrews", 11, 1)
            },
        ];
        let passages = folder_passages(&rows);
        assert_eq!(passages.len(), 2);
        assert_eq!(passages[0].label, "Hebrejom 11:4");
        assert_eq!(passages[1].label, "Hebrews 11:1–3");
        assert_eq!(passages[1].translation.as_deref(), Some("eng-kjv"));
        assert_eq!(passages[0].book_code.as_deref(), Some("HEB"));
        let range = passages[0].chapters[0];
        assert_eq!(
            (range.chapter, range.verse_start, range.verse_end),
            (11, 4, 4)
        );
        let items = crate::state::reading_plan::play_items(&passages);
        assert_eq!(
            items
                .iter()
                .map(|item| (item.passage, item.from, item.to))
                .collect::<Vec<_>>(),
            [(0, 4, 4), (1, 1, 3)]
        );
        assert!(folder_passages(&[]).is_empty());
    }

    #[test]
    fn the_folder_view_words() {
        let row = |id| bookmark(id, "slk-seb", "Hebrejom", 11, 4);
        let longer = Bookmark {
            verse_end: 6,
            ..row(9)
        };
        let key = folder_reading_key(Some(5), &[row(9), row(2)]);
        assert_eq!(key, "folder:5:9.4-4,2.4-4");
        assert_eq!(folder_reading_key(None, &[row(3)]), "folder:-:3.4-4");
        assert!(key.starts_with(&folder_key_family(Some(5))));
        // Folder 55's keys are not folder 5's.
        assert!(!folder_reading_key(Some(55), &[row(9)]).starts_with(&folder_key_family(Some(5))));
        assert_ne!(key, folder_reading_key(Some(5), &[row(2), row(9)]));
        assert_ne!(key, folder_reading_key(Some(5), &[longer, row(2)]));
        assert_eq!(folder_title(None, Some("x")), DEFAULT_FOLDER_NAME);
        assert_eq!(folder_title(Some(5), Some("Zdravie")), "Zdravie");
        assert_eq!(folder_title(Some(5), None), "Priečinok");
        assert_eq!(places_count(1), "1 miesto");
        assert_eq!(places_count(3), "3 miesta");
        assert_eq!(places_count(5), "5 miest");
        assert_eq!(places_count(0), "0 miest");
    }

    #[test]
    fn the_add_button_names_the_place_or_waits() {
        assert_eq!(add_label(Some("Hebrejom 11:4")), "+ Pridať Hebrejom 11:4");
        assert_eq!(add_label(None), "+ Pridať miesto");
        assert_eq!(add_disabled_reason(true), "Kapitola sa ešte načítava…");
        assert_eq!(
            add_disabled_reason(false),
            "Záložku pridáš pri čítaní kapitoly."
        );
    }

    #[test]
    fn the_folder_words_name_the_folder_and_its_bookmarks() {
        assert_eq!(
            added_notice("Hebrejom 11:4", None),
            "Záložka pridaná: Hebrejom 11:4"
        );
        assert_eq!(
            added_notice("Hebrejom 11:4", Some("Viera")),
            "Záložka pridaná do „Viera“: Hebrejom 11:4"
        );
        assert_eq!(
            folder_delete_question("Viera", 0),
            "Zmazať priečinok „Viera“? Je prázdny."
        );
        assert_eq!(
            folder_delete_question("Viera", 1),
            "Zmazať priečinok „Viera“ aj s 1 záložkou? Záložky v ňom zmiznú."
        );
        assert_eq!(
            folder_delete_question("Viera", 5),
            "Zmazať priečinok „Viera“ aj s 5 záložkami? Záložky v ňom zmiznú."
        );
    }

    #[test]
    fn a_folder_gone_from_the_list_falls_back_to_the_default() {
        assert!(!folder_gone(None, &[]));
        assert!(!folder_gone(Some(3), &[1, 3]));
        assert!(folder_gone(Some(4), &[1, 3]));
    }

    #[test]
    fn a_folder_has_its_own_url_and_a_bad_one_none() {
        let route = StudyRoute::reader("slk-seb", "HEB", 11);
        let folder = route
            .clone()
            .with_sheet(Some(StudySheet::Bookmarks(Some(7))));
        assert_eq!(folder.to_url(), "/ui/study?t=slk-seb&p=HEB.11&s=zalozky7");
        assert_eq!(
            StudyRoute::parse("?t=slk-seb&p=HEB.11&s=zalozky7"),
            Some(folder)
        );
        for bad in ["zalozky0", "zalozky-2", "zalozkyx", "zalozky 3"] {
            let parsed = StudyRoute::parse(&format!("?t=slk-seb&p=HEB.11&s={bad}")).expect("route");
            assert_eq!(parsed.sheet, None, "{bad}");
        }
    }

    #[test]
    fn a_row_names_the_place_and_tags_the_translation() {
        assert_eq!(offered_name("Hebrejom", 11, (4, 4)), "Hebrejom 11:4");
        assert_eq!(translation_tag("slk-seb"), "SEB");
        assert_eq!(translation_tag("eng-kjv"), "KJV");
        assert_eq!(offered_name("Žalm", 103, (2, 4)), "Žalm 103:2–4");
        let mut nlt = bookmark(1, "eng-nlt", "Hebrews", 11, 4);
        assert_eq!(row_tag(&nlt), "NLT");
        nlt.text_translation = Some("slk-seb".to_string());
        assert_eq!(row_tag(&nlt), "NLT · text SEB");
    }

    #[test]
    fn the_sheet_opens_on_the_folder_used_in_the_last_four_hours() {
        let used = used_folder(Some(7), 1_000.0);
        assert_eq!(folder_to_open(Some(&used), 2_000.0), Some(7));
        assert_eq!(folder_to_open(Some(&used), 999.0 + FOLDER_KEPT_MS), Some(7));
        assert_eq!(folder_to_open(Some(&used), 1_000.0 + FOLDER_KEPT_MS), None);
        assert_eq!(
            folder_to_open(Some(&used_folder(None, 1_000.0)), 2_000.0),
            None
        );
        for broken in [None, Some(""), Some("7"), Some("x|1"), Some("7|x")] {
            assert_eq!(folder_to_open(broken, 2.0), None, "{broken:?}");
        }
    }

    #[test]
    fn a_text_that_is_the_bibles_again_is_nobodys_own() {
        assert_eq!(own_text("moje", Some("Biblia")), Some("moje".to_string()));
        assert_eq!(own_text("Biblia", Some("Biblia")), None);
        assert_eq!(own_text(" \n", Some("Biblia")), None);
    }

    #[test]
    fn a_bookmark_takes_the_selection_then_the_view_then_verse_one() {
        let reader = StudyRoute::reader("slk-seb", "HEB", 11);
        let selected = reader.clone().with_verses(Some((4, 6)));
        let place = |route: &StudyRoute, in_view| {
            reading_place(route, Some("slk-seb"), in_view).map(|p| (p.book, p.chapter, p.verses))
        };
        assert_eq!(
            place(&selected, Some(9)),
            Some(("HEB".to_string(), 11, (4, 6)))
        );
        assert_eq!(
            place(&reader, Some(9)),
            Some(("HEB".to_string(), 11, (9, 9)))
        );
        assert_eq!(place(&reader, None), Some(("HEB".to_string(), 11, (1, 1))));
        // The sheet over the reader does not change the place.
        let over = reader.with_sheet(Some(StudySheet::Bookmarks(None)));
        assert_eq!(place(&over, Some(2)), Some(("HEB".to_string(), 11, (2, 2))));
    }

    #[test]
    fn compare_moves_to_its_verse_and_other_views_have_no_place() {
        let compare = StudyRoute::compare(Some("slk-seb".to_string()), ("ROM", 8, 28), Vec::new());
        let found = reading_place(&compare, Some("slk-seb"), Some(3)).expect("place");
        assert_eq!(
            found,
            ReadingPlace {
                translation: "slk-seb".to_string(),
                book: "ROM".to_string(),
                chapter: 8,
                verses: (28, 28),
            }
        );
        let search = StudyRoute::search("slk-seb", "viera");
        assert_eq!(reading_place(&search, Some("slk-seb"), Some(1)), None);
        assert_eq!(
            reading_place(&StudyRoute::sermons(None), Some("slk-seb"), None),
            None
        );
        // No installed translation yet: no place.
        assert_eq!(reading_place(&compare, None, None), None);
    }

    #[test]
    fn a_bookmark_opens_the_reader_with_its_verses_selected() {
        let mut row = bookmark(1, "slk-seb", "Hebrejom", 11, 4);
        let route = open_route(&row);
        assert_eq!(route.to_url(), "/ui/study?t=slk-seb&p=HEB.11&v=4");
        row.verse_end = 6;
        assert_eq!(
            open_route(&row).to_url(),
            "/ui/study?t=slk-seb&p=HEB.11&v=4-6"
        );
        assert_eq!(route.sheet, None);
    }

    #[test]
    fn the_bookmark_list_has_a_url_and_the_old_save_sheet_none() {
        let list =
            StudyRoute::reader("slk-seb", "HEB", 11).with_sheet(Some(StudySheet::Bookmarks(None)));
        assert_eq!(list.to_url(), "/ui/study?t=slk-seb&p=HEB.11&s=zalozky");
        assert_eq!(
            StudyRoute::parse("?t=slk-seb&p=HEB.11&s=zalozky"),
            Some(list)
        );
        // #996: the Záložky sheet adds the place; an old `s=zalozka` link opens the
        // verse with no sheet.
        let old_save = StudyRoute::parse("?t=slk-seb&p=HEB.11&v=4&s=zalozka").expect("route");
        assert_eq!(old_save.sheet, None);
        assert_eq!(old_save.verses, Some((4, 4)));
        // The list opens over any view, the sermon list too.
        let sermons = StudyRoute::parse("?view=sermons&s=zalozky").expect("route");
        assert_eq!(sermons.sheet, Some(StudySheet::Bookmarks(None)));
    }
}
