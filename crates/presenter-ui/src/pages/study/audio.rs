//! The Bible read aloud (#1051, mockup `docs/mockups/study-audio-v1.html`):
//! "▶ Počúvať" (last in the verse sheet) starts at the selected verse; the player
//! bar takes the chapter bar's place while it is on (⏮ verse, play / pause,
//! verse ⏭, speed, voice, ✕); the verse being read is marked and kept on
//! screen; the chapter's end goes on with the next one.
//!
//! ONE `<audio>` element per page and ONE file per chapter: iOS 12 keeps a
//! playing element going with the screen locked, but not a change of file.
//! The element is unlocked inside the tap itself (a silent clip), so the play
//! after the server's answer is allowed on iOS. The pure half (verse at a
//! time, steps, labels) is `state::study_audio`.

use presenter_api::study::audio::{
    Audio, ChapterAudio, PlaceAsk, ReadAloud, ReadAloudAsk, ReadAudio, Recording,
};
use std::collections::BTreeMap;

use leptos::prelude::*;
use presenter_core::bible::resolver::Step;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::HtmlMediaElement;

use super::{nav, reader, scroll::ScrollPlan, ChapterPlace, Study};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::global_keys::KeyFocus;
use crate::state::session;
use crate::state::study::{StudyRoute, StudySheet};
use crate::state::study_audio::{
    chosen_voice, parse_continue, parse_speed, parse_voices, position_text, slice_url, start_of,
    step, unavailable, verse_in_range, FileClock, KEY_CONTINUE, KEY_SPEED, KEY_VOICES,
};

mod fade;
mod listen_sheet;
mod lock_screen;
mod playlist;
pub(super) use listen_sheet::{listen_summary, ListenSheet};
use lock_screen::{install_media_session, media_session, update_lock_screen};
pub(super) use playlist::{
    plan_day, play_day, play_day_from_verse, reading_passage, reading_verse, stop_if_stale,
    Playlist,
};

/// A chapter still synthesising on the server is asked again this often.
const PREPARING_POLL_MS: u32 = 2_000;
/// … for at most this long (5 min), then the bar offers ↻.
const PREPARING_POLLS: u32 = 150;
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
    config: RwSignal<Option<Result<Audio, String>>>,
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
    /// The verse the last start asked for: Retry and a voice change read on
    /// from it while nothing is playing yet.
    asked: StoredValue<u16>,
    element: StoredValue<Option<HtmlMediaElement>, LocalStorage>,
    /// A reading-plan day being read, range by range (#1067).
    playlist: RwSignal<Option<Playlist>>,
    /// Where the file playing stands in its chapter's recording: a plan range
    /// is its own file, cut from the chapter (#1067) and led by its place (#1171).
    clock: StoredValue<FileClock>,
    /// The Web Audio gain of the plan ranges' fades (#1067), once routed.
    fade: StoredValue<Option<fade::Fade>, LocalStorage>,
    /// The playing range's fade out is scheduled.
    fade_armed: StoredValue<bool>,
    /// The recording of the day's next range, asked for while this one is read
    /// (`playlist::look_ahead`).
    ahead: StoredValue<Option<(ReadAloudAsk, ChapterAudio)>>,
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
            asked: StoredValue::new(1),
            element: StoredValue::new_local(None),
            playlist: RwSignal::new(None),
            clock: StoredValue::new(FileClock::default()),
            fade: StoredValue::new_local(None),
            fade_armed: StoredValue::new(false),
            ahead: StoredValue::new(None),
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

/// A tap that STARTS a reading is no reason to hold the follow.
fn untouch(s: Study) {
    s.audio.touched.set_value(f64::NEG_INFINITY);
}

/// Why "Počúvať" cannot read the route's translation (`None` = it can).
pub(super) fn listen_blocked(s: Study) -> Option<String> {
    let code = s.translation()?;
    if !reader::chapter_settled(s) {
        return Some("Načítavam kapitolu…".to_string());
    }
    translation_unavailable(s, &code)
}

/// The reader touched or scrolled the text lately: the follow waits.
pub(super) fn follow_paused(s: Study) -> bool {
    now_ms() - s.audio.touched.get_value() < FOLLOW_PAUSE_MS
}

/// Why a translation cannot be read aloud (`None` = it can): a plan day's
/// "▶ Počúvať deň" (#1067), which needs no chapter on screen.
pub(super) fn translation_unavailable(s: Study, code: &str) -> Option<String> {
    let language = s.translations.with(|list| {
        list.iter()
            .find(|t| t.code == code)
            .map(|t| t.language.clone())
    });
    s.audio
        .config
        .with(|config| unavailable(config.as_ref(), code, language.as_deref()))
}

