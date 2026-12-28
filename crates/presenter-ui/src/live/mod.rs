//! The lines of a page to the server: what it hears and what it says on them.
//! One client keeps them all open ([`line`]); here is what each of them is.

pub mod display;
pub mod line;
pub mod video_diag;

use presenter_api::live::{GuestLanguage, HearEvents, HearTranscript, HearTranslation, Listener};
use presenter_api::{address, Endpoint};
use presenter_core::listen::guest::GuestWsMessage;
use presenter_core::listen::ws::ListenWsMessage;
use presenter_core::LiveEvent;
use serde::de::DeserializeOwned;

use line::{Heard, Line, Settings};

/// The events of the service: `heard` gets every one, in its order. The first
/// ones say everything that is on now. `surface` is the page's name in the
/// server's log.
pub fn events(surface: &'static str, heard: impl Fn(LiveEvent) + 'static) -> Line {
    Line::open(of_events(surface), move |_, frame| {
        if let Some(event) = event_in(&frame) {
            heard(event);
        }
    })
}

/// A page opened as a preview says so: its display is not counted among the
/// real ones (#460).
fn of_events(surface: &'static str) -> Settings {
    let preview = crate::utils::window::url_flag_enabled("preview").then_some(1);
    let listener = Listener {
        surface: Some(surface.to_string()),
        preview,
    };
    Settings {
        name: surface,
        url: url_of(HearEvents, &listener),
        may_be_silent: false,
    }
}

/// `None` = not an event this page knows: the server is newer than the page.
fn event_in(frame: &Heard) -> Option<LiveEvent> {
    let Heard::Text(text) = frame else {
        return None;
    };
    serde_json::from_str(text).ok()
}

/// What is said into the microphones, as text. The first message is everything
/// said so far; outside a service there may be none for a long time.
pub fn transcript(heard: impl Fn(ListenWsMessage) + 'static) -> Line {
    let settings = Settings {
        name: "transcript",
        url: url_of(HearTranscript, &()),
        may_be_silent: true,
    };
    Line::open(settings, move |_, frame| {
        if let Heard::Text(text) = frame {
            if let Some(message) = message_in("transcript", &text) {
                heard(message);
            }
        }
    })
}

/// What a guest hears: the translation as speech and as text.
pub enum GuestHeard {
    Message(GuestWsMessage),
    Speech(Vec<u8>),
    /// The line ended; the next one is opened in so long.
    Lost {
        retry_ms: u32,
    },
}

/// The translation into `language` (#999 L3), until the guest stops it. A
/// refusal of the server is the end too.
pub fn translation(language: &str, heard: impl Fn(GuestHeard) + 'static) -> Line {
    let lang = language.to_string();
    let settings = Settings {
        name: "guest",
        url: url_of(HearTranslation, &GuestLanguage { lang }),
        may_be_silent: true,
    };
    Line::open(settings, move |line, frame| match frame {
        Heard::Opened => {}
        Heard::Bytes(speech) => heard(GuestHeard::Speech(speech)),
        Heard::Lost { retry_ms } => heard(GuestHeard::Lost { retry_ms }),
        Heard::Text(text) => {
            let Some(message) = message_in("guest", &text) else {
                return;
            };
            if matches!(message, GuestWsMessage::Refused { .. }) {
                line.end();
            }
            heard(GuestHeard::Message(message));
        }
    })
}

fn message_in<T: DeserializeOwned>(line: &str, text: &str) -> Option<T> {
    serde_json::from_str(text)
        .map_err(|err| leptos::logging::log!("{line} line: unreadable message: {err}"))
        .ok()
}

/// The whole address of a socket.
fn url_of<E: Endpoint<At = ()>>(_: E, ask: &E::Ask) -> String {
    let path = address::<E>(&(), ask).unwrap_or_else(|_| E::PATH.to_string());
    let location = crate::utils::window::window().location();
    let is_https = location
        .protocol()
        .is_ok_and(|protocol| protocol == "https:");
    let protocol = if is_https { "wss:" } else { "ws:" };
    let host = location.host().unwrap_or_else(|_| "localhost".to_string());
    format!("{protocol}//{host}{path}")
}
