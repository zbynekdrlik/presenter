//! Live WebSocket hook for the stream-graphics output page (#709, epic #718).
//!
//! Modeled on `ws/stage.rs` (heartbeat-driven zombie detection + exponential
//! backoff reconnect) but simpler: the output page is a passive CONSUMER — it
//! sends no presence and no heartbeat ACK (like the plain `ws/mod.rs` hook),
//! it only reads. Connects `/live/ws?surface=stream` (`&preview=1` in preview
//! mode so the server can exclude the editor's preview iframe from real-output
//! counts, mirroring the `/stage?preview=1` precedent, #460).

use gloo_net::websocket::{futures::WebSocket, Message};
use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_core::{
    ActiveNameplate, BibleSlideOutput, LiveEvent, StageDisplaySnapshot, TimersOverview,
};
use std::cell::RefCell;
use std::rc::Rc;

const INITIAL_RECONNECT_MS: u32 = 1_000;
const MAX_RECONNECT_MS: u32 = 30_000;
const HEARTBEAT_CHECK_INTERVAL_MS: u32 = 500;
const DEFAULT_DISCONNECT_MS: f64 = 12_000.0;

/// Connection state of the stream output socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamWsState {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
}

/// What an output shows now ([`LiveEvent::StreamState`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamStateMsg {
    pub output: String,
    pub active_scene_id: Option<i64>,
    pub active_overlay_ids: Vec<i64>,
    pub config_revision: u64,
}

/// How an output looks was changed ([`LiveEvent::StreamConfigChanged`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigChangedMsg {
    pub output: String,
    pub config_revision: u64,
}

/// The nameplate on air, `None` = hidden ([`LiveEvent::StreamNameplate`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameplateMsg {
    pub output: String,
    pub active: Option<ActiveNameplate>,
}

/// A `Timers` snapshot stamped with the local receipt time, so the countdown
/// element can tick smoothly BETWEEN server pushes:
/// `remaining = seconds_remaining - floor((now_ms - received_at_ms)/1000)`.
/// Anchoring to the server value at each push avoids any dependence on the
/// client's absolute clock.
#[derive(Debug, Clone, PartialEq)]
pub struct TimersReceipt {
    pub overview: TimersOverview,
    pub received_at_ms: f64,
}

/// Signals produced by the stream WS hook. Separate per-kind signals (not one
/// coalescing `last_event`) so a burst that mixes kinds never drops one kind for
/// another — each kind is latest-wins, which is correct (every payload is a full
/// snapshot / a monotonic revision).
///
/// `stage` and `bible` reuse the EXISTING worship-stage / Bible live events
/// (#710): `stage` is the latest `Stage` snapshot (its `current` drives lyrics),
/// and `bible` is `Some` after a `BibleSlide` event / `None` after `BibleCleared`
/// (drives the verse element). Content pipelines are reused, not duplicated.
#[derive(Clone, Copy)]
pub struct StreamWsHandle {
    pub state: ReadSignal<StreamWsState>,
    pub stream_state: ReadSignal<Option<StreamStateMsg>>,
    pub config_changed: ReadSignal<Option<ConfigChangedMsg>>,
    pub timers: ReadSignal<Option<TimersReceipt>>,
    pub stage: ReadSignal<Option<StageDisplaySnapshot>>,
    pub bible: ReadSignal<Option<BibleSlideOutput>>,
    /// #779: the latest `stream_nameplate` event (which plate is on air).
    pub nameplate: ReadSignal<Option<NameplateMsg>>,
}

/// Signal writers threaded into the reconnecting task.
#[derive(Clone, Copy)]
struct StreamWsSetters {
    state: WriteSignal<StreamWsState>,
    stream_state: WriteSignal<Option<StreamStateMsg>>,
    config_changed: WriteSignal<Option<ConfigChangedMsg>>,
    timers: WriteSignal<Option<TimersReceipt>>,
    stage: WriteSignal<Option<StageDisplaySnapshot>>,
    bible: WriteSignal<Option<BibleSlideOutput>>,
    nameplate: WriteSignal<Option<NameplateMsg>>,
}

/// Open the live socket for the stream output page and keep it reconnected.
pub fn use_stream_websocket() -> StreamWsHandle {
    let (state, set_state) = signal(StreamWsState::Connecting);
    let (stream_state, set_stream_state) = signal::<Option<StreamStateMsg>>(None);
    let (config_changed, set_config_changed) = signal::<Option<ConfigChangedMsg>>(None);
    let (timers, set_timers) = signal::<Option<TimersReceipt>>(None);
    let (stage, set_stage) = signal::<Option<StageDisplaySnapshot>>(None);
    let (bible, set_bible) = signal::<Option<BibleSlideOutput>>(None);
    let (nameplate, set_nameplate) = signal::<Option<NameplateMsg>>(None);

    let setters = StreamWsSetters {
        state: set_state,
        stream_state: set_stream_state,
        config_changed: set_config_changed,
        timers: set_timers,
        stage: set_stage,
        bible: set_bible,
        nameplate: set_nameplate,
    };

    let reconnect_delay = Rc::new(RefCell::new(INITIAL_RECONNECT_MS));
    let last_heartbeat_at = Rc::new(RefCell::new(js_sys::Date::now()));

    // Heartbeat/liveness checker: flip the surfaced state to Disconnected once no
    // frame (heartbeat OR event) has arrived for the disconnect window. The read
    // loop below independently drops the zombie socket and triggers reconnect.
    let last_hb = last_heartbeat_at.clone();
    let _checker = gloo_timers::callback::Interval::new(HEARTBEAT_CHECK_INTERVAL_MS, move || {
        let elapsed = js_sys::Date::now() - *last_hb.borrow();
        if elapsed >= DEFAULT_DISCONNECT_MS {
            set_state.set(StreamWsState::Disconnected);
        }
    });
    _checker.forget();

    spawn_stream_ws(setters, reconnect_delay, last_heartbeat_at);

    StreamWsHandle {
        state,
        stream_state,
        config_changed,
        timers,
        stage,
        bible,
        nameplate,
    }
}

