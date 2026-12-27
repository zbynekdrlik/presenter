//! #851 P3, #1150: a sermon's text through the real composer and the one way it
//! is stored (spec §7.4, §7.5, §13). The NLT comes from a mock API (an external
//! network service, the one thing tests may mock).

use std::time::Duration;

use chrono::{Days, Utc};
use presenter_api::bible::sermons::{NewPassage, SermonEdit, SermonPassage};
use presenter_core::bible::running_text::Side;
use presenter_core::{
    BiblePreferencesDraft, BiblePresentationId, BiblePresentationSlide, BibleSlideId,
    BibleTranslation,
};
use presenter_kit::capture::{quoted, Capture};
use presenter_kit::Why;
use presenter_persistence::{NewSermon as Decided, SermonWrite, StoredSetting};
use presenter_scripture::NLT;
use tokio::time::{sleep, timeout};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::generate::Made;
use super::*;
use crate::fixture::{passage, preacher, refusal, Site, CUT, KJV, SEB};
use presenter_api::bible::sermons::{NewSermon, PlaceChange, PlaceEdit, Seen};
use presenter_kit::local_today;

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
    site: &Site,
    secondary: Option<&str>,
    text: &str,
    stored: &[BiblePresentationSlide],
) -> Made {
    let (sermons, sermon) = (&site.preparation.sermons, sermon(secondary, text));
    let reading = sermons.read_text(&sermon).await.expect("reading");
    let made = sermons.make_slides(&sermon, &reading, stored);
    made.await.expect("slides")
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

fn range(
    translation: &str,
    book_code: &str,
    verses: std::ops::RangeInclusive<u16>,
) -> SermonPassage {
    SermonPassage {
        translation: translation.to_string(),
        book_code: book_code.to_string(),
        chapter: 11,
        verse_start: *verses.start(),
        verse_end: *verses.end(),
        text: None,
    }
}

async fn add(site: &Site, new: NewSermon) -> anyhow::Result<Sermon> {
    let today = date("2026-10-14");
    let added = site.preparation.sermons.add(new, today, preacher());
    added.await
}

async fn add_passage(
    site: &Site,
    id: BiblePresentationId,
    expected_revision: i64,
    passage: SermonPassage,
) -> anyhow::Result<Sermon> {
    let new = NewPassage {
        expected_revision,
        passage,
    };
    let added = site.preparation.sermons.add_passage(id, new, preacher());
    added.await
}

async fn change_place(
    site: &Site,
    at: (BiblePresentationId, usize),
    expected_revision: i64,
    change: PlaceChange,
) -> anyhow::Result<Sermon> {
    let edit = PlaceEdit {
        expected_revision,
        change,
    };
    let changed = site.preparation.sermons.change_place(at, edit, preacher());
    changed.await
}

async fn edit(site: &Site, id: BiblePresentationId, edit: SermonEdit) -> anyhow::Result<Sermon> {
    let edited = site.preparation.sermons.edit(id, edit, preacher());
    edited.await
}

async fn remake(site: &Site, id: BiblePresentationId, expected_revision: i64) -> Sermon {
    let seen = Seen { expected_revision };
    let made = site.preparation.sermons.remake(id, seen, preacher());
    made.await.expect("a person's write stores what it has")
}

/// The ids under "Pripravené", or in the archive.
async fn listed(site: &Site, archived: bool) -> Vec<BiblePresentationId> {
    let rows = site.preparation.presentations.list(archived).await;
    let rows = rows.expect("list").into_iter();
    rows.map(|row| row.id).collect()
}

/// A stored sermon dated `date` (revision 1, no slides yet).
async fn stored_sermon(
    site: &Site,
    date: chrono::NaiveDate,
    secondary: Option<&str>,
    text: &str,
) -> BiblePresentationId {
    let new = Decided {
        title: "Kázeň".to_string(),
        service_date: date,
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: secondary.map(str::to_string),
        author_email: None,
    };
    let created = site.repository.create_sermon(&new).await.expect("create");
    let write = SermonWrite {
        expected_revision: 0,
        title: "Kázeň".to_string(),
        service_date: date,
        secondary_translation_code: secondary.map(str::to_string),
        text: text.to_string(),
        slides: Vec::new(),
    };
    let written = site.repository.save_sermon_change(created.id, &write);
    written.await.expect("seed write");
    created.id
}

// ---- the slides of a text ----------------------------------------------------

#[tokio::test]
async fn a_place_becomes_a_slide_with_its_computed_label() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}");

    let made = generated(&site, None, &text, &[]).await;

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
    let site = Site::hebrews().await;
    site.set_limit(400).await;
    let text = format!(
        "Tri veci o viere\n\n{}\n\n\nHebrejom 11:2-3 (SEB)\n2 {}\n\n3 {}\n\n\n\n#Záver#",
        passage(1, 1),
        SEB[1],
        SEB[2],
    );

    let made = generated(&site, Some("eng-kjv"), &text, &[]).await;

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
    let site = Site::hebrews().await;
    let whole = passage(1, 3);
    site.set_limit(100).await;

    let main_only = generated(&site, None, &whole, &[]).await;
    let with_kjv = generated(&site, Some("eng-kjv"), &whole, &[]).await;
    site.set_limit(60).await;
    let narrow = generated(&site, None, &whole, &[]).await;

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
    let site = Site::hebrews().await;
    let text = format!(
        "Hebrejom 11:1-3 (SEB)\n1 Viera je zárukou toho, v čo dúfame\n3 {}",
        SEB[2]
    );

    let made = generated(&site, Some("eng-kjv"), &text, &[]).await;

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
    let site = Site::hebrews().await;
    let (site, _server) = site.with_nlt_down().await;

    let made = generated(&site, Some(NLT), &passage(1, 2), &[]).await;

    assert_eq!(made.slides.len(), 1);
    assert_eq!(made.slides[0].secondary.value(), "");
    assert_eq!(made.slides[0].secondary_reference, "");
    assert_eq!(made.warnings.len(), 1, "{:?}", made.warnings);
    assert!(made.warnings[0].ends_with("sekundárny preklad vynechaný"));
}

