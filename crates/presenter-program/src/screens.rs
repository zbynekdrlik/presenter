//! What the open pages are told when the picture changes: the displays, the
//! camera crew, the operators.

use std::sync::Arc;

use presenter_core::{is_api_stage_layout, LiveEvent, StageDisplayLayout};

use crate::memory;
use crate::shown::Shown;

#[cfg(test)]
mod tests;

/// Its pages show it whatever the layout of the displays is.
const CAMERA_CREW: &str = "camera-crew";

/// The messages that bring a page from the picture `last` to `next`, in the
/// order they are sent.
pub(crate) fn told(last: &Shown, next: &Shown) -> Vec<LiveEvent> {
    let mut told = Vec::new();
    if last.ticks != next.ticks {
        let overview = next.timers();
        told.push(LiveEvent::Timers { overview });
    }
    let layout = last.layout.code != next.layout.code;
    if layout {
        let code = next.layout.code.clone();
        told.push(LiveEvent::StageLayout { code });
    }
    let text_mode = last.text_mode != next.text_mode;
    if text_mode {
        let mode = next.text_mode;
        told.push(LiveEvent::StageTextMode { mode });
    }
    // The same slide chosen again is sent again: a page that missed it has it.
    let song = last.chosen != next.chosen || last.song != next.song;
    let mut picture = |layout: StageDisplayLayout| {
        let snapshot = next.in_layout(layout);
        told.push(LiveEvent::Stage { snapshot });
    };
    if let Some(crew) = memory::layout(CAMERA_CREW).filter(|_| song) {
        picture(crew);
    }
    // The layouts `api` show the other program's texts, the others the song.
    let anew = if is_api_stage_layout(&next.layout.code) {
        // Also the same texts sent again, like a slide chosen again.
        text_mode || !Arc::ptr_eq(&last.texts, &next.texts)
    } else {
        song
    };
    if layout || anew {
        picture(next.layout.clone());
    }
    if last.wall.changed_at != next.wall.changed_at {
        told.extend(verse(next));
    }
    if last.live != next.live {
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
