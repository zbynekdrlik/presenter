//! One line of the page to the server, kept open: every socket of every page
//! goes through here.
//!
//! A line is connected from the first message of its socket. One that ends, or
//! that is silent although the server says something every 1.5 s, is opened
//! again after 1, 2, 4, 8, 10, 10, … seconds, and at once when the page comes
//! back from a long hide (iOS puts the sockets of a hidden page to sleep) or
//! when the device has a network again. The server tells every new line
//! everything that is on now, so whoever listens has nothing to ask for.
//!
//! The attempts to connect are numbered and only the newest one goes on: the
//! socket of an older one is closed before the next one is opened.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures_channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures_util::future::{select, Either};
use futures_util::stream::SplitSink;
use futures_util::{pin_mut, SinkExt, StreamExt};
use gloo_net::websocket::{futures::WebSocket, Message};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// How often a line looks at itself.
const LOOK_MS: u32 = 500;
/// A socket that said nothing for so long is dead.
const SILENT_MS: f64 = 5_000.0;
/// Without a line for so long, the page says it is disconnected.
const GONE_MS: f64 = 12_000.0;
/// Back from a longer hide, a page does not trust its socket.
const HIDDEN_MS: f64 = 30_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineState {
    Connecting,
    Connected,
    Reconnecting,
    /// For so long that it is no short outage any more.
    Disconnected,
}

impl LineState {
    /// What the pages write into the document, for the styles and the tests.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Reconnecting => "reconnecting",
            Self::Disconnected => "disconnected",
        }
    }

    /// The page had its line and is without it now.
    pub fn is_lost(self) -> bool {
        matches!(self, Self::Reconnecting | Self::Disconnected)
    }
}

/// What a line hears, in the order in which it comes.
pub enum Heard {
    /// A new socket: what is said now is the first thing the server hears.
    Opened,
    Text(String),
    Bytes(Vec<u8>),
    /// The socket ended; the next one is opened in so long.
    Lost {
        retry_ms: u32,
    },
}

pub struct Settings {
    /// In the log of the page.
    pub name: &'static str,
    pub url: String,
    /// The server may have nothing to say for minutes.
    pub may_be_silent: bool,
}

type Listener = Box<dyn Fn(&Line, Heard)>;

#[derive(Clone)]
pub struct Line(Rc<Inner>);

struct Inner {
    settings: Settings,
    listener: Listener,
    state: ArcRwSignal<LineState>,
    connects: ArcRwSignal<u32>,
    /// The newest attempt to connect.
    attempt: Cell<u32>,
    failures: Cell<u32>,
    /// When the socket spoke last.
    heard_at: Cell<f64>,
    ended: Cell<bool>,
    /// What is said on the open socket. Without it, the socket is closed.
    to_say: RefCell<Option<UnboundedSender<String>>>,
}

impl Line {
    /// Open a line and keep it open until [`Line::end`].
    pub fn open(settings: Settings, listener: impl Fn(&Self, Heard) + 'static) -> Self {
        let line = Self(Rc::new(Inner {
            settings,
            listener: Box::new(listener),
            state: ArcRwSignal::new(LineState::Connecting),
            connects: ArcRwSignal::new(0),
            attempt: Cell::new(0),
            failures: Cell::new(0),
            heard_at: Cell::new(js_sys::Date::now()),
            ended: Cell::new(false),
            to_say: RefCell::new(None),
        }));
        wake_with_the_page(&line.0);
        line.connect();
        line
    }

    pub fn state(&self) -> ReadSignal<LineState> {
        self.0.state.read_only().into()
    }

    /// Whether the page has its line now.
    pub fn is_connected(&self) -> Memo<bool> {
        let state = self.state();
        Memo::new(move |_| state.get() == LineState::Connected)
    }

    /// How many sockets have spoken so far. Another one = the page was without
    /// a line, so what it once read by itself may be old.
    pub fn connects(&self) -> ReadSignal<u32> {
        self.0.connects.read_only().into()
    }