#[tokio::test]
async fn a_place_without_words_has_no_slide() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:2 (SEB)\n\n{}", passage(3, 3));
    let made = generated(&site, None, &text, &[]).await;
    assert_eq!(references(&made.slides), ["Hebrejom 11:3 (SEB)"]);
}

/// The words are the preacher's, so a place needs no installed translation;
/// a line without one is in the sermon's own.
#[tokio::test]
async fn a_place_is_shown_as_its_line_names_it() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:1 (GONE)\n{}\n\nHeb 11:2\n{}", SEB[0], SEB[1]);
    let made = generated(&site, None, &text, &[]).await;
    assert_eq!(
        references(&made.slides),
        ["Hebrejom 11:1 (GONE)", "Hebrejom 11:2 (SEB)"]
    );
}

#[tokio::test]
async fn a_secondary_equal_to_the_places_translation_adds_no_line() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}");
    let made = generated(&site, Some("slk-seb"), &text, &[]).await;
    assert_eq!(made.slides[0].secondary.value(), "");
    assert_eq!(made.slides[0].secondary_reference, "");
}

// ---- #851: an outage never takes a prepared secondary line ------------------

#[tokio::test]
async fn an_outage_keeps_the_secondary_line_stored_earlier() {
    let site = Site::hebrews().await;
    let text = passage(1, 2);
    let mut stored = generated(&site, Some("eng-kjv"), &text, &[]).await.slides;
    for slide in &mut stored {
        if let Some(meta) = slide.metadata.as_mut() {
            meta.secondary_translation_code = Some(NLT.to_string());
        }
    }
    let (site, _server) = site.with_nlt_down().await;

    let made = generated(&site, Some(NLT), &text, &stored).await;

    assert_eq!(made.warnings, Vec::<String>::new());
    assert_eq!(
        made.slides[0].secondary.value(),
        format!("1. {} 2. {}", KJV[0], KJV[1])
    );
    assert_eq!(made.slides[0].secondary_reference, "Hebrews 11:1-2 (NLT)");
}

