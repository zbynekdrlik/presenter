//! The Bible read aloud (#1051, mockup `docs/mockups/study-audio-v1.html`):
//! "▶ Počúvať" in the verse sheet starts at the selected verse; the player
//! bar takes the chapter bar's place while it is on (⏮ verse, play / pause,
//! verse ⏭, speed, voice, ✕); the verse being read is marked and kept on
//! screen; the chapter's end goes on with the next one.
//!
//! ONE `<audio>` element per page and ONE file per chapter: iOS 12 keeps a
//! playing element going with the screen locked, but not a change of file.
//! The element is unlocked inside the tap itself (a silent clip), so the play
//! after the server's answer is allowed on iOS. The pure half (verse at a
//! time, steps, labels) is `state::study_audio`.

use std::collections::BTreeMap;

use leptos::prelude::*;
use presenter_core::bible::resolver::Step;
use presenter_core::bible::sermon::translation_short_code;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::HtmlMediaElement;

use super::sheet::Sheet;
use super::{nav, reader, scroll::ScrollPlan, ChapterPlace, Study};
use crate::api::study_audio::{load_audio_config, load_chapter_audio, AudioConfig, ChapterAudio};
use crate::state::session;
use crate::state::study::{StudyRoute, StudySheet};
use crate::state::study_audio::{
    chosen_voice, clock, parse_continue, parse_speed, parse_voices, percent, position_text,
    speed_label, start_of, step, ticks, unavailable, verse_at, voices_for, voices_text,
    KEY_CONTINUE, KEY_SPEED, KEY_VOICES, SPEEDS,
};

/// The reader's own scrolling pauses the follow for this long (mockup).
const FOLLOW_PAUSE_MS: f64 = 10_000.0;
/// Two silent MPEG-2 frames (48 ms): the clip that unlocks the element in a tap.
const UNLOCK_CLIP: &str = "data:audio/mpeg;base64,//NEwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA//NEwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// What the player holds.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Track {
    Off,
    Preparing(ChapterPlace),
    Ready(ChapterPlace, ChapterAudio),
    Failed(ChapterPlace, String),
}

impl Track {
    fn place(&self) -> Option<&ChapterPlace> {
        match self {
            Self::Off => None,
            Self::Preparing(place) | Self::Ready(place, _) | Self::Failed(place, _) => Some(place),
        }
    }
}

/// The page's player. `Copy` (signals only), a field of [`Study`].
#[derive(Clone, Copy)]
pub(super) struct Player {
    /// `None` until `GET /bible/study/audio` answered.
    config: RwSignal<Option<Result<AudioConfig, String>>>,
    track: RwSignal<Track>,
    playing: RwSignal<bool>,
    time: RwSignal<f64>,
    /// The verse being read, while a recording is loaded.
    verse: RwSignal<Option<u16>>,
    speed: RwSignal<f64>,
    keep_going: RwSignal<bool>,
    voices: RwSignal<BTreeMap<String, String>>,
    /// When the reader last touched or scrolled the text (ms, performance clock).
    touched: StoredValue<f64>,
    /// Bumped by every start: only the newest answer may land.
    ticket: StoredValue<u32>,
    /// Where to start once the file's length is known.
    seek_to: StoredValue<Option<f64>>,
    element: StoredValue<Option<HtmlMediaElement>, LocalStorage>,
}

impl Player {
    pub(super) fn new() -> Self {
        Self {
            config: RwSignal::new(None),
            track: RwSignal::new(Track::Off),
            playing: RwSignal::new(false),
            time: RwSignal::new(0.0),
            verse: RwSignal::new(None),
            speed: RwSignal::new(parse_speed(session::get_persistent(KEY_SPEED).as_deref())),
            keep_going: RwSignal::new(parse_continue(
                session::get_persistent(KEY_CONTINUE).as_deref(),
            )),
            voices: RwSignal::new(parse_voices(session::get_persistent(KEY_VOICES).as_deref())),
            touched: StoredValue::new(f64::NEG_INFINITY),
            ticket: StoredValue::new(0),
            seek_to: StoredValue::new(None),
            element: StoredValue::new_local(None),
        }
    }

