//! #852 C4 through the transcript hub: a closed sentence of a mic becomes a
//! `LiveEvent::BibleSuggestions` card named in the main translation; a show
//! of that passage marks it.

use std::time::Duration;

use chrono::Utc;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::listen::detect::Confidence;
use presenter_core::listen::transcript::ClosedSentence;
use presenter_core::{
    BiblePassage, BiblePreferencesDraft, BibleReference, BibleTranslation, LiveEvent,
};
use sea_orm::TransactionTrait;
use tokio::sync::broadcast;

use super::*;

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
        .preparation()
        .change_preferences(BiblePreferencesDraft {
            main_translation: Some("slk-seb".to_string()),
            ..Default::default()
        })
        .await
        .expect("preferences");
    state
}

fn closed(text: &str, language: &str) -> ClosedSentence {
    ClosedSentence {
        text: text.to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some(language.to_string()),
        translation: None,
        words: Vec::new(),
    }
}

/// The next `BibleSuggestions` event, skipping every other one.
async fn next_suggestions(rx: &mut broadcast::Receiver<LiveEvent>) -> Vec<SuggestionDto> {
    loop {
        match rx.recv().await.expect("live event") {
            LiveEvent::BibleSuggestions { items } => return items,
            _ => continue,
        }
    }
}

#[tokio::test]
async fn a_sentence_on_the_hub_becomes_a_suggestion_card() {
    let state = seb_and_kjv().await;
    let mut live = state.live_hub.subscribe();
    state.spawn_bible_suggestions_task();
    let hub = state.listen_transcripts();
    // The task subscribes on its own: offer the sentence until it is heard.
    let items = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            hub.push_sentence(
                "dante-mic-1",
                closed("Turn with me to John three sixteen.", "en"),
            );
            tokio::select! {
                items = next_suggestions(&mut live) => break items,
                () = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
        }
    })
    .await
    .expect("a suggestion within 10 s");
    assert_eq!(items.len(), 1, "{items:?}");
    let card = &items[0];
    assert_eq!(card.book_code, "JHN");
    assert_eq!(card.label, "Ján 3:16");
    assert_eq!(card.translation_code, "slk-seb");
    // The main translation's text of the verse rides along (the interpreter).
    assert_eq!(card.text, "Ján 3:16");
    assert_eq!(card.mic_label, "mic 1");
    assert_eq!(card.confidence, Confidence::Medium);
    assert!(card.heard.contains("John three sixteen"), "{}", card.heard);
    assert!(!card.already_shown);
    assert_eq!(state.bible_suggestions(), items);
}

#[tokio::test]
async fn a_slovak_sentence_reads_the_main_translation_and_a_show_marks_it() {
    let state = seb_and_kjv().await;
    let mut detector = Detector::new();
    let mut cache = StructureCache::default();
    let sentence = TranscriptSentence {
        id: 1,
        mic_id: "dante-mic-2".to_string(),
        text: "Čítame Ján 3,16 až 18.".to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some("sk".to_string()),
        translation: None,
    };
    let mut live = state.live_hub.subscribe();
    state
        .suggest_from_sentence(&mut detector, &mut cache, &sentence)
        .await;
    let items = next_suggestions(&mut live).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "Ján 3:16-18");
    assert_eq!(items[0].text, "Ján 3:16 Ján 3:17 Ján 3:18");
    assert_eq!(items[0].mic_label, "mic 2");
    show_sermon_slide(&state);
    state.mark_suggestions_shown(&state.program().shown());
    let marked = next_suggestions(&mut live).await;
    assert!(marked[0].already_shown);
}

#[tokio::test]
async fn a_sentence_without_a_reference_publishes_nothing() {
    let state = seb_and_kjv().await;
    let mut detector = Detector::new();
    let mut cache = StructureCache::default();
    let sentence = TranscriptSentence {
        id: 1,
        mic_id: "guest".to_string(),
        text: "God loves you in the King James and the NIV.".to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some("en".to_string()),
        translation: None,
    };
    state
        .suggest_from_sentence(&mut detector, &mut cache, &sentence)
        .await;
    assert!(state.bible_suggestions().is_empty());
}

