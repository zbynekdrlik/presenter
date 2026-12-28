use crate::state::AppState;
mod catalog;
mod nameplate_slot;
mod nameplates;
mod protocol;
mod stream;
mod variables;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Router,
};
use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use presenter_core::{
    BibleReference, BibleSlideOutput, PresentationId, SlideId, StageDisplayLayout,
    StageDisplaySnapshot, TimerCommand, TimerState, TimersOverview,
};
use presenter_program::Shown;
use protocol::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::{broadcast::error::RecvError, Mutex};
use tracing::{info, warn};
use uuid::Uuid;

// The one output whose plate list (and #870 slot labels) Companion tracks.
pub(crate) use nameplates::DEFAULT_OUTPUT as NAMEPLATE_OUTPUT;

const COMPANION_SERVER_NAME: &str = "presenter";
const COMPANION_PROTOCOL_VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn serve_companion_socket(state: AppState, socket: WebSocket) {
    let (mut raw_sender, mut raw_receiver) = socket.split();

    let hello =
        match receive_hello(state.companion_token(), &mut raw_sender, &mut raw_receiver).await {
            Ok(hello) => hello,
            Err(_) => {
                return;
            }
        };

    info!(
        client = hello.client.as_deref().unwrap_or("unknown"),
        instance = hello.instance_name.as_deref().unwrap_or("unspecified"),
        "companion client connected"
    );

    let sender = Arc::new(Mutex::new(raw_sender));
    let mut receiver = raw_receiver;
    // Subscribe BEFORE the initial snapshot (#814): a change landing between the
    // snapshot read and the subscribe would otherwise be lost until the next one
    // (a stale catalog / variable). Events buffered meanwhile re-apply as diffs
    // after the initial sends — an unchanged value sends nothing.
    let mut live_rx = state.live_hub().subscribe();
    let mut program = state.program().follow();
    let mut variables = initialise_variable_state(&state).await;

    if let Err(err) = send_message(
        &sender,
        OutgoingMessage::Welcome {
            server: COMPANION_SERVER_NAME,
            version: COMPANION_PROTOCOL_VERSION,
        },
    )
    .await
    {
        warn!(?err, "failed to send companion welcome message");
        return;
    }

    // After the welcome, in this order: the #779 lower-third plate LIST (plate
    // dropdown, per-plate + #870 slot variable definitions, presets), then the
    // variables (the module drops a value it has no definition for yet, so the
    // list must come first), then the #814 catalog (layout / scene / overlay /
    // output dropdowns).
    if let Err(err) = send_snapshot(&sender, &variables).await {
        warn!(?err, "failed to send initial companion snapshot");
        return;
    }

    loop {
        tokio::select! {
            // The newest picture: a button needs none of those in between.
            Ok(()) = program.changed() => {
                let shown = program.borrow_and_update().clone();
                if variables.apply_shown(&shown) {
                    if let Err(err) = send_variables(&sender, &variables).await {
                        warn!(?err, "failed to send companion variables");
                        break;
                    }
                }
            }
            event = live_rx.recv() => {
                match event {
                    Ok(live_event) => {
                        if let Err(err) = handle_live_event(&state, &sender, &mut variables, live_event).await {
                            warn!(?err, "failed to handle companion live event");
                            break;
                        }
                    }
                    Err(RecvError::Lagged(skipped)) => {
                        warn!(skipped, "companion client lagged; resetting variable state");
                        // What still waits in the line is older than what is
                        // read now: it would bring old values back (#1142).
                        live_rx = live_rx.resubscribe();
                        variables = initialise_variable_state(&state).await;
                        if let Err(err) = send_snapshot(&sender, &variables).await {
                            warn!(?err, "failed to send companion snapshot after lag recovery");
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            maybe_msg = receiver.next() => {
                match maybe_msg {
                    Some(Ok(message)) => {
                        if let Err(err) = handle_incoming_message(&state, &sender, message).await {
                            warn!(?err, "terminating companion session due to incoming error");
                            break;
                        }
                    }
                    Some(Err(err)) => {
                        warn!(?err, "companion socket error");
                        break;
                    }
                    None => break,
                }
            }
        }
    }

    info!(
        client = hello.client.as_deref().unwrap_or("unknown"),
        instance = hello.instance_name.as_deref().unwrap_or("unspecified"),
        "companion client disconnected"
    );
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/companion/ws", get(websocket_entry))
        .with_state(state)
}

async fn websocket_entry(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    if !state.companion_enabled() {
        return StatusCode::NOT_FOUND.into_response();
    }

    ws.on_upgrade(move |socket| async move {
        serve_companion_socket(state, socket).await;
    })
}
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod nameplate_slot_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tests;