    /// The player bar replaces the chapter bar while it is on.
    pub(super) fn is_on(self) -> bool {
        self.track.with(|track| *track != Track::Off)
    }
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

fn element(s: Study) -> Option<HtmlMediaElement> {
    s.audio.element.with_value(Clone::clone)
}

/// The translation's language (`sk`), from `/bible/translations`.
fn language_of(s: Study, code: &str) -> Option<String> {
    s.translations.with_untracked(|list| {
        list.iter()
            .find(|t| t.code == code)
            .map(|t| t.language.clone())
    })
}

/// The reader touched the text: the follow waits.
pub(super) fn touched(s: Study) {
    s.audio.touched.set_value(now_ms());
}

/// Why "Počúvať" cannot read the route's translation (`None` = it can).
pub(super) fn listen_blocked(s: Study) -> Option<String> {
    let code = s.translation()?;
    let language = s.translations.with(|list| {
        list.iter()
            .find(|t| t.code == code)
            .map(|t| t.language.clone())
    });
    s.audio
        .config
        .with(|config| unavailable(config.as_ref(), &code, language.as_deref()))
}

/// Once per page: the settings, the element and its listeners, the lock
/// screen's buttons, the keys, the follow.
pub(super) fn install(s: Study) {
    leptos::task::spawn_local(async move {
        let answer = load_audio_config()
            .await
            .map_err(|err| err.user_text("Čítanie nahlas"));
        s.audio.config.set(Some(answer));
    });
    if let Some(media) = create_element(s) {
        s.audio.element.set_value(Some(media));
    }
    install_media_session(s);
    install_keys(s);
    Effect::new(move |_| {
        if let Some(verse) = s.audio.verse.get() {
            follow(s, verse);
            update_lock_screen(s, verse);
        }
    });
}

fn listen<F: FnMut() + 'static>(target: &web_sys::EventTarget, event: &str, handler: F) {
    let closure = Closure::<dyn FnMut()>::new(handler);
    let _ = target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref());
    // The page mounts once per load: the element and its listeners live as long.
    closure.forget();
}

fn create_element(s: Study) -> Option<HtmlMediaElement> {
    let document = crate::utils::window::document();
    let audio: HtmlMediaElement = document.create_element("audio").ok()?.dyn_into().ok()?;
    let _ = audio.set_attribute("data-role", "study-audio");
    let _ = audio.set_attribute("preload", "auto");
    audio.set_hidden(true);
    if let Some(body) = document.body() {
        let _ = body.append_child(&audio);
    }
    let target: &web_sys::EventTarget = audio.as_ref();
    let media = audio.clone();
    listen(target, "loadedmetadata", move || {
        media.set_playback_rate(s.audio.speed.get_untracked());
        if let Some(at) = s.audio.seek_to.try_update_value(Option::take).flatten() {
            media.set_current_time(at);
            on_time(s, at);
        }
    });
    let media = audio.clone();
    listen(target, "timeupdate", move || {
        on_time(s, media.current_time())
    });
    listen(target, "play", move || s.audio.playing.set(true));
    listen(target, "pause", move || s.audio.playing.set(false));
    listen(target, "ended", move || on_ended(s));
    let media = audio.clone();
    listen(target, "error", move || {
        let ready = s
            .audio
            .track
            .with_untracked(|t| matches!(t, Track::Ready(..)));
        if ready && media.src() != UNLOCK_CLIP {
            if let Some(place) = s.audio.track.with_untracked(|t| t.place().cloned()) {
                s.audio.track.set(Track::Failed(
                    place,
                    "Nahrávku sa nepodarilo prehrať".to_string(),
                ));
            }
        }
    });
    Some(audio)
}

