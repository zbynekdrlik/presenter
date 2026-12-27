//! #851 P3, #1150: a sermon's text through the real composer and the commit
//! path (spec §7.4, §7.5, §13). SEB / KJV Hebrews 11:1-3 rows are seeded into
//! the in-memory repository; the NLT comes from a mock API (an external network
//! service, the one thing tests may mock).

use super::*;
use crate::live::LiveEvent;
use crate::state::AppState;
use chrono::{Days, Utc};
use presenter_api::bible::sermons::PlaceChange;
use presenter_core::bible::running_text::Side;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{
    BiblePassage, BiblePreferencesDraft, BiblePresentationId, BiblePresentationSlide,
    BibleReference, BibleSlideId, BibleTranslation,
};
use presenter_kit::capture::{quoted, Capture};
use presenter_persistence::{NewSermon, RepositoryError, SermonRecord, SermonWrite, StoredSetting};
use presenter_scripture::{NltConfig, NLT};
use std::time::Duration;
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

/// Hebrews 11:1 as the preacher cut it to `1a`.
const CUT: &str = "#Viera# je zárukou toho, v čo dúfame";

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

/// Hebrews 11 from `first` to `last` as the preacher's page has it.
fn passage(first: u16, last: u16) -> String {
    let verses = first..=last;
    if first == last {
        return format!("Hebrejom 11:{first} (SEB)\n{}", SEB[usize::from(first) - 1]);
    }
    let lines: Vec<String> = verses
        .map(|verse| format!("{verse} {}", SEB[usize::from(verse) - 1]))
        .collect();
    format!("Hebrejom 11:{first}-{last} (SEB)\n{}", lines.join("\n"))
}