#[tokio::test]
async fn the_limit_pass_leaves_a_sermon_it_cannot_complete() {
    let site = Site::hebrews().await;
    let id = stored_sermon(&site, local_today(), Some(NLT), &passage(1, 3)).await;
    let (site, _server) = site.with_nlt_down().await;

    site.preparation
        .sermons
        .divide_again_from(local_today())
        .await;

    let left = site.sermon(id).await;
    assert_eq!((left.revision, left.slides.len()), (1, 0));
}

#[tokio::test]
async fn a_missing_line_shows_on_a_read() {
    let site = Site::hebrews().await;
    let text = format!("{}\n\n\nTéma", passage(1, 1));
    let id = stored_sermon(&site, local_today(), Some(NLT), &text).await;
    let (site, _server) = site.with_nlt_down().await;
    let warned = remake(&site, id, 1).await;
    assert_eq!(warned.warnings.len(), 1);

    let read = site.sermon(id).await;

    assert!(read.secondary_missing);
    assert_eq!(read.slides.len(), 3);
    // An empty slide and the preacher's own words never have the line.
    let own = site.write(id, 2, "Téma\n\n\n").await.expect("write");
    assert!(!own.secondary_missing);
}

#[tokio::test]
async fn a_new_character_limit_regenerates_future_sermons_only() {
    let site = Site::hebrews().await;
    let today = local_today();
    let past_date = today.checked_sub_days(Days::new(7)).expect("a week ago");
    let future = stored_sermon(&site, today, None, &passage(1, 3)).await;
    let past = stored_sermon(&site, past_date, None, &passage(1, 3)).await;
    let capture = Capture::install();

    site.set_limit(60).await;

    // #1026: verse 1 (71 characters) is split into two parts at 60.
    let now = site.sermon(future).await;
    assert_eq!((now.revision, now.slides.len()), (2, 4));
    assert_eq!(site.sermon(past).await.revision, 1);
    assert_eq!(site.told(), [future.to_string()]);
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

    site.set_limit(60).await;
    let same = site.sermon(future).await.revision;
    assert_eq!(same, 2, "same limit, no pass");
}

