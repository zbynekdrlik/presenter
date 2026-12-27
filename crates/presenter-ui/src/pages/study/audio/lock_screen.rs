//! The lock screen (Media Session, #1051): the chapter and verse as the title,
//! ▶ ❚❚ ⏮ ⏭ for a loaded recording. Not on iOS 12 (no Media Session there).

use leptos::prelude::*;
use presenter_core::bible::sermon::translation_short_code;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::super::{Chapter, Study};
use super::{element, is_loaded, play_now, step_verse};

/// A button of the lock screen, by its name in the Media Session API.
type Action = (&'static str, Box<dyn Fn()>);

/// The lock screen's title and buttons (Media Session, where it exists: not
/// on iOS 12).
pub(super) fn media_session() -> Option<JsValue> {
    let navigator = web_sys::window()?.navigator();
    let session = js_sys::Reflect::get(&navigator, &"mediaSession".into()).ok()?;
    (!session.is_undefined() && !session.is_null()).then_some(session)
}

pub(super) fn install_media_session(s: Study) {
    let Some(session) = media_session() else {
        return;
    };
    let Some(set_handler) = js_sys::Reflect::get(&session, &"setActionHandler".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    // Only a loaded recording answers the lock screen: after ✕ its ▶ must not
    // bring back a chapter with no player on screen.
    let actions: [Action; 4] = [
        (
            "play",
            Box::new(move || {
                if let (true, Some(media)) = (is_loaded(s), element(s)) {
                    play_now(s, &media);
                }
            }),
        ),
        (
            "pause",
            Box::new(move || {
                if let Some(media) = element(s) {
                    let _ = media.pause();
                }
            }),
        ),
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

pub(super) fn update_lock_screen(s: Study, verse: u16) {
    let Some(session) = media_session() else {
        return;
    };
    let Some(place) = s.audio.track.with_untracked(|t| t.place().cloned()) else {
        return;
    };
    let book = s.chapter.with_untracked(|chapter| match chapter {
        Chapter::Ready(shown, text) if *shown == place => text.book.clone(),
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
