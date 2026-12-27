pub mod guest;
pub mod listen;
pub mod passive;
pub mod stage;
pub mod stage_diag;
pub mod stream;

use presenter_api::live::{HearEvents, Listener};
use presenter_api::{address, Endpoint};

/// Where a page hears the events, by its name in the server's log. One opened
/// as a preview says so: its display is not counted among the real ones (#460).
fn events_for(surface: &str) -> String {
    let preview = crate::utils::window::url_flag_enabled("preview").then_some(1);
    let surface = Some(surface.to_string());
    socket(HearEvents, &Listener { surface, preview })
}

/// The whole address of a socket.
fn socket<E: Endpoint<At = ()>>(_: E, ask: &E::Ask) -> String {
    let path = address::<E>(&(), ask).unwrap_or_else(|_| E::PATH.to_string());
    format!("{}{path}", ws_origin())
}

/// `ws://host` or `wss://host` of the current page.
fn ws_origin() -> String {
    let window = web_sys::window().expect("no global window");
    let location = window.location();
    let protocol = location.protocol().unwrap_or_else(|_| "http:".to_string());
    let host = location.host().unwrap_or_else(|_| "localhost".to_string());
    let ws_protocol = if protocol == "https:" { "wss:" } else { "ws:" };
    format!("{ws_protocol}//{host}")
}