/// A browser that leaves ends its request, and the limit is stored by then: the
/// sermons are made again all the same.
#[tokio::test]
async fn a_limit_whose_page_has_left_still_makes_the_sermons_again() {
    let site = Site::hebrews().await;
    let id = stored_sermon(&site, local_today(), Some(NLT), &passage(1, 3)).await;
    let server = MockServer::start().await;
    let slow = ResponseTemplate::new(503).set_delay(Duration::from_millis(300));
    Mock::given(any()).respond_with(slow).mount(&server).await;
    let site = site.with_nlt(&server.uri());
    let two = stored_sermon(&site, local_today(), None, &passage(1, 3)).await;

    let request = site.set_limit(60);
    let left = timeout(Duration::from_millis(100), request).await;
    assert!(left.is_err(), "the page left while the NLT was read");

    let made = async {
        while site.sermon(two).await.revision == 1 {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let made = timeout(Duration::from_secs(5), made).await;
    assert!(made.is_ok(), "the second sermon still has its old slides");
    assert_eq!(site.sermon(two).await.slides.len(), 4);
    assert_eq!(site.sermon(id).await.revision, 1, "it lacks its NLT line");
}

/// The limit is stored even though nobody waits for it, so the sermons follow.
#[tokio::test]
async fn a_limit_whose_page_leaves_at_once_still_makes_the_sermons_again() {
    let site = Site::hebrews().await;
    let id = stored_sermon(&site, local_today(), None, &passage(1, 3)).await;

    // One look at the request, then it is gone.
    tokio::select! {
        biased;
        () = site.set_limit(60) => panic!("the store waits for its one connection"),
        () = std::future::ready(()) => {}
    }

    let made = async {
        while site.sermon(id).await.revision == 1 {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let made = timeout(Duration::from_secs(5), made).await;
    assert!(made.is_ok(), "the sermon still has its old slides");
    assert_eq!(site.sermon(id).await.slides.len(), 4);
}

// ---- #851 P4a: the sermon reads ---------------------------------------------

#[tokio::test]
async fn the_detail_names_the_places_and_their_slides() {
    let site = Site::hebrews().await;
    let text = format!(
        "Úvod\n\nHebrejom 11:1 (SEB)\n{CUT}\n\n\n{}\n\nHebrejom 11:1 (GONE)\nSlová",
        passage(2, 3)
    );

    let read = site.written(&text).await;

    assert_eq!((read.revision, read.text.as_str()), (1, text.as_str()));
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
    let unknown = site.preparation.sermons.find(BiblePresentationId::new());
    assert!(unknown.await.expect("read").is_none());
}

/// Spec §5.7: a Bible re-import never changes a sermon.
#[tokio::test]
async fn a_changed_database_text_changes_no_sermon() {
    let site = Site::hebrews().await;
    let before = site.written(&passage(1, 2)).await;
    assert!(before.places[0].bible_text);
    let other = [SEB[0], "Iné znenie druhého verša.", SEB[2]];
    site.install("slk-seb", "sk", "Hebrejom", &other).await;

    let id = before.id;
    let after = site.sermon(id).await;
    assert_eq!(after.text, before.text);
    assert_eq!(after.slides, before.slides);
    assert!(!after.places[0].bible_text);

    // Asked for, the Bible's words of today come.
    let change = PlaceChange::BibleText { translation: None };
    let fresh = change_place(&site, (id, 0), 1, change).await;
    let fresh = fresh.expect("the Bible's text");
    assert!(fresh.text.ends_with("\n2 Iné znenie druhého verša."));
    assert!(fresh.places[0].bible_text);
}

#[tokio::test]
async fn the_list_carries_the_server_dates_and_today_lists_todays_sermons() {
    let site = Site::hebrews().await;
    let today = local_today();
    let tomorrow = today.checked_add_days(Days::new(1)).expect("tomorrow");
    let todays = stored_sermon(&site, today, None, "").await;
    stored_sermon(&site, tomorrow, None, "").await;

    let sermons = &site.preparation.sermons;
    let list = sermons.list(date("2026-10-14")).await.expect("list");
    let on = sermons.on(today).await.expect("today");
    let on: Vec<BiblePresentationId> = on.into_iter().map(|sermon| sermon.id).collect();

    assert_eq!(list.today, date("2026-10-14"));
    assert_eq!(list.default_service_date, date("2026-10-18"));
    assert_eq!(list.sermons.len(), 2);
    assert_eq!(on, [todays]);
}

// ---- #851 P4b: create, delete ------------------------------------------------

#[tokio::test]
async fn create_takes_the_server_dates_and_the_bible_preferences() {
    let site = Site::hebrews().await;
    site.prefer(BiblePreferencesDraft {
        main_translation: Some("slk-seb".to_string()),
        secondary_translation: Some("eng-kjv".to_string()),
        ..Default::default()
    })
    .await;

    let created = add(&site, NewSermon::default()).await.expect("create");

    let sermon = &created;
    assert_eq!(sermon.service_date, date("2026-10-18"));
    assert_eq!(sermon.title, "Kázeň 18. 10. 2026");
    assert_eq!(sermon.default_translation, "slk-seb");
    // #937: the preference's secondary is the live console's, never a new
    // sermon's — nobody chose a bilingual sermon.
    assert_eq!(sermon.secondary_translation, None);
    assert_eq!(sermon.author_email.as_deref(), Some("preacher@example.org"));
    assert_eq!(sermon.revision, 0);
    let nlt = NewSermon {
        default_translation: Some(NLT.to_string()),
        ..NewSermon::default()
    };
    let err = add(&site, nlt)
        .await
        .expect_err("the NLT is never a sermon's translation");
    assert_eq!(
        refusal(&err).words,
        "NLT sa do kázne neukladá — vyber iný preklad"
    );
}

#[tokio::test]
async fn a_sermon_keeps_the_whole_codes_of_translations_named_by_the_short_ones() {
    let site = Site::hebrews().await;
    let draft = NewSermon {
        default_translation: Some("SEB".to_string()),
        secondary_translation: Some("kjv".to_string()),
        ..NewSermon::default()
    };

    let created = add(&site, draft).await.expect("create");

    let sermon = &created;
    assert_eq!(sermon.default_translation, "slk-seb");
    assert_eq!(sermon.secondary_translation.as_deref(), Some("eng-kjv"));
}

/// #937 (owner 2026-11-12: "vyrobilo to nejake dvojjazicne slidy"): a sermon
/// made with no secondary has single-language slides even while the Bible
/// preference names one.
#[tokio::test]
async fn a_new_sermon_has_no_secondary_line_unless_one_is_picked() {
    let site = Site::hebrews().await;
    site.prefer(BiblePreferencesDraft {
        main_translation: Some("slk-seb".to_string()),
        secondary_translation: Some("eng-kjv".to_string()),
        ..Default::default()
    })
    .await;
    let created = add(&site, NewSermon::default()).await.expect("create");
    assert_eq!(created.secondary_translation, None);
    let written = site
        .write(created.id, 0, &passage(1, 2))
        .await
        .expect("write");
    assert_eq!(written.slides.len(), 1);
    assert_eq!(written.slides[0].secondary_text, "");
    assert_eq!(written.slides[0].secondary_reference, "");
}

#[tokio::test]
async fn deleting_only_deletes_sermons_and_logs_with_the_author() {
    let site = Site::hebrews().await;
    let id = site.new_sermon().await.id;
    let presentations = &site.preparation.presentations;
    let plain = presentations.add("Ad hoc", Vec::new(), preacher()).await;
    let plain = plain.expect("plain presentation");
    let capture = Capture::install();

    let sermons = &site.preparation.sermons;
    let err = sermons.delete(plain.id, preacher()).await;
    let err = err.expect_err("a plain presentation is no sermon");
    sermons.delete(id, preacher()).await.expect("delete");

    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::NotFound(_))
    ));
    assert!(sermons.find(id).await.expect("read").is_none());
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
    let site = Site::hebrews().await;
    let id = stored_sermon(&site, local_today(), None, &passage(1, 1)).await;
    let capture = Capture::install();

    let presentations = &site.preparation.presentations;
    presentations.delete(id, preacher()).await.expect("delete");

    let lines = capture.events("presenter::bible::sermon");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].field("op"), Some(quoted("delete").as_str()));
    assert_eq!(lines[0].field("places"), Some("1"));
    let gone = site.repository.fetch_sermon(id).await.expect("fetch");
    assert!(gone.is_none());
}

