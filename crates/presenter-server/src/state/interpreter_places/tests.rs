//! #1042 through the transcript hub: the guest's open sentence becomes a
//! place before it closes (latency measured), only the guest's speech
//! counts, a translation named later names the place, and
//! `GET /interpreter/places` serves the list.

use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::Utc;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::listen::language::SpokenLanguage;
use presenter_core::listen::transcript::{ClosedSentence, TailText};
use presenter_core::listen::transcription::TranscriptionState;
use presenter_core::{BiblePassage, BiblePreferences, BibleReference, BibleTranslation};
use tokio::sync::broadcast;
use tower::ServiceExt;

use super::*;

/// The server's work from a tail on the hub to the places event: detection
/// on a probe + the list + the publish. The page's share (the socket and a
/// render) is measured by `interpreter-places.spec.ts` against the 1 s goal.
const SERVER_BUDGET: Duration = Duration::from_millis(250);

/// John 3:1-18 in one translation.
async fn seed(state: &AppState, code: &str, language: &str, book: &str) {
    let translation = BibleTranslation::new(code, code, language);
    let passages = (1..=18)
        .map(|verse| {
            let reference =
                BibleReference::new_with_code(book, "JHN", 43, 3, verse, verse).expect("reference");
            BiblePassage::new(reference, translation.clone(), format!("{book} 3:{verse}"))
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
}

async fn seb_and_kjv() -> AppState {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "slk-seb", "sk", "Ján").await;
    seed(&state, "eng-kjv", "en", "John").await;
    state
        .set_bible_preferences(
            BiblePreferences::default().with_main_translation(Some("slk-seb".to_string())),
        )
        .await
        .expect("preferences");
    state
}

fn session(mic: &str, language: SpokenLanguage, guest: bool) -> MicTranscription {
    MicTranscription {
        mic_id: mic.to_string(),
        state: TranscriptionState::Streaming,
        spoken_language: Some(language),
        guest,
        ..MicTranscription::default()
    }
}

fn sentence(mic: &str, text: &str, language: &str) -> TranscriptSentence {
    TranscriptSentence {
        id: 1,
        mic_id: mic.to_string(),
        text: text.to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some(language.to_string()),
        translation: None,
    }
}

fn tail(mic: &str, final_text: &str, partial: &str) -> TranscriptTail {
    TranscriptTail {
        mic_id: mic.to_string(),
        final_text: final_text.to_string(),
        partial_text: partial.to_string(),
        updated_at: Utc::now(),
        language: Some("en".to_string()),
        start_ms: None,
        translation: None,
        slovak_at: None,
    }
}

/// The next `InterpreterPlaces` event, skipping every other one.
async fn next_places(rx: &mut broadcast::Receiver<LiveEvent>) -> Vec<PlaceDto> {
    loop {
        match rx.recv().await.expect("live event") {
            LiveEvent::InterpreterPlaces { items } => return items,
            _ => continue,
        }
    }
}

fn labels(items: &[PlaceDto]) -> Vec<(String, Option<String>, bool)> {
    items
        .iter()
        .map(|p| (p.label.clone(), p.translation.clone(), p.open))
        .collect()
}

#[tokio::test]
async fn the_guests_open_sentence_is_a_place_within_the_budget_and_settles() {
    let state = seb_and_kjv().await;
    let mut live = state.live_hub.subscribe();
    let hub = state.listen_transcripts();
    hub.set_session(session("guest", SpokenLanguage::Foreign, false));
    state.spawn_interpreter_places_task();
    // the task subscribes on its own: offer a word until it reads the hub
    // (the structures are read on that first tail, outside the measurement)
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            hub.set_tail(
                "guest",
                Some(TailText {
                    start_ms: None,
                    final_text: "Turn with me to John 3:1".to_string(),
                    partial_text: String::new(),
                    language: Some("en".to_string()),
                    translation: None,
                    slovak_at: None,
                }),
                Utc::now(),
            );
            tokio::select! {
                _ = next_places(&mut live) => break,
                () = tokio::time::sleep(Duration::from_millis(150)) => {}
            }
        }
    })
    .await
    .expect("the task reads the hub");

    // measured: the tail that names the place → the places event
    tokio::time::sleep(Duration::from_millis(150)).await;
    let started = Instant::now();
    hub.set_tail(
        "guest",
        Some(TailText {
            start_ms: None,
            final_text: "Turn with me to John chapter 3, from verse 16".to_string(),
            partial_text: ", I'm reading from the NIV".to_string(),
            language: Some("en".to_string()),
            translation: None,
            slovak_at: None,
        }),
        Utc::now(),
    );
    let items = next_places(&mut live).await;
    let took = started.elapsed();
    assert!(took < SERVER_BUDGET, "tail → place took {took:?}");
    assert_eq!(
        labels(&items),
        [("Ján 3:16".to_string(), Some("NIV".to_string()), true)],
        "the open sentence's place, before the sentence closed"
    );
    let open_id = items[0].id;

    // the sentence closes: the same place, settled
    hub.push_sentence(
        "guest",
        ClosedSentence {
            text: "Turn with me to John chapter 3, from verse 16, I'm reading from the NIV."
                .to_string(),
            start_ms: 0,
            end_ms: 3_000,
            closed_at: Utc::now(),
            language: Some("en".to_string()),
            translation: None,
        },
    );
    let items = next_places(&mut live).await;
    assert_eq!(
        labels(&items),
        [("Ján 3:16".to_string(), Some("NIV".to_string()), false)]
    );
    assert_eq!(items[0].id, open_id);
    assert_eq!(items[0].translation_code, "slk-seb");
    assert_eq!(state.interpreter_places(), items);
}

