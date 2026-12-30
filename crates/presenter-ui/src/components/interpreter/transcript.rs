//! The interpreter's EN column (#852 C3-9, spec §8.2, plan Decision 15): the
//! guest's live transcript from `GET /listen/ws`. Since #852 T1 every handheld
//! is transcribed; the column shows only the text of a mic whose SPEAKER
//! speaks a foreign language ([`for_the_interpreter`], #1031: the mic's
//! `spokenLanguage` on its session decides, never a sentence's own tag, which
//! Soniox flips in real time) — the original speaker, never the pastor's or
//! the interpreter's own Slovak. Since #1031 round 2 the server chooses ONE
//! mic, the guest preacher's (`guest` on its session, a sticky choice that a
//! mic flipping between languages never gets); then the column shows only
//! that mic and hides its sentences / tails tagged Slovak ([`shows_text`]).
//! Every sentence and tail is kept, so a mic
//! known later to be foreign shows its earlier text too. Closed sentences
//! newest at the bottom (older ones dimmed, the newest 300 kept), then the open
//! sentence: its final words normal, the live (non-final) rest lighter. The
//! column follows the bottom while the reader is there; scrolling up pauses it
//! and shows "▼ Naživo · N nové" (N = sentences closed since), a tap jumps
//! back. The ⏸ Pauza button (C5a) freezes what the column shows while the
//! events keep arriving (counted the same way); ▶ or "Naživo" jumps back.
//! Pausing never stops listening. A banner says when the transcript cannot come (C-S7) or the socket is
//! down. The column shows only once there is something to show — a sentence, a
//! live tail, or a reason worth a banner — so a service without a foreign
//! speaker keeps the tips area full width (`data-transcript="absent"`; the
//! sessions run at every service since #852 T1, so a running one alone does
//! not open the column).
//!
//! Every (re)connect starts with the server's snapshot, which REPLACES what the
//! column held; the messages after it are applied in arrival order, in place.
//! [`TranscriptModel`] holds sentences, tails and sessions in their own signals
//! and changes them only through the pure functions below (host-tested), so a
//! tail every ~0.2 s neither copies nor re-diffs the sentence list.
//!
//! Tap-a-word (#852, owner 08.12.2026): every word of a sentence and of the
//! open sentence is a `transcript-word` span; ONE click listener on the list
//! reads the tapped span, its position and its sentence (`data-id`, or the
//! open sentence's `data-mic` + `data-start`) and hands a
//! [`TappedWord`] to the page, whose right column shows that sentence's
//! Slovak translation (`components/interpreter/words.rs`). The column itself
//! stays English only.

use crate::components::icon::{icon, DOWN, PAUSE, PLAY};
use crate::live::line::LineState;
use crate::state::interpreter_places::{mark_runs, PlaceWords};
use crate::state::interpreter_words::{resolve, word_at, word_runs, TapView, TappedWord};
use crate::utils::resized::on_resize;
use leptos::prelude::*;
use presenter_core::listen::transcription::{MicTranscription, OffReason, TranscriptionState};
use presenter_core::listen::ws::{
    ListenWsMessage, TranscriptSentence, TranscriptSnapshot, TranscriptTail,
};
use presenter_core::words::counted;
use wasm_bindgen::JsCast;

/// Sentences kept (and in the DOM).
pub const MAX_SENTENCES: usize = 300;
/// The reader is "at the bottom" within this many pixels.
const BOTTOM_SLACK_PX: i32 = 24;
/// The banner while `/listen/ws` itself is down (no other banner applies).
const SOCKET_DOWN: &str = "Prepis: bez spojenia so serverom — obnovujem…";

/// What a snapshot leaves: its newest [`MAX_SENTENCES`] sentences (oldest
/// first), its non-empty tails and its sessions.
type Parts = (
    Vec<TranscriptSentence>,
    Vec<TranscriptTail>,
    Vec<MicTranscription>,
);

/// A text of `mic_id` tagged `language` is for the interpreter: the ONE
/// rule in core (`guest_mic::interpreter_hears`, #1031), shared with the
/// server's Bible places (#1042) — the guest's chosen mic, else a mic whose
/// speaker speaks a foreign language, never a Slovak-tagged text (#1031).
fn shows_text(sessions: &[MicTranscription], mic_id: &str, language: Option<&str>) -> bool {
    presenter_core::listen::guest_mic::interpreter_hears(sessions, mic_id, language)
}

fn shows_sentence(sessions: &[MicTranscription], sentence: &TranscriptSentence) -> bool {
    shows_text(sessions, &sentence.mic_id, sentence.language.as_deref())
}

/// The held sentences the column shows (see [`shows_text`]), in order.
fn for_the_interpreter(
    sentences: &[TranscriptSentence],
    sessions: &[MicTranscription],
) -> Vec<TranscriptSentence> {
    sentences
        .iter()
        .filter(|s| shows_sentence(sessions, s))
        .cloned()
        .collect()
}

/// The newest `count` shown sentences (oldest first), read from the end.
fn newest_shown(
    sentences: &[TranscriptSentence],
    sessions: &[MicTranscription],
    count: usize,
) -> Vec<TranscriptSentence> {
    let mut newest: Vec<TranscriptSentence> = sentences
        .iter()
        .rev()
        .filter(|s| shows_sentence(sessions, s))
        .take(count)
        .cloned()
        .collect();
    newest.reverse();
    newest
}

fn snapshot_parts(snapshot: TranscriptSnapshot) -> Parts {
    let mut sentences = snapshot.sentences;
    sentences.sort_by_key(|s| s.id);
    let cut = sentences.len().saturating_sub(MAX_SENTENCES);
    let tails = snapshot
        .tails
        .into_iter()
        .map(TranscriptTail::without_slovak)
        .filter(|tail| !tail_is_empty(tail))
        .collect();
    (sentences.split_off(cut), tails, snapshot.sessions)
}