fn sermon(secondary: Option<&str>, text: &str) -> SermonRecord {
    SermonRecord {
        id: BiblePresentationId::new(),
        title: "Kázeň".to_string(),
        service_date: local_today(),
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: secondary.map(str::to_string),
        author_email: None,
        text: text.to_string(),
        revision: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

async fn generated(
    state: &AppState,
    secondary: Option<&str>,
    text: &str,
    stored: &[BiblePresentationSlide],
) -> super::generate::GeneratedSermon {
    let sermon = sermon(secondary, text);
    let reading = state.read_sermon_text(&sermon).await.expect("reading");
    state
        .generate_sermon_slides(&sermon, &reading, stored)
        .await
        .expect("slides")
}

async fn set_limit(state: &AppState, limit: u32) {
    state
        .change_bible_preferences(BiblePreferencesDraft {
            character_limit: Some(limit),
            ..Default::default()
        })
        .await
        .expect("preferences");
}

/// Main reference and main text of every slide.
fn shown(slides: &[BiblePresentationSlide]) -> Vec<(&str, &str)> {
    slides
        .iter()
        .map(|slide| (slide.main_reference.as_str(), slide.main.value()))
        .collect()
}

fn references(slides: &[BiblePresentationSlide]) -> Vec<&str> {
    let named = slides.iter().map(|slide| slide.main_reference.as_str());
    named.collect()
}

fn date(text: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("date")
}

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

fn range(translation: &str, book_code: &str, verses: std::ops::RangeInclusive<u16>) -> VerseRange {
    VerseRange {
        translation: translation.to_string(),
        book_code: book_code.to_string(),
        chapter: 11,
        verse_start: *verses.start(),
        verse_end: *verses.end(),
    }
}

/// A stored sermon dated `date` (revision 1, no slides yet).
async fn stored_sermon(
    state: &AppState,
    date: chrono::NaiveDate,
    secondary: Option<&str>,
    text: &str,
) -> BiblePresentationId {
    let new = NewSermon {
        title: "Kázeň".to_string(),
        service_date: date,
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: secondary.map(str::to_string),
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
        secondary_translation_code: secondary.map(str::to_string),
        text: text.to_string(),
        slides: Vec::new(),
    };
    state
        .repository()
        .save_sermon_change(created.id, &write)
        .await
        .expect("seed write");
    created.id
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

/// A new sermon with `text` (revision 1).
async fn written(state: &AppState, text: &str) -> SermonDetail {
    let id = new_sermon(state).await.sermon.id;
    state
        .write_sermon_text(id, 0, text, &preacher())
        .await
        .expect("write")
}

async fn detail(state: &AppState, id: BiblePresentationId) -> SermonDetail {
    state
        .sermon_detail(id)
        .await
        .expect("detail")
        .expect("sermon")
}

fn slides_of(detail: &SermonDetail) -> Vec<BiblePresentationSlide> {
    detail
        .slides
        .iter()
        .map(|view| view.slide.clone())
        .collect()
}

// ---- the slides of a text ----------------------------------------------------

#[tokio::test]
async fn a_place_becomes_a_slide_with_its_computed_label() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}");

    let made = generated(&state, None, &text, &[]).await;

    let slide = &made.slides[0];
    assert_eq!(
        shown(&made.slides),
        [(
            "Hebrejom 11:1a (SEB)",
            "1. VIERA je zárukou toho, v čo dúfame"
        )]
    );
    assert_eq!(slide.secondary.value(), "");
    let metadata = slide.metadata.as_ref().expect("bible metadata");
    assert_eq!(
        (metadata.book_code.as_deref(), metadata.chapter),
        (Some("HEB"), 11)
    );
    assert!(made.warnings.is_empty());
}

/// #1150 (owner 27.12.2026): empty slides between the groups of verses.
#[tokio::test]
async fn an_empty_row_is_the_next_slide_a_second_one_an_empty_slide() {
    let state = hebrews().await;
    set_limit(&state, 400).await;
    let text = format!(
        "Tri veci o viere\n\n{}\n\n\nHebrejom 11:2-3 (SEB)\n2 {}\n\n3 {}\n\n\n\n#Záver#",
        passage(1, 1),
        SEB[1],
        SEB[2],
    );

    let made = generated(&state, Some("eng-kjv"), &text, &[]).await;

    let (first, second, third) = (
        format!("1. {}", SEB[0]),
        format!("2. {}", SEB[1]),
        format!("3. {}", SEB[2]),
    );
    assert_eq!(
        shown(&made.slides),
        [
            ("", "Tri veci o viere"),
            ("Hebrejom 11:1 (SEB)", first.as_str()),
            ("", ""),
            ("Hebrejom 11:2 (SEB)", second.as_str()),
            ("Hebrejom 11:3 (SEB)", third.as_str()),
            ("", ""),
            ("", ""),
            ("", "ZÁVER"),
        ]
    );
    let secondary: Vec<&str> = made
        .slides
        .iter()
        .map(|slide| slide.secondary_reference.as_str())
        .collect();
    assert_eq!(
        secondary,
        [
            "",
            "Hebrews 11:1 (KJV)",
            "",
            "Hebrews 11:2 (KJV)",
            "Hebrews 11:3 (KJV)",
            "",
            "",
            ""
        ]
    );
    assert!(made.slides[2].metadata.is_none());
}

#[tokio::test]
async fn sermon_slides_obey_the_828_limits() {
    let state = hebrews().await;
    let whole = passage(1, 3);
    set_limit(&state, 100).await;

    let main_only = generated(&state, None, &whole, &[]).await;
    let with_kjv = generated(&state, Some("eng-kjv"), &whole, &[]).await;
    set_limit(&state, 60).await;
    let narrow = generated(&state, None, &whole, &[]).await;

    // 2 + 3 SEB lines fit 100 chars; their KJV lines (126) do not: the longer decides.
    assert_eq!(main_only.slides.len(), 2);
    assert_eq!(with_kjv.slides.len(), 3);
    // #1026: the limit is a hard maximum — verse 1 (71 characters) does not
    // fit 60, so it is split into two parts (1a, 1b) of at most 60.
    assert_eq!(narrow.slides.len(), 4);
    assert!(narrow.slides[0].main.value().starts_with("1a. "));
    assert!(narrow.slides[1].main.value().starts_with("1b. "));
    for slide in &narrow.slides {
        let text = slide.main.value();
        assert!(text.chars().count() <= 60, "{text}");
    }
}

#[tokio::test]
async fn the_secondary_line_has_the_full_kept_verses_and_its_own_book() {
    let state = hebrews().await;
    let text = format!(
        "Hebrejom 11:1-3 (SEB)\n1 Viera je zárukou toho, v čo dúfame\n3 {}",
        SEB[2]
    );

    let made = generated(&state, Some("eng-kjv"), &text, &[]).await;

    assert_eq!(
        shown(&made.slides),
        [(
            "Hebrejom 11:1a, 3 (SEB)",
            "1. Viera je zárukou toho, v čo dúfame 3. Vierou poznávame, že svety vznikli Božím slovom."
        )]
    );
    let slide = &made.slides[0];
    assert_eq!(slide.secondary_reference, "Hebrews 11:1, 3 (KJV)");
    assert_eq!(
        slide.secondary.value(),
        format!("1. {} 3. {}", KJV[0], KJV[2])
    );
}

#[tokio::test]
async fn an_unavailable_nlt_gives_slides_without_the_line_and_a_warning() {
    let mut state = hebrews().await;
    let _server = nlt_down(&mut state).await;

    let made = generated(&state, Some(NLT), &passage(1, 2), &[]).await;

    assert_eq!(made.slides.len(), 1);
    assert_eq!(made.slides[0].secondary.value(), "");
    assert_eq!(made.slides[0].secondary_reference, "");
    assert_eq!(made.warnings.len(), 1, "{:?}", made.warnings);
    assert!(made.warnings[0].ends_with("sekundárny preklad vynechaný"));
}

#[tokio::test]
async fn a_place_without_words_has_no_slide() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:2 (SEB)\n\n{}", passage(3, 3));
    let made = generated(&state, None, &text, &[]).await;
    assert_eq!(references(&made.slides), ["Hebrejom 11:3 (SEB)"]);
}