fn on_time(s: Study, time: f64) {
    s.audio.time.set(time);
    let verse = s.audio.track.with_untracked(|track| match track {
        Track::Ready(_, audio) => verse_at(&audio.verses, time),
        _ => None,
    });
    if s.audio.verse.get_untracked() != verse {
        s.audio.verse.set(verse);
    }
}

/// `play()` answers a promise that rejects when a newer load interrupts it (the
/// unlock clip, a quick ⏭): awaited here, so no unhandled rejection reaches
/// the console.
fn start_playing(media: &HtmlMediaElement) {
    if let Ok(promise) = media.play() {
        leptos::task::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        });
    }
}

/// The element may play after an await only once a tap played it (iOS).
fn unlock(media: &HtmlMediaElement) {
    if media.src().is_empty() {
        media.set_src(UNLOCK_CLIP);
        start_playing(&media);
    }
}

/// "▶ Počúvať" in the verse sheet: from the selection's first verse.
pub(super) fn listen_from_selection(s: Study) -> bool {
    let Some(place) = s.place() else {
        return false;
    };
    if listen_blocked(s).is_some() || !reader::chapter_settled_untracked(s) {
        return false;
    }
    let verse = s
        .route
        .with_untracked(|route| route.verses.map_or(1, |(start, _)| start));
    if let Some(media) = element(s) {
        unlock(&media);
    }
    nav::close_sheet(s);
    start(s, place, verse);
    true
}

/// Asks for the chapter's recording and plays it from `verse`.
fn start(s: Study, place: ChapterPlace, verse: u16) {
    let ticket = s.audio.ticket.try_update_value(|n| {
        *n = n.wrapping_add(1);
        *n
    });
    s.audio.track.set(Track::Preparing(place.clone()));
    s.audio.verse.set(None);
    s.audio.time.set(0.0);
    let voice = voice_for(s, &place.translation);
    leptos::task::spawn_local(async move {
        let answer = load_chapter_audio(
            &place.translation,
            &place.book,
            place.chapter,
            voice.as_deref(),
        )
        .await;
        if s.audio.ticket.try_get_value() != ticket {
            return;
        }
        match answer {
            Ok(audio) => play(s, place, audio, verse),
            Err(err) => s
                .audio
                .track
                .set(Track::Failed(place, err.user_text("Čítanie nahlas"))),
        }
    });
}

fn play(s: Study, place: ChapterPlace, audio: ChapterAudio, verse: u16) {
    let Some(media) = element(s) else {
        s.audio
            .track
            .set(Track::Failed(place, "Prehrávač tu nie je".to_string()));
        return;
    };
    let at = start_of(&audio.verses, verse);
    let url = audio.url.clone();
    s.audio.seek_to.set_value(Some(at));
    s.audio.track.set(Track::Ready(place, audio));
    on_time(s, at);
    media.set_src(&url);
    media.set_playback_rate(s.audio.speed.get_untracked());
    start_playing(&media);
}

fn voice_for(s: Study, translation: &str) -> Option<String> {
    let language = language_of(s, translation)?;
    s.audio.config.with_untracked(|config| match config {
        Some(Ok(config)) => s
            .audio
            .voices
            .with_untracked(|stored| chosen_voice(config, &language, stored, translation)),
        _ => None,
    })
}

/// The chapter ended: the next one, when the reader wants it and there is one.
fn on_ended(s: Study) {
    s.audio.playing.set(false);
    // The unlock clip's end is no chapter's end.
    let finished = s.audio.track.with_untracked(|track| match track {
        Track::Ready(place, _) => Some(place.clone()),
        _ => None,
    });
    let Some(place) = finished.filter(|_| s.audio.keep_going.get_untracked()) else {
        return;
    };
    let next = s.structures.with_untracked(|map| {
        map.get(&place.translation).and_then(|structure| {
            crate::state::study::step_chapter(structure, &place.book, place.chapter, Step::Next)
        })
    });
    let Some((book, chapter)) = next else {
        return;
    };
    let reading_it = s.place().as_ref() == Some(&place);
    if reading_it {
        nav::go(
            s,
            StudyRoute::reader(&place.translation, &book, chapter),
            ScrollPlan::Top,
        );
    }
    start(
        s,
        ChapterPlace {
            translation: place.translation,
            book,
            chapter,
        },
        1,
    );
}

