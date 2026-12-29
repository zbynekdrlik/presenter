//! A passage as slides: with the NLT as the main or the second translation and
//! without it when it does not answer (#826), and by the names a person types.
//! The NLT is a mock API (an external network service, the one thing tests may
//! mock).

use presenter_api::bible::console::BibleSlide;
use presenter_core::bible::BibleIngestionBatch;
use presenter_kit::Why;
use presenter_scripture::NLT;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::fixture::{refusal, Site, SEB};

const FIRST_JOHN: &str =
    include_str!("../../../presenter-scripture/src/nlt/fixtures/nlt_1jn_1_1-3.html");

/// The first letter of John 1:1-3 in SEB and KJV.
async fn first_john() -> Site {
    let site = Site::empty().await;
    let slovak = [
        "Čo bolo od počiatku.",
        "Lebo život sa zjavil.",
        "Čo sme videli a počuli.",
    ];
    let english = [
        "That which was from the beginning.",
        "For the life was manifested.",
        "That which we have seen and heard.",
    ];
    for (code, language, book, texts) in [
        ("slk-seb", "sk", "1 Ján", slovak),
        ("eng-kjv", "en", "1 John", english),
    ] {
        let translation = BibleTranslation::new(code, code, language);
        let verses = texts.iter().zip(1..).map(|(text, verse)| {
            let at = BibleReference::new_with_code(book, "1JN", 62, 1, verse, verse);
            let at = at.expect("reference");
            BiblePassage::new(at, translation.clone(), (*text).to_string())
        });
        let batch = BibleIngestionBatch::new(translation.clone(), verses.collect());
        let batch = batch.expect("batch");
        let stored = site.repository.replace_bible_translation_passages(&batch);
        stored.await.expect("seed");
    }
    site
}

/// The NLT answers `response`, and it is asked `times` times.
async fn with_nlt(site: Site, response: ResponseTemplate, times: u64) -> (Site, MockServer) {
    let server = MockServer::start().await;
    Mock::given(path("/api/passages"))
        .and(query_param("ref", "1Jn.1.1-50"))
        .respond_with(response)
        .expect(times)
        .mount(&server)
        .await;
    (site.with_nlt(&server.uri()), server)
}

/// Its slides in two translations, as a request names them.
async fn slides_in(site: &Site, main: &str, second: Option<&str>) -> anyhow::Result<PassageSlides> {
    let ask = PassageAsk {
        main_translation: main.to_string(),
        secondary_translation: second.map(str::to_string),
        book: "1 John".to_string(),
        book_code: Some("1JN".to_string()),
        chapter: 1,
        verse_start: 1,
        verse_end: Some(3),
        character_limit: Some(2000),
        ..PassageAsk::default()
    };
    site.preparation.passages.resolve(&ask).await
}

fn references(slide: &BibleSlide) -> [&str; 2] {
    [
        &slide.bible_main_reference,
        &slide.bible_translation_reference,
    ]
}

#[tokio::test]
async fn the_nlt_as_the_second_language_names_the_book_in_english() {
    let page = ResponseTemplate::new(200).set_body_string(FIRST_JOHN);
    let (site, server) = with_nlt(first_john().await, page, 1).await;

    let found = slides_in(&site, "slk-seb", Some(NLT)).await;

    let found = found.expect("slides");
    assert_eq!(found.warning, None);
    assert_eq!(found.slides.len(), 1);
    let slide = &found.slides[0];
    assert_eq!(
        references(slide),
        ["1 Ján 1:1-3 (SEB)", "1 John 1:1-3 (NLT)"]
    );
    let second = &slide.bible_translation;
    assert!(
        second.starts_with(
            "1. We proclaim to you the one who existed from the beginning, whom we have heard"
        ),
        "{second}"
    );
    assert!(
        second.contains(" 3. We proclaim to you what we ourselves"),
        "{second}"
    );
    assert!(!second.contains('\n'), "{second}");
    server.verify().await;
}

#[tokio::test]
async fn an_unreachable_second_language_is_a_warning() {
    let (site, _server) = with_nlt(first_john().await, ResponseTemplate::new(500), 1).await;

    let found = slides_in(&site, "slk-seb", Some(NLT)).await;

    let found = found.expect("the SEB text still loads");
    let warning = found.warning.expect("a warning");
    assert!(warning.starts_with("NLT nedostupné"), "{warning}");
    assert!(
        warning.contains("sekundárny preklad vynechaný"),
        "{warning}"
    );
    assert_eq!(found.slides.len(), 1);
    let slide = &found.slides[0];
    assert!(slide.bible_main.starts_with("1. Čo bolo od počiatku."));
    assert_eq!(slide.bible_translation, "");
    assert_eq!(references(slide), ["1 Ján 1:1-3 (SEB)", ""]);

    // Another second translation keeps working meanwhile.
    let with_kjv = slides_in(&site, "slk-seb", Some("eng-kjv")).await;
    let with_kjv = with_kjv.expect("KJV still works");
    assert_eq!(with_kjv.warning, None);
    assert_eq!(references(&with_kjv.slides[0])[1], "1 John 1:1-3 (KJV)");
}