/// The words are the preacher's, so a place needs no installed translation;
/// a line without one is in the sermon's own.
#[tokio::test]
async fn a_place_is_shown_as_its_line_names_it() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:1 (GONE)\n{}\n\nHeb 11:2\n{}", SEB[0], SEB[1]);
    let made = generated(&state, None, &text, &[]).await;
    assert_eq!(
        references(&made.slides),
        ["Hebrejom 11:1 (GONE)", "Hebrejom 11:2 (SEB)"]
    );
}

#[tokio::test]
async fn a_secondary_equal_to_the_places_translation_adds_no_line() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}");
    let made = generated(&state, Some("slk-seb"), &text, &[]).await;
    assert_eq!(made.slides[0].secondary.value(), "");
    assert_eq!(made.slides[0].secondary_reference, "");
}

// ---- #851: an outage never takes a prepared secondary line ------------------

async fn nlt_down(state: &mut AppState) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/api/passages"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    state.set_test_nlt(NltConfig::for_test(&server.uri(), Duration::from_secs(5)));
    server
}

#[tokio::test]
async fn an_outage_keeps_the_secondary_line_stored_earlier() {
    let mut state = hebrews().await;
    let text = passage(1, 2);
    let mut stored = generated(&state, Some("eng-kjv"), &text, &[]).await.slides;
    for slide in &mut stored {
        if let Some(meta) = slide.metadata.as_mut() {
            meta.secondary_translation_code = Some(NLT.to_string());
        }
    }
    let _server = nlt_down(&mut state).await;

    let made = generated(&state, Some(NLT), &text, &stored).await;

    assert_eq!(made.warnings, Vec::<String>::new());
    assert_eq!(
        made.slides[0].secondary.value(),
        format!("1. {} 2. {}", KJV[0], KJV[1])
    );
    assert_eq!(made.slides[0].secondary_reference, "Hebrews 11:1-2 (NLT)");
}

#[tokio::test]
async fn the_limit_pass_leaves_a_sermon_it_cannot_complete() {
    let mut state = hebrews().await;
    let id = stored_sermon(&state, local_today(), Some(NLT), &passage(1, 3)).await;
    let _server = nlt_down(&mut state).await;

    state.regenerate_future_sermons(local_today()).await;

    let left = detail(&state, id).await;
    assert_eq!((left.sermon.revision, left.slides.len()), (1, 0));
}

#[tokio::test]
async fn a_missing_line_shows_on_a_read() {
    let mut state = hebrews().await;
    let text = format!("{}\n\n\nTéma", passage(1, 1));
    let id = stored_sermon(&state, local_today(), Some(NLT), &text).await;
    let _server = nlt_down(&mut state).await;
    let warned = state
        .regenerate_sermon(id, 1, &preacher())
        .await
        .expect("a person's write stores what it has");
    assert_eq!(warned.warnings.len(), 1);

    let read = detail(&state, id).await;

    assert!(read.secondary_missing);
    assert_eq!(read.slides.len(), 3);
    // An empty slide and the preacher's own words never have the line.
    let own = state
        .write_sermon_text(id, 2, "Téma\n\n\n", &preacher())
        .await
        .expect("write");
    assert!(!own.secondary_missing);
}

#[tokio::test]
async fn a_new_character_limit_regenerates_future_sermons_only() {
    let state = hebrews().await;
    let today = local_today();
    let past_date = today.checked_sub_days(Days::new(7)).expect("a week ago");
    let future = stored_sermon(&state, today, None, &passage(1, 3)).await;
    let past = stored_sermon(&state, past_date, None, &passage(1, 3)).await;
    let mut events = state.live_hub().subscribe();
    let capture = Capture::install();

    set_limit(&state, 60).await;

    // #1026: verse 1 (71 characters) is split into two parts at 60.
    let now = detail(&state, future).await;
    assert_eq!((now.sermon.revision, now.slides.len()), (2, 4));
    assert_eq!(detail(&state, past).await.sermon.revision, 1);
    let mut changed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let LiveEvent::BibleSlidesChanged { presentation_id } = event {
            changed.push(presentation_id);
        }
    }
    assert_eq!(changed, [future.to_string()]);
    let writes = capture.events_with_message("sermon write");
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].level, tracing::Level::INFO);
    assert_eq!(writes[0].field("op"), Some(quoted("regenerate").as_str()));
    assert_eq!(
        writes[0].field("client_ip"),
        Some(quoted("system").as_str())
    );
    assert_eq!(writes[0].field("author"), Some(quoted("-").as_str()));
    assert_eq!(writes[0].field("places"), Some("1"));
    assert_eq!(writes[0].field("slides"), Some("4"));

    set_limit(&state, 60).await;
    let same = detail(&state, future).await.sermon.revision;
    assert_eq!(same, 2, "same limit, no pass");
}

// ---- #851 P4a: the sermon reads ---------------------------------------------

