//! What the screens show now, complete: whoever draws a screen needs nothing
//! else.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use presenter_api::stage::Texts;
use presenter_core::bible::wall_tap::WallState;
use presenter_core::{
    is_api_stage_layout, StageDisplayLayout, StageDisplaySlide, StageDisplaySnapshot,
    StageTextMode, TimersOverview, TimersState,
};
use uuid::Uuid;

use crate::memory;
use crate::song::SongOnStage;
use crate::verse::Verse;

#[derive(Debug, Clone)]
pub struct Shown {
    pub song: Arc<SongOnStage>,
    /// The last choice, which is what the wall shows. `None` = nobody chose a
    /// slide, and none was on when the server started.
    pub chosen: Option<Arc<Chosen>>,
    /// The layout of the displays.
    pub layout: StageDisplayLayout,
    /// What another program (SongPlayer) shows in the layouts `api`.
    pub texts: Arc<TextsOnStage>,
    pub text_mode: StageTextMode,
    pub(crate) timers: TimersState,
    /// Another number every second and after a command to the timers.
    pub ticks: u64,
    pub verse: Option<Arc<Verse>>,
    /// The newest change of the verse and the tap that made it.
    pub wall: WallState,
    /// The service is broadcast.
    pub live: bool,
    /// When this was so; the timers are counted for this moment.
    pub at: DateTime<Utc>,
}

/// A slide somebody chose, also the same one again, or the broom.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    /// Another one for every choice.
    pub id: Uuid,
    /// The song as it was on then, with the words of the slide as they are now.
    /// A song start that waits is not in it.
    pub song: SongOnStage,
}

/// The texts of another program with the colours of its groups.
#[derive(Debug, Clone, Default)]
pub struct TextsOnStage {
    current: Option<StageDisplaySlide>,
    next: Option<StageDisplaySlide>,
    song: Option<String>,
    next_song: Option<String>,
}

impl TextsOnStage {
    /// `color` = that of a group.
    pub(crate) fn of(texts: Texts, color: impl Fn(&str) -> Option<String>) -> Self {
        let slide = |main: String, translation: String, group: String| {
            let empty = main.is_empty() && translation.is_empty() && group.is_empty();
            (!empty).then(|| StageDisplaySlide {
                main,
                translation,
                stage: String::new(),
                group_color: color(&group),
                group: said(group),
            })
        };
        Self {
            current: slide(
                texts.current_text,
                texts.current_translation,
                texts.current_group,
            ),
            next: slide(texts.next_text, texts.next_translation, texts.next_group),
            song: said(texts.current_song),
            next_song: said(texts.next_song),
        }
    }
}

fn said(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

impl Shown {
    #[must_use]
    pub fn timers(&self) -> TimersOverview {
        self.timers.overview(self.at)
    }

    /// The picture of the displays.
    #[must_use]
    pub fn on_the_displays(&self) -> StageDisplaySnapshot {
        self.in_layout(self.layout.clone())
    }

    /// The picture in the layout `code`, whatever the displays show; `None` =
    /// there is no such layout.
    #[must_use]
    pub fn picture(&self, code: &str) -> Option<StageDisplaySnapshot> {
        memory::layout(code).map(|layout| self.in_layout(layout))
    }

    pub(crate) fn in_layout(&self, layout: StageDisplayLayout) -> StageDisplaySnapshot {
        let api = is_api_stage_layout(&layout.code);
        let empty = StageDisplaySnapshot::empty(layout, self.at, self.timers());
        if api {
            let texts = self.texts.as_ref().clone();
            return StageDisplaySnapshot {
                song_name: texts.song,
                next_song_name: texts.next_song,
                current: texts.current,
                next: texts.next,
                text_mode: Some(self.text_mode),
                ..empty
            };
        }
        let song = self.song.as_ref().clone();
        let (current_slide_id, current) = song.current.map(|on| (on.id, on.texts)).unzip();
        let (next_slide_id, next) = song.next.map(|on| (on.id, on.texts)).unzip();
        let mut picture = StageDisplaySnapshot {
            presentation_id: song.presentation_id,
            presentation_name: song.presentation_name,
            library_name: song.library_name,
            song_name: song.name,
            song_number: song.number,
            next_song_name: song.next_name,
            current_slide_id,
            current,
            next_slide_id,
            next,
            current_position: song.position,
            total_slides: song.slides,
            upcoming_groups: song.upcoming_groups,
            song_start_pending: song.waits,
            ..empty
        };
        if let Some(playlist) = song.playlist {
            picture.playlist_id = Some(playlist.id);
            picture.playlist_name = Some(playlist.name);
            picture.playlist_entries = Some(playlist.entries);
            picture.active_entry_index = playlist.active_entry;
        }
        picture
    }
}
