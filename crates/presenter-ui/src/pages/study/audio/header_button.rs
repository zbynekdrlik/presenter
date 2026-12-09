//! The 🎧 in the reader's header (approved mockup `study-audio-v1.html`,
//! frames 1–3 + tablet; owner bounce 09.12.2026: "nevidím žiadne tlačidlo
//! počúvať po otvorení study linku"): in sight as soon as a chapter opens, a
//! tap reads the chapter from verse 1, a tap while it reads pauses, again goes
//! on; `aria-pressed` (the mockup's `on`) while this chapter is prepared or
//! read. No button where the translation is never read (no key, the NLT, no
//! voice). A tap while ANOTHER chapter is read reads this one from verse 1,
//! like the verse sheet's Počúvať.

use leptos::prelude::*;

use super::super::{reader, Study};
use super::{language_of_tracked, listen_from, listenable_place, toggle, Track};
use crate::state::study_audio::{header_listen, HeaderListen};

/// Where the 🎧 stands now (tracked).
fn header_state(s: Study) -> HeaderListen {
    let Some(code) = s.translation() else {
        return HeaderListen::Waiting;
    };
    let language = language_of_tracked(s, &code);
    let settled = reader::chapter_settled(s);
    s.audio
        .config
        .with(|config| header_listen(config.as_ref(), &code, language.as_deref(), settled))
}

/// The player holds the chapter on screen: `Some(playing)`, `None` otherwise.
/// A recording still being prepared counts as playing (it starts by itself).
fn reading_here(s: Study) -> Option<bool> {
    let here = s.place()?;
    s.audio.track.with(|track| match track {
        Track::Preparing(place) if *place == here => Some(true),
        Track::Ready(place, _) if *place == here => Some(s.audio.playing.get()),
        _ => None,
    })
}

fn on_tap(s: Study) {
    if untrack(|| reading_here(s)).is_none() {
        if let Some(place) = listenable_place(s) {
            listen_from(s, place, 1);
        }
    } else {
        // A recording still being prepared starts by itself: `toggle` waits
        // for a loaded one, so a second tap never asks (or pays) again.
        toggle(s);
    }
}

/// Mounted ONCE with the page's header and never swapped in or out (a `Show`
/// around a component with its own memos panicked on a view change, see
/// `bible-study.md`): `hidden` off the reader or where nothing can be read.
#[component]
pub(in super::super) fn ListenHeaderButton(s: Study, away: Memo<bool>) -> impl IntoView {
    let state = Memo::new(move |_| header_state(s));
    let pressed = Memo::new(move |_| reading_here(s) == Some(true));
    view! {
        <button
            type="button"
            class="study-icon study-icon--listen"
            data-role="study-listen-header"
            aria-label="Počúvať"
            title="Počúvať kapitolu od začiatku"
            hidden=move || away.get() || state.get() == HeaderListen::Hidden
            aria-pressed=move || if pressed.get() { "true" } else { "false" }
            disabled=move || state.get() != HeaderListen::Ready
            on:click=move |_| on_tap(s)
        >
            <svg
                class="study-icon__svg"
                viewBox="0 0 24 24"
                width="22"
                height="22"
                aria-hidden="true"
            >
                <path
                    d="M4 15v-3a8 8 0 0 1 16 0v3"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2"
                    stroke-linecap="round"
                />
                <rect x="3" y="14" width="5" height="7" rx="2" fill="currentColor" />
                <rect x="16" y="14" width="5" height="7" rx="2" fill="currentColor" />
            </svg>
        </button>
    }
}