#[tokio::test]
async fn the_detail_names_the_places_and_their_slides() {
    let state = hebrews().await;
    let text = format!(
        "Úvod\n\nHebrejom 11:1 (SEB)\n{CUT}\n\n\n{}\n\nHebrejom 11:1 (GONE)\nSlová",
        passage(2, 3)
    );

    let read = written(&state, &text).await;

    assert_eq!(
        (read.sermon.revision, read.sermon.text.as_str()),
        (1, text.as_str())
    );
    let places: Vec<_> = read
        .places
        .iter()
        .map(|place| {
            (
                place.label.as_str(),
                place.translation.as_deref(),
                (place.verse_before, place.verse_after),
                place.bible_text,
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            (
                "Hebrejom 11:1a (SEB)",
                Some("slk-seb"),
                (None, Some(2)),
                false
            ),
            (
                "Hebrejom 11:2-3 (SEB)",
                Some("slk-seb"),
                (Some(1), None),
                true
            ),
            ("Hebrejom 11:1 (GONE)", None, (None, None), false),
        ]
    );
    let of_place: Vec<Option<usize>> = read.slides.iter().map(|slide| slide.place).collect();
    assert_eq!(of_place, [None, Some(0), None, Some(1), Some(2)]);
    assert!(read.warnings.is_empty() && !read.secondary_missing);
    let unknown = state
        .sermon_detail(BiblePresentationId::new())
        .await
        .expect("detail");
    assert!(unknown.is_none());
}

/// Spec §5.7: a Bible re-import never changes a sermon.
#[tokio::test]
async fn a_changed_database_text_changes_no_sermon() {
    let state = hebrews().await;
    let before = written(&state, &passage(1, 2)).await;
    assert!(before.places[0].bible_text);
    let other = [SEB[0], "Iné znenie druhého verša.", SEB[2]];
    seed(&state, "slk-seb", "sk", "Hebrejom", &other).await;

    let id = before.sermon.id;
    let after = detail(&state, id).await;
    assert_eq!(after.sermon.text, before.sermon.text);
    assert_eq!(slides_of(&after), slides_of(&before));
    assert!(!after.places[0].bible_text);

    // Asked for, the Bible's words of today come.
    let change = PlaceChange::BibleText { translation: None };
    let fresh = state
        .change_sermon_place(id, 0, 1, &change, &preacher())
        .await
        .expect("the Bible's text");
    assert!(fresh.sermon.text.ends_with("\n2 Iné znenie druhého verša."));
    assert!(fresh.places[0].bible_text);
}

#[tokio::test]
async fn the_list_carries_the_server_dates_and_today_lists_todays_sermons() {
    let state = hebrews().await;
    let today = local_today();
    let tomorrow = today.checked_add_days(Days::new(1)).expect("tomorrow");
    let todays = stored_sermon(&state, today, None, "").await;
    stored_sermon(&state, tomorrow, None, "").await;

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

// ---- #851 P4b: create, delete ------------------------------------------------

#[tokio::test]
async fn create_takes_the_server_dates_and_the_bible_preferences() {
    let state = hebrews().await;
    state
        .change_bible_preferences(BiblePreferencesDraft {
            main_translation: Some("slk-seb".to_string()),
            secondary_translation: Some("eng-kjv".to_string()),
            ..Default::default()
        })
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
        default_translation: Some(NLT.to_string()),
        ..SermonDraft::default()
    };
    let err = state
        .create_sermon(nlt, date("2026-10-14"), &preacher())
        .await
        .expect_err("the NLT is never a sermon's translation");
    assert_eq!(
        refusal(&err).as_deref(),
        Some("NLT sa do kázne neukladá — vyber iný preklad")
    );
}

#[tokio::test]
async fn a_sermon_keeps_the_whole_codes_of_translations_named_by_the_short_ones() {
    let state = hebrews().await;
    let draft = SermonDraft {
        default_translation: Some("SEB".to_string()),
        secondary_translation: Some("kjv".to_string()),
        ..SermonDraft::default()
    };

    let created = state
        .create_sermon(draft, date("2026-10-14"), &preacher())
        .await
        .expect("create");

    let sermon = &created.sermon;
    assert_eq!(sermon.default_translation_code, "slk-seb");
    assert_eq!(
        sermon.secondary_translation_code.as_deref(),
        Some("eng-kjv")
    );
}

/// #937 (owner 2026-11-12: "vyrobilo to nejake dvojjazicne slidy"): a sermon
/// made with no secondary has single-language slides even while the Bible
/// preference names one.
#[tokio::test]
async fn a_new_sermon_has_no_secondary_line_unless_one_is_picked() {
    let state = hebrews().await;
    state
        .change_bible_preferences(BiblePreferencesDraft {
            main_translation: Some("slk-seb".to_string()),
            secondary_translation: Some("eng-kjv".to_string()),
            ..Default::default()
        })
        .await
        .expect("preferences");
    let created = state
        .create_sermon(SermonDraft::default(), date("2026-10-14"), &preacher())
        .await
        .expect("create");
    assert_eq!(created.sermon.secondary_translation_code, None);
    let written = state
        .write_sermon_text(created.sermon.id, 0, &passage(1, 2), &preacher())
        .await
        .expect("write");
    assert_eq!(written.slides.len(), 1);
    assert_eq!(written.slides[0].slide.secondary.value(), "");
    assert_eq!(written.slides[0].slide.secondary_reference, "");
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
async fn deleting_a_sermon_as_a_presentation_logs_the_sermon_line() {
    let state = hebrews().await;
    let id = stored_sermon(&state, local_today(), None, &passage(1, 1)).await;
    let capture = Capture::install();

    state.delete_bible_presentation(id).await.expect("delete");

    let lines = capture.events("presenter::bible::sermon");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].field("op"), Some(quoted("delete").as_str()));
    assert_eq!(lines[0].field("places"), Some("1"));
    let gone = state.repository().fetch_sermon(id).await.expect("fetch");
    assert!(gone.is_none());
}

