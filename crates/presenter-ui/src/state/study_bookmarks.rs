//! The pure half of the study page's bookmarks (#915, #951): what a row says,
//! the name a new bookmark is given, which verse the Záložky sheet's add button
//! keeps (#996), and the words of the bulk delete. No `web_sys` here, host-tested with
//! `cargo test --lib`.

use presenter_core::bible::reading_plan::{BoundPassage, PassageChapter};
use presenter_core::bible::sermon::translation_short_code;

use crate::api::bookmarks::Bookmark;

use crate::state::study::{StudyRoute, StudyView};

/// The default folder (#952): the bookmarks with no folder, the list #915/#951
/// always had. The Záložky sheet opens on it (#996: its add button saves into
/// the folder shown).
pub const DEFAULT_FOLDER_NAME: &str = "Kde som skončil";

/// The Záložky sheet's add button (#996): `Pridať Hebrejom 11:4`, or a plain
/// "Pridať miesto" while there is no place to add.
pub fn add_label(place: Option<&str>) -> String {
    match place {
        Some(place) => format!("Pridať {place}"),
        None => "Pridať miesto".to_string(),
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
/// (#951: the label IS the place, nothing is renamed).
pub fn offered_name(book: &str, chapter: u16, verse: u16) -> String {
    format!("{book} {chapter}:{verse}")
}

/// The small translation tag after a row's place: `SEB`.
pub fn translation_tag(translation: &str) -> String {
    translation_short_code(translation).to_string()
}

/// The one delete button of the selection (#951): `Zmazať (2)`.
pub fn delete_label(count: usize) -> String {
    format!("Zmazať ({count})")
}

/// The toast after a delete, in Slovak number agreement.
pub fn deleted_notice(count: usize) -> String {
    match count {
        1 => "Zmazaná 1 záložka".to_string(),
        2..=4 => format!("Zmazané {count} záložky"),
        _ => format!("Zmazaných {count} záložiek"),
    }
}

/// The chosen ids in the list's order, without one that is no longer listed
/// (deleted on another device and reloaded).
pub fn chosen_in_order(listed: &[i64], chosen: &[i64]) -> Vec<i64> {
    listed
        .iter()
        .copied()
        .filter(|id| chosen.contains(id))
        .collect()
}

/// A tap on a row while choosing: in if it was out, out if it was in.
pub fn toggle_chosen(chosen: &mut Vec<i64>, id: i64) {
    if let Some(at) = chosen.iter().position(|held| *held == id) {
        chosen.remove(at);
    } else {
        chosen.push(id);
    }
}

/// Späť puts deleted rows back in ascending index order: each index is a place
/// in the list as it was, so inserting the lower ones first lands every row
/// exactly where it stood.
pub fn restore_order<T>(mut deleted: Vec<(T, usize)>) -> Vec<(T, usize)> {
    deleted.sort_by_key(|(_, index)| *index);
    deleted
}

/// The verse being read, as a bookmark keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingPlace {
    pub translation: String,
    pub book: String,
    pub chapter: u16,
    pub verse: u16,
}

/// The verse being read: in the reader the first selected verse, else the
/// verse at the top of the screen, else the chapter's first; in compare its
/// verse. Elsewhere (a search, a sermon) there is no place.
pub fn reading_place(
    route: &StudyRoute,
    translation: Option<&str>,
    in_view: Option<u16>,
) -> Option<ReadingPlace> {
    let translation = translation?.to_string();
    let (book, chapter, verse) = match &route.view {
        StudyView::Reader { book, chapter } => {
            let verse = route
                .verses
                .map(|(first, _)| first)
                .or(in_view)
                .unwrap_or(1);
            (book, *chapter, verse)
        }
        StudyView::Compare {
            book,
            chapter,
            verse,
            ..
        } => (book, *chapter, *verse),
        _ => return None,
    };
    Some(ReadingPlace {
        translation,
        book: book.clone(),
        chapter,
        verse,
    })
}

/// Where a bookmark opens: the reader at its verse, highlighted.
pub fn open_route(translation: &str, book: &str, chapter: u16, verse: u16) -> StudyRoute {
    StudyRoute::reader(translation, book, chapter).with_verses(Some((verse, verse)))
}

/// A folder read like a plan day (#1070): one passage per bookmark, in the
/// folder's own order (top-first, as the sheet shows it), headed by its place
/// ("Hebrejom 11:4"), its one verse in its own translation.
pub fn folder_passages(bookmarks: &[Bookmark]) -> Vec<BoundPassage> {
    bookmarks
        .iter()
        .map(|bookmark| BoundPassage {
            label: offered_name(&bookmark.book, bookmark.chapter, bookmark.verse),
            translation: Some(bookmark.translation.clone()),
            book_code: Some(bookmark.book_code.clone()),
            chapters: vec![PassageChapter {
                chapter: bookmark.chapter,
                verse_start: bookmark.verse,
                verse_end: bookmark.verse,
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
/// followed by the bookmark ids in order, so a folder changed in the sheet (a
/// delete, a move) is another list and an older reading never marks the new
/// one.
pub fn folder_reading_key(folder: Option<i64>, ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    format!("{}{}", folder_key_family(folder), ids.join(","))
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
            text: None,
        }
    }

    #[test]
    fn a_folder_reads_its_bookmarks_in_order_one_verse_each() {
        let rows = [
            bookmark(7, "slk-seb", "Hebrejom", 11, 4),
            bookmark(3, "eng-kjv", "Hebrews", 11, 1),
        ];
        let passages = folder_passages(&rows);
        assert_eq!(passages.len(), 2);
        assert_eq!(passages[0].label, "Hebrejom 11:4");
        assert_eq!(passages[1].label, "Hebrews 11:1");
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
            [(0, 4, 4), (1, 1, 1)]
        );
        assert!(folder_passages(&[]).is_empty());
    }

    #[test]
    fn the_folder_view_words() {
        assert_eq!(folder_reading_key(Some(5), &[9, 2]), "folder:5:9,2");
        assert_eq!(folder_reading_key(None, &[3]), "folder:-:3");
        assert!(folder_reading_key(Some(5), &[9]).starts_with(&folder_key_family(Some(5))));
        // Folder 55's keys are not folder 5's.
        assert!(!folder_reading_key(Some(55), &[9]).starts_with(&folder_key_family(Some(5))));
        assert_ne!(
            folder_reading_key(Some(5), &[9, 2]),
            folder_reading_key(Some(5), &[2, 9])
        );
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
        assert_eq!(add_label(Some("Hebrejom 11:4")), "Pridať Hebrejom 11:4");
        assert_eq!(add_label(None), "Pridať miesto");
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
        assert_eq!(offered_name("Hebrejom", 11, 4), "Hebrejom 11:4");
        assert_eq!(translation_tag("slk-seb"), "SEB");
        assert_eq!(translation_tag("eng-kjv"), "KJV");
    }

    #[test]
    fn the_delete_words_agree_with_the_count() {
        assert_eq!(delete_label(0), "Zmazať (0)");
        assert_eq!(delete_label(3), "Zmazať (3)");
        assert_eq!(deleted_notice(1), "Zmazaná 1 záložka");
        assert_eq!(deleted_notice(2), "Zmazané 2 záložky");
        assert_eq!(deleted_notice(4), "Zmazané 4 záložky");
        assert_eq!(deleted_notice(5), "Zmazaných 5 záložiek");
        assert_eq!(deleted_notice(12), "Zmazaných 12 záložiek");
    }

    #[test]
    fn choosing_toggles_and_keeps_the_list_order() {
        let mut chosen = Vec::new();
        toggle_chosen(&mut chosen, 7);
        toggle_chosen(&mut chosen, 3);
        toggle_chosen(&mut chosen, 9);
        toggle_chosen(&mut chosen, 7);
        assert_eq!(chosen, vec![3, 9]);
        // 9 was deleted elsewhere and the list reloaded.
        assert_eq!(chosen_in_order(&[1, 3, 5], &chosen), vec![3]);
        assert_eq!(chosen_in_order(&[9, 1, 3], &chosen), vec![9, 3]);
    }

    #[test]
    fn spat_restores_lowest_index_first() {
        let back = restore_order(vec![("e", 4), ("a", 0), ("c", 2)]);
        assert_eq!(back, vec![("a", 0), ("c", 2), ("e", 4)]);
    }

    #[test]
    fn the_reader_moves_a_bookmark_to_the_selection_then_the_view_then_verse_one() {
        let reader = StudyRoute::reader("slk-seb", "HEB", 11);
        let selected = reader.clone().with_verses(Some((4, 6)));
        let place = |route: &StudyRoute, in_view| {
            reading_place(route, Some("slk-seb"), in_view).map(|p| (p.book, p.chapter, p.verse))
        };
        assert_eq!(place(&selected, Some(9)), Some(("HEB".to_string(), 11, 4)));
        assert_eq!(place(&reader, Some(9)), Some(("HEB".to_string(), 11, 9)));
        assert_eq!(place(&reader, None), Some(("HEB".to_string(), 11, 1)));
        // The sheet over the reader does not change the place.
        let over = reader.with_sheet(Some(StudySheet::Bookmarks(None)));
        assert_eq!(place(&over, Some(2)), Some(("HEB".to_string(), 11, 2)));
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
                verse: 28,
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
    fn a_bookmark_opens_the_reader_with_its_verse_selected() {
        let route = open_route("slk-seb", "HEB", 11, 4);
        assert_eq!(route.to_url(), "/ui/study?t=slk-seb&p=HEB.11&v=4");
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