#[tokio::test]
async fn only_the_guests_speech_makes_a_place() {
    let state = seb_and_kjv().await;
    let mut reader = PlacesReader::new(vec![
        session("guest", SpokenLanguage::Foreign, false),
        session("interp", SpokenLanguage::Slovak, false),
    ]);
    // the interpreter's own Slovak: never a place, open or closed
    state
        .places_from_tail(&mut reader, &tail("interp", "Čítame Ján 3,16", ""))
        .await;
    state
        .places_from_sentence(&mut reader, &sentence("interp", "Čítame Ján 3,16.", "sk"))
        .await;
    assert!(state.interpreter_places().is_empty());
    // the guest (no guest chosen yet: his mic speaks a foreign language)
    state
        .places_from_sentence(
            &mut reader,
            &sentence("guest", "Read John 3:3 with me.", "en"),
        )
        .await;
    assert_eq!(labels(&state.interpreter_places())[0].0, "Ján 3:3");

    // once a guest mic is chosen, only it — and never its Slovak-tagged text
    state
        .apply_places_message(
            &mut reader,
            ListenWsMessage::Session {
                session: session("guest", SpokenLanguage::Foreign, true),
            },
        )
        .await;
    state
        .places_from_sentence(&mut reader, &sentence("guest", "Ján 3,5 hovorí.", "sk"))
        .await;
    state
        .places_from_sentence(&mut reader, &sentence("other", "John 3:7 says.", "en"))
        .await;
    assert_eq!(
        state
            .interpreter_places()
            .iter()
            .map(|p| p.label.as_str())
            .collect::<Vec<_>>(),
        ["Ján 3:3"]
    );
}

#[tokio::test]
async fn a_translation_named_in_the_next_sentence_names_the_place() {
    let state = seb_and_kjv().await;
    let mut reader = PlacesReader::new(vec![session("guest", SpokenLanguage::Foreign, true)]);
    state
        .places_from_sentence(&mut reader, &sentence("guest", "Open John 3:16.", "en"))
        .await;
    assert_eq!(state.interpreter_places()[0].translation, None);
    let mut live = state.live_hub.subscribe();
    state
        .places_from_sentence(
            &mut reader,
            &sentence("guest", "I'm reading from the King James.", "en"),
        )
        .await;
    let items = next_places(&mut live).await;
    assert_eq!(items[0].translation.as_deref(), Some("KJV"));
    // a tail that stops naming the place takes its guess away again
    state
        .places_from_tail(&mut reader, &tail("guest", "and John 3:2", ""))
        .await;
    assert_eq!(state.interpreter_places().len(), 2);
    state
        .places_from_tail(&mut reader, &tail("guest", "", ""))
        .await;
    assert_eq!(state.interpreter_places().len(), 1);
}

#[tokio::test]
async fn get_interpreter_places_serves_the_list() {
    let state = seb_and_kjv().await;
    let mut reader = PlacesReader::new(vec![session("guest", SpokenLanguage::Foreign, true)]);
    state
        .places_from_sentence(
            &mut reader,
            &sentence("guest", "John 3:16 in the NIV.", "en"),
        )
        .await;
    let app = crate::router::build_router(state.clone());
    let response = app
        .oneshot(
            Request::get("/interpreter/places")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value[0]["label"], "Ján 3:16");
    assert_eq!(value[0]["translation"], "NIV");
    assert_eq!(value[0]["bookCode"], "JHN");
    assert_eq!(value[0]["open"], false);
}

/// #1031 round 3 (ROZHODNUTÉ option A, DEV VBAN replay 15.12.2026): with no
/// guest mic chosen (before one qualifies, or after it let go) the
/// interpreter's Slovak on the guest's foreign-speaking handheld is never a
/// place — neither a closed Slovak-tagged sentence nor the Slovak words a
/// tail appends after the guest's English.
#[tokio::test]
async fn without_a_chosen_guest_the_interpreters_slovak_is_never_a_place() {
    let state = seb_and_kjv().await;
    let mut reader = PlacesReader::new(vec![session("guest", SpokenLanguage::Foreign, false)]);
    state
        .places_from_sentence(
            &mut reader,
            &sentence("guest", "Otvorte si Ján 3,16 prosím.", "sk"),
        )
        .await;
    assert!(
        state.interpreter_places().is_empty(),
        "a Slovak-tagged sentence of the foreign mic"
    );
    // the open sentence: the guest's English, then the interpreter's Slovak
    let english = "If you are hiding your light under the.";
    let mut open = tail("guest", english, " Všimli ste si Ján 3,5");
    open.slovak_at = Some(english.len());
    state.places_from_tail(&mut reader, &open).await;
    assert!(
        state.interpreter_places().is_empty(),
        "the Slovak words after the English of a tail"
    );
    // the guest's own English still makes a place
    state
        .places_from_sentence(
            &mut reader,
            &sentence("guest", "Read John 3:3 with me.", "en"),
        )
        .await;
    assert_eq!(labels(&state.interpreter_places())[0].0, "Ján 3:3");
}
