//! #1053: cross-references are KJV-numbered (OpenBible), both the verse asked
//! and the verses listed. A translation numbering like the Hebrew (the SEB: a
//! psalm's title is verse 1, KJV Joel 2:28-3:21 is SEB Joel 3-4) is asked in
//! the KJV's numbering and answers in its own. Only the chapters' verse counts
//! matter: every verse reads `"<translation> <code> <chapter>:<verse>"`.

use super::*;
use presenter_core::bible::{BibleIngestionBatch, StudySource};
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

const KJV: &str = "eng-kjv";
const SEB: &str = "slk-seb";

/// (book, code, number, verses per chapter).
type Book = (&'static str, &'static str, u16, Vec<u16>);

/// Psalms 1-60: only Psalm 60 differs (its title is two SEB verses).
fn psalms(sixty: u16) -> Book {
    let mut chapters = vec![5; 59];
    chapters.push(sixty);
    ("Psalms", "PSA", 19, chapters)
}

fn acts() -> Book {
    ("Acts", "ACT", 44, vec![5, 21])
}

fn kjv() -> Vec<Book> {
    vec![("Joel", "JOL", 29, vec![20, 32, 21]), psalms(12), acts()]
}

fn seb() -> Vec<Book> {
    vec![("Joel", "JOL", 29, vec![20, 27, 5, 21]), psalms(14), acts()]
}

async fn seed(state: &AppState, code: &str, books: Vec<Book>) {
    let translation = BibleTranslation::new(code, code, "sk");
    let mut passages = Vec::new();
    for (book, book_code, number, chapters) in books {
        for (at, count) in chapters.into_iter().enumerate() {
            let chapter = u16::try_from(at + 1).expect("chapter");
            for verse in 1..=count {
                let reference =
                    BibleReference::new_with_code(book, book_code, number, chapter, verse, verse)
                        .expect("reference");
                let text = format!("{code} {book_code} {chapter}:{verse}");
                passages.push(BiblePassage::new(reference, translation.clone(), text));
            }
        }
    }
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
}

/// A KJV-numbered row: `(book, chapter, verse)` → `to`..=`end`.
fn row(from: (i32, i32, i32), to: (i32, i32, i32), end: (i32, i32)) -> bible::CrossReference {
    bible::CrossReference {
        from_book: from.0,
        from_chapter: from.1,
        from_verse: from.2,
        to_book: to.0,
        to_chapter: to.1,
        to_verse: to.2,
        to_book_end: to.0,
        to_chapter_end: end.0,
        to_verse_end: end.1,
        votes: 9,
    }
}

async fn state(rows: &[bible::CrossReference]) -> AppState {
    state_with(seb(), rows).await
}

async fn state_with(seb: Vec<Book>, rows: &[bible::CrossReference]) -> AppState {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, KJV, kjv()).await;
    seed(&state, SEB, seb).await;
    let source = StudySource {
        code: "openbible-xref".to_string(),
        name: "OpenBible.info".to_string(),
        license: "CC BY".to_string(),
        source_digest: "digest".to_string(),
    };
    state
        .repository()
        .replace_bible_cross_references(&source, rows)
        .await
        .expect("seed references");
    state
}

async fn refs(state: &AppState, translation: &str, at: (&str, u16, u16)) -> Vec<CrossReference> {
    let ask = CrossReferencesAsk {
        translation: translation.to_string(),
        book_code: at.0.to_string(),
        chapter: at.1,
        verse: at.2,
        limit: None,
    };
    let CrossReferences { total, items } = state
        .study_cross_references(&ask)
        .await
        .expect("read")
        .expect("known");
    assert_eq!(total, items.len());
    items
}

fn shown(item: &CrossReference) -> (&str, u16, u16, u16, u16) {
    (
        item.book_code.as_str(),
        item.chapter,
        item.verse,
        item.chapter_end,
        item.verse_end,
    )
}

#[tokio::test]
async fn an_seb_joel_4_verse_asks_the_kjv_joel_3_verse() {
    // KJV Joel 3:8 → Acts 1:2; the SEB reads it as Joel 4:8.
    let state = state(&[row((29, 3, 8), (44, 1, 2), (1, 2))]).await;
    let items = refs(&state, SEB, ("JOL", 4, 8)).await;
    assert_eq!(items.len(), 1, "SEB Joel 4:8 = KJV Joel 3:8");
    assert_eq!(items[0].text, "slk-seb ACT 1:2");
    let kjv = refs(&state, KJV, ("JOL", 3, 8)).await;
    assert_eq!(kjv.len(), 1, "the KJV asks with its own numbers");
}

#[tokio::test]
async fn an_seb_joel_3_verse_is_never_the_kjv_joel_3_verse() {
    // KJV Joel 3:1 (= SEB 4:1) and KJV Joel 2:28 (= SEB 3:1) have other rows.
    let state = state(&[
        row((29, 3, 1), (44, 1, 3), (1, 3)),
        row((29, 2, 28), (44, 1, 4), (1, 4)),
    ])
    .await;
    let items = refs(&state, SEB, ("JOL", 3, 1)).await;
    let texts: Vec<_> = items.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(texts, vec!["slk-seb ACT 1:4"]);
}

