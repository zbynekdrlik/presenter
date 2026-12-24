//! #851 P3: sermon slides through the real composer and the commit path
//! (spec §7.4, §7.5, §13). SEB / KJV Hebrews 11:1-3 rows are seeded into the
//! in-memory repository; the NLT comes from a mock API (an external network
//! service, the one thing tests may mock).

use super::generate::stable_slide_id;
use super::*;
use crate::bible_remote::{NltClient, NLT_CODE};
use crate::live::LiveEvent;
use crate::state::AppState;
use crate::tracing_capture::{quoted, Capture};
use chrono::{Days, Utc};
use presenter_core::bible::running_text::Side;
use presenter_core::bible::sermon::{text_of_marks, SourceVerse, VerseMarks, WordMarks};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{
    BiblePassage, BiblePreferences, BiblePresentationId, BibleReference, BibleSlideId,
    BibleTranslation,
};
use presenter_persistence::{NewSermon, SermonItemRecord, SermonRecord, SermonWrite};
use std::time::Duration;
use uuid::Uuid;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

/// SEB Heb 11:1 (the mockup's verse) and two made-up verses after it.
const SEB: [&str; 3] = [
    "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,",
    "Pre ňu dostali starší dobré svedectvo.",
    "Vierou poznávame, že svety vznikli Božím slovom.",
];
/// KJV Heb 11:1-3 (public domain), shortened at the end of verse 3.
const KJV: [&str; 3] = [
    "Now faith is the substance of things hoped for, the evidence of things not seen.",
    "For by it the elders obtained a good report.",
    "Through faith we understand that the worlds were framed by the word of God.",
];

async fn seed(state: &AppState, code: &str, language: &str, book: &str, texts: &[&str]) {
    let translation = BibleTranslation::new(code, code, language);
    let mut passages = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        let verse = index as u16 + 1;
        let reference =
            BibleReference::new_with_code(book, "HEB", 58, 11, verse, verse).expect("reference");
        passages.push(BiblePassage::new(
            reference,
            translation.clone(),
            (*text).to_string(),
        ));
    }
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed translation");
}

async fn hebrews() -> AppState {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "slk-seb", "sk", "Hebrejom", &SEB).await;
    seed(&state, "eng-kjv", "en", "Hebrews", &KJV).await;
    state
}