/// A sermon's slide of John 3:16 on the wall (`BibleShowSource::Sermon`: the
/// preacher's prepared cut, never recorded in "Táto bohoslužba").
fn show_sermon_slide(state: &AppState) {
    use super::super::bible::BibleSlideReferenceMetadata;
    use super::super::bible_show_log::{BibleShowOrigin, BibleShowSource};
    let output = presenter_core::BibleSlideOutput::new(
        "Lebo tak Boh miloval svet",
        "Ján 3:16 (SEB)",
        "",
        "",
        Utc::now(),
    );
    let metadata = BibleSlideReferenceMetadata {
        translation_code: Some("slk-seb".to_string()),
        book: Some("Ján".to_string()),
        book_code: Some("JHN".to_string()),
        book_number: Some(43),
        chapter: Some(3),
        verse_start: Some(16),
        verse_end: Some(16),
    };
    let origin = BibleShowOrigin::internal(BibleShowSource::Sermon);
    state.trigger_bible_slide_output(output, metadata, origin);
}

/// SNV 29.11.2026: the operator put the preacher's slide of Hosea 4:6 on the
/// wall, the preacher read it 7 s later, and the card came without "už bolo
/// na stene" (spec §7.2: a passage already on the wall is marked).
#[tokio::test]
async fn a_sermon_slide_already_on_the_wall_marks_the_card_heard_after_it() {
    let state = seb_and_kjv().await;
    let mut detector = Detector::new();
    let mut cache = StructureCache::default();
    show_sermon_slide(&state);
    let sentence = TranscriptSentence {
        id: 1,
        mic_id: "dante-mic-1".to_string(),
        text: "Čítame Ján 3,16.".to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some("sk".to_string()),
        translation: None,
    };
    state
        .suggest_from_sentence(&mut detector, &mut cache, &sentence)
        .await;
    let items = state.bible_suggestions();
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].already_shown, "{items:?}");
    // "Táto bohoslužba" still leaves the sermon's slide out.
    assert!(state.program().verses_today().is_empty());
}

#[tokio::test]
async fn a_sermon_slide_shown_after_the_card_marks_it() {
    let state = seb_and_kjv().await;
    let mut detector = Detector::new();
    let mut cache = StructureCache::default();
    let sentence = TranscriptSentence {
        id: 1,
        mic_id: "dante-mic-1".to_string(),
        text: "Čítame Ján 3,16.".to_string(),
        start_ms: 0,
        end_ms: 1_000,
        closed_at: Utc::now(),
        language: Some("sk".to_string()),
        translation: None,
    };
    state
        .suggest_from_sentence(&mut detector, &mut cache, &sentence)
        .await;
    assert!(!state.bible_suggestions()[0].already_shown);
    let mut live = state.live_hub.subscribe();
    state.spawn_bible_suggestions_task();
    show_sermon_slide(&state);
    let marked = tokio::time::timeout(Duration::from_secs(10), next_suggestions(&mut live));
    assert!(marked.await.expect("the card is told")[0].already_shown);
}

/// Reading a sentence waits for the database, or for the NLT over the internet.
/// A verse that is shown meanwhile, maybe only for a moment, marks its card.
#[tokio::test]
async fn a_verse_shown_while_a_sentence_is_read_marks_its_card() {
    let state = seb_and_kjv().await;
    let mut live = state.live_hub.subscribe();
    state.spawn_bible_suggestions_task();
    let hub = state.listen_transcripts();
    // The task subscribes on its own: offer the sentence until it is heard.
    let heard = async {
        loop {
            hub.push_sentence("dante-mic-1", closed("Čítame Ján 3,16.", "sk"));
            let card = next_suggestions(&mut live);
            let card = tokio::time::timeout(Duration::from_millis(100), card);
            if let Ok(items) = card.await {
                break items;
            }
        }
    };
    let heard = tokio::time::timeout(Duration::from_secs(10), heard);
    assert!(!heard.await.expect("the card")[0].already_shown);

    let hangs = state.repository.connection().begin().await.unwrap();
    hub.push_sentence("dante-mic-1", closed("A teraz Ján 3,18.", "sk"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    show_sermon_slide(&state);
    let marked = tokio::time::timeout(Duration::from_secs(10), next_suggestions(&mut live));
    let marked = marked.await.expect("the card is told");
    assert_eq!(marked.len(), 1, "the second sentence is still read");
    assert!(marked[0].already_shown);
    hangs.rollback().await.unwrap();
}
