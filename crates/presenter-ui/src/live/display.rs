//! The line of a display. A display also speaks: it says which one it is and
//! what it shows, it answers each pulse of the server, so that the server knows
//! how far away it is, and it says at once when its picture stops (#732).

use std::cell::Cell;
use std::rc::Rc;

use gloo_timers::callback::Interval;
use leptos::prelude::*;
use presenter_core::{InboundMessage, LiveEvent};
use uuid::Uuid;

use super::line::{Heard, Line, LineState};
use super::video_diag::{collect_ndi_video_diag, diag_change_key, displayed_layout_code};
use super::{event_in, of_events};
use crate::utils::window::set_global;

/// How often a display looks whether its picture stopped.
const LOOK_MS: u32 = 500;

#[derive(Clone, Copy)]
pub struct Display {
    pub state: ReadSignal<LineState>,
    /// The way to the server and back, as the server measured it.
    pub latency_ms: ReadSignal<Option<f64>>,
}

/// Open the line of the display `client_id`, which shows `layout`.
pub fn open(
    client_id: String,
    layout: impl Fn() -> String + 'static,
    heard: impl Fn(LiveEvent) + 'static,
) -> Display {
    set_global("__presenterStageClientId", &client_id);
    let (latency_ms, set_latency_ms) = signal(None);
    let id = client_id.parse::<Uuid>().ok();
    // What the server knows of the picture; a new socket knows nothing.
    let told = Rc::new(Cell::new(None));

    let (me, told_there) = (client_id.clone(), Rc::clone(&told));
    let line = Line::open(of_events("stage"), move |line, frame| {
        if matches!(frame, Heard::Opened) {
            told_there.set(None);
            say(
                line,
                &InboundMessage::StagePresence {
                    client_id: me.clone(),
                    layout_code: layout(),
                    user_agent: crate::utils::window::window().navigator().user_agent().ok(),
                },
            );
        }
        let Some(event) = event_in(&frame) else {
            return;
        };
        match &event {
            LiveEvent::Heartbeat { id, .. } => say(
                line,
                &InboundMessage::StageHeartbeatAck {
                    client_id: me.clone(),
                    heartbeat_id: Some(id.to_string()),
                    ndi_video: collect_ndi_video_diag(),
                    layout_code: displayed_layout_code(),
                },
            ),
            LiveEvent::StageConnection { snapshot } if Some(snapshot.id) == id => {
                set_latency_ms.set(snapshot.latency_ms.map(|ms| ms as f64));
            }
            _ => {}
        }
        heard(event);
    });

    let state = line.state();
    Effect::new(move |_| {
        set_global("__presenterStageConnectionState", state.get().as_str());
    });
    Interval::new(LOOK_MS, move || {
        let diag = collect_ndi_video_diag();
        let now = diag.as_ref().map(diag_change_key);
        if told.replace(now) == now {
            return;
        }
        // A picture that is gone from the page is no news of a picture.
        if diag.is_some() {
            let client_id = client_id.clone();
            say(
                &line,
                &InboundMessage::StageDiag {
                    client_id,
                    ndi_video: diag,
                },
            );
        }
    })
    .forget();
    Display { state, latency_ms }
}

fn say(line: &Line, message: &InboundMessage) {
    if let Ok(text) = serde_json::to_string(message) {
        line.say(text);
    }
}