fn sermon(secondary: Option<&str>) -> SermonRecord {
    SermonRecord {
        id: BiblePresentationId::new(),
        title: "Kázeň".to_string(),
        service_date: local_today(),
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: secondary.map(str::to_string),
        author_email: None,
        revision: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

/// An SEB Hebrews 11 item over `verses` (1-based, contiguous) with the words of
/// `struck` taken out.
fn item(verses: std::ops::RangeInclusive<u16>, struck: &[(u16, &[u16])]) -> SermonItemRecord {
    let source: Vec<SourceVerse> = verses
        .clone()
        .map(|verse| SourceVerse {
            verse,
            text: SEB[usize::from(verse - 1)].to_string(),
        })
        .collect();
    let marks = WordMarks(
        struck
            .iter()
            .map(|(verse, deleted)| {
                let marks = VerseMarks {
                    deleted: deleted.to_vec(),
                    emphasized: Vec::new(),
                };
                (*verse, marks)
            })
            .collect(),
    );
    let edited = text_of_marks(&source, &marks);
    SermonItemRecord {
        id: Uuid::new_v4(),
        translation_code: "slk-seb".to_string(),
        book_code: "HEB".to_string(),
        book_number: 58,
        book_name: "Hebrejom".to_string(),
        chapter: 11,
        verse_start: *verses.start(),
        verse_end: *verses.end(),
        source,
        edited,
        slide_count: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

/// Hebrews 11:1 as the preacher cut it to `1a`.
const CUT: &str = "#Viera# je zárukou toho, v čo dúfame";

async fn set_limit(state: &AppState, limit: u32) {
    state
        .set_bible_preferences(BiblePreferences::default().with_character_limit(limit))
        .await
        .expect("preferences");
}

#[tokio::test]
async fn an_item_becomes_a_slide_with_its_computed_label() {
    let state = hebrews().await;
    let mut emphasized = item(1..=1, &[]);
    emphasized.edited = Some(CUT.to_string());

    let generated = state
        .generate_sermon_slides(&sermon(None), &[emphasized.clone()])
        .await
        .expect("generate");

    assert_eq!(generated.slide_counts, [1]);
    let slide = &generated.slides[0];
    assert_eq!(slide.main.value(), "1. VIERA je zárukou toho, v čo dúfame");
    assert_eq!(slide.main_reference, "Hebrejom 11:1a (SEB)");
    assert_eq!(slide.secondary.value(), "");
    assert_eq!(slide.id, stable_slide_id(emphasized.id, 0));
    let metadata = slide.metadata.as_ref().expect("bible metadata");
    assert_eq!(
        (metadata.book_code.as_deref(), metadata.chapter),
        (Some("HEB"), 11)
    );
    assert!(generated.warnings.is_empty());
}

#[tokio::test]
async fn sermon_slides_obey_the_828_limits() {
    let state = hebrews().await;
    let whole = item(1..=3, &[]);
    set_limit(&state, 100).await;

    let main_only = state
        .generate_sermon_slides(&sermon(None), std::slice::from_ref(&whole))
        .await
        .expect("main only");
    let with_kjv = state
        .generate_sermon_slides(&sermon(Some("eng-kjv")), std::slice::from_ref(&whole))
        .await
        .expect("with KJV");
    set_limit(&state, 60).await;
    let narrow = state
        .generate_sermon_slides(&sermon(None), &[whole])
        .await
        .expect("narrow");

    // 2 + 3 SEB lines fit 100 chars; their KJV lines (126) do not: the longer decides.
    assert_eq!(main_only.slide_counts, [2]);
    assert_eq!(with_kjv.slide_counts, [3]);
    // #1026: the limit is a hard maximum — verse 1 (71 characters) does not
    // fit 60, so it is split into two parts (1a, 1b) of at most 60.
    assert_eq!(narrow.slide_counts, [4]);
    assert!(narrow.slides[0].main.value().starts_with("1a. "));
    assert!(narrow.slides[1].main.value().starts_with("1b. "));
    for slide in &narrow.slides {
        assert!(
            slide.main.value().chars().count() <= 60,
            "{}",
            slide.main.value()
        );
    }
}

#[tokio::test]
async fn the_secondary_line_has_the_full_kept_verses_and_its_own_book() {
    let state = hebrews().await;
    let cut = item(1..=3, &[(1, &[7, 8, 9, 10, 11]), (2, &[0, 1, 2, 3, 4, 5])]);

    let generated = state
        .generate_sermon_slides(&sermon(Some("eng-kjv")), &[cut])
        .await
        .expect("generate");

    assert_eq!(generated.slides.len(), 1);
    let slide = &generated.slides[0];
    assert_eq!(slide.main_reference, "Hebrejom 11:1a, 3 (SEB)");
    assert_eq!(
        slide.main.value(),
        "1. Viera je zárukou toho, v čo dúfame 3. Vierou poznávame, že svety vznikli Božím slovom."
    );
    assert_eq!(slide.secondary_reference, "Hebrews 11:1, 3 (KJV)");
    assert_eq!(
        slide.secondary.value(),
        format!("1. {} 3. {}", KJV[0], KJV[2])
    );
}

#[tokio::test]
async fn slide_ids_are_stable_across_a_regeneration() {
    let state = hebrews().await;
    let items = [item(1..=1, &[]), item(2..=3, &[])];

    let first = state
        .generate_sermon_slides(&sermon(None), &items)
        .await
        .expect("first");
    let second = state
        .generate_sermon_slides(&sermon(None), &items)
        .await
        .expect("second");

    let first_ids: Vec<_> = first.slides.iter().map(|slide| slide.id).collect();
    let second_ids: Vec<_> = second.slides.iter().map(|slide| slide.id).collect();
    assert_eq!(first_ids, second_ids);
    assert_eq!(
        first_ids,
        [
            stable_slide_id(items[0].id, 0),
            stable_slide_id(items[1].id, 0)
        ]
    );
}

#[tokio::test]
async fn an_unavailable_nlt_gives_slides_without_the_line_and_a_warning() {
    let mut state = hebrews().await;
    let server = MockServer::start().await;
    Mock::given(path("/api/passages"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    state.set_test_nlt_client(NltClient::for_test(&server.uri(), Duration::from_secs(5)));

    let generated = state
        .generate_sermon_slides(&sermon(Some(NLT_CODE)), &[item(1..=2, &[])])
        .await
        .expect("a failed secondary never fails the write");

    assert_eq!(generated.slide_counts, [1]);
    assert_eq!(generated.slides[0].secondary.value(), "");
    assert_eq!(generated.slides[0].secondary_reference, "");
    assert_eq!(generated.warnings.len(), 1, "{:?}", generated.warnings);
    assert!(generated.warnings[0].ends_with("sekundárny preklad vynechaný"));
}

#[tokio::test]
async fn an_item_with_every_word_struck_has_no_slides() {
    let state = hebrews().await;
    let struck = item(2..=2, &[(2, &[0, 1, 2, 3, 4, 5])]);

    let generated = state
        .generate_sermon_slides(&sermon(None), &[struck, item(3..=3, &[])])
        .await
        .expect("generate");

    assert_eq!(generated.slide_counts, [0, 1]);
    assert_eq!(generated.slides.len(), 1);
}

#[tokio::test]
async fn an_item_of_a_removed_translation_still_renders_from_its_snapshot() {
    let state = hebrews().await;
    let mut gone = item(1..=1, &[]);
    gone.translation_code = "slk-gone".to_string();

    let generated = state
        .generate_sermon_slides(&sermon(None), &[gone])
        .await
        .expect("generate");

    assert_eq!(generated.slide_counts, [1]);
    assert_eq!(generated.slides[0].main_reference, "Hebrejom 11:1 (GONE)");
}

/// A stored sermon dated `date` holding `items` (revision 1, no slides yet).
async fn stored_sermon(
    state: &AppState,
    date: chrono::NaiveDate,
    items: Vec<SermonItemRecord>,
) -> BiblePresentationId {
    let new = NewSermon {
        title: "Kázeň".to_string(),
        service_date: date,
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: None,
        author_email: None,
    };
    let created = state
        .repository()
        .create_sermon(&new)
        .await
        .expect("create");
    let write = SermonWrite {
        expected_revision: 0,
        title: "Kázeň".to_string(),
        service_date: date,
        secondary_translation_code: None,
        items,
        slides: Vec::new(),
    };
    state
        .repository()
        .save_sermon_change(created.id, &write)
        .await
        .expect("seed write");
    created.id
}

#[tokio::test]
async fn a_new_character_limit_regenerates_future_sermons_only() {
    let state = hebrews().await;
    let today = local_today();
    let past_date = today.checked_sub_days(Days::new(7)).expect("a week ago");
    let future = stored_sermon(&state, today, vec![item(1..=3, &[])]).await;
    let past = stored_sermon(&state, past_date, vec![item(1..=3, &[])]).await;
    let mut events = state.live_hub().subscribe();
    let capture = Capture::install();

    set_limit(&state, 60).await;

    let fetch = |id| {
        let state = state.clone();
        async move {
            state
                .repository()
                .fetch_sermon(id)
                .await
                .expect("fetch")
                .expect("sermon")
        }
    };
    let future_now = fetch(future).await;
    assert_eq!(future_now.sermon.revision, 2);
    // #1026: verse 1 (71 characters) is split into two parts at 60.
    assert_eq!(future_now.items[0].slide_count, 4);
    let future_slides = state
        .bible_presentation_detail(future)
        .await
        .expect("detail")
        .expect("presentation")
        .slides;
    assert_eq!(future_slides.len(), 4);
    assert_eq!(fetch(past).await.sermon.revision, 1);
    let mut changed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let LiveEvent::BibleSlidesChanged { presentation_id } = event {
            changed.push(presentation_id);
        }
    }
    assert_eq!(changed, [future.to_string()]);
    let writes: Vec<_> = capture
        .events("presenter::bible::sermon")
        .into_iter()
        .filter(|line| line.field("message") == Some("sermon write"))
        .collect();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].level, tracing::Level::INFO);
    assert_eq!(writes[0].field("op"), Some(quoted("regenerate").as_str()));
    assert_eq!(
        writes[0].field("client_ip"),
        Some(quoted("system").as_str())
    );
    assert_eq!(writes[0].field("author"), Some(quoted("-").as_str()));
    assert_eq!(writes[0].field("slides"), Some("4"));

    set_limit(&state, 60).await;
    assert_eq!(
        fetch(future).await.sermon.revision,
        2,
        "same limit, no pass"
    );
}

// ---- #851 P4a: the sermon reads ---------------------------------------------

fn date(text: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("date")
}

#[tokio::test]
async fn the_detail_names_items_and_owns_their_slides() {
    let state = hebrews().await;
    let cut = item(1..=1, &[(1, &[7, 8, 9, 10, 11])]);
    let id = stored_sermon(&state, local_today(), vec![cut, item(2..=3, &[])]).await;
    state.regenerate_future_sermons(local_today()).await;

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");

    assert_eq!(detail.sermon.revision, 2);
    let labels: Vec<&str> = detail
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(labels, ["Hebrejom 11:1a (SEB)", "Hebrejom 11:2-3 (SEB)"]);
    assert_eq!(
        detail.items[0].rendered_text,
        "1. Viera je zárukou toho, v čo dúfame"
    );
    let owners: Vec<Uuid> = detail.slides.iter().map(|slide| slide.item_id).collect();
    assert_eq!(
        owners,
        [detail.items[0].record.id, detail.items[1].record.id]
    );
    assert_eq!(detail.items[0].slide_ids, [detail.slides[0].slide.id]);
    assert!(detail.items.iter().all(|item| !item.source_changed));
    assert!(detail.warnings.is_empty());
    let unknown = state
        .sermon_detail(BiblePresentationId::new())
        .await
        .expect("detail");
    assert!(unknown.is_none());
}

#[tokio::test]
async fn a_changed_database_text_flags_the_item_and_keeps_its_snapshot() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), vec![item(1..=2, &[])]).await;

    seed(
        &state,
        "slk-seb",
        "sk",
        "Hebrejom",
        &[SEB[0], "Iné znenie druhého verša.", SEB[2]],
    )
    .await;

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert!(detail.items[0].source_changed);
    assert_eq!(
        detail.items[0].record.source[1].text, SEB[1],
        "the snapshot stays"
    );
}