/// Append a sentence newer than every one held, whatever its mic (a repeat
/// or an older one is ignored → `false`); the oldest goes past
/// [`MAX_SENTENCES`].
fn push_sentence(sentences: &mut Vec<TranscriptSentence>, sentence: TranscriptSentence) -> bool {
    if !is_newer(sentences, &sentence) {
        return false;
    }
    sentences.push(sentence);
    if sentences.len() > MAX_SENTENCES {
        sentences.remove(0);
    }
    true
}

fn is_newer(sentences: &[TranscriptSentence], sentence: &TranscriptSentence) -> bool {
    sentences.last().is_none_or(|last| last.id < sentence.id)
}

/// The "N nové" count after a sentence arrived: counted only while the reader
/// looks back, and only for a sentence the column shows.
fn unseen_after(
    unseen: usize,
    following: bool,
    sessions: &[MicTranscription],
    sentence: &TranscriptSentence,
) -> usize {
    if following || !shows_sentence(sessions, sentence) {
        unseen
    } else {
        unseen + 1
    }
}

/// A mic's tail replaces its previous one (whatever its mic); an empty one
/// clears it. Held without its Slovak run (#1031 round 3): the interpreter's
/// words heard on the guest's handheld never follow the guest's English.
fn apply_tail(tails: &mut Vec<TranscriptTail>, tail: TranscriptTail) {
    let tail = tail.without_slovak();
    tails.retain(|t| t.mic_id != tail.mic_id);
    if !tail_is_empty(&tail) {
        tails.push(tail);
    }
}

/// A mic's session replaces its previous one (the newest last).
fn apply_session(sessions: &mut Vec<MicTranscription>, session: MicTranscription) {
    sessions.retain(|s| s.mic_id != session.mic_id);
    sessions.push(session);
}

/// The session the column speaks about: one that runs, else the newest one
/// received (a replaced guest mic comes once as `off`).
fn current_session(sessions: &[MicTranscription]) -> Option<&MicTranscription> {
    sessions
        .iter()
        .rev()
        .find(|s| s.state != TranscriptionState::Off)
        .or_else(|| sessions.last())
}

/// The open sentence shown under the closed ones: the newest non-empty tail
/// of a foreign mic.
fn newest_tail<'a>(
    tails: &'a [TranscriptTail],
    sessions: &[MicTranscription],
) -> Option<&'a TranscriptTail> {
    tails
        .iter()
        .filter(|tail| shows_text(sessions, &tail.mic_id, tail.language.as_deref()))
        .max_by_key(|tail| tail.updated_at)
}

/// The column shows once it has text or a reason worth a banner — never for
/// a session that only runs (#852 T1: it runs at every service) or a plain
/// "stopped today".
fn shows(has_sentences: bool, has_tail: bool, session: Option<&MicTranscription>) -> bool {
    has_sentences || has_tail || session.is_some_and(|s| banner_text(s).is_some())
}

fn tail_is_empty(tail: &TranscriptTail) -> bool {
    tail.final_text.trim().is_empty() && tail.partial_text.trim().is_empty()
}

/// The banner (C-S7) for a session, or none when the transcript runs or waits
/// for the next words (a gated or parked session is a normal pause — the
/// "no sound from the guest mic" banner needs the mic's packet age, which the
/// session does not carry).
fn banner_text(session: &MicTranscription) -> Option<&'static str> {
    match (session.state, session.reason) {
        (TranscriptionState::Reconnecting, _) => Some("Služba prepisu nedostupná — skúšam znova"),
        (_, Some(OffReason::Auth | OffReason::Payment)) => {
            Some("Prepis vypnutý — problém s účtom služby")
        }
        (_, Some(OffReason::CapReached)) => Some("Denný limit prepisu dosiahnutý"),
        (_, Some(reason @ (OffReason::Refused | OffReason::TooManyConnections))) => {
            Some(reason.slovak())
        }
        _ => None,
    }
}

/// The banner shown: the session's, else the socket's own when it is down.
fn shown_banner(session: Option<&MicTranscription>, ws: LineState) -> Option<&'static str> {
    session
        .and_then(banner_text)
        .or(ws.is_lost().then_some(SOCKET_DOWN))
}

/// The "▼ Naživo" button's text.
fn live_button_text(unseen: usize) -> String {
    if unseen == 0 {
        "Naživo".to_string()
    } else {
        let new = counted(unseen, "nová veta", "nové vety", "nových viet");
        format!("Naživo · {new}")
    }
}

/// The pause key freezes the column, and pressed goes back to its live end.
fn pause_key(paused: bool) -> (&'static str, &'static str) {
    if paused {
        (PLAY, "Naživo")
    } else {
        (PAUSE, "Pauza")
    }
}

/// The newest closed sentences and the open one.
pub type NewestParts = (Vec<TranscriptSentence>, Option<TranscriptTail>);

/// What a paused column keeps showing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Frozen {
    sentences: Vec<TranscriptSentence>,
    tail: Option<TranscriptTail>,
}

/// Shown sentences of a (re)connect snapshot newer than every one held: they
/// count as "N nové" for a reader looking back or paused.
fn added_since(
    held: &[TranscriptSentence],
    snapshot: &[TranscriptSentence],
    sessions: &[MicTranscription],
) -> usize {
    let last = held.last().map(|s| s.id);
    snapshot
        .iter()
        .filter(|s| last.is_none_or(|last| s.id > last) && shows_sentence(sessions, s))
        .count()
}

/// The texts of the newest `count` shown sentences (oldest first).
fn newest_texts(
    sentences: &[TranscriptSentence],
    sessions: &[MicTranscription],
    count: usize,
) -> Vec<String> {
    newest_shown(sentences, sessions, count)
        .into_iter()
        .map(|s| s.text)
        .collect()
}

