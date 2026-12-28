use std::time::Duration;

use axum::http::{Method, StatusCode};
use presenter_api::stage::{
    BroadcastLive, Code, InLayout, ReadBroadcastLive, ReadLayout, ReadLayouts, ReadSnapshot,
    ReadTextMode, SelectLayout, SetBroadcastLive, SetTextMode, ShowSlide, ShowTexts, SlideOnStage,
    TextMode, Texts,
};
use presenter_core::{
    Presentation, PresentationId, SlideId, StageDisplaySnapshot, StageTextMode,
    DEFAULT_STAGE_LAYOUT_CODE,
};
use sea_orm::ConnectionTrait;
use serde_json::json;
use tokio::sync::broadcast::Receiver;
use tokio::time::timeout;

use crate::live::LiveEvent;
use crate::router::asked::{asked, raw};
use crate::state::stage_display::STAGE_LAYOUT;
use crate::state::{seed_sample_library, AppState};

async fn a_song() -> (AppState, Presentation) {
    let state = AppState::in_memory().await.unwrap();
    seed_sample_library(&state).await.unwrap();
    let song = state.songbook().libraries.read_all().await.unwrap()[0].presentations[0].clone();
    (state, song)
}

async fn in_layout(code: &str) -> AppState {
    let state = AppState::in_memory().await.unwrap();
    state.set_stage_layout_code(code).await.unwrap();
    state
}

fn code(code: &str) -> Code {
    Code {
        code: code.to_string(),
    }
}

async fn break_the_database(state: &AppState, statement: &str) {
    let database = state.repository().connection();
    database.execute_unprepared(statement).await.unwrap();
}

const BREAK_THE_TIMERS: &str = "UPDATE timers SET countdown_state = 'corrupted-state'";

/// The camera crew's layout is only for its own page.
#[tokio::test]
async fn an_operator_may_select_every_layout_but_the_one_of_the_cameras() {
    let state = AppState::in_memory().await.unwrap();
    let layouts = asked(&state, ReadLayouts, (), ()).await.unwrap();
    let codes: Vec<&str> = layouts.iter().map(|layout| layout.code.as_str()).collect();
    assert_eq!(codes.len(), 9, "{codes:?}");
    for code in [
        DEFAULT_STAGE_LAYOUT_CODE,
        "ndi-fullscreen",
        "bible",
        "fulltext",
        "api",
        "api-ambient",
    ] {
        assert!(codes.contains(&code), "{code}: {codes:?}");
    }
    assert!(!codes.contains(&"camera-crew"));
}

#[tokio::test]
async fn a_page_reads_its_own_layout_whatever_is_selected() {
    let (state, _) = a_song().await;
    state.set_stage_layout_code("worship-snv").await.unwrap();

    let camera = InLayout::of("camera-crew");
    let snapshot = asked(&state, ReadSnapshot, (), camera).await.unwrap();
    assert_eq!(snapshot.layout.code, "camera-crew");
    let selected = InLayout::default();
    let snapshot = asked(&state, ReadSnapshot, (), selected).await.unwrap();
    assert_eq!(snapshot.layout.code, "worship-snv");
}

#[tokio::test]
async fn the_broadcast_is_said_to_be_live_and_not_live() {
    let state = AppState::in_memory().await.unwrap();
    for enabled in [true, false] {
        let live = BroadcastLive { enabled };
        asked(&state, SetBroadcastLive, (), live).await.unwrap();
        assert_eq!(state.broadcast_live(), enabled);
        assert_eq!(asked(&state, ReadBroadcastLive, (), ()).await, Ok(live));
    }
}

/// A 404 says that there is no such layout; a failure of the server's own must
/// not look like it (#588).
#[tokio::test]
async fn only_an_unknown_layout_is_not_found() {
    let state = in_layout("timer").await;
    let refused = asked(&state, SelectLayout, (), code("no-such-layout")).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);
    let refused = asked(&state, SelectLayout, (), code(" ")).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::BAD_REQUEST);

    break_the_database(&state, BREAK_THE_TIMERS).await;
    let failed = asked(&state, SelectLayout, (), code("preach")).await;
    assert_eq!(failed.unwrap_err().0, StatusCode::INTERNAL_SERVER_ERROR);
}

/// A page that hears "it failed" must find the layout it had: nothing switched,
/// stored or sent to the displays (#631, #652).
#[tokio::test]
async fn a_failed_switch_changes_nothing() {
    let state = in_layout("timer").await;
    break_the_database(&state, BREAK_THE_TIMERS).await;
    let mut events = state.live_hub().subscribe();

    let failed = asked(&state, SelectLayout, (), code("preach")).await;
    assert!(failed.is_err());

    let shown = asked(&state, ReadLayout, (), ()).await.unwrap();
    assert_eq!(shown.code, "timer");
    let repository = state.repository();
    let stored = repository.setting(&STAGE_LAYOUT).await.unwrap();
    assert_eq!(stored.as_deref(), Some("timer"));
    let sent = timeout(Duration::from_millis(50), events.recv()).await;
    assert!(sent.is_err(), "{sent:?}");
}