// ---- the preacher's page ------------------------------------------------------

/// What the tablet or the console selected survives an edit elsewhere.
#[tokio::test]
async fn slides_keep_their_ids_when_the_text_changes() {
    let site = Site::hebrews().await;
    let text = format!("{}\n\n{}", passage(1, 1), passage(2, 3));
    let first = site.written(&text).await;
    let id = first.id;
    let ids = |sermon: &Sermon| -> Vec<BibleSlideId> {
        sermon.slides.iter().map(|slide| slide.id).collect()
    };
    let before = ids(&first);

    // The first place cut, an empty slide after it, the second untouched.
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n\n{}", passage(2, 3));
    let second = site.write(id, 1, &text).await.expect("write");
    let after = ids(&second);
    assert_eq!((after[0], after[2]), (before[0], before[1]));
    assert!(!before.contains(&after[1]));

    // The places the other way round.
    let text = format!("{}\n\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3));
    let third = site.write(id, 2, &text).await.expect("write");
    assert_eq!(ids(&third), [after[2], after[1], after[0]]);
}

#[tokio::test]
async fn a_text_out_of_bounds_is_refused() {
    let site = Site::hebrews().await;
    let id = site.new_sermon().await.id;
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
        let err = site.write(id, 0, &text).await.expect_err("refused");
        assert_eq!(refusal(&err).words, message);
    }
    assert_eq!(site.sermon(id).await.revision, 0);
}

#[tokio::test]
async fn a_passage_comes_at_the_end_with_the_bibles_or_the_preachers_words() {
    let site = Site::hebrews().await;
    let id = site.written("Úvod").await.id;
    let bibles = range("slk-seb", "HEB", 2..=3);
    let bibles = add_passage(&site, id, 1, bibles).await;
    bibles.expect("the Bible's");
    let saved = SermonPassage {
        text: Some(CUT.to_string()),
        ..range("slk-seb", "HEB", 1..=1)
    };
    let both = add_passage(&site, id, 2, saved).await;
    let both = both.expect("a saved place");
    assert_eq!(
        both.text,
        format!("Úvod\n\n{}\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3))
    );
    assert_eq!(both.revision, 3);
}

#[tokio::test]
async fn passage_refusals_name_the_problem_in_slovak() {
    let site = Site::hebrews().await;
    let id = site.new_sermon().await.id;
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
            SermonPassage {
                verse_start: 3,
                verse_end: 2,
                ..range("slk-seb", "HEB", 1..=1)
            },
            "Neplatný rozsah veršov",
        ),
    ];
    for (bad, message) in cases {
        let err = add_passage(&site, id, 0, bad.clone()).await;
        let err = err.expect_err("refused");
        assert_eq!(refusal(&err).words, message, "{bad:?}");
    }
    assert_eq!(site.sermon(id).await.revision, 0);
}

