//! The LED walls: Resolume writes the texts into its clips.

use std::time::Instant;

use presenter_core::format_countdown;
use presenter_program::{Chosen, Shown};
use tokio::sync::watch;

use crate::resolume::{BibleUpdate, ResolumeRegistry, StageUpdate, StageWords, TimerFrame};

/// Send the walls what they do not have yet, until the program is gone. They
/// have what is on when this begins.
///
/// A slide goes there when somebody chose it. A word corrected in it since is
/// only written: no clip starts, and what somebody took off stays off.
pub(crate) async fn follow(mut program: watch::Receiver<Shown>, walls: ResolumeRegistry) {
    let mut sent = program.borrow_and_update().clone();
    while program.changed().await.is_ok() {
        let shown = program.borrow_and_update().clone();
        match (&sent.chosen, &shown.chosen) {
            (Some(last), Some(now)) if last.id == now.id => {
                let now = words(now);
                if words(last) != now {
                    walls.correct_stage(now).await;
                }
            }
            (_, Some(now)) => walls.stage_update(slide(now)).await,
            (_, None) => {}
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

/// An empty text empties its clip.
fn words(chosen: &Chosen) -> StageWords {
    let texts = chosen.song.current.as_ref().map(|on| &on.texts);
    StageWords {
        main: texts.map_or_else(String::new, |texts| texts.main.clone()),
        translation: texts.map_or_else(String::new, |texts| texts.translation.clone()),
    }
}

/// Everything the clips show of a song.
fn slide(chosen: &Chosen) -> StageUpdate {
    let song = &chosen.song;
    let words = words(chosen);
    StageUpdate {
        current_main: Some(words.main),
        current_translation: Some(words.translation),
        song_name: Some(song.own_name()),
        band_name: Some(song.library_name.clone().unwrap_or_default()),
        enqueued_at: Some(Instant::now()),
        correlation_id: Some(chosen.id),
    }
}