#[tokio::test]
async fn an_unreachable_main_translation_is_an_error() {
    let (site, _server) = with_nlt(first_john().await, ResponseTemplate::new(500), 1).await;

    let err = slides_in(&site, NLT, Some("slk-seb")).await;

    let err = err.expect_err("without the main text there is nothing to show");
    let remote = err.downcast_ref::<RemoteBibleError>();
    assert!(
        matches!(remote, Some(RemoteBibleError::Status { status: 500, .. })),
        "{err:#}"
    );
}

/// #850: a typed book and a short code of the translation are enough.
#[tokio::test]
async fn a_typed_name_is_answered_with_the_stored_one() {
    let site = Site::hebrews().await;
    let ask = PassageAsk {
        main_translation: " SEB ".to_string(),
        book: "Hebr".to_string(),
        chapter: 11,
        verse_start: 1,
        verse_end: Some(2),
        ..PassageAsk::default()
    };

    let found = site.preparation.passages.resolve(&ask).await;

    let found = found.expect("slides");
    assert_eq!(found.main_translation.code, "slk-seb");
    assert_eq!(found.slides.len(), 1);
    assert_eq!(
        found.slides[0].bible_main,
        format!("1. {} 2. {}", SEB[0], SEB[1])
    );
    assert_eq!(references(&found.slides[0])[0], "Hebrejom 11:1-2 (SEB)");
}

/// #1028: of a whole chapter each slide names its own verses.
#[tokio::test]
async fn a_whole_chapter_names_the_verses_on_each_slide() {
    let site = Site::hebrews().await;
    let ask = PassageAsk {
        main_translation: "slk-seb".to_string(),
        book: "Hebrejom".to_string(),
        chapter: 11,
        verse_start: 1,
        character_limit: Some(100),
        ..PassageAsk::default()
    };

    let found = site.preparation.passages.resolve(&ask).await;

    let found = found.expect("slides").slides;
    let named: Vec<&str> = found.iter().map(|slide| references(slide)[0]).collect();
    assert_eq!(named, ["Hebrejom 11:1 (SEB)", "Hebrejom 11:2-3 (SEB)"]);
}

/// The AI may ask for any number; no slide of 5000 letters can be stored.
#[tokio::test]
async fn slides_longer_than_a_slide_can_be_are_refused() {
    let site = Site::hebrews().await;
    for limit in [0, 5000] {
        let ask = PassageAsk {
            main_translation: "slk-seb".to_string(),
            book: "Hebrejom".to_string(),
            chapter: 11,
            verse_start: 1,
            character_limit: Some(limit),
            ..PassageAsk::default()
        };
        let refused = site.preparation.passages.resolve(&ask).await;
        let refused = refused.expect_err("no such slide");
        assert_eq!(refusal(&refused).why, Why::Unfit, "{limit}");
    }
}

/// The Bible page shows the whole chapter; a card of it goes to the wall as the
/// verse asked for alone would (#1142).
#[tokio::test]
async fn a_chapter_verse_by_verse_is_each_verse_as_it_is_alone() {
    let site = Site::hebrews().await;
    let ask = PassageAsk {
        main_translation: "slk-seb".to_string(),
        secondary_translation: Some("eng-kjv".to_string()),
        book: "Hebrejom".to_string(),
        chapter: 11,
        verse_start: 1,
        character_limit: Some(60),
        ..PassageAsk::default()
    };
    let resolve = async |ask: PassageAsk| {
        let found = site.preparation.passages.resolve(&ask).await;
        found.expect("slides").slides
    };
    let said = |slide: &BibleSlide| {
        (
            slide.bible_main.clone(),
            slide.bible_translation.clone(),
            references(slide).map(str::to_string),
            slide.metadata.clone(),
        )
    };

    let chapter = resolve(PassageAsk {
        verse_by_verse: true,
        ..ask.clone()
    })
    .await;

    let mut alone = Vec::new();
    for verse in 1..=3 {
        let verse = PassageAsk {
            verse_start: verse,
            verse_end: Some(verse),
            ..ask.clone()
        };
        alone.extend(resolve(verse).await);
    }
    assert!(alone.len() > 3, "a verse has to be over the limit");
    let expected: Vec<_> = alone.iter().map(said).collect();
    assert_eq!(chapter.iter().map(said).collect::<Vec<_>>(), expected);
    let orders: Vec<u32> = chapter.iter().map(|slide| slide.order).collect();
    assert_eq!(orders, (0..).take(alone.len()).collect::<Vec<u32>>());
}