#[tokio::test]
async fn a_range_with_a_hole_in_the_translation_is_refused() {
    let site = Site::hebrews().await;
    let translation = BibleTranslation::new("slk-gap", "slk-gap", "sk");
    let numbered = [(1, "Text."), (3, "Text.")].into_iter();
    site.install_verses(translation, "Hebrejom", numbered).await;
    let id = site.new_sermon().await.id;

    let err = add_passage(&site, id, 0, range("slk-gap", "HEB", 1..=3)).await;
    let err = err.expect_err("verse 2 is missing");

    assert_eq!(refusal(&err).words, "HEB 11:1-3 nie je celé v preklade GAP");
}

#[tokio::test]
async fn a_place_grows_by_the_verse_beside_it_and_keeps_the_words() {
    let site = Site::hebrews().await;
    let first = site.written("Hebrejom 11:2 (SEB)\nmoje znenie").await;
    let id = first.id;
    let grow = |revision, side| {
        let change = PlaceChange::OneMoreVerse(side);
        change_place(&site, (id, 0), revision, change)
    };

    grow(1, Side::After).await.expect("after");
    let grown = grow(2, Side::Before).await.expect("before");

    assert_eq!(
        grown.text,
        format!(
            "Hebrejom 11:1-3 (SEB)\n1 {}\n2 moje znenie\n3 {}",
            SEB[0], SEB[2]
        )
    );
    let place = &grown.places[0];
    assert_eq!((place.verse_before, place.verse_after), (None, None));
    let err = grow(3, Side::After).await.expect_err("the chapter ends");
    assert_eq!(refusal(&err).words, "Ďalší verš sa pridať nedá");
}

#[tokio::test]
async fn a_place_takes_the_words_of_another_translation() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n\nTéma");
    let id = site.written(&text).await.id;
    let change = PlaceChange::BibleText {
        translation: Some("eng-kjv".to_string()),
    };

    let changed = change_place(&site, (id, 0), 1, change.clone()).await;
    let changed = changed.expect("translation");

    assert_eq!(
        changed.text,
        format!("Hebrews 11:1 (KJV)\n{}\n\n\nTéma", KJV[0])
    );
    assert_eq!(changed.places[0].translation.as_deref(), Some("eng-kjv"));
    let err = change_place(&site, (id, 1), 2, change).await;
    let err = err.expect_err("there is one place");
    assert_eq!(refusal(&err).why, Why::NotThere);
}

#[tokio::test]
async fn a_stale_revision_is_refused_before_anything_changes() {
    let site = Site::hebrews().await;
    let id = site.written("Prvý zápis").await.id;

    let err = site.write(id, 0, "Druhý zápis").await.expect_err("stale");

    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(
            presenter_persistence::SERMON_CONFLICT
        ))
    ));
    let left = site.sermon(id).await;
    assert_eq!((left.revision, left.text.as_str()), (1, "Prvý zápis"));
}

#[tokio::test]
async fn update_and_regenerate() {
    let site = Site::hebrews().await;
    let id = site.written(&passage(1, 1)).await.id;
    let named = SermonEdit {
        expected_revision: 1,
        title: Some("  Viera  ".to_string()),
        service_date: Some(date("2026-10-25")),
        secondary_translation: Some(Some("eng-kjv".to_string())),
    };

    let updated = edit(&site, id, named).await.expect("update");

    assert_eq!(updated.title, "Viera");
    assert_eq!(updated.service_date, date("2026-10-25"));
    let presentation = site.preparation.presentations.find(id).await;
    let presentation = presentation.expect("read").expect("a presentation");
    assert_eq!(presentation.name, "Viera");
    assert_eq!(
        presentation.slides[0].bible_translation_reference,
        "Hebrews 11:1 (KJV)"
    );
    let empty = SermonEdit {
        expected_revision: 2,
        title: Some("  ".to_string()),
        service_date: None,
        secondary_translation: None,
    };
    let err = edit(&site, id, empty).await.expect_err("empty title");
    assert_eq!(refusal(&err).words, "Názov kázne nesmie byť prázdny");
    assert_eq!(remake(&site, id, 2).await.revision, 3);
}