#[tokio::test]
async fn the_list_carries_the_server_dates_and_today_lists_todays_sermons() {
    let state = hebrews().await;
    let today = local_today();
    let tomorrow = today.checked_add_days(Days::new(1)).expect("tomorrow");
    let todays = stored_sermon(&state, today, Vec::new()).await;
    stored_sermon(&state, tomorrow, Vec::new()).await;

    let list = state.list_sermons(date("2026-10-14")).await.expect("list");
    let on: Vec<BiblePresentationId> = state
        .sermons_on(today)
        .await
        .expect("today")
        .into_iter()
        .map(|detail| detail.sermon.id)
        .collect();

    assert_eq!(list.today, date("2026-10-14"));
    assert_eq!(list.default_service_date, date("2026-10-18"));
    assert_eq!(list.sermons.len(), 2);
    assert_eq!(on, [todays]);
}

// ---- #851 P4b: create, delete, the slide guard -------------------------------

fn preacher() -> SermonOrigin {
    SermonOrigin {
        author: Some("preacher@example.org".to_string()),
        client_ip: "203.0.113.9".to_string(),
    }
}

fn refusal(err: &anyhow::Error) -> Option<String> {
    err.downcast_ref::<SermonRefusal>()
        .map(|refusal| refusal.0.clone())
}

/// A new SEB sermon for today with no secondary line.
async fn new_sermon(state: &AppState) -> SermonDetail {
    let draft = SermonDraft {
        service_date: Some(local_today()),
        default_translation: Some("slk-seb".to_string()),
        ..SermonDraft::default()
    };
    state
        .create_sermon(draft, local_today(), &preacher())
        .await
        .expect("create")
}

#[tokio::test]
async fn create_takes_the_server_dates_and_the_bible_preferences() {
    let state = hebrews().await;
    state
        .set_bible_preferences(
            BiblePreferences::default()
                .with_main_translation(Some("slk-seb".to_string()))
                .with_secondary_translation(Some("eng-kjv".to_string())),
        )
        .await
        .expect("preferences");

    let created = state
        .create_sermon(SermonDraft::default(), date("2026-10-14"), &preacher())
        .await
        .expect("create");

    let sermon = &created.sermon;
    assert_eq!(sermon.service_date, date("2026-10-18"));
    assert_eq!(sermon.title, "Kázeň 18. 10. 2026");
    assert_eq!(sermon.default_translation_code, "slk-seb");
    // #937: the preference's secondary is the live console's, never a new
    // sermon's — nobody chose a bilingual sermon.
    assert_eq!(sermon.secondary_translation_code, None);
    assert_eq!(sermon.author_email.as_deref(), Some("preacher@example.org"));
    assert_eq!(sermon.revision, 0);
    let nlt = SermonDraft {
        default_translation: Some(NLT_CODE.to_string()),
        ..SermonDraft::default()
    };
    let err = state
        .create_sermon(nlt, date("2026-10-14"), &preacher())
        .await
        .expect_err("the NLT is never an item translation");
    assert_eq!(
        refusal(&err).as_deref(),
        Some("NLT sa do kázne neukladá — vyber iný preklad")
    );
}

/// #937 (owner 2026-11-12: "vyrobilo to nejake dvojjazicne slidy"): a sermon
/// made with no secondary has single-language slides even while the Bible
/// preference names one.
#[tokio::test]
async fn a_new_sermon_has_no_secondary_line_unless_one_is_picked() {
    let state = hebrews().await;
    state
        .set_bible_preferences(
            BiblePreferences::default()
                .with_main_translation(Some("slk-seb".to_string()))
                .with_secondary_translation(Some("eng-kjv".to_string())),
        )
        .await
        .expect("preferences");
    let created = state
        .create_sermon(SermonDraft::default(), date("2026-10-14"), &preacher())
        .await
        .expect("create");
    assert_eq!(created.sermon.secondary_translation_code, None);
    let added = state
        .add_sermon_item(
            created.sermon.id,
            created.sermon.revision,
            None,
            &range("slk-seb", "HEB", 1..=2),
            None,
            &preacher(),
        )
        .await
        .expect("add");
    assert_eq!(added.slides.len(), 1);
    assert_eq!(added.slides[0].slide.secondary.value(), "");
    assert_eq!(added.slides[0].slide.secondary_reference, "");
}