    /// Say `text` on the open socket. Without one there is nobody to hear it.
    pub fn say(&self, text: String) {
        if let Some(to_say) = &*self.0.to_say.borrow() {
            // Refused by a socket that has just ended.
            let _ = to_say.unbounded_send(text);
        }
    }

    /// Close the line for good.
    pub fn end(&self) {
        self.0.ended.set(true);
        self.0.to_say.replace(None);
        self.next_attempt();
    }

    /// Every older attempt stands down from now on.
    fn next_attempt(&self) -> u32 {
        let attempt = self.0.attempt.get().wrapping_add(1);
        self.0.attempt.set(attempt);
        attempt
    }

    fn is_current(&self, attempt: u32) -> bool {
        self.0.attempt.get() == attempt
    }

    /// Connect now, and again whenever the socket ends.
    fn connect(&self) {
        let attempt = self.next_attempt();
        let line = self.clone();
        leptos::task::spawn_local(async move {
            loop {
                match WebSocket::open(&line.0.settings.url) {
                    Ok(socket) => line.hold(socket, attempt).await,
                    Err(err) => line.note(&format!("not opened: {err:?}")),
                }
                if !line.is_current(attempt) {
                    return;
                }
                let failures = line.0.failures.get().saturating_add(1);
                line.0.failures.set(failures);
                let retry_ms = wait_ms(failures);
                line.lost(retry_ms);
                if !line.wait(retry_ms, attempt).await {
                    return;
                }
            }
        });
    }

    /// Listen and speak until the socket ends or falls silent, or a newer
    /// attempt takes over.
    async fn hold(&self, socket: WebSocket, attempt: u32) {
        let (write, mut read) = socket.split();
        let (to_say, waits) = unbounded();
        self.0.to_say.replace(Some(to_say));
        // One for the whole life of the socket: a text it has begun to send is
        // neither lost nor sent again when a message comes in between.
        let said = say_all(write, waits);
        pin_mut!(said);
        self.tell(Heard::Opened);
        let opened_at = js_sys::Date::now();
        let mut spoke = false;
        while self.is_current(attempt) {
            let frame = {
                let next = read.next();
                let look = TimeoutFuture::new(LOOK_MS);
                pin_mut!(next, look);
                match select(next, select(said.as_mut(), look)).await {
                    Either::Left((frame, _)) => frame,
                    Either::Right((Either::Left(_), _)) => None,
                    Either::Right((Either::Right(_), _)) => {
                        let silent = js_sys::Date::now() - self.0.heard_at.get().max(opened_at);
                        if !self.0.settings.may_be_silent && silent >= SILENT_MS {
                            self.note(&format!("silent for {silent:.0} ms"));
                            return;
                        }
                        continue;
                    }
                }
            };
            if !self.is_current(attempt) {
                return;
            }
            let heard = match frame {
                Some(Ok(Message::Text(text))) => Heard::Text(text),
                Some(Ok(Message::Bytes(bytes))) => Heard::Bytes(bytes),
                Some(Err(_)) | None => return,
            };
            self.0.heard_at.set(js_sys::Date::now());
            if !spoke {
                spoke = true;
                self.0.failures.set(0);
                self.set_state(LineState::Connected);
                self.0.connects.update(|connects| *connects += 1);
            }
            self.tell(heard);
        }
    }

    /// There is no socket now.
    fn lost(&self, retry_ms: u32) {
        self.0.to_say.replace(None);
        self.set_state(self.without_a_line());
        self.tell(Heard::Lost { retry_ms });
    }

    /// Wait before the next socket; `false` = a newer attempt took over.
    async fn wait(&self, wait_ms: u32, attempt: u32) -> bool {
        let mut left = wait_ms;
        while left > 0 {
            let step = left.min(LOOK_MS);
            TimeoutFuture::new(step).await;
            if !self.is_current(attempt) {
                return false;
            }
            self.set_state(self.without_a_line());
            left -= step;
        }
        true
    }

