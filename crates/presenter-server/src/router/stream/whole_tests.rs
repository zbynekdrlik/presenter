//! A change of the graphics is stored whole or not at all, and the pages hear
//! of every one that was stored, also when the page that asked has left.

use std::future::{poll_fn, Future};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use axum::http::StatusCode;
use presenter_api::stream::outputs::{
    AddOutput, EditOutput, InPreset, NewOutput, OutputEdit, ReadOutput,
};
use presenter_api::stream::scenes::{AddScene, EditScene, NewScene, SceneEdit};
use presenter_core::{LiveEvent, SceneKind, StreamOutputDef, STREAM_TRANSITION_MAX_MS};
use tokio::sync::broadcast::Receiver;

use crate::router::asked::asked;
use crate::state::AppState;

const OUTPUT: &str = "celok";

/// A server with one output and one scene in it.
async fn with_scene() -> (AppState, i64) {
    let state = AppState::in_memory().await.unwrap();
    let output = NewOutput {
        slug: OUTPUT.to_string(),
        name: "Celok".to_string(),
    };
    asked(&state, AddOutput, (), output).await.unwrap();
    let scene = NewScene {
        name: "Scéna".to_string(),
        kind: SceneKind::Base,
        preset_id: None,
    };
    let at = OUTPUT.to_string();
    let scene = asked(&state, AddScene, at, scene).await.unwrap();
    (state, scene.id)
}

async fn output(state: &AppState) -> StreamOutputDef {
    let ask = InPreset::default();
    let read = asked(state, ReadOutput, OUTPUT.to_string(), ask).await;
    read.unwrap()
}

#[tokio::test]
async fn a_refused_field_leaves_an_output_and_a_scene_as_they_were() {
    let (state, scene) = with_scene().await;
    let before = output(&state).await;
    let too_long = STREAM_TRANSITION_MAX_MS + 1;

    let edits = [
        OutputEdit {
            name: Some("Iný".to_string()),
            default_transition_ms: Some(too_long),
            ..OutputEdit::default()
        },
        OutputEdit {
            default_transition_ms: Some(700),
            overlay_transition_ms: Some(Some(too_long)),
            ..OutputEdit::default()
        },
    ];
    for edit in edits {
        let refused = asked(&state, EditOutput, OUTPUT.to_string(), edit).await;
        let (status, words) = refused.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{words}");
        assert_eq!(output(&state).await, before);
    }

    let edit = SceneEdit {
        name: Some("Iná".to_string()),
        transition_ms: Some(Some(too_long)),
    };
    let refused = asked(&state, EditScene, scene, edit).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(output(&state).await, before);
}

/// `work` until it has waited `times` times, then the one who asked is gone.
async fn left_after<T>(times: usize, work: impl Future<Output = T>) -> Option<T> {
    let (mut work, mut waited) = (pin!(work), 0);
    let until_then = poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(answer) => Poll::Ready(Some(answer)),
        Poll::Pending if waited == times => Poll::Ready(None),
        Poll::Pending => {
            waited += 1;
            Poll::Pending
        }
    });
    until_then.await
}

/// The last revision of the output that the pages were told.
fn last_told(line: &mut Receiver<LiveEvent>, before: u64) -> u64 {
    let told = std::iter::from_fn(|| line.try_recv().ok());
    let revisions = told.filter_map(|event| match event {
        LiveEvent::StreamConfigChanged {
            config_revision, ..
        } => Some(config_revision),
        _ => None,
    });
    revisions.last().unwrap_or(before)
}

#[tokio::test]
async fn a_stored_change_is_told_also_when_the_page_that_asked_has_left() {
    let (state, _) = with_scene().await;
    let mut line = state.live_hub().subscribe();
    let mut told = output(&state).await.config_revision;
    for times in 0.. {
        let edit = OutputEdit {
            name: Some(format!("Meno {times}")),
            ..OutputEdit::default()
        };
        let work = asked(&state, EditOutput, OUTPUT.to_string(), edit);
        let answered = left_after(times, work).await.is_some();
        // What was begun may still go on.
        let mut stored = 0;
        for _ in 0..50 {
            stored = output(&state).await.config_revision;
            told = last_told(&mut line, told);
            if stored == told {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(stored, told, "left after it had waited {times} times");
        if answered {
            let name = output(&state).await.name;
            assert_eq!(name, format!("Meno {times}"));
            assert!(times > 1, "it did not leave in the middle");
            return;
        }
    }
}