/// What is wrong with a slide that cannot be shown: its song is gone (404), it
/// is not in the song (422), or the server failed (500) (#652).
#[tokio::test]
async fn a_slide_that_cannot_be_shown_says_why() {
    let (state, song) = a_song().await;
    let slide = SlideOnStage {
        presentation_id: song.id,
        current_slide_id: song.slides[0].id,
        next_slide_id: None,
        playlist_id: None,
        entry_index: None,
    };
    let of_nobody = SlideOnStage {
        presentation_id: PresentationId::new(),
        ..slide
    };
    let not_in_it = SlideOnStage {
        current_slide_id: SlideId::new(),
        ..slide
    };
    for (slide, status) in [
        (of_nobody, StatusCode::NOT_FOUND),
        (not_in_it, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let refused = asked(&state, ShowSlide, (), slide).await;
        assert_eq!(refused.unwrap_err().0, status);
    }
    break_the_database(&state, "DROP TABLE stage_state").await;
    let failed = asked(&state, ShowSlide, (), slide).await;
    assert_eq!(failed.unwrap_err().0, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn an_id_that_is_none_is_refused_by_its_name() {
    let state = AppState::in_memory().await.unwrap();
    let slide = json!({
        "presentationId": "not-a-uuid",
        "currentSlideId": SlideId::new(),
    });
    let (status, refusal) = raw(&state, Method::POST, "/stage/state", Some(slide)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let words = refusal["message"].as_str().unwrap();
    assert!(words.contains("presentationId"), "{words}");
}

/// The next message for the displays in a layout an operator may select.
async fn next_snapshot(events: &mut Receiver<LiveEvent>) -> StageDisplaySnapshot {
    let next = async {
        loop {
            match events.recv().await {
                Ok(LiveEvent::Stage { snapshot }) if snapshot.layout.code != "camera-crew" => {
                    return snapshot
                }
                Ok(_) => {}
                Err(err) => panic!("{err}"),
            }
        }
    };
    let next = timeout(Duration::from_millis(500), next).await;
    next.expect("a snapshot for the displays")
}

/// SongPlayer sends the translation beside the original (#799).
#[tokio::test]
async fn the_texts_of_another_program_reach_its_layout_with_their_translation() {
    let state = in_layout("api-ambient").await;
    let mut events = state.live_hub().subscribe();
    let texts = Texts {
        current_text: "Hallelujah".to_string(),
        current_translation: "Haleluja".to_string(),
        next_text: "Amen".to_string(),
        next_translation: "Nech sa stane".to_string(),
        ..Texts::default()
    };
    asked(&state, ShowTexts, (), texts).await.unwrap();

    let sent = next_snapshot(&mut events).await;
    let read = asked(&state, ReadSnapshot, (), InLayout::default()).await;
    for snapshot in [sent, read.unwrap()] {
        assert_eq!(snapshot.layout.code, "api-ambient");
        assert_eq!(snapshot.text_mode, Some(StageTextMode::Both));
        let current = snapshot.current.expect("current slide");
        assert_eq!(current.main, "Hallelujah");
        assert_eq!(current.translation, "Haleluja");
        let next = snapshot.next.expect("next slide");
        assert_eq!(next.translation, "Nech sa stane");
    }
}

/// The texts sent while `api` was selected show at once in `api-ambient`.
#[tokio::test]
async fn a_switch_between_the_layouts_of_other_programs_keeps_their_texts() {
    let state = in_layout("api").await;
    let texts = Texts {
        current_text: "Stored line".to_string(),
        ..Texts::default()
    };
    asked(&state, ShowTexts, (), texts).await.unwrap();
    let mut events = state.live_hub().subscribe();

    let ambient = code("api-ambient");
    asked(&state, SelectLayout, (), ambient).await.unwrap();

    let snapshot = next_snapshot(&mut events).await;
    assert_eq!(snapshot.layout.code, "api-ambient");
    let shown = snapshot.current.map(|slide| slide.main);
    assert_eq!(shown.as_deref(), Some("Stored line"));
    let ambient = InLayout::of("api-ambient");
    let read = asked(&state, ReadSnapshot, (), ambient).await.unwrap();
    assert_eq!(read.layout.code, "api-ambient");
}

#[tokio::test]
async fn the_text_mode_is_set_and_read() {
    let state = AppState::in_memory().await.unwrap();
    let both = TextMode {
        mode: StageTextMode::Both,
    };
    assert_eq!(asked(&state, ReadTextMode, (), ()).await, Ok(both));
    let translation = TextMode {
        mode: StageTextMode::Translation,
    };
    let set = asked(&state, SetTextMode, (), translation).await;
    assert_eq!(set, Ok(translation));
    assert_eq!(asked(&state, ReadTextMode, (), ()).await, Ok(translation));
}