#[tokio::test]
async fn deleting_only_deletes_sermons_and_logs_with_the_author() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let plain = state
        .create_bible_presentation("Ad hoc")
        .await
        .expect("plain presentation");
    let capture = Capture::install();

    let err = state
        .delete_sermon(plain.id, &preacher())
        .await
        .expect_err("a plain presentation is no sermon");
    state.delete_sermon(id, &preacher()).await.expect("delete");

    assert!(matches!(
        err.downcast_ref::<presenter_persistence::RepositoryError>(),
        Some(presenter_persistence::RepositoryError::NotFound(_))
    ));
    assert!(state.sermon_detail(id).await.expect("detail").is_none());
    let writes: Vec<_> = capture
        .events("presenter::bible::sermon")
        .into_iter()
        .filter(|line| line.field("message") == Some("sermon write"))
        .collect();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].field("op"), Some(quoted("delete").as_str()));
    assert_eq!(
        writes[0].field("author"),
        Some(quoted("preacher@example.org").as_str())
    );
    assert_eq!(
        writes[0].field("client_ip"),
        Some(quoted("203.0.113.9").as_str())
    );
    assert_eq!(writes[0].field("sermon_id"), Some(id.to_string().as_str()));
}

#[tokio::test]
async fn sermon_slides_are_read_only_on_the_presentation_paths() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), vec![item(1..=3, &[])]).await;
    state.regenerate_future_sermons(local_today()).await;
    let slides = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon")
        .slides;
    let slide_id = slides[0].slide.id;

    // #917: append, delete and reorder map to the items (tests below); a slide's
    // text is still generated from its item. #939: the AI's
    // update_bible_presentation (replace every slide) is refused the same way.
    let refusals = [
        state
            .update_bible_slide(
                id,
                slide_id,
                "x".into(),
                "y".into(),
                String::new(),
                String::new(),
                None,
            )
            .await
            .map(|_| ()),
        state
            .replace_bible_presentation_slides(id, Vec::new())
            .await,
    ];

    for refused in refusals {
        let err = refused.expect_err("a sermon's slides are generated");
        assert!(matches!(
            err.downcast_ref::<presenter_persistence::RepositoryError>(),
            Some(presenter_persistence::RepositoryError::Conflict(
                super::guard::SERMON_SLIDES_REFUSAL
            ))
        ));
    }
    state
        .rename_bible_presentation(id, "Nový názov")
        .await
        .expect("rename stays allowed");
    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert_eq!(detail.sermon.title, "Nový názov");
    assert_eq!(detail.slides.len(), slides.len());
}

// ---- #851 P4c: add and edit items --------------------------------------------

fn range(translation: &str, book_code: &str, verses: std::ops::RangeInclusive<u16>) -> ItemRange {
    ItemRange {
        translation: translation.to_string(),
        book_code: book_code.to_string(),
        chapter: 11,
        verse_start: *verses.start(),
        verse_end: *verses.end(),
    }
}

#[tokio::test]
async fn an_added_item_snapshots_the_text_and_owns_its_slides() {
    let state = hebrews().await;
    let sermon = new_sermon(&state).await;

    let detail = state
        .add_sermon_item(
            sermon.sermon.id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=3),
            None,
            &preacher(),
        )
        .await
        .expect("add");

    assert_eq!(detail.sermon.revision, 1);
    let item = &detail.items[0];
    let texts: Vec<&str> = item.record.source.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(texts, SEB);
    assert_eq!(item.record.book_name, "Hebrejom");
    assert_eq!(item.label, "Hebrejom 11:1-3 (SEB)");
    assert!(!item.source_changed);
    assert_eq!(detail.slides.len(), 1);
    assert_eq!(detail.slides[0].item_id, item.record.id);
    assert_eq!(item.slide_ids, [detail.slides[0].slide.id]);
    assert!(item.rendered_text.starts_with("1. Viera je zárukou"));
}

#[tokio::test]
async fn item_refusals_name_the_problem_in_slovak() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let cases = [
        (
            range(NLT_CODE, "HEB", 1..=1),
            "NLT sa do kázne neukladá — vyber iný preklad",
        ),
        (
            range("slk-seb", "HEB", 1..=61),
            "Položka môže mať najviac 60 veršov",
        ),
        (
            range("slk-seb", "HEB", 1..=5),
            "HEB 11:1-5 nie je celé v preklade SEB",
        ),
        (range("slk-seb", "XYZ", 1..=1), "Neznáma kniha XYZ"),
        (
            range("slk-xyz", "HEB", 1..=1),
            "Preklad slk-xyz nie je nainštalovaný",
        ),
        (
            ItemRange {
                verse_start: 3,
                verse_end: 2,
                ..range("slk-seb", "HEB", 1..=1)
            },
            "Neplatný rozsah veršov",
        ),
    ];

    for (bad, message) in cases {
        let err = state
            .add_sermon_item(id, 0, None, &bad, None, &preacher())
            .await
            .expect_err("refused");
        assert_eq!(refusal(&err).as_deref(), Some(message), "{bad:?}");
    }
    let unchanged = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert_eq!(unchanged.sermon.revision, 0);
}

#[tokio::test]
async fn an_item_takes_the_preachers_text_and_gives_the_bibles_back() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let added = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=1),
            None,
            &preacher(),
        )
        .await
        .expect("add");
    let item_id = added.items[0].record.id;

    let edited = state
        .set_sermon_item_text(id, item_id, 1, Some(CUT), &preacher())
        .await
        .expect("edit");

    let stored = &edited.items[0];
    assert_eq!(stored.record.edited.as_deref(), Some(CUT));
    assert_eq!(stored.label, "Hebrejom 11:1a (SEB)");
    assert_eq!(
        edited.slides[0].slide.main.value(),
        "1. VIERA je zárukou toho, v čo dúfame"
    );
    // The Bible's own words, or nothing at all, are no text of his.
    for (revision, text) in [(2, Some(SEB[0])), (3, Some(" \n")), (4, None)] {
        let back = state
            .set_sermon_item_text(id, item_id, revision, text, &preacher())
            .await
            .expect("the Bible's text");
        assert_eq!(back.items[0].record.edited, None, "{text:?}");
        assert_eq!(back.items[0].label, "Hebrejom 11:1 (SEB)");
    }
    let long = "a".repeat(20_001);
    let err = state
        .set_sermon_item_text(id, item_id, 5, Some(&long), &preacher())
        .await
        .expect_err("too long");
    assert_eq!(
        refusal(&err).as_deref(),
        Some("Text môže mať najviac 20000 znakov")
    );
}

