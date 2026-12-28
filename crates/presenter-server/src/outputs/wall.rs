//! The LED walls: Resolume writes the texts into its clips.

use std::time::Instant;

use presenter_core::format_countdown;
use presenter_program::{Chosen, Shown};
use tokio::sync::watch;

use crate::resolume::{BibleUpdate, ResolumeRegistry, StageUpdate, TimerFrame};

/// Send the walls what they do not have yet, until the program is gone.
///
/// A slide goes there when somebody chose it. A word corrected in the slide that
/// is on is on the displays at once, on a wall only when the slide is chosen
/// again.
pub(crate) async fn follow(mut program: watch::Receiver<Shown>, walls: ResolumeRegistry) {
    let mut sent = program.borrow_and_update().clone();
    while program.changed().await.is_ok() {
        let shown = program.borrow_and_update().clone();
        let chosen = shown.chosen.as_ref();
        if let Some(chosen) = chosen.filter(|chosen| sent.chosen.as_ref() != Some(*chosen)) {
            walls.stage_update(slide(chosen)).await;
        }
        if shown.wall.changed_at != sent.wall.changed_at {
            let verse = shown.verse.as_ref().map(|verse| verse.slide.clone());
            walls
                .bible_update(BibleUpdate::from_slide_output(verse))
                .await;
        }
        if shown.ticks != sent.ticks {
            let left = shown.timers().countdown_to_start.seconds_remaining;
            walls
                .timer_update(TimerFrame::new(format_countdown(left)))
                .await;
        }
        sent = shown;
    }
}

/// Everything the clips show of a song: an empty text empties its clip.
fn slide(chosen: &Chosen) -> StageUpdate {
    let song = &chosen.song;
    let texts = song.current.as_ref().map(|on| &on.texts);
    StageUpdate {
        current_main: Some(texts.map_or_else(String::new, |texts| texts.main.clone())),
        current_translation: Some(texts.map_or_else(String::new, |on| on.translation.clone())),
        song_name: Some(song.own_name()),
        band_name: Some(song.library_name.clone().unwrap_or_default()),
        enqueued_at: Some(Instant::now()),
        correlation_id: Some(chosen.id),
    }
}