// ---- the preacher's page ------------------------------------------------------

/// What the tablet or the console selected survives an edit elsewhere.
#[tokio::test]
async fn slides_keep_their_ids_when_the_text_changes() {
    let state = hebrews().await;
    let text = format!("{}\n\n{}", passage(1, 1), passage(2, 3));
    let first = written(&state, &text).await;
    let id = first.sermon.id;
    let ids = |detail: &SermonDetail| -> Vec<BibleSlideId> {
        detail.slides.iter().map(|view| view.slide.id).collect()
    };
    let before = ids(&first);

    // The first place cut, an empty slide after it, the second untouched.
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n\n{}", passage(2, 3));
    let second = state
        .write_sermon_text(id, 1, &text, &preacher())
        .await
        .expect("write");
    let after = ids(&second);
    assert_eq!((after[0], after[2]), (before[0], before[1]));
    assert!(!before.contains(&after[1]));

    // The places the other way round.
    let text = format!("{}\n\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3));
    let third = state
        .write_sermon_text(id, 2, &text, &preacher())
        .await
        .expect("write");
    assert_eq!(ids(&third), [after[2], after[1], after[0]]);
}

#[tokio::test]
async fn a_text_out_of_bounds_is_refused() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let refused = [
        ("a".repeat(200_001), "Kázeň môže mať najviac 200000 znakov"),
        (
            "\n".repeat(1_100) + "a",
            "Kázeň môže mať najviac 1000 slajdov",
        ),
        (
            "a".repeat(4_001),
            "Jeden slajd môže mať najviac 4000 znakov — oddeľ text prázdnym riadkom",
        ),
    ];
    for (text, message) in refused {
        let err = state
            .write_sermon_text(id, 0, &text, &preacher())
            .await
            .expect_err("refused");
        assert_eq!(refusal(&err).as_deref(), Some(message));
    }
    assert_eq!(detail(&state, id).await.sermon.revision, 0);
}

#[tokio::test]
async fn a_passage_comes_at_the_end_with_the_bibles_or_the_preachers_words() {
    let state = hebrews().await;
    let id = written(&state, "Úvod").await.sermon.id;
    state
        .add_sermon_passage(id, 1, &range("slk-seb", "HEB", 2..=3), None, &preacher())
        .await
        .expect("the Bible's");
    let saved = range("slk-seb", "HEB", 1..=1);
    let both = state
        .add_sermon_passage(id, 2, &saved, Some(CUT), &preacher())
        .await
        .expect("a saved place");
    assert_eq!(
        both.sermon.text,
        format!("Úvod\n\n{}\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3))
    );
    assert_eq!(both.sermon.revision, 3);
}

#[tokio::test]
async fn passage_refusals_name_the_problem_in_slovak() {
    let state = hebrews().await;
    let id = new_sermon(&state).await.sermon.id;
    let cases = [
        (
            range(NLT, "HEB", 1..=1),
            "NLT sa do kázne neukladá — vyber iný preklad",
        ),
        (
            range("nlt", "HEB", 1..=1),
            "NLT sa do kázne neukladá — vyber iný preklad",
        ),
        (
            range("slk-seb", "HEB", 1..=61),
            "Naraz sa dá pridať najviac 60 veršov",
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
            VerseRange {
                verse_start: 3,
                verse_end: 2,
                ..range("slk-seb", "HEB", 1..=1)
            },
            "Neplatný rozsah veršov",
        ),
    ];
    for (bad, message) in cases {
        let err = state
            .add_sermon_passage(id, 0, &bad, None, &preacher())
            .await
            .expect_err("refused");
        assert_eq!(refusal(&err).as_deref(), Some(message), "{bad:?}");
    }
    assert_eq!(detail(&state, id).await.sermon.revision, 0);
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
        .add_sermon_passage(id, 0, &range("slk-gap", "HEB", 1..=3), None, &preacher())
        .await
        .expect_err("verse 2 is missing");

    assert_eq!(
        refusal(&err).as_deref(),
        Some("HEB 11:1-3 nie je celé v preklade GAP")
    );
}

#[tokio::test]
async fn a_place_grows_by_the_verse_beside_it_and_keeps_the_words() {
    let state = hebrews().await;
    let first = written(&state, "Hebrejom 11:2 (SEB)\nmoje znenie").await;
    let id = first.sermon.id;
    let grow = |revision, side| {
        let state = state.clone();
        async move {
            let change = PlaceChange::OneMoreVerse(side);
            state
                .change_sermon_place(id, 0, revision, &change, &preacher())
                .await
        }
    };

    grow(1, Side::After).await.expect("after");
    let grown = grow(2, Side::Before).await.expect("before");

    assert_eq!(
        grown.sermon.text,
        format!(
            "Hebrejom 11:1-3 (SEB)\n1 {}\n2 moje znenie\n3 {}",
            SEB[0], SEB[2]
        )
    );
    let place = &grown.places[0];
    assert_eq!((place.verse_before, place.verse_after), (None, None));
    let err = grow(3, Side::After).await.expect_err("the chapter ends");
    assert_eq!(refusal(&err).as_deref(), Some("Ďalší verš sa pridať nedá"));
}

#[tokio::test]
async fn a_place_takes_the_words_of_another_translation() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n\nTéma");
    let id = written(&state, &text).await.sermon.id;
    let change = PlaceChange::BibleText {
        translation: Some("eng-kjv".to_string()),
    };

    let changed = state
        .change_sermon_place(id, 0, 1, &change, &preacher())
        .await
        .expect("translation");

    assert_eq!(
        changed.sermon.text,
        format!("Hebrews 11:1 (KJV)\n{}\n\n\nTéma", KJV[0])
    );
    assert_eq!(changed.places[0].translation.as_deref(), Some("eng-kjv"));
    let err = state
        .change_sermon_place(id, 1, 2, &change, &preacher())
        .await
        .expect_err("there is one place");
    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::NotFound(_))
    ));
}