/// Spawn the connect → read → backoff-reconnect task.
fn spawn_stream_ws(
    setters: StreamWsSetters,
    reconnect_delay: Rc<RefCell<u32>>,
    last_heartbeat_at: Rc<RefCell<f64>>,
) {
    use futures_util::StreamExt;

    let reconnect_delay_clone = reconnect_delay.clone();
    let last_hb = last_heartbeat_at.clone();

    leptos::task::spawn_local(async move {
        let url = super::events_for("stream");

        match WebSocket::open(&url) {
            Ok(ws) => {
                let (_write, read) = ws.split();
                setters.state.set(StreamWsState::Connected);
                *reconnect_delay_clone.borrow_mut() = INITIAL_RECONNECT_MS;
                *last_hb.borrow_mut() = js_sys::Date::now();

                run_read_loop(read, setters, &last_hb).await;

                setters.state.set(StreamWsState::Reconnecting);
            }
            Err(_) => {
                setters.state.set(StreamWsState::Disconnected);
            }
        }

        // Exponential backoff reconnect.
        let delay = {
            let mut d = reconnect_delay.borrow_mut();
            let current = *d;
            *d = (*d * 2).min(MAX_RECONNECT_MS);
            current
        };

        Timeout::new(delay, move || {
            setters.state.set(StreamWsState::Connecting);
            spawn_stream_ws(setters, reconnect_delay, last_heartbeat_at);
        })
        .forget();
    });
}

/// Read frames until the socket closes, errors, or goes silent past the
/// disconnect window (zombie: TCP-open but the server's forward task died).
/// Returning lets the caller drop the socket and schedule a reconnect — the
/// exact `ws/stage.rs` zombie-recovery pattern.
async fn run_read_loop(
    mut read: futures_util::stream::SplitStream<WebSocket>,
    setters: StreamWsSetters,
    last_hb: &Rc<RefCell<f64>>,
) {
    use futures_util::StreamExt;

    loop {
        let msg = {
            let next_msg = read.next();
            let timeout = gloo_timers::future::TimeoutFuture::new(HEARTBEAT_CHECK_INTERVAL_MS);
            futures_util::pin_mut!(next_msg, timeout);
            match futures_util::future::select(next_msg, timeout).await {
                futures_util::future::Either::Left((msg, _)) => msg,
                futures_util::future::Either::Right(((), _)) => {
                    let elapsed = js_sys::Date::now() - *last_hb.borrow();
                    if elapsed >= DEFAULT_DISCONNECT_MS {
                        leptos::logging::log!(
                            "stream ws: no frame for {elapsed:.0}ms — dropping zombie socket and reconnecting"
                        );
                        return;
                    }
                    continue;
                }
            }
        };
        let Some(msg) = msg else { return };
        match msg {
            Ok(Message::Text(text)) => handle_text(&text, setters, last_hb),
            Ok(Message::Bytes(_)) => {}
            Err(_) => return,
        }
    }
}

/// One message. Any, also one this page does not know, says the link is alive.
fn handle_text(text: &str, setters: StreamWsSetters, last_hb: &Rc<RefCell<f64>>) {
    let now = js_sys::Date::now();
    *last_hb.borrow_mut() = now;
    let Ok(event) = serde_json::from_str::<LiveEvent>(text) else {
        return;
    };
    match event {
        LiveEvent::StreamState {
            output,
            active_scene_id,
            active_overlay_ids,
            config_revision,
        } => setters.stream_state.set(Some(StreamStateMsg {
            output,
            active_scene_id,
            active_overlay_ids,
            config_revision,
        })),
        LiveEvent::StreamConfigChanged {
            output,
            config_revision,
        } => setters.config_changed.set(Some(ConfigChangedMsg {
            output,
            config_revision,
        })),
        LiveEvent::StreamNameplate { output, active } => {
            setters.nameplate.set(Some(NameplateMsg { output, active }));
        }
        LiveEvent::Timers { overview } => setters.timers.set(Some(TimersReceipt {
            overview,
            received_at_ms: now,
        })),
        LiveEvent::Stage { snapshot } => setters.stage.set(Some(snapshot)),
        LiveEvent::BibleSlide { output } => setters.bible.set(Some(output)),
        LiveEvent::BibleCleared => setters.bible.set(None),
        LiveEvent::Heartbeat { .. } => setters.state.set(StreamWsState::Connected),
        _ => {}
    }
}