fn load_config(s: Study) {
    leptos::task::spawn_local(async move {
        let answer = call(ReadAudio, (), ())
            .await
            .map_err(|err| err.told("Čítanie nahlas zlyhalo"));
        s.audio.config.set(Some(answer));
    });
}

/// The verse sheet opened: a settings read that failed is asked again.
pub(super) fn reload_config_if_failed(s: Study) {
    if s.audio.config.with_untracked(|c| matches!(c, Some(Err(_)))) {
        s.audio.config.set(None);
        load_config(s);
    }
}

/// Once per page: the settings, the element and its listeners, the lock
/// screen's buttons, the keys, the follow.
pub(super) fn install(s: Study) {
    load_config(s);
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
        // A new file reports 0 before `loadedmetadata` seeks it: the verse
        // asked for stays shown (and a plan range is not judged at 0).
        if s.audio.seek_to.get_value().is_none() {
            on_time(s, media.current_time());
        }
    });
    listen(target, "play", move || s.audio.playing.set(true));
    let media = audio.clone();
    listen(target, "playing", move || fade::on_playing(s, &media));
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

/// `time` = the playing FILE's clock; the verse is looked up at the chapter's.
fn on_time(s: Study, time: f64) {
    let ranged = s.audio.playlist.with_untracked(Option::is_some);
    if ranged {
        playlist::on_range_time(s, time);
    }
    let time = s.audio.clock.get_value().chapter_time(time);
    s.audio.time.set(time);
    let to = if ranged { playlist::range_end(s) } else { None };
    let verse = s.audio.track.with_untracked(|track| match track {
        Track::Ready(_, audio) => verse_in_range(&audio.verses, time, to),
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

/// Every play of a recording: a context the system suspended runs again
/// first (#1067: once a plan day routed the element through Web Audio, a
/// suspended context would play silence).
fn play_now(s: Study, media: &HtmlMediaElement) {
    fade::resume(s);
    start_playing(media);
}

/// The element may play after an await only once a tap played it (iOS).
fn unlock(media: &HtmlMediaElement) {
    if media.src().is_empty() {
        media.set_src(UNLOCK_CLIP);
        start_playing(media);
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
    // The chapter's own reading, not a plan day's ranges.
    s.audio.playlist.set(None);
    start(s, place, verse);
    true
}

/// Asks for the chapter's recording (and the place said before the range being
/// read, if it says one) and plays it from `verse`.
fn start(s: Study, place: ChapterPlace, verse: u16) {
    let ticket = s.audio.ticket.try_update_value(|n| {
        *n = n.wrapping_add(1);
        *n
    });
    s.audio.asked.set_value(verse);
    s.audio.track.set(Track::Preparing(place.clone()));
    s.audio.verse.set(None);
    s.audio.time.set(0.0);
    let ask = ask_for(s, &place, playlist::place_said(s, &place));
    if let Some(audio) = playlist::asked_ahead(s, &ask) {
        // No wait: a locked iPhone plays on only what starts at once.
        play(s, place, audio, verse);
        return;
    }
    leptos::task::spawn_local(async move {
        for _ in 0..PREPARING_POLLS {
            let answer = call(ReadAloud, (), ask.clone()).await;
            if s.audio.ticket.try_get_value() != ticket {
                return;
            }
            match answer {
                Ok(Recording::Ready(audio)) => return play(s, place, audio, verse),
                // #1067: still synthesising on the server — ask again soon.
                Ok(Recording::Preparing(_)) => {
                    gloo_timers::future::TimeoutFuture::new(PREPARING_POLL_MS).await;
                    if s.audio.ticket.try_get_value() != ticket {
                        return;
                    }
                }
                Err(err) => {
                    return s
                        .audio
                        .track
                        .set(Track::Failed(place, err.told("Čítanie nahlas zlyhalo")))
                }
            }
        }
        s.audio.track.set(Track::Failed(
            place,
            "Nahrávka sa nepripravila — skús znova".to_string(),
        ));
    });
}

fn ask_for(s: Study, place: &ChapterPlace, said: Option<PlaceAsk>) -> ReadAloudAsk {
    ReadAloudAsk {
        translation: place.translation.clone(),
        book_code: place.book.clone(),
        chapter: place.chapter,
        voice: voice_for(s, &place.translation),
        place: said,
    }
}

/// Reads on from the verse being read, or asked for: in another voice, or after
/// a failure.
fn read_on(s: Study, place: ChapterPlace) {
    let verse = s.audio.verse.get_untracked();
    let verse = verse.unwrap_or_else(|| s.audio.asked.get_value());
    playlist::read_on_from(s, &place, verse);
    start(s, place, verse);
}

fn play(s: Study, place: ChapterPlace, audio: ChapterAudio, verse: u16) {
    let Some(media) = element(s) else {
        s.audio
            .track
            .set(Track::Failed(place, "Prehrávač tu nie je".to_string()));
        return;
    };
    // A plan day on a range of this chapter: the range's own file.
    if let Some((from, to)) = playlist::range_for(s, &place) {
        s.audio.track.set(Track::Ready(place, audio.clone()));
        playlist::play_range(s, &audio, audio.place.as_ref(), from, to);
        return;
    }
    // #1067: from a verse, the server's cut from that verse to the chapter's
    // end (still ONE file to the end: the lock screen and `ended` → next
    // chapter as before), never a seek into the whole file.
    let (url, start) = from_verse(&audio, verse);
    s.audio.clock.set_value(FileClock { lead: 0.0, start });
    s.audio.seek_to.set_value(None);
    s.audio.track.set(Track::Ready(place, audio));
    on_time(s, 0.0);
    media.set_src(&url);
    media.set_playback_rate(s.audio.speed.get_untracked());
    play_now(s, &media);
}

/// The file that reads a chapter from `verse` to its end, and where it
/// starts in the chapter: the whole file from verse 1, else the server's cut.
fn from_verse(audio: &ChapterAudio, verse: u16) -> (String, f64) {
    let at = start_of(&audio.verses, verse);
    let first = audio.verses.iter().find(|v| v.verse >= verse);
    match (first, audio.verses.last()) {
        (Some(first), Some(last)) if at > 0.0 => {
            (slice_url(&audio.url, first.verse, last.verse, None), at)
        }
        _ => (audio.url.clone(), 0.0),
    }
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
    if playlist::on_ended(s) {
        return;
    }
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

fn is_loaded(s: Study) -> bool {
    s.audio
        .track
        .with_untracked(|track| matches!(track, Track::Ready(..)))
}

/// Whether there is a recording to hear, not only one asked for.
pub(super) fn is_heard(s: Study) -> bool {
    s.audio
        .track
        .with(|track| matches!(track, Track::Ready(..)))
}

pub(super) fn has_failed(s: Study) -> bool {
    s.audio
        .track
        .with(|track| matches!(track, Track::Failed(..)))
}

fn toggle(s: Study) {
    if !is_loaded(s) {
        return;
    }
    let Some(media) = element(s) else {
        return;
    };
    if media.paused() {
        play_now(s, &media);
    } else {
        let _ = media.pause();
    }
}

fn step_verse(s: Study, direction: i32) {
    let target = s.audio.track.with_untracked(|track| match track {
        Track::Ready(_, audio) => step(&audio.verses, s.audio.time.get_untracked(), direction),
        _ => None,
    });
    let Some(at) = target else {
        return;
    };
    let at_place = element(s).and_then(|media| {
        let clock = s.audio.clock.get_value();
        let time = clock.step_at_place(media.current_time(), direction)?;
        Some((media, time))
    });
    match at_place {
        Some((media, time)) => go_in_file(s, &media, time),
        None => seek_chapter(s, at),
    }
}

/// Goes to `time` of the file playing, at full gain again.
fn go_in_file(s: Study, media: &HtmlMediaElement, time: f64) {
    media.set_current_time(time);
    fade::full(s);
    on_time(s, time);
}

/// Goes to `at` (the chapter's clock) in the file playing: a seek when the
/// file holds it, else that verse read anew — a cut file starts inside its
/// chapter.
fn seek_chapter(s: Study, at: f64) {
    let Some(media) = element(s) else {
        return;
    };
    if let Some(time) = s.audio.clock.get_value().file_time(at) {
        go_in_file(s, &media, time);
        return;
    }
    let ready = s.audio.track.with_untracked(|track| match track {
        Track::Ready(place, audio) => Some((place.clone(), audio.clone())),
        _ => None,
    });
    if let Some((place, audio)) = ready {
        let verse = crate::state::study_audio::verse_at(&audio.verses, at).unwrap_or(1);
        s.audio.playlist.set(None);
        play(s, place, audio, verse);
    }
}

/// A tap on a verse of the reader while the player is on (owner 10.12.2026:
/// a tap on a verse = read from there): its chapter is read from that verse —
/// a seek when that chapter's whole recording is playing, else the chapter
/// from the verse (a plan day's range gives way to the reader's chapter).
pub(super) fn jump_to(s: Study, verse: u16) {
    let Some(place) = s.place() else {
        return;
    };
    let (on, loaded) = s.audio.track.with_untracked(|track| match track {
        Track::Off => (false, None),
        Track::Ready(held, audio) if *held == place => (true, Some(audio.clone())),
        _ => (true, None),
    });
    if !on {
        return;
    }
    let ranged = s.audio.playlist.with_untracked(Option::is_some);
    match (loaded, element(s)) {
        (Some(audio), Some(media)) if !ranged => {
            seek_chapter(s, start_of(&audio.verses, verse));
            play_now(s, &media);
        }
        (Some(audio), Some(_)) => {
            s.audio.playlist.set(None);
            play(s, place, audio, verse);
        }
        _ => {
            s.audio.playlist.set(None);
            start(s, place, verse);
        }
    }
}

fn close(s: Study) {
    s.audio.ticket.update_value(|n| *n = n.wrapping_add(1));
    if let Some(media) = element(s) {
        let _ = media.pause();
    }
    s.audio.track.set(Track::Off);
    s.audio.verse.set(None);
    s.audio.playlist.set(None);
    if let Some(session) = media_session() {
        let _ = js_sys::Reflect::set(&session, &"metadata".into(), &JsValue::NULL);
        let _ = js_sys::Reflect::set(&session, &"playbackState".into(), &"none".into());
    }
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

/// Space = pause, ← → = a verse back / on: only while a recording is loaded,
/// no sheet is open and no field has the focus (Space on a focused button is
/// the button's).
fn install_keys(s: Study) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let closure =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            let sheet_open = s.route.with_untracked(|route| route.sheet.is_some());
            if !is_loaded(s)
                || sheet_open
                || ev.ctrl_key()
                || ev.meta_key()
                || ev.alt_key()
                || typing()
            {
                return;
            }
            let key = ev.key();
            // Space on a focused button is the button's (the global-keys rule).
            if key == " " && crate::utils::keyboard::focus_kind() == KeyFocus::Button {
                return;
            }
            match key.as_str() {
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

/// What the bar names (owner 10.12.2026: the passage + the verse): the
/// recording's book in its translation's own name and the chapter.
fn place_label(s: Study, place: &ChapterPlace) -> String {
    let key = crate::state::study::chapter_key(&place.translation, &place.book, place.chapter);
    let book = s
        .cache
        .try_update_value(|cache| cache.get(&key).map(|text| text.book.clone()))
        .flatten()
        .filter(|name| !name.is_empty())
        .or_else(|| {
            s.chapter.with_untracked(|shown| match shown {
                super::Chapter::Ready(held, text) if held == place => Some(text.book.clone()),
                _ => None,
            })
        })
        .or_else(|| {
            s.structures.with_untracked(|map| {
                Some(map.get(&place.translation)?.book(&place.book)?.name.clone())
            })
        })
        .unwrap_or_else(|| place.book.clone());
    format!("{book} {}", place.chapter)
}

/// The bar under the text while the player is on (#1067, owner 10.12.2026:
/// only ▶/❚❚, what is read and ✕ — one row that fits a 360 px phone).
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
    let place = move || {
        let range = p.playlist.with(|list| {
            let list = list.as_ref()?;
            list.items.get(list.index).map(|item| (item.from, item.to))
        });
        p.track
            .with(|track| track.place().cloned())
            .map(|place| match range {
                Some((from, to)) if from == to => format!("{}:{from}", place_label(s, &place)),
                Some((from, to)) => format!("{}:{from}-{to}", place_label(s, &place)),
                None => place_label(s, &place),
            })
            .unwrap_or_default()
    };
    let position = move || {
        p.track.with(|track| match track {
            Track::Ready(_, audio) => position_text(&audio.verses, p.verse.get()),
            Track::Preparing(_) => "Pripravujem čítanie…".to_string(),
            _ => String::new(),
        })
    };
    let retry = move |_| {
        if let Some(place) = p.track.with_untracked(|t| t.place().cloned()) {
            read_on(s, place);
        }
    };
    view! {
        <div class="study-player" data-role="study-player" data-state=state>
            <Show
                when=move || failure().is_none()
                fallback=move || {
                    view! {
                        <button
                            type="button"
                            class="ws-button ws-main study-player__play"
                            data-role="study-player-retry"
                            aria-label="Skúsiť znova"
                            on:click=retry
                        >
                            {icon(icon::AGAIN)}
                        </button>
                    }
                }
            >
                <button
                    type="button"
                    class="ws-button ws-main study-player__play"
                    data-role="study-player-toggle"
                    aria-label=move || if p.playing.get() { "Pauza" } else { "Prehrať" }
                    data-playing=move || if p.playing.get() { "true" } else { "false" }
                    disabled=move || !loaded()
                    on:click=move |_| toggle(s)
                >
                    {move || icon(if p.playing.get() { icon::PAUSE } else { icon::PLAY })}
                </button>
            </Show>
            <div class="study-player__what">
                <span class="study-player__place" data-role="study-player-place">{place}</span>
                <span class="study-player__verse" data-role="study-player-verse">{position}</span>
            </div>
            <button
                type="button"
                class="ws-button ws-icon"
                data-role="study-player-close"
                aria-label="Zavrieť prehrávač"
                on:click=move |_| close(s)
            >
                {icon(icon::CROSS)}
            </button>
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
        </div>
    }
}