#[tokio::test]
async fn a_stale_revision_is_refused_before_anything_changes() {
    let state = hebrews().await;
    let id = written(&state, "Prvý zápis").await.sermon.id;

    let err = state
        .write_sermon_text(id, 0, "Druhý zápis", &preacher())
        .await
        .expect_err("stale");

    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(
            presenter_persistence::SERMON_CONFLICT
        ))
    ));
    let left = detail(&state, id).await.sermon;
    assert_eq!((left.revision, left.text.as_str()), (1, "Prvý zápis"));
}

#[tokio::test]
async fn update_and_regenerate() {
    let state = hebrews().await;
    let id = written(&state, &passage(1, 1)).await.sermon.id;
    let patch = SermonPatch {
        title: Some("  Viera  ".to_string()),
        service_date: Some(date("2026-10-25")),
        secondary_translation: Some(Some("eng-kjv".to_string())),
    };

    let updated = state
        .update_sermon(id, 1, patch, &preacher())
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
        .update_sermon(id, 2, empty, &preacher())
        .await
        .expect_err("empty title");
    assert_eq!(
        refusal(&err).as_deref(),
        Some("Názov kázne nesmie byť prázdny")
    );
    let regenerated = state
        .regenerate_sermon(id, 2, &preacher())
        .await
        .expect("regenerate");
    assert_eq!(regenerated.sermon.revision, 3);
}

// ---- #1150: Presenter's slide editor changes the same text -------------------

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

fn empty_slide() -> BiblePresentationSlide {
    BiblePresentationSlide {
        main: presenter_core::SlideText::from_stored_unchecked(""),
        main_reference: String::new(),
        metadata: None,
        ..console_slide("slk-seb", &[])
    }
}

/// Write `text` on the slide as the slide editor does; what it sends besides
/// the main text is not used.
async fn write_slide(
    state: &AppState,
    id: BiblePresentationId,
    slide: BibleSlideId,
    text: &str,
) -> anyhow::Result<BiblePresentationSlide> {
    let (reference, none) = ("Niečo 1:1".to_string(), String::new());
    state
        .update_bible_slide(
            id,
            slide,
            text.to_string(),
            reference,
            none.clone(),
            none,
            None,
        )
        .await
}

#[tokio::test]
async fn a_slide_written_in_the_slide_editor_is_the_sermons_text() {
    let state = hebrews().await;
    let text = format!("{}\n\n{}", passage(1, 1), passage(2, 3));
    let first = written(&state, &text).await;
    let id = first.sermon.id;
    let slides = slides_of(&first);

    let answered = write_slide(
        &state,
        id,
        slides[0].id,
        "1. Viera je zárukou toho, v čo dúfame",
    )
    .await
    .expect("a sermon's slide is changed");

    assert_eq!(answered.id, slides[0].id);
    assert_eq!(answered.main_reference, "Hebrejom 11:1a (SEB)");
    let now = detail(&state, id).await;
    assert_eq!(
        now.sermon.text,
        format!(
            "Hebrejom 11:1 (SEB)\nViera je zárukou toho, v čo dúfame\n\n{}",
            passage(2, 3)
        )
    );
    assert_eq!(now.sermon.revision, 2);
    assert_eq!(slides_of(&now)[1], slides[1]);

    // The page goes on from it, and what was made in the editor stays.
    let more = state
        .write_sermon_text(
            id,
            2,
            &format!("{}\n\n\nZáver", now.sermon.text),
            &preacher(),
        )
        .await
        .expect("write");
    assert_eq!(slides_of(&more)[0], answered);
}

