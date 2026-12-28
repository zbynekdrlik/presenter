//! What an open page is told when the picture changes: a display, the camera
//! crew, an operator.

use std::sync::Arc;

use presenter_core::{is_api_stage_layout, LiveEvent, StageDisplayLayout};

use crate::memory;
use crate::shown::Shown;

#[cfg(test)]
mod tests;

/// Its pages show it whatever the layout of the displays is.
const CAMERA_CREW: &str = "camera-crew";

/// The messages that bring a page from the picture `last` to `next`, in the
/// order they are sent; `None` = the page has no picture yet, so it gets all of
/// it.
#[must_use]
pub fn told(last: Option<&Shown>, next: &Shown) -> Vec<LiveEvent> {
    // A page without a picture differs in everything.
    let differs = |differs: fn(&Shown, &Shown) -> bool| last.is_none_or(|last| differs(last, next));
    let mut told = Vec::new();
    if differs(|last, next| last.ticks != next.ticks) {
        let overview = next.timers();
        told.push(LiveEvent::Timers { overview });
    }
    let layout = differs(|last, next| last.layout.code != next.layout.code);
    if layout {
        let code = next.layout.code.clone();
        told.push(LiveEvent::StageLayout { code });
    }
    let text_mode = differs(|last, next| last.text_mode != next.text_mode);
    if text_mode {
        let mode = next.text_mode;
        told.push(LiveEvent::StageTextMode { mode });
    }
    // The same slide chosen again is sent again: a page that missed it has it.
    let choice = |shown: &Shown| shown.chosen.as_ref().map(|chosen| chosen.id);
    let anew = last.is_none_or(|last| choice(last) != choice(next));
    let song = anew || differs(|last, next| last.song != next.song);
    let mut picture = |layout: StageDisplayLayout| {
        let snapshot = next.in_layout(layout);
        told.push(LiveEvent::Stage { snapshot });
    };
    if let Some(crew) = memory::layout(CAMERA_CREW).filter(|_| song) {
        picture(crew);
    }
    // The layouts `api` show the other program's texts, the others the song.
    let picture_differs = if is_api_stage_layout(&next.layout.code) {
        // Also the same texts sent again, like a slide chosen again.
        text_mode || differs(|last, next| !Arc::ptr_eq(&last.texts, &next.texts))
    } else {
        song
    };
    if layout || picture_differs {
        picture(next.layout.clone());
    }
    if differs(|last, next| last.wall.changed_at != next.wall.changed_at) {
        told.extend(verse(next));
    }
    if differs(|last, next| last.live != next.live) {
        let enabled = next.live;
        told.push(LiveEvent::BroadcastLive { enabled });
    }
    told
}

/// The time of the change comes last: the tablet orders its taps by it (#1009).
fn verse(next: &Shown) -> Vec<LiveEvent> {
    let mut told = match next.verse.as_deref() {
        Some(verse) => vec![
            LiveEvent::Bible {
                broadcast: verse.broadcast.clone(),
            },
            LiveEvent::BibleSlide {
                output: verse.slide.clone(),
            },
        ],
        None => vec![LiveEvent::BibleCleared],
    };
    let wall = next.wall.clone();
    told.push(LiveEvent::BibleWall { wall });
    told
}
