//! #915: the bookmark rules over a seeded in-memory state (SEB + KJV Hebrews
//! 11:1-3; the NLT reads the KJV's structure, so no request is made).

use super::*;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

async fn seed(state: &AppState, code: &str, book: &str) {
    seed_verses(state, code, book, &[1, 2, 3]).await;
}

async fn seed_verses(state: &AppState, code: &str, book: &str, verses: &[u16]) {
    let translation = BibleTranslation::new(code, code, "sk");
    let passages = verses
        .iter()
        .map(|&verse| {
            let reference = BibleReference::new_with_code(book, "HEB", 58, 11, verse, verse)
                .expect("reference");
            BiblePassage::new(reference, translation.clone(), format!("verš {verse}"))
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
}

async fn hebrews() -> AppState {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "slk-seb", "Hebrejom").await;
    seed(&state, "eng-kjv", "Hebrews").await;
    state
}

fn place(translation: &str, book: &str, chapter: u16, verse: u16) -> BookmarkPlace {
    BookmarkPlace {
        translation: translation.to_string(),
        book_code: book.to_string(),
        chapter,
        verse,
        verse_end: None,
        edited: None,
    }
}

fn refusal(err: &anyhow::Error) -> String {
    err.downcast_ref::<BookmarkRefusal>()
        .map(|refusal| refusal.0.clone())
        .unwrap_or_else(|| format!("not a refusal: {err}"))
}

#[tokio::test]
async fn a_bookmark_keeps_its_trimmed_name_and_the_translations_book_name() {
    let state = hebrews().await;
    let owner = Some("preacher@example.org");
    let made = state
        .create_study_bookmark(
            owner,
            None,
            "  Kázeň  ",
            &place("SLK-SEB", "heb", 11, 3),
            None,
        )
        .await
        .expect("create");
    assert_eq!(made.name, "Kázeň");
    assert_eq!(made.translation, "slk-seb");
    assert_eq!(made.book_code, "HEB");
    assert_eq!(made.book, "Hebrejom");
    assert_eq!((made.chapter, made.verse), (11, 3));
    let list = state.list_study_bookmarks(owner, None).await.expect("list");
    // The list adds the verse's text (#951); a write answers none.
    assert_eq!((made.text.as_deref(), made.verse_end), (None, 3));
    let listed = Bookmark {
        text: Some("verš 3".to_string()),
        text_translation: Some("slk-seb".to_string()),
        verse_before: Some(2),
        ..made
    };
    assert_eq!(list, vec![listed]);
    assert!(state
        .list_study_bookmarks(None, None)
        .await
        .expect("lan")
        .is_empty());
}

#[tokio::test]
async fn a_place_the_translation_lacks_is_refused_in_slovak() {
    let state = hebrews().await;
    let cases = [
        (place("slk-seb", "XYZ", 11, 1), "Neznáma kniha XYZ"),
        (
            place("slk-roh", "HEB", 11, 1),
            "Preklad slk-roh nie je nainštalovaný",
        ),
        (
            place("slk-seb", "HEB", 11, 4),
            "Hebrejom 11:4 v preklade SEB nie je",
        ),
        (
            place("slk-seb", "HEB", 11, 0),
            "Hebrejom 11:0 v preklade SEB nie je",
        ),
        (
            place("slk-seb", "HEB", 12, 1),
            "Hebrejom 12:1 v preklade SEB nie je",
        ),
        (
            place("slk-seb", "JHN", 1, 1),
            "JHN 1:1 v preklade SEB nie je",
        ),
    ];
    for (asked, expected) in cases {
        let err = state
            .create_study_bookmark(None, None, "Kázeň", &asked, None)
            .await
            .expect_err("refused");
        assert_eq!(refusal(&err), expected, "{asked:?}");
    }
    assert!(state
        .list_study_bookmarks(None, None)
        .await
        .expect("list")
        .is_empty());
}

#[tokio::test]
async fn the_nlt_is_checked_against_its_structure_without_a_request() {
    let state = hebrews().await;
    let made = state
        .create_study_bookmark(None, None, "NLT", &place("eng-nlt", "HEB", 11, 2), None)
        .await
        .expect("create");
    assert_eq!((made.translation.as_str(), made.verse), ("eng-nlt", 2));
    assert_eq!(made.book, "Hebrews");
}

#[tokio::test]
async fn a_translation_named_by_its_short_code_is_stored_whole() {
    let state = hebrews().await;
    let made = state
        .create_study_bookmark(None, None, "SEB", &place("SEB", "HEB", 11, 2), None)
        .await
        .expect("create");
    assert_eq!(made.translation, "slk-seb");
}

#[tokio::test]
async fn an_empty_or_too_long_name_is_refused() {
    let state = hebrews().await;
    let heb = place("slk-seb", "HEB", 11, 1);
    let empty = state
        .create_study_bookmark(None, None, "   ", &heb, None)
        .await
        .expect_err("empty");
    assert_eq!(refusal(&empty), "Záložka potrebuje názov");
    let long = "a".repeat(MAX_NAME_CHARS + 1);
    let too_long = state
        .create_study_bookmark(None, None, &long, &heb, None)
        .await
        .expect_err("long");
    assert_eq!(
        refusal(&too_long),
        "Názov záložky môže mať najviac 80 znakov"
    );
    let fits = "ž".repeat(MAX_NAME_CHARS);
    assert!(state
        .create_study_bookmark(None, None, &fits, &heb, None)
        .await
        .is_ok());
}

#[tokio::test]
async fn a_full_list_refuses_one_more() {
    let state = hebrews().await;
    let heb = place("slk-seb", "HEB", 11, 1);
    for index in 0..MAX_BOOKMARKS {
        state
            .create_study_bookmark(None, None, &format!("Z {index}"), &heb, None)
            .await
            .expect("fits");
    }
    let err = state
        .create_study_bookmark(None, None, "Navyše", &heb, None)
        .await
        .expect_err("full");
    assert_eq!(
        refusal(&err),
        "Záložiek môže byť najviac 100 — niektorú zmaž"
    );
    // Another list is not full.
    assert!(state
        .create_study_bookmark(Some("preacher@example.org"), None, "Moja", &heb, None)
        .await
        .is_ok());
}

#[tokio::test]
async fn the_list_is_newest_first_with_each_verses_text() {
    let state = hebrews().await;
    for verse in [1, 2, 3] {
        state
            .create_study_bookmark(None, None, "x", &place("slk-seb", "HEB", 11, verse), None)
            .await
            .expect("create");
    }
    // The NLT is remote: no text of its own, and no main translation set → none.
    state
        .create_study_bookmark(None, None, "nlt", &place("eng-nlt", "HEB", 11, 2), Some(3))
        .await
        .expect("nlt");
    let list = state.list_study_bookmarks(None, None).await.expect("list");
    let shown: Vec<(u16, Option<&str>)> = list
        .iter()
        .map(|row| (row.verse, row.text.as_deref()))
        .collect();
    assert_eq!(
        shown,
        vec![
            (3, Some("verš 3")),
            (2, Some("verš 2")),
            (1, Some("verš 1")),
            (2, None),
        ]
    );
    // With the KJV as the main translation, the NLT row reads its text.
    let mut prefs = state.get_bible_preferences().await.expect("prefs");
    prefs.main_translation = Some("eng-kjv".to_string());
    state.set_bible_preferences(prefs).await.expect("set prefs");
    let list = state.list_study_bookmarks(None, None).await.expect("list");
    assert_eq!(list[3].text.as_deref(), Some("verš 2"));
    assert_eq!(list[0].text.as_deref(), Some("verš 3"));
    // The NLT as the main translation: its rows borrow the KJV's text.
    let mut prefs = state.get_bible_preferences().await.expect("prefs");
    prefs.main_translation = Some("eng-nlt".to_string());
    state.set_bible_preferences(prefs).await.expect("set prefs");
    let list = state.list_study_bookmarks(None, None).await.expect("list");
    assert_eq!(list[3].text.as_deref(), Some("verš 2"));
}

#[tokio::test]
async fn a_passage_is_saved_whole_and_a_wrong_one_is_refused() {
    let state = hebrews().await;
    let passage = |verse, end| BookmarkPlace {
        verse_end: Some(end),
        ..place("slk-seb", "HEB", 11, verse)
    };
    state
        .create_study_bookmark(None, None, "x", &passage(1, 3), None)
        .await
        .expect("create");
    let list = state.list_study_bookmarks(None, None).await.expect("list");
    assert_eq!((list[0].verse, list[0].verse_end), (1, 3));
    assert_eq!(
        list[0].text.as_deref(),
        Some("1 verš 1\n2 verš 2\n3 verš 3")
    );
    let past = state
        .create_study_bookmark(None, None, "x", &passage(2, 4), None)
        .await
        .expect_err("past the chapter");
    assert_eq!(
        refusal(&past),
        "Hebrejom 11:2\u{2013}4 v preklade SEB nie je"
    );
    let long = state
        .create_study_bookmark(None, None, "x", &passage(1, 61), None)
        .await
        .expect_err("too long");
    assert_eq!(refusal(&long), "Jedna záložka môže mať najviac 60 veršov");
}

#[tokio::test]
async fn the_readers_text_is_kept_beside_the_bibles_and_a_blank_one_goes_back() {
    let state = hebrews().await;
    let id = state
        .create_study_bookmark(None, None, "x", &place("slk-seb", "HEB", 11, 1), None)
        .await
        .expect("create")
        .id;
    let read = || async {
        let mut list = state.list_study_bookmarks(None, None).await.expect("list");
        let row = list.remove(0);
        (row.text, row.edited)
    };
    let bible = Some("verš 1".to_string());
    state
        .set_study_bookmark_text(None, None, id, Some("môj\r\n\r\n#verš#"))
        .await
        .expect("text");
    let mine = Some("môj\n\n#verš#".to_string());
    assert_eq!(read().await, (bible.clone(), mine));
    state
        .set_study_bookmark_text(None, None, id, Some(" \n "))
        .await
        .expect("blank");
    assert_eq!(read().await, (bible, None));
    let long = "a".repeat(MAX_TEXT_CHARS + 1);
    let err = state
        .set_study_bookmark_text(None, None, id, Some(&long))
        .await
        .expect_err("long");
    assert_eq!(refusal(&err), "Text môže mať najviac 20000 znakov");
}

#[tokio::test]
async fn a_place_grows_by_the_verse_before_and_after_up_to_the_chapters_ends() {
    let state = hebrews().await;
    let id = state
        .create_study_bookmark(None, None, "x", &place("slk-seb", "HEB", 11, 2), None)
        .await
        .expect("create")
        .id;
    // Not rewritten: the Bible's text of the longer place, nothing of one's own.
    let grown = state
        .extend_study_bookmark(None, None, id, Side::After)
        .await
        .expect("after");
    assert_eq!((grown.verse, grown.verse_end), (2, 3));
    assert_eq!(grown.name, "Hebrejom 11:2\u{2013}3");
    assert_eq!(grown.text.as_deref(), Some("2 verš 2\n3 verš 3"));
    assert_eq!(grown.edited, None);
    // Rewritten, perhaps on another device: the verse joins the stored text.
    state
        .set_study_bookmark_text(None, None, id, Some("2 moje\n\n3 iné"))
        .await
        .expect("text");
    let grown = state
        .extend_study_bookmark(None, None, id, Side::Before)
        .await
        .expect("before");
    assert_eq!((grown.verse, grown.verse_end), (1, 3));
    assert_eq!(grown.edited.as_deref(), Some("1 verš 1\n2 moje\n\n3 iné"));
    for side in [Side::Before, Side::After] {
        let err = state
            .extend_study_bookmark(None, None, id, side)
            .await
            .expect_err("the chapter ends");
        assert_eq!(refusal(&err), "Ďalší verš v kapitole nie je");
    }
}

#[tokio::test]
async fn a_place_grows_over_a_verse_its_translation_leaves_out() {
    let state = hebrews().await;
    seed_verses(&state, "slk-seb", "Hebrejom", &[1, 2, 4]).await;
    let id = state
        .create_study_bookmark(None, None, "x", &place("slk-seb", "HEB", 11, 2), None)
        .await
        .expect("create")
        .id;
    state
        .set_study_bookmark_text(None, None, id, Some("moje"))
        .await
        .expect("text");
    let grown = state
        .extend_study_bookmark(None, None, id, Side::After)
        .await
        .expect("after");
    assert_eq!((grown.verse, grown.verse_end), (2, 4));
    assert_eq!(grown.edited.as_deref(), Some("2 moje\n4 verš 4"));
    assert_eq!((grown.verse_before, grown.verse_after), (Some(1), None));
}

#[tokio::test]
async fn a_borrowed_text_grows_a_place_only_as_far_as_its_own_translation() {
    let state = hebrews().await;
    // The main SEB has a verse 4, the KJV (the NLT's structure) ends at 3.
    seed_verses(&state, "slk-seb", "Hebrejom", &[1, 2, 3, 4]).await;
    let mut prefs = state.get_bible_preferences().await.expect("prefs");
    prefs.main_translation = Some("slk-seb".to_string());
    state.set_bible_preferences(prefs).await.expect("set");
    let id = state
        .create_study_bookmark(None, None, "x", &place("eng-nlt", "HEB", 11, 3), None)
        .await
        .expect("create")
        .id;
    let err = state
        .extend_study_bookmark(None, None, id, Side::After)
        .await
        .expect_err("not in the NLT");
    assert_eq!(refusal(&err), "Hebrews 11:3\u{2013}4 v preklade NLT nie je");
    let grown = state
        .extend_study_bookmark(None, None, id, Side::Before)
        .await
        .expect("before");
    assert_eq!((grown.verse, grown.verse_end), (2, 3));
}

#[tokio::test]
async fn a_bulk_delete_with_spat_keeps_every_place_and_the_readers_text() {
    let state = hebrews().await;
    let heb = place("slk-seb", "HEB", 11, 1);
    let mut ids = Vec::new();
    for name in ["C", "B", "A"] {
        let made = state
            .create_study_bookmark(None, None, name, &heb, None)
            .await
            .expect("create");
        ids.push(made.id);
    }
    let names = |list: Vec<Bookmark>| -> Vec<String> {
        list.into_iter().map(|bookmark| bookmark.name).collect()
    };
    assert_eq!(
        names(state.list_study_bookmarks(None, None).await.expect("list")),
        ["A", "B", "C"]
    );
    state
        .set_study_bookmark_text(None, None, ids[0], Some("moje"))
        .await
        .expect("text");
    let deleted = state
        .delete_study_bookmarks(None, None, &[ids[1], ids[0]])
        .await
        .expect("delete");
    let answered: Vec<(&str, usize)> = deleted
        .iter()
        .map(|gone| (gone.bookmark.name.as_str(), gone.index))
        .collect();
    assert_eq!(answered, [("B", 1), ("C", 2)]);
    for DeletedBookmark { bookmark, index } in &deleted {
        let back = BookmarkPlace {
            edited: bookmark.edited.clone(),
            ..heb.clone()
        };
        state
            .create_study_bookmark(None, None, &bookmark.name, &back, Some(*index))
            .await
            .expect("back");
    }
    let list = state.list_study_bookmarks(None, None).await.expect("list");
    assert_eq!(list[2].edited.as_deref(), Some("moje"));
    assert_eq!(names(list), ["A", "B", "C"]);
    let nothing = state
        .delete_study_bookmarks(None, None, &[])
        .await
        .expect_err("nothing");
    assert_eq!(refusal(&nothing), "Nie je čo zmazať");
}