/// The server's token of a state (`data-state`).
fn state_token(state: TranscriptionState) -> Option<String> {
    serde_json::to_value(state)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
}

/// Client state of the column. `Copy` (signals only).
#[derive(Clone, Copy)]
pub struct TranscriptModel {
    sentences: RwSignal<Vec<TranscriptSentence>>,
    tails: RwSignal<Vec<TranscriptTail>>,
    sessions: RwSignal<Vec<MicTranscription>>,
    /// The reader is at the bottom: new text scrolls into view.
    following: RwSignal<bool>,
    /// Sentences closed while the reader looked back (or paused).
    unseen: RwSignal<usize>,
    /// ⏸ Pauza: the column shows this instead of the live list.
    frozen: RwSignal<Option<Frozen>>,
}

impl TranscriptModel {
    pub fn new() -> Self {
        Self {
            sentences: RwSignal::new(Vec::new()),
            tails: RwSignal::new(Vec::new()),
            sessions: RwSignal::new(Vec::new()),
            following: RwSignal::new(true),
            unseen: RwSignal::new(0),
            frozen: RwSignal::new(None),
        }
    }

    /// One `/listen/ws` message (the socket's handler), applied in place.
    pub fn apply(self, message: ListenWsMessage) {
        match message {
            ListenWsMessage::Snapshot { snapshot } => {
                let (sentences, tails, sessions) = snapshot_parts(snapshot);
                if !self.following.get_untracked() {
                    let added = self
                        .sentences
                        .with_untracked(|held| added_since(held, &sentences, &sessions));
                    self.unseen.update(|n| *n += added);
                }
                self.sentences.set(sentences);
                self.tails.set(tails);
                self.sessions.set(sessions);
            }
            ListenWsMessage::Sentence { sentence } => {
                if self.sentences.with_untracked(|s| is_newer(s, &sentence)) {
                    let following = self.following.get_untracked();
                    let unseen = self.sessions.with_untracked(|sessions| {
                        unseen_after(self.unseen.get_untracked(), following, sessions, &sentence)
                    });
                    self.sentences.update(|s| {
                        push_sentence(s, sentence);
                    });
                    if unseen != self.unseen.get_untracked() {
                        self.unseen.set(unseen);
                    }
                }
            }
            ListenWsMessage::Tail { tail } => self.tails.update(|t| apply_tail(t, tail)),
            ListenWsMessage::Session { session } => {
                self.sessions.update(|s| apply_session(s, session));
            }
        }
    }

    /// The texts of the newest `count` shown sentences (the "Čísla a mená"
    /// strip reads them; a pause never freezes them).
    pub fn newest_texts(self, count: usize) -> Memo<Vec<String>> {
        Memo::new(move |_| {
            self.sessions
                .with(|m| self.sentences.with(|s| newest_texts(s, m, count)))
        })
    }

    /// The newest `count` shown sentences and the open one (TV layout).
    pub fn newest(self, count: usize) -> Memo<NewestParts> {
        Memo::new(move |_| {
            self.sessions.with(|m| {
                let sentences = self.sentences.with(|s| newest_shown(s, m, count));
                (sentences, self.tails.with(|t| newest_tail(t, m).cloned()))
            })
        })
    }

    /// The sentences the column shows now (live, not paused).
    fn shown_sentences(self) -> Vec<TranscriptSentence> {
        self.sessions
            .with(|m| self.sentences.with(|s| for_the_interpreter(s, m)))
    }

    /// The open sentence the column shows now.
    fn shown_tail(self) -> Option<TranscriptTail> {
        self.sessions
            .with(|m| self.tails.with(|t| newest_tail(t, m).cloned()))
    }

    fn paused(self) -> bool {
        self.frozen.with(Option::is_some)
    }

    /// ⏸ Pauza: freeze the view; the events go on into the model.
    fn pause(self) {
        let (sentences, tail) = self.sessions.with_untracked(|m| {
            (
                self.sentences.with_untracked(|s| for_the_interpreter(s, m)),
                self.tails.with_untracked(|t| newest_tail(t, m).cloned()),
            )
        });
        self.following.set(false);
        self.frozen.set(Some(Frozen { sentences, tail }));
    }

    /// ▶ / "Naživo": back to the live end (the caller scrolls).
    fn resume(self) {
        self.frozen.set(None);
        self.following.set(true);
        self.unseen.set(0);
    }

    /// What the card shows for a tap now (#852): its sentence's translation,
    /// followed live while the sentence is still open.
    pub fn tap_view(self, tap: &TappedWord) -> TapView {
        self.tails
            .with(|t| self.sentences.with(|s| resolve(tap, s, t)))
    }

    /// `data-transcript`: the column has something to show.
    pub fn present(self) -> Memo<bool> {
        Memo::new(move |_| {
            self.sessions.with(|m| {
                let has_sentences = self
                    .sentences
                    .with(|s| s.iter().any(|s| shows_sentence(m, s)));
                let has_tail = self.tails.with(|t| newest_tail(t, m).is_some());
                shows(has_sentences, has_tail, current_session(m))
            })
        })
    }
}

impl Default for TranscriptModel {
    fn default() -> Self {
        Self::new()
    }
}

fn at_bottom(el: &web_sys::Element) -> bool {
    el.scroll_height() - el.scroll_top() - el.client_height() <= BOTTOM_SLACK_PX
}

/// The height of the text and the height of the list.
fn sizes(el: &web_sys::Element) -> (i32, i32) {
    (el.scroll_height(), el.client_height())
}

fn scroll_to_bottom(el: &web_sys::Element) {
    el.set_scroll_top(el.scroll_height());
}