fn toggle(s: Study) {
    let Some(media) = element(s) else {
        return;
    };
    if media.paused() {
        start_playing(&media);
    } else {
        let _ = media.pause();
    }
}

fn step_verse(s: Study, direction: i32) {
    let target = s.audio.track.with_untracked(|track| match track {
        Track::Ready(_, audio) => step(&audio.verses, s.audio.time.get_untracked(), direction),
        _ => None,
    });
    if let (Some(at), Some(media)) = (target, element(s)) {
        media.set_current_time(at);
        on_time(s, at);
    }
}

/// A tap on a verse while its chapter is being read jumps there.
pub(super) fn jump_to(s: Study, verse: u16) {
    let at = s.audio.track.with_untracked(|track| match track {
        Track::Ready(place, audio) if Some(place) == s.place().as_ref() => {
            Some(start_of(&audio.verses, verse))
        }
        _ => None,
    });
    if let (Some(at), Some(media)) = (at, element(s)) {
        media.set_current_time(at);
        on_time(s, at);
    }
}

fn close(s: Study) {
    s.audio.ticket.update_value(|n| *n = n.wrapping_add(1));
    if let Some(media) = element(s) {
        let _ = media.pause();
    }
    s.audio.track.set(Track::Off);
    s.audio.verse.set(None);
    if nav_sheet_is_listen(s) {
        nav::close_sheet(s);
    }
}

fn nav_sheet_is_listen(s: Study) -> bool {
    s.route.with_untracked(|route| route.sheet) == Some(StudySheet::Listen)
}

/// How a verse of the reader is marked: `now`, `done` or nothing.
pub(super) fn reading_mark(s: Study, verse: u16) -> Option<&'static str> {
    let same = s.audio.track.with(|track| match track {
        Track::Ready(place, _) => s.chapter.with(|chapter| match chapter {
            super::Chapter::Ready(shown, _) => shown == place,
            _ => false,
        }),
        _ => false,
    });
    if !same {
        return None;
    }
    let now = s.audio.verse.get()?;
    match verse.cmp(&now) {
        std::cmp::Ordering::Equal => Some("now"),
        std::cmp::Ordering::Less => Some("done"),
        std::cmp::Ordering::Greater => None,
    }
}

/// Keeps the verse being read on screen, unless the reader scrolled lately.
fn follow(s: Study, verse: u16) {
    if now_ms() - s.audio.touched.get_value() < FOLLOW_PAUSE_MS
        || reading_mark_untracked(s, verse).is_none()
    {
        return;
    }
    let Some(scroller) = s.scroller.get_untracked() else {
        return;
    };
    let selector = format!("[data-role=\"study-verse\"][data-verse=\"{verse}\"]");
    let Ok(Some(found)) = scroller.query_selector(&selector) else {
        return;
    };
    let frame = scroller.get_bounding_client_rect();
    let rect = found.get_bounding_client_rect();
    if rect.top() >= frame.top() && rect.bottom() <= frame.bottom() - 24.0 {
        return;
    }
    let options = web_sys::ScrollIntoViewOptions::new();
    options.set_block(web_sys::ScrollLogicalPosition::Center);
    options.set_behavior(web_sys::ScrollBehavior::Smooth);
    found.scroll_into_view_with_scroll_into_view_options(&options);
}

fn reading_mark_untracked(s: Study, verse: u16) -> Option<&'static str> {
    leptos::prelude::untrack(|| reading_mark(s, verse))
}