#[tokio::test]
async fn a_titled_psalm_verse_asks_the_kjv_verse_behind_the_title() {
    // KJV Ps 60:1 = SEB 60:3 (after two title verses), KJV 60:8 = SEB 60:10.
    let state = state(&[
        row((19, 60, 1), (44, 1, 1), (1, 1)),
        row((19, 60, 8), (44, 1, 5), (1, 5)),
        row((19, 60, 3), (44, 2, 1), (2, 1)),
    ])
    .await;
    let texts = |items: Vec<CrossReference>| -> Vec<String> {
        items.into_iter().map(|item| item.text).collect()
    };
    assert_eq!(
        texts(refs(&state, SEB, ("PSA", 60, 3)).await),
        ["slk-seb ACT 1:1"]
    );
    assert_eq!(
        texts(refs(&state, SEB, ("PSA", 60, 10)).await),
        ["slk-seb ACT 1:5"]
    );
    assert_eq!(
        texts(refs(&state, SEB, ("PSA", 60, 1)).await),
        ["slk-seb ACT 1:1"],
        "the title is the KJV's verse 1"
    );
}

#[tokio::test]
async fn a_joel_target_opens_where_the_seb_numbers_it() {
    // Acts 2:17 → KJV Joel 2:28-32 = SEB Joel 3:1-5, read from the SEB itself.
    let state = state(&[row((44, 2, 17), (29, 2, 28), (2, 32))]).await;
    let items = refs(&state, SEB, ("ACT", 2, 17)).await;
    assert_eq!(shown(&items[0]), ("JOL", 3, 1, 3, 5));
    assert_eq!(items[0].label, "Joel 3:1-5");
    assert_eq!(
        items[0].text,
        "slk-seb JOL 3:1 slk-seb JOL 3:2 slk-seb JOL 3:3 slk-seb JOL 3:4 slk-seb JOL 3:5"
    );
    assert_eq!(items[0].fallback_translation, None);
    let kjv = refs(&state, KJV, ("ACT", 2, 17)).await;
    assert_eq!(
        shown(&kjv[0]),
        ("JOL", 2, 28, 2, 32),
        "the KJV keeps its own"
    );
}

#[tokio::test]
async fn a_kjv_joel_3_target_is_seb_joel_4() {
    let state = state(&[row((44, 1, 1), (29, 3, 8), (3, 8))]).await;
    let items = refs(&state, SEB, ("ACT", 1, 1)).await;
    assert_eq!(shown(&items[0]), ("JOL", 4, 8, 4, 8));
    assert_eq!(items[0].label, "Joel 4:8");
    assert_eq!(items[0].text, "slk-seb JOL 4:8");
}

#[tokio::test]
async fn a_titled_psalm_target_shifts_by_the_title() {
    let state = state(&[
        row((44, 1, 1), (19, 60, 8), (60, 8)),
        row((44, 1, 2), (19, 60, 1), (60, 1)),
    ])
    .await;
    let later = refs(&state, SEB, ("ACT", 1, 1)).await;
    assert_eq!(shown(&later[0]), ("PSA", 60, 10, 60, 10));
    assert_eq!(later[0].text, "slk-seb PSA 60:10");
    // KJV verse 1 holds the title: the SEB's title verses and its first verse.
    let first = refs(&state, SEB, ("ACT", 1, 2)).await;
    assert_eq!(shown(&first[0]), ("PSA", 60, 1, 60, 3));
    assert_eq!(first[0].label, "Psalms 60:1-3");
}

#[tokio::test]
async fn an_end_past_a_shifted_chapter_is_clamped_in_the_translations_numbering() {
    // A made-up SEB whose Joel 4 (= KJV Joel 3) is a verse shorter: KJV 3:18-21
    // ends at SEB 4:20, never at "3:21" read as the SEB's own chapter 3.
    let mut seb = seb();
    seb[0].3 = vec![20, 27, 5, 20];
    let state = state_with(seb, &[row((44, 1, 1), (29, 3, 18), (3, 21))]).await;
    let items = refs(&state, SEB, ("ACT", 1, 1)).await;
    assert_eq!(shown(&items[0]), ("JOL", 4, 18, 4, 20));
    assert_eq!(items[0].label, "Joel 4:18-20");
    assert_eq!(items[0].fallback_translation, None);
}

#[tokio::test]
async fn a_start_no_count_places_reads_the_kjv_under_its_own_numbers() {
    // The same SEB: KJV Joel 3:21 has no exact counterpart in SEB Joel 4.
    let mut seb = seb();
    seb[0].3 = vec![20, 27, 5, 20];
    let state = state_with(seb, &[row((44, 1, 1), (29, 3, 21), (3, 21))]).await;
    let items = refs(&state, SEB, ("ACT", 1, 1)).await;
    assert_eq!(shown(&items[0]), ("JOL", 3, 21, 3, 21));
    assert_eq!(items[0].text, "eng-kjv JOL 3:21");
    assert_eq!(items[0].fallback_translation.as_deref(), Some(KJV));
}