#[tokio::test]
async fn an_empty_slide_is_added_after_a_slide_and_deleted_again() {
    let state = hebrews().await;
    let text = format!("{}\n\n{}", passage(1, 1), passage(2, 3));
    let first = written(&state, &text).await;
    let (id, slides) = (first.sermon.id, slides_of(&first));

    let longer = state
        .add_bible_slides(id, Some(slides[0].id), vec![empty_slide()], &preacher())
        .await
        .expect("an empty slide");

    assert_eq!(
        references(&longer.slides),
        ["Hebrejom 11:1 (SEB)", "", "Hebrejom 11:2-3 (SEB)"]
    );
    assert!(longer.slides[1].main.is_empty());
    assert_eq!(
        detail(&state, id).await.sermon.text,
        format!("{}\n\n\n{}", passage(1, 1), passage(2, 3))
    );
    let shorter = state
        .delete_bible_slide(id, longer.slides[1].id)
        .await
        .expect("delete");
    assert_eq!(shorter.slides, slides);
    assert_eq!(detail(&state, id).await.sermon.text, text);
}

#[tokio::test]
async fn slides_are_ordered_and_deleted_with_the_preachers_cuts() {
    let state = hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n{}\n\n—\nTéma", passage(2, 3));
    let first = written(&state, &text).await;
    let (id, slides) = (first.sermon.id, slides_of(&first));

    let ordered = state
        .reorder_bible_slides(id, vec![slides[2].id, slides[1].id, slides[0].id])
        .await
        .expect("reorder");
    let ids: Vec<BibleSlideId> = ordered.slides.iter().map(|slide| slide.id).collect();
    assert_eq!(ids, [slides[2].id, slides[1].id, slides[0].id]);
    assert_eq!(
        detail(&state, id).await.sermon.text,
        format!("Téma\n\n{}\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3))
    );
    let same = state
        .reorder_bible_slides(id, ids)
        .await
        .expect("the same order");
    assert_eq!(same.slides, ordered.slides);
    assert_eq!(
        detail(&state, id).await.sermon.revision,
        2,
        "nothing written"
    );

    let left = state
        .delete_bible_slide(id, slides[1].id)
        .await
        .expect("delete");
    assert_eq!(references(&left.slides), ["", "Hebrejom 11:1a (SEB)"]);
    let err = state
        .delete_bible_slide(id, slides[1].id)
        .await
        .expect_err("it is gone");
    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::NotFound(_))
    ));
}

/// A verse over the limit is several slides of one text; one of them changes.
#[tokio::test]
async fn one_part_of_a_long_verse_is_changed() {
    let state = hebrews().await;
    set_limit(&state, 60).await;
    let first = written(&state, &passage(1, 1)).await;
    let (id, slides) = (first.sermon.id, slides_of(&first));
    assert_eq!(slides.len(), 2);
    let second = slides[1].main.value();
    let shorter = second.trim_end_matches(" čo nevidíme,").to_string();
    assert_ne!(shorter, second);

    write_slide(&state, id, slides[1].id, &shorter)
        .await
        .expect("write");

    let text = detail(&state, id).await.sermon.text;
    assert!(!text.contains("nevidíme"), "{text}");
    assert!(
        text.starts_with("Hebrejom 11:1 (SEB)\nViera je zárukou"),
        "{text}"
    );
}

/// A text is stored as its card is left, and the tap that leaves it is often
/// the next change ("+ Prázdna", ✕): neither may refuse the other.
#[tokio::test]
async fn changes_of_a_sermons_slides_made_at_once_are_all_kept() {
    let state = hebrews().await;
    let text = format!("{}\n\n{}\n\n—\nTéma", passage(1, 1), passage(2, 3));
    let first = written(&state, &text).await;
    let (id, slides) = (first.sermon.id, slides_of(&first));

    let author = preacher();
    let (shorter, gap, gone) = tokio::join!(
        write_slide(&state, id, slides[0].id, "1. Viera je zárukou"),
        state.add_bible_slides(id, Some(slides[0].id), vec![empty_slide()], &author),
        state.delete_bible_slide(id, slides[2].id),
    );

    shorter.expect("the text");
    gap.expect("the empty slide");
    gone.expect("the deleted slide");
    let now = detail(&state, id).await;
    assert_eq!(
        now.sermon.text,
        format!(
            "Hebrejom 11:1 (SEB)\nViera je zárukou\n\n\n{}",
            passage(2, 3)
        )
    );
}

#[tokio::test]
async fn a_slide_emptied_before_an_empty_one_is_stored_and_answered() {
    let state = hebrews().await;
    let text = format!("{}\n\n{}\n\n\nTéma", passage(1, 1), passage(2, 3));
    let first = written(&state, &text).await;
    let (id, slides) = (first.sermon.id, slides_of(&first));

    let emptied = write_slide(&state, id, slides[1].id, "")
        .await
        .expect("stored");

    assert!(emptied.main.is_empty());
    let now = slides_of(&detail(&state, id).await);
    assert_eq!(
        references(&now),
        ["Hebrejom 11:1 (SEB)", "", "", ""],
        "two empty slides and the topic"
    );
}