// ---- #940: the archive --------------------------------------------------------

/// #940: the injected "today" decides: 31 days past → archived (logged, the
/// lists told), 30 and 29 → kept, an already archived one keeps its archive
/// time; nothing is deleted.
#[tokio::test]
async fn sermons_more_than_a_month_past_go_to_the_archive() {
    let site = Site::hebrews().await;
    let today = date("2026-11-12");
    let dated = |days: u64| today.checked_sub_days(Days::new(days)).expect("a date");
    let old = site.sermon_dated(dated(31)).await.id;
    let month = site.sermon_dated(dated(30)).await.id;
    let recent = site.sermon_dated(dated(29)).await.id;
    let done = site.sermon_dated(dated(60)).await.id;
    let (sermons, presentations) = (&site.preparation.sermons, &site.preparation.presentations);
    let archived = presentations.archive(done, preacher()).await;
    archived.expect("archive");
    assert_eq!(listed(&site, true).await, [done]);
    site.told();
    let capture = Capture::install();

    let count = sermons.archive_old(today).await.expect("pass");

    assert_eq!(count, 1);
    // The already archived one is no input of the pass: count 1, and only `old`
    // is told.
    let archived = listed(&site, true).await;
    assert_eq!(archived.len(), 2, "{archived:?}");
    assert!(archived.contains(&old) && archived.contains(&done));
    let mut active = listed(&site, false).await;
    active.sort_by_key(|id| *id != month);
    assert_eq!(active, [month, recent]);
    let kept = site.repository.fetch_sermon(old).await.expect("fetch");
    assert!(kept.is_some());
    assert_eq!(site.told(), [old.to_string()]);
    let lines = capture.events_with_message("sermon archived automatically");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, tracing::Level::INFO);
    assert_eq!(lines[0].field("sermon_id"), Some(old.to_string().as_str()));
    assert_eq!(lines[0].field("service_date"), Some("2026-10-12"));

    assert_eq!(sermons.archive_old(today).await.expect("again"), 0);

    // A sermon the preacher restored stays restored: the same day, the next
    // day and after a restart (the mark is stored). The next day takes only
    // the sermon that crossed the cutoff since.
    let restored = presentations.restore(old, preacher()).await;
    restored.expect("restore");
    assert_eq!(sermons.archive_old(today).await.expect("same day"), 0);
    let tomorrow = today.checked_add_days(Days::new(1)).expect("a date");
    assert_eq!(sermons.archive_old(tomorrow).await.expect("next day"), 1);
    let active = listed(&site, false).await;
    assert!(active.contains(&old), "restored stays: {active:?}");
    assert!(!active.contains(&month), "crossed the cutoff: {active:?}");
    assert!(active.contains(&recent));
}

/// #940: an unreadable mark looks at every older sermon once more.
#[tokio::test]
async fn an_unreadable_archive_mark_starts_from_the_beginning() {
    let site = Site::hebrews().await;
    let today = date("2026-11-12");
    let old = site.sermon_dated(date("2026-09-01")).await.id;
    let mark = StoredSetting::text(super::archive::ARCHIVED_THROUGH.key());
    let unreadable = "not a date".to_string();
    let stored = site.repository.store_setting(&mark, &unreadable).await;
    stored.expect("mark");

    let sermons = &site.preparation.sermons;
    assert_eq!(sermons.archive_old(today).await.expect("pass"), 1);

    assert_eq!(listed(&site, true).await, [old]);
    let mark = site.repository.setting(&super::archive::ARCHIVED_THROUGH);
    assert_eq!(mark.await.expect("read"), Some(date("2026-10-13")));
}