/// The lock screen's title and buttons (Media Session, where it exists: not
/// on iOS 12).
fn media_session() -> Option<JsValue> {
    let navigator = web_sys::window()?.navigator();
    let session = js_sys::Reflect::get(&navigator, &"mediaSession".into()).ok()?;
    (!session.is_undefined() && !session.is_null()).then_some(session)
}

fn install_media_session(s: Study) {
    let Some(session) = media_session() else {
        return;
    };
    let Some(set_handler) = js_sys::Reflect::get(&session, &"setActionHandler".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let actions: [(&str, Box<dyn Fn()>); 4] = [
        ("play", Box::new(move || toggle(s))),
        ("pause", Box::new(move || toggle(s))),
        ("previoustrack", Box::new(move || step_verse(s, -1))),
        ("nexttrack", Box::new(move || step_verse(s, 1))),
    ];
    for (name, action) in actions {
        let closure = Closure::<dyn Fn()>::new(action);
        // An action a browser does not know throws; the others still work.
        let _ = set_handler.call2(&session, &name.into(), closure.as_ref());
        closure.forget();
    }
}

fn update_lock_screen(s: Study, verse: u16) {
    let Some(session) = media_session() else {
        return;
    };
    let Some(place) = s.audio.track.with_untracked(|t| t.place().cloned()) else {
        return;
    };
    let book = s.chapter.with_untracked(|chapter| match chapter {
        super::Chapter::Ready(shown, text) if *shown == place => text.book.clone(),
        _ => place.book.clone(),
    });
    let init = js_sys::Object::new();
    let set = |key: &str, value: &str| {
        let _ = js_sys::Reflect::set(&init, &key.into(), &value.into());
    };
    set("title", &format!("{book} {}, verš {verse}", place.chapter));
    set("artist", "Presenter · štúdium");
    set("album", &translation_short_code(&place.translation));
    let Some(constructor) = web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &"MediaMetadata".into()).ok())
        .and_then(|c| c.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    if let Ok(metadata) = js_sys::Reflect::construct(&constructor, &js_sys::Array::of1(&init)) {
        let _ = js_sys::Reflect::set(&session, &"metadata".into(), &metadata);
    }
}

/// Space = pause, ← → = a verse back / on: only while a recording is loaded
/// and no field has the focus.
fn install_keys(s: Study) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let closure =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            let loaded = s
                .audio
                .track
                .with_untracked(|t| matches!(t, Track::Ready(..)));
            if !loaded || ev.ctrl_key() || ev.meta_key() || ev.alt_key() || typing() {
                return;
            }
            match ev.key().as_str() {
                " " => toggle(s),
                "ArrowLeft" => step_verse(s, -1),
                "ArrowRight" => step_verse(s, 1),
                _ => return,
            }
            ev.prevent_default();
        });
    let _ = window.add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref());
    closure.forget();
}

fn typing() -> bool {
    crate::utils::window::document()
        .active_element()
        .is_some_and(|el| {
            matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
                || el.get_attribute("contenteditable").is_some()
        })
}

fn open_settings(s: Study) {
    nav::open_sheet(s, nav::sheet_route(s, StudySheet::Listen));
}

