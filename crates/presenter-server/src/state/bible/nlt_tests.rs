//! #826: the wall with the NLT as the main or the second translation, and
//! without it when it does not answer. It comes from a mock API (an external
//! network service, the one thing tests may mock).

use crate::state::AppState;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::bible::NLT;
use presenter_core::{BiblePassage, BiblePreferencesDraft, BibleReference, BibleTranslation};
use presenter_scripture::NltConfig;
use std::time::Duration;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FIXTURE_1JN: &str =
    include_str!("../../../../presenter-scripture/src/nlt/fixtures/nlt_1jn_1_1-3.html");

/// One book of one translation: `(name, code, number, chapter, verse texts)`.
struct SeedBook<'a> {
    name: &'a str,
    code: &'a str,
    number: u16,
    chapter: u16,
    verses: &'a [&'a str],
}

async fn seed(state: &AppState, translation: BibleTranslation, books: &[SeedBook<'_>]) {
    let mut passages = Vec::new();
    for book in books {
        for (index, text) in book.verses.iter().enumerate() {
            let verse = index as u16 + 1;
            let reference = BibleReference::new_with_code(
                book.name,
                book.code,
                book.number,
                book.chapter,
                verse,
                verse,
            )
            .expect("reference");
            passages.push(BiblePassage::new(
                reference,
                translation.clone(),
                (*text).to_string(),
            ));
        }
    }
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed translation");
}

async fn seed_seb(state: &AppState) {
    let book = SeedBook {
        name: "1 Ján",
        code: "1JN",
        number: 62,
        chapter: 1,
        verses: &[
            "Čo bolo od počiatku.",
            "Lebo život sa zjavil.",
            "Čo sme videli a počuli.",
        ],
    };
    let translation = BibleTranslation::new("slk-seb", "Slovenský ekumenický preklad", "sk");
    seed(state, translation, &[book]).await;
}

async fn seed_kjv(state: &AppState) {
    let first_john = SeedBook {
        name: "1 John",
        code: "1JN",
        number: 62,
        chapter: 1,
        verses: &[
            "That which was from the beginning.",
            "For the life was manifested.",
            "That which we have seen and heard.",
        ],
    };
    // eng-kjv names this book "Psalms"; the canonical English name is "Psalm".
    let psalms = SeedBook {
        name: "Psalms",
        code: "PSA",
        number: 19,
        chapter: 1,
        verses: &[
            "Blessed is the man.",
            "But his delight.",
            "And he shall be.",
        ],
    };
    let translation = BibleTranslation::new("eng-kjv", "King James Version", "en");
    seed(state, translation, &[first_john, psalms]).await;
}

async fn seb_and_kjv() -> AppState {
    let state = AppState::in_memory().await.expect("state");
    seed_seb(&state).await;
    seed_kjv(&state).await;
    state
}

/// A mock NLT API answering `ref=<reference>` with `response`, expected
/// exactly `expect` times, wired into `state`.
async fn mock_nlt(
    state: &mut AppState,
    reference: &str,
    response: ResponseTemplate,
    expect: u64,
) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/api/passages"))
        .and(query_param("ref", reference))
        .respond_with(response)
        .expect(expect)
        .mount(&server)
        .await;
    state.set_test_nlt(NltConfig::for_test(&server.uri(), Duration::from_secs(5)));
    server
}

fn page(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(body)
}

#[tokio::test]
async fn legacy_trigger_reads_the_nlt_as_main_translation() {
    let mut state = seb_and_kjv().await;
    let server = mock_nlt(&mut state, "1Jn.1.1-50", page(FIXTURE_1JN), 1).await;
    let reference = BibleReference::new_with_code("1 John", "1JN", 62, 1, 1, 3).expect("reference");

    let broadcast = state
        .trigger_bible_passage(
            NLT,
            &reference,
            Default::default(),
            crate::state::bible_show_log::BibleShowOrigin::internal(
                crate::state::bible_show_log::BibleShowSource::Trigger,
            ),
        )
        .await
        .expect("trigger");

    assert_eq!(broadcast.passage.translation.code, NLT);
    assert!(
        broadcast.passage.text.starts_with("1. We proclaim to you"),
        "{}",
        broadcast.passage.text
    );
    assert!(broadcast
        .passage
        .text
        .contains(" 2. This one who is life itself"));
    assert!(!broadcast.passage.text.contains('\n'));
    server.verify().await;
}

#[tokio::test]
async fn legacy_trigger_goes_on_air_without_an_unreachable_nlt_secondary() {
    let mut state = seb_and_kjv().await;
    let server = mock_nlt(&mut state, "1Jn.1.1-50", ResponseTemplate::new(503), 1).await;
    state
        .preparation()
        .change_preferences(BiblePreferencesDraft {
            secondary_translation: Some(NLT.to_string()),
            ..Default::default()
        })
        .await
        .expect("preferences");
    let reference = BibleReference::new_with_code("1 Ján", "1JN", 62, 1, 1, 3).expect("reference");

    let broadcast = state
        .trigger_bible_passage(
            "slk-seb",
            &reference,
            Default::default(),
            crate::state::bible_show_log::BibleShowOrigin::internal(
                crate::state::bible_show_log::BibleShowSource::Trigger,
            ),
        )
        .await
        .expect("the SEB passage still triggers");

    assert_eq!(broadcast.passage.translation.code, "slk-seb");
    assert!(broadcast
        .passage
        .text
        .starts_with("1. Čo bolo od počiatku."));
    server.verify().await;
}