/// The EN column (spec §8.2); `ws` is the `/listen/ws` socket's state.
#[component]
pub fn TranscriptColumn(
    model: TranscriptModel,
    ws: ReadSignal<LineState>,
    /// The guest's places' words, underlined where they were said (#1042).
    places: Memo<Vec<PlaceWords>>,
    /// A word was tapped (#852): the page shows its sentence's translation.
    on_word: Callback<TappedWord>,
) -> impl IntoView {
    let list = NodeRef::<leptos::html::Div>::new();
    let taps = StoredValue::new(0_u64);
    let on_tap = move |event: web_sys::MouseEvent| {
        let key = taps.get_value() + 1;
        if let Some(tap) = tapped_word(&event, key) {
            taps.set_value(key);
            on_word.run(tap);
        }
    };
    let session = Memo::new(move |_| model.sessions.with(|s| current_session(s).cloned()));
    let banner = Memo::new(move |_| session.with(|s| shown_banner(s.as_ref(), ws.get())));
    let live_tail = Memo::new(move |_| model.shown_tail());
    // ⏸ Pauza shows what was there when it was pressed.
    let tail = Memo::new(move |_| match model.frozen.get() {
        Some(frozen) => frozen.tail,
        None => live_tail.get(),
    });
    let shown = Memo::new(move |_| match model.frozen.get() {
        Some(frozen) => frozen.sentences,
        None => model.shown_sentences(),
    });
    // While he follows, the newest words stay in sight: after new text, when his
    // reader opens on a phone, when he turns the screen or takes larger letters.
    // The column can be gone by then (#1031: it unmounts when the only mic with
    // text turns out to be Slovak), so the list is read through `try_`.
    let content = NodeRef::<leptos::html::Div>::new();
    let followed = StoredValue::new((0, 0));
    let follow = move || {
        if model.following.try_get_untracked() == Some(true) {
            if let Some(el) = list.try_get_untracked().flatten() {
                scroll_to_bottom(&el);
                followed.set_value(sizes(&el));
            }
        }
    };
    for part in [list, content] {
        Effect::new(move |_| {
            if let Some(el) = part.get() {
                on_resize(&el, follow);
            }
        });
    }
    let settling = StoredValue::new(false);
    let on_scroll = move |_| {
        if model.frozen.with_untracked(Option::is_some) || settling.get_value() {
            return; // paused (only ▶ / "Naživo" go back) or resuming
        }
        if let Some(el) = list.get_untracked() {
            let bottom = at_bottom(&el);
            // The browser moved the list, not he: a size changed and `follow`
            // has yet to run.
            if !bottom && model.following.get_untracked() && followed.get_value() != sizes(&el) {
                return;
            }
            if bottom != model.following.get_untracked() {
                model.following.set(bottom);
            }
            if bottom {
                model.unseen.set(0);
            }
        }
    };
    let jump = move || {
        let was_paused = model.frozen.with_untracked(Option::is_some);
        model.resume();
        if !was_paused {
            if let Some(el) = list.get_untracked() {
                scroll_to_bottom(&el);
            }
            return;
        }
        // After a pause the live list renders first: scroll once it has, and
        // ignore the scroll events of the frozen list in between (they would
        // read "not at the bottom" and stop the follow again).
        settling.set_value(true);
        request_animation_frame(move || {
            if let Some(el) = list.try_get_untracked().flatten() {
                scroll_to_bottom(&el);
            }
            let _ = settling.try_update_value(|s| *s = false);
        });
    };
    let toggle_pause = move |_| {
        if model.frozen.with_untracked(Option::is_some) {
            jump();
        } else {
            model.pause();
        }
    };
    view! {
        <section class="interpreter-transcript" data-role="transcript"
            data-ws=move || ws.get().as_str()
            data-state=move || session.with(|s| s.as_ref().and_then(|s| state_token(s.state)))>
            <header class="interpreter-head">
                <h2>"Prepis"</h2>
                <button type="button" class="ws-button interpreter-key interpreter-pause" data-role="transcript-pause"
                    aria-pressed=move || if model.paused() { "true" } else { "false" }
                    on:click=toggle_pause>
                    {move || {
                        let (line, words) = pause_key(model.paused());
                        view! { {icon(line)} <span>{words}</span> }
                    }}
                </button>
            </header>
            <Show when=move || banner.with(Option::is_some)>
                <p class="interpreter-banner" data-role="transcript-banner" role="status">
                    {move || banner.get().unwrap_or_default()}
                </p>
            </Show>
            <div class="interpreter-transcript__list" data-role="transcript-list" node_ref=list on:scroll=on_scroll
                on:click=on_tap
                data-paused=move || if model.paused() { "true" } else { "false" }>
              <div node_ref=content>
                <For each=move || shown.get() key=|sentence| sentence.id
                    children=move |sentence: TranscriptSentence| {
                        let id = sentence.id.to_string();
                        let mic = sentence.mic_id.clone();
                        view! {
                            <p class="interpreter-transcript__sentence" data-role="transcript-sentence"
                                data-id=id data-mic=mic>
                                {move || places.with(|w| marked_text(&sentence.text, &sentence.mic_id, w))}
                            </p>
                        }
                    }
                />
                <Show when=move || tail.with(Option::is_some)>
                    <p class="interpreter-transcript__tail" data-role="transcript-tail"
                        data-mic=move || tail.with(|t| t.as_ref().map(|t| t.mic_id.clone()))
                        data-start=move || tail.with(|t| t.as_ref().and_then(|t| t.start_ms).map(|ms| ms.to_string()))>
                        <span>{move || tail.with(|t| word_spans(t.as_ref().map_or("", |t| t.final_text.as_str()), 0))}</span>
                        <span class="interpreter-transcript__partial" data-partial="true">
                            {move || tail.with(|t| t.as_ref().map(|t| word_spans(&t.partial_text, t.final_text.len())))}
                        </span>
                    </p>
                </Show>
              </div>
            </div>
            <Show when=move || !model.following.get()>
                <button type="button" class="ws-button ws-main interpreter-to-live" data-role="transcript-live"
                    on:click=move |_| jump()>{icon(DOWN)} <span>{move || live_button_text(model.unseen.get())}</span></button>
            </Show>
        </section>
    }
}