/// The bar under the text while the player is on (mockup 2, desktop: one row).
#[component]
pub(super) fn PlayerBar(s: Study) -> impl IntoView {
    let p = s.audio;
    let state = move || {
        p.track.with(|track| match track {
            Track::Off => "off",
            Track::Preparing(_) => "preparing",
            Track::Ready(..) => "ready",
            Track::Failed(..) => "failed",
        })
    };
    let loaded = move || p.track.with(|t| matches!(t, Track::Ready(..)));
    let failure = move || {
        p.track.with(|track| match track {
            Track::Failed(_, message) => Some(message.clone()),
            _ => None,
        })
    };
    let position = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => position_text(&audio.verses, p.verse.get()),
            Track::Preparing(_) => "Pripravujem nahrávku…".to_string(),
            _ => String::new(),
        })
    };
    let times = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => {
                format!("{} / {}", clock(p.time.get()), clock(audio.duration))
            }
            _ => String::new(),
        })
    };
    let fill = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => {
                format!("width: {:.2}%", percent(p.time.get(), audio.duration))
            }
            _ => "width: 0%".to_string(),
        })
    };
    let marks = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => ticks(&audio.verses, audio.duration),
            _ => Vec::new(),
        })
    };
    let voice_label = move || {
        let wanted = p.track.with(|track| match track {
            Track::Ready(_, audio) => Some(audio.voice.clone()),
            _ => None,
        });
        let label = wanted.and_then(|name| {
            p.config.with(|config| match config {
                Some(Ok(config)) => config
                    .voices
                    .values()
                    .flatten()
                    .find(|voice| voice.name == name)
                    .map(|voice| voice.label.clone()),
                _ => None,
            })
        });
        format!("Hlas {}", label.unwrap_or_else(|| "…".to_string()))
    };
    let retry = move |_| {
        if let Some(place) = p.track.with_untracked(|t| t.place().cloned()) {
            start(s, place, p.verse.get_untracked().unwrap_or(1));
        }
    };
    view! {
        <div class="study-player" data-role="study-player" data-state=state>
            <div class="study-player__progress" aria-hidden="true">
                <i style=fill></i>
                {move || {
                    marks()
                        .into_iter()
                        .map(|at| view! { <b style=format!("left: {at:.2}%")></b> })
                        .collect_view()
                }}
            </div>
            <div class="study-player__meta">
                <span data-role="study-player-verse">{position}</span>
                <span data-role="study-player-time">{times}</span>
            </div>
            {move || {
                failure()
                    .map(|message| {
                        view! {
                            <p class="study-player__error" data-role="study-player-error" role="alert">
                                {message}
                            </p>
                        }
                    })
            }}
            <div class="study-player__controls">
                <button
                    type="button"
                    class="study-player__button"
                    data-role="study-player-prev"
                    aria-label="Verš späť"
                    disabled=move || !loaded()
                    on:click=move |_| step_verse(s, -1)
                >
                    "⏮"
                </button>
                <Show
                    when=move || failure().is_none()
                    fallback=move || {
                        view! {
                            <button
                                type="button"
                                class="study-player__button study-player__button--play"
                                data-role="study-player-retry"
                                on:click=retry
                            >
                                "↻"
                            </button>
                        }
                    }
                >
                    <button
                        type="button"
                        class="study-player__button study-player__button--play"
                        data-role="study-player-toggle"
                        aria-label=move || if p.playing.get() { "Pauza" } else { "Prehrať" }
                        data-playing=move || if p.playing.get() { "true" } else { "false" }
                        disabled=move || !loaded()
                        on:click=move |_| toggle(s)
                    >
                        {move || if p.playing.get() { "❚❚" } else { "▶" }}
                    </button>
                </Show>
                <button
                    type="button"
                    class="study-player__button"
                    data-role="study-player-next"
                    aria-label="Verš dopredu"
                    disabled=move || !loaded()
                    on:click=move |_| step_verse(s, 1)
                >
                    "⏭"
                </button>
                <span class="study-player__grow"></span>
                <button
                    type="button"
                    class="study-player__pill"
                    data-role="study-player-speed"
                    on:click=move |_| open_settings(s)
                >
                    {move || speed_label(p.speed.get())}
                </button>
                <button
                    type="button"
                    class="study-player__pill"
                    data-role="study-player-voice"
                    on:click=move |_| open_settings(s)
                >
                    {voice_label}
                </button>
                <button
                    type="button"
                    class="study-player__close"
                    data-role="study-player-close"
                    aria-label="Zavrieť prehrávač"
                    on:click=move |_| close(s)
                >
                    "✕"
                </button>
            </div>
        </div>
    }
}