/// #1111 (owner 23.12.2026): an empty line = the verse alone on a slide.
#[tokio::test]
async fn an_empty_line_in_the_text_starts_a_slide_with_its_own_label() {
    let state = hebrews().await;
    set_limit(&state, 400).await;
    let mut parted = item(1..=3, &[]);
    parted.edited = Some(format!("1 {}\n\n2 {}\n3 {}", SEB[0], SEB[1], SEB[2]));

    let generated = state
        .generate_sermon_slides(
            &sermon(Some("eng-kjv")),
            &[parted.clone(), item(1..=3, &[])],
        )
        .await
        .expect("generate");

    assert_eq!(generated.slide_counts, [2, 1]);
    let shown: Vec<(&str, &str)> = generated
        .slides
        .iter()
        .map(|slide| {
            (
                slide.main_reference.as_str(),
                slide.secondary_reference.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("Hebrejom 11:1 (SEB)", "Hebrews 11:1 (KJV)"),
            ("Hebrejom 11:2-3 (SEB)", "Hebrews 11:2-3 (KJV)"),
            ("Hebrejom 11:1-3 (SEB)", "Hebrews 11:1-3 (KJV)"),
        ]
    );
    assert_eq!(generated.slides[0].main.value(), format!("1. {}", SEB[0]));
    assert_eq!(generated.slides[1].id, stable_slide_id(parted.id, 1));
}

#[tokio::test]
async fn a_saved_place_comes_with_its_own_text() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let added = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=1),
            Some(CUT),
            &preacher(),
        )
        .await
        .expect("add");
    assert_eq!(added.items[0].record.edited.as_deref(), Some(CUT));
    assert_eq!(
        added.slides[0].slide.main.value(),
        "1. VIERA je zárukou toho, v čo dúfame"
    );
}

#[tokio::test]
async fn an_item_grows_by_the_verse_beside_it_and_keeps_the_text() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let added = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 2..=2),
            Some("moje znenie"),
            &preacher(),
        )
        .await
        .expect("add");
    let item = &added.items[0];
    assert_eq!((item.verse_before, item.verse_after), (Some(1), Some(3)));
    let item_id = item.record.id;

    state
        .extend_sermon_item(id, item_id, 1, Side::After, &preacher())
        .await
        .expect("after");
    let grown = state
        .extend_sermon_item(id, item_id, 2, Side::Before, &preacher())
        .await
        .expect("before");

    let item = &grown.items[0];
    assert_eq!((item.record.verse_start, item.record.verse_end), (1, 3));
    assert_eq!((item.verse_before, item.verse_after), (None, None));
    let texts: Vec<&str> = item.record.source.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(texts, SEB);
    assert_eq!(
        item.record.edited,
        Some(format!("1 {}\n2 moje znenie\n3 {}", SEB[0], SEB[2]))
    );
    assert!(!item.source_changed);
    let err = state
        .extend_sermon_item(id, item_id, 3, Side::After, &preacher())
        .await
        .expect_err("the chapter ends");
    assert_eq!(refusal(&err).as_deref(), Some("Ďalší verš sa pridať nedá"));
}

#[tokio::test]
async fn a_stale_revision_is_refused_before_anything_changes() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=1),
            None,
            &preacher(),
        )
        .await
        .expect("add");

    let err = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 2..=2),
            None,
            &preacher(),
        )
        .await
        .expect_err("stale");

    assert!(matches!(
        err.downcast_ref::<presenter_persistence::RepositoryError>(),
        Some(presenter_persistence::RepositoryError::Conflict(
            presenter_persistence::SERMON_CONFLICT
        ))
    ));
    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert_eq!((detail.sermon.revision, detail.items.len()), (1, 1));
}

// ---- #851 P4d: item upkeep, reorder, update, regenerate ----------------------

/// A sermon with HEB 11:1 (verse 1 cut to `1a`) and HEB 11:2-3; revision 3.
async fn sermon_with_two_items(state: &AppState) -> SermonDetail {
    let id = new_sermon(state).await.sermon.id;
    let first = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=1),
            None,
            &preacher(),
        )
        .await
        .expect("add first");
    state
        .set_sermon_item_text(id, first.items[0].record.id, 1, Some(CUT), &preacher())
        .await
        .expect("edit");
    state
        .add_sermon_item(
            id,
            2,
            None,
            &range("slk-seb", "HEB", 2..=3),
            None,
            &preacher(),
        )
        .await
        .expect("add second")
}

#[tokio::test]
async fn changing_the_translation_resnapshots_and_drops_the_text() {
    let state = hebrews().await;
    let sermon = sermon_with_two_items(&state).await;
    let item_id = sermon.items[0].record.id;

    let changed = state
        .change_sermon_item_translation(sermon.sermon.id, item_id, 3, "eng-kjv", &preacher())
        .await
        .expect("translation");

    let item = &changed.items[0];
    assert_eq!(
        item.record.id, item_id,
        "the item keeps its id and its slide ids"
    );
    assert_eq!(item.record.translation_code, "eng-kjv");
    assert_eq!(item.record.book_name, "Hebrews");
    assert_eq!(item.record.edited, None);
    assert_eq!(item.label, "Hebrews 11:1 (KJV)");
    assert_eq!(item.record.source[0].text, KJV[0]);
}

#[tokio::test]
async fn refreshing_a_changed_text_drops_the_preachers_one() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let added = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-seb", "HEB", 1..=2),
            Some("1 moje\n2 znenie"),
            &preacher(),
        )
        .await
        .expect("add");
    let item_id = added.items[0].record.id;
    let same = state
        .refresh_sermon_item_source(id, item_id, 1, &preacher())
        .await
        .expect("nothing changed");
    assert_eq!(
        same.items[0].record.edited.as_deref(),
        Some("1 moje\n2 znenie")
    );
    seed(
        &state,
        "slk-seb",
        "sk",
        "Hebrejom",
        &[SEB[0], "Iné znenie druhého verša.", SEB[2]],
    )
    .await;

    let refreshed = state
        .refresh_sermon_item_source(id, item_id, 2, &preacher())
        .await
        .expect("refresh");

    let item = &refreshed.items[0];
    assert!(!item.source_changed);
    assert_eq!(item.record.source[1].text, "Iné znenie druhého verša.");
    assert_eq!(item.record.edited, None);
}