/// A transcript text with the guest's places' words in `<mark>` (mockup v1
/// screen 1: the place is underlined where it was said); every word a
/// tappable span (#852).
fn marked_text(text: &str, mic: &str, words: &[PlaceWords]) -> AnyView {
    let mut at = 0;
    mark_runs(text, mic, words)
        .into_iter()
        .map(|(run, place)| {
            let base = at;
            at += run.len();
            if place {
                view! { <mark class="interpreter-transcript__place" data-role="transcript-place">{word_spans(&run, base)}</mark> }
                    .into_any()
            } else {
                word_spans(&run, base)
            }
        })
        .collect_view()
        .into_any()
}

/// `text` with every word in a `transcript-word` span (the rest plain);
/// `data-at` = the word's byte offset in its whole sentence (`base` = where
/// `text` starts in it), so a tap names the word exactly even where a place
/// mark or the final / live boundary cut it.
fn word_spans(text: &str, base: usize) -> AnyView {
    let mut at = base;
    word_runs(text)
        .into_iter()
        .map(|(run, is_word)| {
            let start = at;
            at += run.len();
            let run = run.to_owned();
            if is_word {
                view! { <span class="interpreter-transcript__word" data-role="transcript-word" data-at=start.to_string()>{run}</span> }
                    .into_any()
            } else {
                run.into_any()
            }
        })
        .collect_view()
        .into_any()
}