/// One word left of a verse whose translation needs two slides: the second one
/// shows `…`, and the sermon can still be changed slide by slide.
#[tokio::test]
async fn a_verse_shorter_than_its_translation_can_be_changed() {
    let state = hebrews().await;
    set_limit(&state, 60).await;
    let first = written(&state, "Hebrejom 11:1 (SEB)\nViera\n\n—\nTéma").await;
    let id = first.sermon.id;
    let patch = SermonPatch {
        secondary_translation: Some(Some("eng-kjv".to_string())),
        ..SermonPatch::default()
    };
    let both = state
        .update_sermon(id, first.sermon.revision, patch, &preacher())
        .await
        .expect("second language");
    let slides = slides_of(&both);
    let mains: Vec<&str> = slides.iter().map(|slide| slide.main.value()).collect();
    assert_eq!(mains, ["1a. Viera", "1b. …", "Téma"]);

    write_slide(&state, id, slides[2].id, "Iná téma")
        .await
        .expect("another slide is changed");

    assert_eq!(
        detail(&state, id).await.sermon.text,
        "Hebrejom 11:1 (SEB)\nViera\n\n—\nIná téma"
    );
}

#[tokio::test]
async fn console_verses_join_a_sermon_as_passages() {
    let state = hebrews().await;
    let id = written(&state, &passage(1, 1)).await.sermon.id;

    // One passage split over two slides (2, then 3) + a verse in KJV.
    let sent = vec![
        console_slide("slk-seb", &[(2, 2)]),
        console_slide("slk-seb", &[(3, 3)]),
        console_slide("eng-kjv", &[(1, 1)]),
    ];
    let longer = state
        .append_bible_presentation_slides(id, sent)
        .await
        .expect("a sermon takes verses from the console");

    let now = detail(&state, id).await;
    assert_eq!(
        now.sermon.text,
        format!(
            "{}\n\n{}\n\nHebrews 11:1 (KJV)\n{}",
            passage(1, 1),
            passage(2, 3),
            KJV[0]
        )
    );
    assert_eq!(now.sermon.revision, 2);
    assert_eq!(longer.slides, slides_of(&now));
    let nlt = vec![console_slide(NLT, &[(1, 1)])];
    let err = state
        .append_bible_presentation_slides(id, nlt)
        .await
        .expect_err("the NLT is not stored");
    assert!(refusal(&err).is_some());
}

/// Slides made by older rules of the text: the change is refused, they are
/// made again, and the next one goes through.
#[tokio::test]
async fn slides_of_older_rules_are_made_again_before_a_change() {
    let state = hebrews().await;
    let id = written(&state, &passage(1, 1)).await.sermon.id;
    let mut old = console_slide("slk-seb", &[(1, 1)]);
    old.main = presenter_core::SlideText::from_stored_unchecked("1. Iné slová");
    let write = SermonWrite {
        expected_revision: 1,
        title: "Kázeň".to_string(),
        service_date: local_today(),
        secondary_translation_code: None,
        text: passage(1, 1),
        slides: vec![old.clone()],
    };
    let repository = state.repository();
    repository
        .save_sermon_change(id, &write)
        .await
        .expect("old slides");
    assert_eq!(detail(&state, id).await.slides[0].place, None);

    let err = state
        .delete_bible_slide(id, old.id)
        .await
        .expect_err("made again first");
    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(_))
    ));
    let slide = slides_of(&detail(&state, id).await).remove(0);
    assert_eq!(slide.main.value(), format!("1. {}", SEB[0]));
    let left = state
        .delete_bible_slide(id, slide.id)
        .await
        .expect("now it goes");
    assert!(left.slides.is_empty());
}

/// #939: the AI's update_bible_presentation replaces every slide, a sermon's
/// text would be lost; the title may change.
#[tokio::test]
async fn a_sermons_slides_are_not_replaced_all_at_once() {
    let state = hebrews().await;
    let before = written(&state, &passage(1, 3)).await;
    let id = before.sermon.id;
    let err = state
        .replace_bible_presentation_slides(id, Vec::new())
        .await
        .expect_err("refused");
    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(
            super::guard::SERMON_SLIDES_REFUSAL
        ))
    ));
    state
        .rename_bible_presentation(id, "Nový názov")
        .await
        .expect("rename stays allowed");
    let after = detail(&state, id).await;
    assert_eq!(after.sermon.title, "Nový názov");
    assert_eq!(slides_of(&after), slides_of(&before));
}

// ---- #940: the archive --------------------------------------------------------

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
        .store_setting(
            &StoredSetting::text(super::archive::ARCHIVED_THROUGH.key()),
            &"not a date".to_string(),
        )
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
            .setting(&super::archive::ARCHIVED_THROUGH)
            .await
            .expect("read"),
        Some(date("2026-10-13"))
    );
}