fn set_speed(s: Study, speed: f64) {
    session::set_persistent(KEY_SPEED, &speed.to_string());
    s.audio.speed.set(speed);
    if let Some(media) = element(s) {
        media.set_playback_rate(speed);
    }
}

/// Another voice: stored for the translation, and the chapter asked again from
/// the verse being read.
fn set_voice(s: Study, translation: String, voice: String) {
    s.audio.voices.update(|stored| {
        stored.insert(translation.clone(), voice);
    });
    session::set_persistent(KEY_VOICES, &s.audio.voices.with_untracked(voices_text));
    let place = s.audio.track.with_untracked(|t| t.place().cloned());
    if let Some(place) = place.filter(|place| place.translation == translation) {
        let verse = s.audio.verse.get_untracked().unwrap_or(1);
        start(s, place, verse);
    }
}

/// `s=citanie`: speed, voice per translation, the next chapter (mockup 3).
#[component]
pub(super) fn ListenSheet(s: Study) -> impl IntoView {
    let p = s.audio;
    let translation = Memo::new(move |_| {
        p.track
            .with(|t| t.place().map(|place| place.translation.clone()))
            .or_else(|| s.translation())
            .unwrap_or_default()
    });
    let voices = move || {
        let code = translation.get();
        let language = s.translations.with(|list| {
            list.iter()
                .find(|t| t.code == code)
                .map(|t| t.language.clone())
        });
        p.config.with(|config| match (config, language) {
            (Some(Ok(config)), Some(language)) => voices_for(config, &language).to_vec(),
            _ => Vec::new(),
        })
    };
    let current = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => Some(audio.voice.clone()),
            _ => None,
        })
    };
    let title = Signal::derive(|| "Počúvanie".to_string());
    view! {
        <Sheet s=s role="study-listen-sheet" title=title modal=true>
            <div class="study-listen">
                <p class="study-listen__label">"Rýchlosť"</p>
                <div class="study-listen__row">
                    {SPEEDS
                        .into_iter()
                        .map(|speed| {
                            view! {
                                <button
                                    type="button"
                                    class="study-listen__choice"
                                    data-role="study-listen-speed"
                                    data-speed=speed.to_string()
                                    aria-pressed=move || {
                                        if (p.speed.get() - speed).abs() < 1e-9 { "true" } else { "false" }
                                    }
                                    on:click=move |_| set_speed(s, speed)
                                >
                                    {speed_label(speed)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="study-listen__label">
                    {move || format!("Hlas pre {}", translation_short_code(&translation.get()))}
                </p>
                <div class="study-listen__voices">
                    {move || {
                        voices()
                            .into_iter()
                            .map(|voice| {
                                let name = voice.name.clone();
                                let chosen = name.clone();
                                view! {
                                    <button
                                        type="button"
                                        class="study-listen__voice"
                                        data-role="study-listen-voice"
                                        data-voice=voice.name.clone()
                                        aria-pressed=move || {
                                            if current().as_deref() == Some(chosen.as_str()) { "true" } else { "false" }
                                        }
                                        on:click=move |_| set_voice(s, translation.get_untracked(), name.clone())
                                    >
                                        {voice.label}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                <label class="study-listen__toggle">
                    <input
                        type="checkbox"
                        data-role="study-listen-continue"
                        prop:checked=move || p.keep_going.get()
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            session::set_persistent(KEY_CONTINUE, if on { "1" } else { "0" });
                            p.keep_going.set(on);
                        }
                    />
                    <span>"Pokračovať ďalšou kapitolou"</span>
                </label>
                <p class="study-listen__note">
                    "Číta umelý hlas (prevod textu na reč). Nahrávka sa raz pripraví a ostáva v kostole na serveri."
                </p>
            </div>
        </Sheet>
    }
}