/// The word a click landed on, its position and its sentence; `None` when
/// the click was not on a word.
fn tapped_word(event: &web_sys::MouseEvent, key: u64) -> Option<TappedWord> {
    let target = event.target()?.dyn_into::<web_sys::Element>().ok()?;
    let word = target.closest("[data-role=transcript-word]").ok()??;
    let holder = word
        .closest("[data-role=transcript-sentence],[data-role=transcript-tail]")
        .ok()??;
    let english = holder.text_content().unwrap_or_default();
    let at: usize = word.get_attribute("data-at")?.parse().ok()?;
    // The whole word around the tapped span (a span may be a piece of it).
    let (word_start, whole) = word_at(&english, at)?;
    Some(TappedWord {
        key,
        word: whole.to_owned(),
        word_start,
        mic_id: holder.get_attribute("data-mic")?,
        sentence_id: holder.get_attribute("data-id").and_then(|v| v.parse().ok()),
        start_ms: holder
            .get_attribute("data-start")
            .and_then(|v| v.parse().ok()),
        english,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, TimeZone, Utc};
    use presenter_core::listen::guest_mic::{GuestMicChoice, MicSample};
    use presenter_core::listen::language::SpokenLanguage;

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 9, 30, second)
            .single()
            .unwrap()
    }

    fn sentence(id: u64) -> TranscriptSentence {
        TranscriptSentence {
            id,
            mic_id: "guest".into(),
            text: format!("Sentence {id}."),
            start_ms: id * 1_000,
            end_ms: id * 1_000 + 900,
            closed_at: at(0),
            language: Some("en".into()),
            translation: None,
        }
    }

    fn tail(final_text: &str, partial: &str, second: u32) -> TranscriptTail {
        TranscriptTail {
            mic_id: "guest".into(),
            final_text: final_text.into(),
            partial_text: partial.into(),
            updated_at: at(second),
            language: None,
            start_ms: None,
            translation: None,
            slovak_at: None,
        }
    }

    fn session(state: TranscriptionState, reason: Option<OffReason>) -> MicTranscription {
        MicTranscription {
            mic_id: "guest".into(),
            state,
            reason,
            ..MicTranscription::default()
        }
    }

    #[test]
    fn a_snapshot_keeps_its_newest_300_in_order_and_drops_empty_tails() {
        let snapshot = TranscriptSnapshot {
            sentences: (10..=320).rev().map(sentence).collect(),
            tails: vec![tail("", " ", 1), tail("For God", " so", 2)],
            sessions: vec![session(TranscriptionState::Streaming, None)],
        };
        let (sentences, tails, sessions) = snapshot_parts(snapshot);
        assert_eq!(sentences.len(), MAX_SENTENCES);
        assert_eq!(sentences[0].id, 21, "the oldest beyond 300 are gone");
        assert_eq!(sentences.last().map(|s| s.id), Some(320));
        assert_eq!(tails.len(), 1, "an empty tail is not shown");
        assert_eq!(sessions.len(), 1);
    }

    #[test]
    fn sentences_append_once_and_the_oldest_goes_past_300() {
        let mut sentences = Vec::new();
        assert!(push_sentence(&mut sentences, sentence(5)));
        assert!(!push_sentence(&mut sentences, sentence(5)), "a repeat");
        assert!(!push_sentence(&mut sentences, sentence(4)), "an older one");
        for id in 6..=305 {
            assert!(push_sentence(&mut sentences, sentence(id)));
        }
        assert_eq!(sentences.len(), MAX_SENTENCES);
        assert_eq!(sentences[0].id, 6);
    }

    #[test]
    fn only_a_reader_looking_back_counts_new_sentences() {
        let guest = [speaking("guest", Some(SpokenLanguage::Foreign))];
        assert_eq!(
            unseen_after(0, true, &guest, &sentence(1)),
            0,
            "following: nothing to count"
        );
        assert_eq!(unseen_after(2, false, &guest, &sentence(1)), 3);
        assert_eq!(live_button_text(0), "Naživo");
        assert_eq!(live_button_text(3), "Naživo · 3 nové vety");
        assert_eq!(live_button_text(5), "Naživo · 5 nových viet");
    }

    #[test]
    fn the_pause_button_names_what_a_tap_does_and_the_strip_reads_the_newest() {
        assert_eq!(pause_key(false).1, "Pauza");
        assert_eq!(pause_key(true).1, "Naživo");
        let held: Vec<TranscriptSentence> = (1..=5).map(sentence).collect();
        let guest = [speaking("guest", Some(SpokenLanguage::Foreign))];
        assert_eq!(
            newest_texts(&held, &guest, 2),
            ["Sentence 4.", "Sentence 5."]
        );
        assert_eq!(newest_texts(&held[..1], &guest, 3), ["Sentence 1."]);
        let snapshot: Vec<TranscriptSentence> = (3..=8).map(sentence).collect();
        assert_eq!(
            added_since(&held, &snapshot, &guest),
            3,
            "6, 7, 8 came while away"
        );
        assert_eq!(added_since(&[], &snapshot, &guest), 6);
    }

    #[test]
    fn a_tail_replaces_its_mics_tail_and_an_empty_one_clears_it() {
        let guest = [speaking("guest", Some(SpokenLanguage::Foreign))];
        let mut tails = Vec::new();
        apply_tail(&mut tails, tail("For God", " so lo", 1));
        apply_tail(&mut tails, tail("For God so", " loved", 2));
        assert_eq!(
            newest_tail(&tails, &guest).map(|t| t.partial_text.as_str()),
            Some(" loved")
        );
        assert_eq!(tails.len(), 1);
        apply_tail(&mut tails, tail("", "", 3));
        assert_eq!(
            newest_tail(&tails, &guest),
            None,
            "an empty tail clears the open sentence"
        );
    }

    #[test]
    fn the_column_shows_only_when_there_is_something_to_show() {
        assert!(
            !shows(false, false, None),
            "no session, no text: the tips stay full width"
        );
        let waiting = session(TranscriptionState::Off, Some(OffReason::OverrideOff));
        assert!(
            !shows(false, false, Some(&waiting)),
            "stopped for today is not worth a column"
        );
        let cap = session(TranscriptionState::Off, Some(OffReason::CapReached));
        assert!(shows(false, false, Some(&cap)), "the cap is worth a banner");
        let gated = session(TranscriptionState::Gated, None);
        assert!(
            !shows(false, false, Some(&gated)),
            "#852 T1: a session runs at every service, alone it is no column"
        );
        assert!(shows(true, false, None), "text from before stays readable");
        assert!(shows(false, true, None));
    }

    /// A mic's running session with its spoken language (#1031).
    fn speaking(mic: &str, language: Option<SpokenLanguage>) -> MicTranscription {
        MicTranscription {
            mic_id: mic.into(),
            state: TranscriptionState::Streaming,
            spoken_language: language,
            ..MicTranscription::default()
        }
    }

    fn from(mut sentence: TranscriptSentence, mic: &str, language: &str) -> TranscriptSentence {
        sentence.mic_id = mic.into();
        sentence.language = Some(language.into());
        sentence
    }

    fn ids(sentences: &[TranscriptSentence]) -> Vec<u64> {
        sentences.iter().map(|s| s.id).collect()
    }

    #[test]
    fn the_mic_decides_never_a_sentences_own_tag() {
        // #1031: the guest speaks on dante-mic-1, his Slovak interpreter on
        // dante-mic-2; Soniox tags some of the interpreter's words `en`.
        let sessions = vec![
            speaking("dante-mic-1", Some(SpokenLanguage::Foreign)),
            speaking("dante-mic-2", Some(SpokenLanguage::Slovak)),
        ];
        let held = vec![
            from(sentence(1), "dante-mic-1", "en"),
            from(sentence(2), "dante-mic-2", "en"),
            from(sentence(3), "dante-mic-2", "sk"),
            from(sentence(4), "dante-mic-1", "sk"),
        ];
        // #1031 round 3 (ROZHODNUTÉ 15.12.2026, option A): the guest's mic
        // without its Slovak-tagged text (sentence 4 = the interpreter heard
        // on the guest's handheld), nothing of the interpreter's own mic.
        assert_eq!(
            ids(&for_the_interpreter(&held, &sessions)),
            [1],
            "the guest's mic without its Slovak, nothing of the interpreter's"
        );
        assert!(shows_text(&sessions, "dante-mic-1", None));
        assert!(!shows_text(&sessions, "dante-mic-2", None));
        assert!(
            !shows_text(&sessions, "guest", None),
            "a mic with no session"
        );

        let mut slovak_tail = tail("Milosť", " a", 2);
        slovak_tail.mic_id = "dante-mic-2".into();
        slovak_tail.language = Some("en".into());
        let mut guest_tail = tail("Grace", " and", 1);
        guest_tail.mic_id = "dante-mic-1".into();
        let tails = vec![guest_tail, slovak_tail];
        assert_eq!(
            newest_tail(&tails, &sessions).map(|t| t.final_text.as_str()),
            Some("Grace"),
            "the interpreter's newer `en`-tagged tail never shows"
        );
        assert_eq!(newest_texts(&held, &sessions, 3), ["Sentence 1."]);
    }

    #[test]
    fn every_sentence_and_tail_is_kept_so_a_mic_known_later_shows_its_text() {
        let mut held = Vec::new();
        assert!(push_sentence(
            &mut held,
            from(sentence(1), "dante-mic-1", "sk")
        ));
        assert!(push_sentence(
            &mut held,
            from(sentence(2), "dante-mic-1", "en")
        ));
        let mut tails = Vec::new();
        let mut open = tail("Grace", " and", 3);
        open.mic_id = "dante-mic-1".into();
        open.language = Some("en".into());
        apply_tail(&mut tails, open);
        assert_eq!(tails.len(), 1, "a tail of an unknown mic is kept");

        let unknown = vec![speaking("dante-mic-1", None)];
        assert!(
            for_the_interpreter(&held, &unknown).is_empty(),
            "unknown: hidden"
        );
        assert!(newest_tail(&tails, &unknown).is_none());

        let known = vec![speaking("dante-mic-1", Some(SpokenLanguage::Foreign))];
        // #1031 round 3 (ROZHODNUTÉ 15.12.2026): never its Slovak-tagged one.
        assert_eq!(
            ids(&for_the_interpreter(&held, &known)),
            [2],
            "once foreign, its earlier English sentences appear"
        );
        assert!(newest_tail(&tails, &known).is_some());

        let snapshot = TranscriptSnapshot {
            sentences: vec![
                from(sentence(5), "dante-mic-2", "sk"),
                from(sentence(4), "dante-mic-1", "en"),
            ],
            tails: Vec::new(),
            sessions: Vec::new(),
        };
        let (sentences, _, _) = snapshot_parts(snapshot);
        assert_eq!(
            ids(&sentences),
            [4, 5],
            "the snapshot keeps every mic's text"
        );
    }

    #[test]
    fn only_a_foreign_mics_sentence_counts_as_new() {
        let sessions = vec![
            speaking("dante-mic-1", Some(SpokenLanguage::Foreign)),
            speaking("dante-mic-2", Some(SpokenLanguage::Slovak)),
        ];
        let guest = from(sentence(1), "dante-mic-1", "en");
        let interpreter = from(sentence(2), "dante-mic-2", "en");
        assert_eq!(unseen_after(0, false, &sessions, &guest), 1);
        assert_eq!(unseen_after(1, false, &sessions, &interpreter), 1);
        assert_eq!(unseen_after(1, true, &sessions, &guest), 1, "following");
        let held = vec![guest.clone()];
        let snapshot = vec![guest, interpreter, from(sentence(3), "dante-mic-1", "en")];
        assert_eq!(
            added_since(&held, &snapshot, &sessions),
            1,
            "only the guest's 3"
        );
    }

    #[test]
    fn the_running_session_wins_over_a_replaced_mics_off() {
        let mut sessions = Vec::new();
        apply_session(&mut sessions, session(TranscriptionState::Streaming, None));
        let mut old = session(TranscriptionState::Off, Some(OffReason::NoMics));
        old.mic_id = "old".into();
        apply_session(&mut sessions, old);
        assert_eq!(
            current_session(&sessions).map(|s| s.mic_id.as_str()),
            Some("guest")
        );
        apply_session(&mut sessions, session(TranscriptionState::Gated, None));
        assert_eq!(sessions.len(), 2, "a mic's session replaces its own");
    }

    #[test]
    fn the_banners_follow_c_s7_and_name_a_dead_socket() {
        let banner = |state, reason| banner_text(&session(state, reason));
        assert_eq!(
            banner(TranscriptionState::Reconnecting, None),
            Some("Služba prepisu nedostupná — skúšam znova")
        );
        assert_eq!(
            banner(TranscriptionState::Stopped, Some(OffReason::Payment)),
            Some("Prepis vypnutý — problém s účtom služby")
        );
        assert_eq!(
            banner(TranscriptionState::Off, Some(OffReason::CapReached)),
            Some("Denný limit prepisu dosiahnutý")
        );
        assert_eq!(banner(TranscriptionState::Streaming, None), None);
        assert_eq!(
            banner(TranscriptionState::Gated, None),
            None,
            "a pause is normal"
        );
        assert_eq!(
            banner(TranscriptionState::Parked, None),
            None,
            "five quiet minutes (a song, a prayer) are normal too"
        );
        let streaming = session(TranscriptionState::Streaming, None);
        assert_eq!(
            shown_banner(Some(&streaming), LineState::Reconnecting),
            Some(SOCKET_DOWN)
        );
        assert_eq!(shown_banner(Some(&streaming), LineState::Connected), None);
        let outage = session(TranscriptionState::Reconnecting, None);
        assert_eq!(
            shown_banner(Some(&outage), LineState::Reconnecting),
            banner_text(&outage),
            "the service's own reason first"
        );
        assert_eq!(
            state_token(TranscriptionState::Reconnecting).as_deref(),
            Some("reconnecting")
        );
    }

    /// The sessions the server publishes for the two handhelds at one moment:
    /// each mic's language, and `guest` on the mic the choice follows.
    fn published(choice: &GuestMicChoice, interpreter: SpokenLanguage) -> Vec<MicTranscription> {
        [
            ("dante-mic-1", interpreter),
            ("dante-mic-2", SpokenLanguage::Foreign),
        ]
        .into_iter()
        .map(|(mic, language)| MicTranscription {
            guest: choice.chosen() == Some(mic),
            ..speaking(mic, Some(language))
        })
        .collect()
    }

    #[test]
    fn on_a_2_12_like_service_the_column_never_shows_the_interpreters_mic() {
        // #1031 round 2 (comment 7457953197): the guest preaches English on
        // mic 2; the interpreter's mic 1 hears him too, so its language flips
        // every 3-4 s (foreign 3 s, Slovak 4 s) and it closes the guest's
        // sentences in `en` and its own in `sk`; now and then the
        // interpreter bleeds into mic 2 as an `sk` sentence.
        let mut choice = GuestMicChoice::default();
        let mut held = Vec::new();
        let mut id = 0;
        let mut close = |held: &mut Vec<TranscriptSentence>, mic: &str, language: &str| {
            id += 1;
            push_sentence(held, from(sentence(id), mic, language));
        };
        let mut shipped_rule_showed_mic_1 = false;
        for second in 0..900_u64 {
            let interpreter = if second % 7 < 3 {
                SpokenLanguage::Foreign
            } else {
                SpokenLanguage::Slovak
            };
            let samples = [
                MicSample {
                    mic_id: "dante-mic-1",
                    language: Some(interpreter),
                    streaming: true,
                },
                MicSample {
                    mic_id: "dante-mic-2",
                    language: Some(SpokenLanguage::Foreign),
                    streaming: true,
                },
            ];
            let _change = choice.observe(second * 1_000, &samples);
            if second % 2 == 0 {
                close(&mut held, "dante-mic-2", "en");
            }
            if second % 7 == 2 {
                close(&mut held, "dante-mic-1", "en");
            }
            if second % 7 == 5 {
                close(&mut held, "dante-mic-1", "sk");
            }
            if second % 30 == 29 {
                close(&mut held, "dante-mic-2", "sk");
            }
            let sessions = published(&choice, interpreter);
            let shown = for_the_interpreter(&held, &sessions);
            if choice.chosen().is_none() {
                shipped_rule_showed_mic_1 |= shown.iter().any(|s| s.mic_id == "dante-mic-1");
                continue;
            }
            assert!(
                shown
                    .iter()
                    .all(|s| s.mic_id == "dante-mic-2" && s.language.as_deref() == Some("en")),
                "second {second}: only the guest's own sentences"
            );
            assert!(!shown.is_empty());
            assert_eq!(
                newest_texts(&held, &sessions, 3).len(),
                3,
                "the strip and the TV read the same filter"
            );
        }
        assert_eq!(choice.chosen(), Some("dante-mic-2"));
        assert!(
            shipped_rule_showed_mic_1,
            "until a guest is known the shipped per-mic rule applies: the flipping mic blinks"
        );
    }

    #[test]
    fn inside_the_guests_mic_a_slovak_tagged_tail_or_sentence_is_hidden() {
        let sessions = vec![
            MicTranscription {
                guest: true,
                ..speaking("dante-mic-2", Some(SpokenLanguage::Foreign))
            },
            speaking("dante-mic-1", Some(SpokenLanguage::Foreign)),
        ];
        let held = vec![
            from(sentence(1), "dante-mic-2", "en"),
            from(sentence(2), "dante-mic-2", "sk"),
            from(sentence(3), "dante-mic-1", "en"),
            from(sentence(4), "dante-mic-2", "cs"),
        ];
        assert_eq!(
            ids(&for_the_interpreter(&held, &sessions)),
            [1],
            "the guest's English only: no bleed of the interpreter, no other mic"
        );
        let mut bleed = tail("Pamätajte", " na", 3);
        bleed.mic_id = "dante-mic-2".into();
        bleed.language = Some("sk".into());
        let mut other = tail("Remember", " the", 4);
        other.mic_id = "dante-mic-1".into();
        other.language = Some("en".into());
        let mut guest = tail("Remember", " the", 2);
        guest.mic_id = "dante-mic-2".into();
        guest.language = Some("en".into());
        let tails = vec![guest, bleed.clone(), other];
        assert_eq!(
            newest_tail(&tails, &sessions).map(|t| t.updated_at),
            Some(at(2)),
            "the guest's own tail, never the newer bleed or another mic's"
        );
        let untagged = TranscriptTail {
            language: None,
            ..bleed
        };
        assert!(
            newest_tail(&[untagged], &sessions).is_some(),
            "a tail with no tag yet shows"
        );
        let mut switching = sessions.clone();
        apply_session(
            &mut switching,
            MicTranscription {
                guest: true,
                ..speaking("dante-mic-3", Some(SpokenLanguage::Foreign))
            },
        );
        assert!(
            shows_text(&switching, "dante-mic-3", None),
            "the new guest, sent before the old one is cleared, wins"
        );
        assert_eq!(unseen_after(0, false, &sessions, &held[1]), 0);
        assert_eq!(unseen_after(0, false, &sessions, &held[0]), 1);
    }

    /// #1031 round 3 (DEV VBAN replay 15.12.2026, ROZHODNUTÉ option A): once
    /// the guest choice let go, the interpreter's Slovak on the guest's
    /// foreign-speaking handheld filled the column (10 sentences) and his
    /// words were appended to the guest's English tail.
    #[test]
    fn without_a_chosen_guest_no_slovak_reaches_the_column_or_the_tail() {
        let released = vec![speaking("guest", Some(SpokenLanguage::Foreign))];
        let held = vec![
            from(sentence(1), "guest", "en"),
            from(sentence(2), "guest", "sk"),
            from(sentence(3), "guest", "en"),
            from(sentence(4), "guest", "cs"),
        ];
        assert_eq!(
            ids(&for_the_interpreter(&held, &released)),
            [1, 3],
            "the guest's English only, never the interpreter heard on his mic"
        );
        assert_eq!(ids(&newest_shown(&held, &released, 5)), [1, 3]);
        assert_eq!(unseen_after(0, false, &released, &held[1]), 0);

        let english = "If you are hiding your light under the.";
        let mut open = tail(english, " Všimli ste", 3);
        open.language = Some("en".into());
        open.slovak_at = Some(english.len());
        let mut tails = Vec::new();
        apply_tail(&mut tails, open);
        let shown = newest_tail(&tails, &released).expect("the guest's tail");
        assert_eq!(shown.final_text, english);
        assert_eq!(shown.partial_text, "", "no Slovak word after the English");
        // a tail that is Slovak from its first word is gone altogether
        let mut slovak = tail("Všimli", " ste", 4);
        slovak.slovak_at = Some(0);
        apply_tail(&mut tails, slovak);
        assert!(tails.is_empty());
        // the snapshot cuts its tails the same way
        let mut marked = tail("Remember", " Všimli", 5);
        marked.slovak_at = Some("Remember".len());
        let (_, tails, _) = snapshot_parts(TranscriptSnapshot {
            sentences: Vec::new(),
            tails: vec![marked],
            sessions: released,
        });
        assert_eq!(tails[0].partial_text, "");
    }
}