#[tokio::test]
async fn deleting_and_reordering_items() {
    let state = hebrews().await;
    let sermon = sermon_with_two_items(&state).await;
    let id = sermon.sermon.id;
    let (first, second) = (sermon.items[0].record.id, sermon.items[1].record.id);

    let reordered = state
        .reorder_sermon_items(id, 3, &[second, first], &preacher())
        .await
        .expect("reorder");
    let order: Vec<_> = reordered.items.iter().map(|item| item.record.id).collect();
    assert_eq!(order, [second, first]);
    assert_eq!(
        reordered.slides[0].item_id, second,
        "slides follow the items"
    );

    let stale_set = state
        .reorder_sermon_items(id, 4, &[second], &preacher())
        .await
        .expect_err("a different item set is a stale view");
    assert!(matches!(
        stale_set.downcast_ref::<presenter_persistence::RepositoryError>(),
        Some(presenter_persistence::RepositoryError::Conflict(_))
    ));

    let deleted = state
        .delete_sermon_item(id, second, 4, &preacher())
        .await
        .expect("delete item");
    let left: Vec<_> = deleted.items.iter().map(|item| item.record.id).collect();
    assert_eq!(left, [first]);
    assert_eq!(deleted.slides.len(), 1);
}

#[tokio::test]
async fn update_and_regenerate() {
    let state = hebrews().await;
    let sermon = sermon_with_two_items(&state).await;
    let id = sermon.sermon.id;
    let patch = SermonPatch {
        title: Some("  Viera  ".to_string()),
        service_date: Some(date("2026-10-25")),
        secondary_translation: Some(Some("eng-kjv".to_string())),
    };

    let updated = state
        .update_sermon(id, 3, patch, &preacher())
        .await
        .expect("update");

    assert_eq!(updated.sermon.title, "Viera");
    assert_eq!(updated.sermon.service_date, date("2026-10-25"));
    let presentation = state
        .bible_presentation_detail(id)
        .await
        .expect("detail")
        .expect("presentation");
    assert_eq!(presentation.name, "Viera");
    assert_eq!(
        presentation.slides[0].secondary_reference,
        "Hebrews 11:1 (KJV)"
    );
    let empty = SermonPatch {
        title: Some("  ".to_string()),
        ..SermonPatch::default()
    };
    let err = state
        .update_sermon(id, 4, empty, &preacher())
        .await
        .expect_err("empty title");
    assert_eq!(
        refusal(&err).as_deref(),
        Some("Názov kázne nesmie byť prázdny")
    );
    let regenerated = state
        .regenerate_sermon(id, 4, &preacher())
        .await
        .expect("regenerate");
    assert_eq!(regenerated.sermon.revision, 5);
}

// ---- #851: an outage never takes a prepared secondary line ------------------

/// A sermon dated today with an NLT secondary and `item`, stored with `slides`.
async fn nlt_sermon(
    state: &AppState,
    item: SermonItemRecord,
    slides: Vec<presenter_core::BiblePresentationSlide>,
) -> BiblePresentationId {
    let new = NewSermon {
        title: "Kázeň".to_string(),
        service_date: local_today(),
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: Some(NLT_CODE.to_string()),
        author_email: None,
    };
    let created = state
        .repository()
        .create_sermon(&new)
        .await
        .expect("create");
    let write = SermonWrite {
        expected_revision: 0,
        title: "Kázeň".to_string(),
        service_date: local_today(),
        secondary_translation_code: Some(NLT_CODE.to_string()),
        items: vec![item],
        slides,
    };
    state
        .repository()
        .save_sermon_change(created.id, &write)
        .await
        .expect("seed write");
    created.id
}

async fn nlt_down(state: &mut AppState) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/api/passages"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    state.set_test_nlt_client(NltClient::for_test(&server.uri(), Duration::from_secs(5)));
    server
}

#[tokio::test]
async fn an_outage_keeps_the_secondary_line_stored_earlier() {
    let mut state = hebrews().await;
    let heb = item(1..=2, &[]);
    let mut slides = state
        .generate_sermon_slides(&sermon(Some("eng-kjv")), std::slice::from_ref(&heb))
        .await
        .expect("generate")
        .slides;
    for slide in &mut slides {
        if let Some(meta) = slide.metadata.as_mut() {
            meta.secondary_translation_code = Some(NLT_CODE.to_string());
        }
    }
    let id = nlt_sermon(&state, heb.clone(), slides).await;
    let _server = nlt_down(&mut state).await;
    let mut record = sermon(Some(NLT_CODE));
    record.id = id;

    let generated = state
        .generate_sermon_slides(&record, &[heb])
        .await
        .expect("generate");

    assert_eq!(generated.warnings, Vec::<String>::new());
    assert_eq!(
        generated.slides[0].secondary.value(),
        format!("1. {} 2. {}", KJV[0], KJV[1])
    );
    assert_eq!(
        generated.slides[0].secondary_reference,
        "Hebrews 11:1-2 (NLT)"
    );
}

#[tokio::test]
async fn the_limit_pass_leaves_a_sermon_it_cannot_complete() {
    let mut state = hebrews().await;
    let id = nlt_sermon(&state, item(1..=3, &[]), Vec::new()).await;
    let _server = nlt_down(&mut state).await;

    state.regenerate_future_sermons(local_today()).await;

    let snapshot = state
        .repository()
        .fetch_sermon(id)
        .await
        .expect("fetch")
        .expect("sermon");
    assert_eq!(snapshot.sermon.revision, 1);
    assert_eq!(snapshot.items[0].slide_count, 0);
}