    /// The page woke up, or the device has a network again: a socket that has
    /// spoken just now is trusted, anything else is replaced without a wait.
    fn wake(&self) {
        let silent = js_sys::Date::now() - self.0.heard_at.get();
        let connected = self.0.state.get_untracked() == LineState::Connected;
        if self.0.ended.get() || (connected && silent < SILENT_MS) {
            return;
        }
        self.0.failures.set(0);
        self.lost(0);
        self.connect();
    }

    fn without_a_line(&self) -> LineState {
        without_a_line(js_sys::Date::now() - self.0.heard_at.get())
    }

    fn set_state(&self, state: LineState) {
        if self.0.state.get_untracked() != state {
            self.0.state.set(state);
        }
    }

    fn tell(&self, heard: Heard) {
        (self.0.listener)(self, heard);
    }

    fn note(&self, what: &str) {
        leptos::logging::log!("{} line: {what}", self.0.settings.name);
    }
}

/// Say everything, one after the other. It ends when nothing can be said any
/// more: the socket is gone, or the line has no use for it.
async fn say_all(mut write: SplitSink<WebSocket, Message>, mut waits: UnboundedReceiver<String>) {
    while let Some(text) = waits.next().await {
        if write.send(Message::Text(text)).await.is_err() {
            return;
        }
    }
}

/// How long to wait before the next socket after so many failures in a row.
fn wait_ms(failures: u32) -> u32 {
    let doubled = failures.saturating_sub(1).min(4);
    (1_000_u32 << doubled).min(10_000)
}

/// The state of a page whose line said nothing for `silent_ms` and is not open.
fn without_a_line(silent_ms: f64) -> LineState {
    if silent_ms >= GONE_MS {
        LineState::Disconnected
    } else {
        LineState::Reconnecting
    }
}

thread_local! {
    /// The lines of this page; empty until the first one is opened.
    static LINES: RefCell<Vec<Weak<Inner>>> = const { RefCell::new(Vec::new()) };
}

/// The line wakes with the page from now on.
fn wake_with_the_page(line: &Rc<Inner>) {
    let is_first = LINES.with_borrow_mut(|lines| {
        let is_first = lines.is_empty();
        lines.push(Rc::downgrade(line));
        is_first
    });
    if is_first {
        watch_the_page();
    }
}

fn wake_the_lines() {
    let lines: Vec<_> = LINES.with_borrow(|lines| lines.iter().map(Weak::upgrade).collect());
    for line in lines.into_iter().flatten() {
        Line(line).wake();
    }
}

/// The page is back from a long hide, the device has a network again.
fn watch_the_page() {
    let online = Closure::<dyn Fn()>::new(wake_the_lines);
    let _ = crate::utils::window::window()
        .add_event_listener_with_callback("online", online.as_ref().unchecked_ref());
    online.forget();

    let hidden_at = Cell::new(None::<f64>);
    let turned = Closure::<dyn Fn()>::new(move || {
        let now = js_sys::Date::now();
        if crate::utils::window::document().hidden() {
            hidden_at.set(Some(now));
        } else if hidden_at
            .take()
            .is_some_and(|since| now - since > HIDDEN_MS)
        {
            wake_the_lines();
        }
    });
    let _ = crate::utils::window::document()
        .add_event_listener_with_callback("visibilitychange", turned.as_ref().unchecked_ref());
    turned.forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waits_double_up_to_ten_seconds() {
        let waits: Vec<u32> = (1..=6).map(wait_ms).collect();
        assert_eq!(waits, [1_000, 2_000, 4_000, 8_000, 10_000, 10_000]);
        assert_eq!(wait_ms(u32::MAX), 10_000);
    }

    #[test]
    fn a_long_outage_is_a_disconnection() {
        assert_eq!(without_a_line(0.0), LineState::Reconnecting);
        assert_eq!(without_a_line(GONE_MS - 1.0), LineState::Reconnecting);
        assert_eq!(without_a_line(GONE_MS), LineState::Disconnected);
    }
}