#[tokio::test]
async fn a_missing_line_shows_on_a_read() {
    let mut state = hebrews().await;
    let heb = item(1..=1, &[]);
    let id = nlt_sermon(&state, heb.clone(), Vec::new()).await;
    let _server = nlt_down(&mut state).await;
    let snapshot = state
        .repository()
        .fetch_sermon(id)
        .await
        .expect("fetch")
        .expect("sermon");
    state
        .commit_sermon(commit::SermonChange {
            op: SermonOp::Regenerate,
            origin: &SermonOrigin {
                author: None,
                client_ip: "192.0.2.7".to_string(),
            },
            expected_revision: snapshot.sermon.revision,
            sermon: snapshot.sermon,
            items: snapshot.items,
            item_id: None,
        })
        .await
        .expect("a person's write stores what it has");

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");

    assert!(detail.secondary_missing);
    assert_eq!(detail.slides.len(), 1);
}

#[tokio::test]
async fn a_secondary_equal_to_the_item_translation_adds_no_line() {
    let state = hebrews().await;
    let cut = item(1..=1, &[(1, &[7, 8, 9, 10, 11])]);

    let generated = state
        .generate_sermon_slides(&sermon(Some("slk-seb")), &[cut])
        .await
        .expect("generate");

    assert_eq!(generated.slides[0].secondary.value(), "");
    assert_eq!(generated.slides[0].secondary_reference, "");
}

#[tokio::test]
async fn deleting_a_sermon_as_a_presentation_logs_the_sermon_line() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), vec![item(1..=1, &[])]).await;
    let capture = Capture::install();

    state.delete_bible_presentation(id).await.expect("delete");

    let lines = capture.events("presenter::bible::sermon");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].field("op"), Some(quoted("delete").as_str()));
    assert!(state
        .repository()
        .fetch_sermon(id)
        .await
        .expect("fetch")
        .is_none());
}

#[tokio::test]
async fn a_range_with_a_hole_in_the_translation_is_refused() {
    let state = hebrews().await;
    let translation = BibleTranslation::new("slk-gap", "slk-gap", "sk");
    let passages = [1, 3]
        .iter()
        .map(|verse| {
            let reference =
                BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, *verse, *verse)
                    .expect("reference");
            BiblePassage::new(reference, translation.clone(), "Text.".to_string())
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation.clone(), passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    let id = new_sermon(&state).await.sermon.id;

    let err = state
        .add_sermon_item(
            id,
            0,
            None,
            &range("slk-gap", "HEB", 1..=3),
            None,
            &preacher(),
        )
        .await
        .expect_err("verse 2 is missing");

    assert_eq!(
        refusal(&err).as_deref(),
        Some("HEB 11:1-3 nie je celé v preklade GAP")
    );
}

// ---- #917: verses from the console become sermon items ----------------------

/// A slide as the operator console sends it: Hebrews 11 in `translation`.
fn console_slide(
    translation: &str,
    verses: &[(u16, u16)],
) -> presenter_core::BiblePresentationSlide {
    use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
    presenter_core::BiblePresentationSlide {
        id: presenter_core::BibleSlideId::new(),
        order: 0,
        main: presenter_core::SlideText::new("text").expect("text"),
        main_reference: "Hebrejom 11 (SEB)".to_string(),
        secondary: presenter_core::SlideText::new("").expect("empty"),
        secondary_reference: String::new(),
        metadata: Some(BibleSlideMetadata {
            translation_code: translation.to_string(),
            secondary_translation_code: None,
            book: "Hebrejom".to_string(),
            book_code: Some("HEB".to_string()),
            book_number: Some(58),
            chapter: 11,
            verses: verses
                .iter()
                .map(|(start, end)| BibleSlideVerseRef::new(*start, *end))
                .collect(),
            main_reference_label: None,
            translation_reference_label: None,
        }),
    }
}

#[tokio::test]
async fn console_verses_appended_to_a_sermon_become_one_item_per_passage() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), vec![item(1..=1, &[])]).await;
    let before = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");

    // One passage split over two slides (2, then 3) + the same verse in KJV.
    let presentation = state
        .append_bible_presentation_slides(
            id,
            vec![
                console_slide("slk-seb", &[(2, 2)]),
                console_slide("slk-seb", &[(3, 3)]),
                console_slide("eng-kjv", &[(1, 1)]),
            ],
        )
        .await
        .expect("a sermon takes verses from the console");

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    let items: Vec<(String, u16, u16)> = detail
        .items
        .iter()
        .map(|i| {
            (
                i.record.translation_code.clone(),
                i.record.verse_start,
                i.record.verse_end,
            )
        })
        .collect();
    assert_eq!(
        items,
        vec![
            ("slk-seb".to_string(), 1, 1),
            ("slk-seb".to_string(), 2, 3),
            ("eng-kjv".to_string(), 1, 1),
        ]
    );
    assert_eq!(detail.sermon.revision, before.sermon.revision + 1);
    assert_eq!(presentation.slides.len(), detail.slides.len());
    assert!(presentation.slides.len() > before.slides.len());
}

#[tokio::test]
async fn a_slide_without_verses_is_refused_for_a_sermon_with_a_slovak_reason() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), Vec::new()).await;
    let mut empty = console_slide("slk-seb", &[(1, 1)]);
    empty.metadata = None;

    let err = state
        .append_bible_presentation_slides(id, vec![empty])
        .await
        .expect_err("an empty slide is no verse");
    let refusal = err.downcast_ref::<SermonRefusal>().expect("422 refusal");
    assert_eq!(refusal.0, "Do kázne sa pridávajú len verše z Biblie");
    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert!(detail.items.is_empty());
}

// ---- #917: delete / reorder a sermon's slides from the console = its items ----

async fn two_item_sermon(state: &AppState) -> (BiblePresentationId, Vec<(Uuid, BibleSlideId)>) {
    let id = stored_sermon(
        state,
        local_today(),
        vec![item(1..=1, &[]), item(2..=3, &[])],
    )
    .await;
    state.regenerate_future_sermons(local_today()).await;
    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    let firsts = detail
        .items
        .iter()
        .map(|i| (i.record.id, i.slide_ids[0]))
        .collect();
    (id, firsts)
}

#[tokio::test]
async fn deleting_a_sermon_slide_deletes_its_item() {
    let state = hebrews().await;
    let (id, items) = two_item_sermon(&state).await;
    let before = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");

    let presentation = state
        .delete_bible_slide(id, items[1].1)
        .await
        .expect("the console deletes a sermon slide");

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    let left: Vec<Uuid> = detail.items.iter().map(|i| i.record.id).collect();
    assert_eq!(left, vec![items[0].0]);
    assert_eq!(detail.sermon.revision, before.sermon.revision + 1);
    assert_eq!(presentation.slides.len(), detail.slides.len());
}

#[tokio::test]
async fn reordering_sermon_slides_reorders_its_items() {
    let state = hebrews().await;
    let (id, items) = two_item_sermon(&state).await;

    state
        .reorder_bible_slides(id, vec![items[1].1, items[0].1])
        .await
        .expect("the console reorders a sermon");

    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    let order: Vec<Uuid> = detail.items.iter().map(|i| i.record.id).collect();
    assert_eq!(order, vec![items[1].0, items[0].0]);
}

#[tokio::test]
async fn deleting_an_unknown_sermon_slide_is_not_found() {
    let state = hebrews().await;
    let (id, _) = two_item_sermon(&state).await;
    let err = state
        .delete_bible_slide(id, BibleSlideId::new())
        .await
        .expect_err("unknown slide");
    assert!(matches!(
        err.downcast_ref::<presenter_persistence::RepositoryError>(),
        Some(presenter_persistence::RepositoryError::NotFound(_))
    ));
}

#[tokio::test]
async fn a_sermon_slide_whose_item_carries_the_pastors_cuts_is_not_deleted() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), vec![item(1..=1, &[(1, &[0])])]).await;
    state.regenerate_future_sermons(local_today()).await;
    let detail = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    let slide_id = detail.items[0].slide_ids[0];

    let err = state
        .delete_bible_slide(id, slide_id)
        .await
        .expect_err("the pastor's cuts are not thrown away from the console");
    let refusal = err.downcast_ref::<SermonRefusal>().expect("422 refusal");
    assert_eq!(
        refusal.0,
        "Táto snímka patrí k položke kázne s úpravami alebo s viacerými snímkami — zmaž ju v Štúdiu"
    );
    let after = state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon");
    assert_eq!(after.items.len(), 1);
}

/// #940: the injected "today" decides: 31 days past → archived (logged, the
/// lists told), 30 and 29 → kept, an already archived one keeps its archive
/// time; nothing is deleted.
#[tokio::test]
async fn sermons_more_than_a_month_past_go_to_the_archive() {
    let state = hebrews().await;
    let today = date("2026-11-12");
    let dated = |days: u64| today.checked_sub_days(Days::new(days)).expect("a date");
    let create = |service_date| {
        let state = state.clone();
        async move {
            let draft = SermonDraft {
                service_date: Some(service_date),
                default_translation: Some("slk-seb".to_string()),
                ..SermonDraft::default()
            };
            state
                .create_sermon(draft, service_date, &preacher())
                .await
                .expect("create")
                .sermon
                .id
        }
    };
    let old = create(dated(31)).await;
    let month = create(dated(30)).await;
    let recent = create(dated(29)).await;
    let done = create(dated(60)).await;
    state
        .archive_bible_presentation(done)
        .await
        .expect("archive");
    let archived_before = state
        .list_archived_bible_presentations()
        .await
        .expect("archive list");
    let mut events = state.live_hub().subscribe();
    let capture = Capture::install();

    let count = state.archive_old_sermons(today).await.expect("pass");

    assert_eq!(count, 1);
    let archived: Vec<_> = state
        .list_archived_bible_presentations()
        .await
        .expect("archive list")
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert_eq!(archived.len(), 2, "{archived:?}");
    assert!(archived.contains(&old) && archived.contains(&done));
    let active: Vec<_> = state
        .list_bible_presentations()
        .await
        .expect("active list")
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert!(
        active.contains(&month) && active.contains(&recent),
        "{active:?}"
    );
    assert!(!active.contains(&old));
    // The already archived one is no input of the pass (count 1, and the
    // only event names `old`); the repository keeps its archive time anyway.
    assert_eq!(archived_before.len(), 1);
    assert!(state
        .repository()
        .fetch_sermon(old)
        .await
        .expect("fetch")
        .is_some());
    let mut changed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let LiveEvent::BibleSlidesChanged { presentation_id } = event {
            changed.push(presentation_id);
        }
    }
    assert_eq!(changed, [old.to_string()]);
    let lines = capture.events_with_message("sermon archived automatically");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, tracing::Level::INFO);
    assert_eq!(lines[0].field("sermon_id"), Some(old.to_string().as_str()));
    assert_eq!(lines[0].field("service_date"), Some("2026-10-12"));

    assert_eq!(state.archive_old_sermons(today).await.expect("again"), 0);

    // A sermon the preacher restored stays restored: the same day, the next
    // day and after a restart (the mark is stored). The next day takes only
    // the sermon that crossed the cutoff since.
    state
        .restore_bible_presentation(old)
        .await
        .expect("restore");
    assert_eq!(state.archive_old_sermons(today).await.expect("same day"), 0);
    let tomorrow = today.checked_add_days(Days::new(1)).expect("a date");
    assert_eq!(
        state.archive_old_sermons(tomorrow).await.expect("next day"),
        1
    );
    let active: Vec<_> = state
        .list_bible_presentations()
        .await
        .expect("active list")
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert!(active.contains(&old), "restored stays: {active:?}");
    assert!(!active.contains(&month), "crossed the cutoff: {active:?}");
    assert!(active.contains(&recent));
}

/// #940: an unreadable mark looks at every older sermon once more.
#[tokio::test]
async fn an_unreadable_archive_mark_starts_from_the_beginning() {
    let state = hebrews().await;
    let today = date("2026-11-12");
    let draft = SermonDraft {
        service_date: Some(date("2026-09-01")),
        default_translation: Some("slk-seb".to_string()),
        ..SermonDraft::default()
    };
    let old = state
        .create_sermon(draft, today, &preacher())
        .await
        .expect("create")
        .sermon
        .id;
    state
        .repository()
        .set_app_setting(super::archive::ARCHIVED_THROUGH_KEY, "not a date")
        .await
        .expect("mark");
    assert_eq!(state.archive_old_sermons(today).await.expect("pass"), 1);
    let archived: Vec<_> = state
        .list_archived_bible_presentations()
        .await
        .expect("archive")
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert_eq!(archived, [old]);
    assert_eq!(
        state
            .repository()
            .get_app_setting(super::archive::ARCHIVED_THROUGH_KEY)
            .await
            .expect("read")
            .as_deref(),
        Some("2026-10-13")
    );
}
