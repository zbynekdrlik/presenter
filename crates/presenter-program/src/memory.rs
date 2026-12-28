//! What the program remembers. Its changes are in the files of what they are
//! about; none of them waits for anything.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use presenter_core::timer::TimerError;
use presenter_core::{
    StageDisplayLayout, StageTextMode, TimerCommand, TimerState, TimersOverview, TimersState,
    DEFAULT_STAGE_LAYOUT_CODE,
};
use uuid::Uuid;

use crate::kept::Kept;
use crate::playing::Reading;
use crate::shown::{Chosen, Shown, TextsOnStage};
use crate::song::{draw, OnStage, SongOnStage};
use crate::start::Start;
use crate::verse::Wall;

pub(crate) struct Memory {
    pub(crate) stage: OnStage,
    pub(crate) chosen: Option<Arc<Chosen>>,
    pub(crate) start: Start,
    pub(crate) reading: Arc<Reading>,
    pub(crate) layout: StageDisplayLayout,
    /// Those of another program.
    pub(crate) texts: Arc<TextsOnStage>,
    pub(crate) text_mode: StageTextMode,
    pub(crate) timers: TimersState,
    /// Another number when the timers are to be told.
    pub(crate) ticks: u64,
    pub(crate) wall: Wall,
    /// The service is broadcast: the pages of the crew show it.
    pub(crate) live: bool,
}

/// The built-in layout `code`.
pub(crate) fn layout(code: &str) -> Option<StageDisplayLayout> {
    let mut layouts = StageDisplayLayout::built_in().into_iter();
    layouts.find(|layout| layout.code == code)
}

impl Memory {
    pub(crate) fn new(now: DateTime<Utc>) -> Self {
        Self {
            stage: OnStage::default(),
            chosen: None,
            start: Start::default(),
            reading: Arc::default(),
            layout: layout(DEFAULT_STAGE_LAYOUT_CODE).unwrap_or_else(StageDisplayLayout::api),
            texts: Arc::default(),
            text_mode: StageTextMode::default(),
            timers: TimersState::default(now),
            ticks: 0,
            wall: Wall::new(),
            live: false,
        }
    }

    pub(crate) fn shown(&self, at: DateTime<Utc>) -> Shown {
        Shown {
            song: Arc::new(self.drawn()),
            chosen: self.chosen.clone(),
            layout: self.layout.clone(),
            texts: Arc::clone(&self.texts),
            text_mode: self.text_mode,
            timers: self.timers.clone(),
            ticks: self.ticks,
            verse: self.wall.verse.clone(),
            wall: self.wall.state(),
            live: self.live,
            at,
        }
    }

    fn drawn(&self) -> SongOnStage {
        if self.start.undecided {
            return SongOnStage {
                waits: true,
                ..SongOnStage::default()
            };
        }
        draw(&self.stage, &self.reading)
    }

    /// Somebody chose what is on now.
    pub(crate) fn chosen_now(&mut self, id: Uuid) {
        let song = self.drawn();
        self.chosen = Some(Arc::new(Chosen { id, song }));
    }

    /// The song that is on was read again: the last choice has the words of its
    /// slide as they are now. It stays the same choice, so nothing starts again.
    /// A slide that is gone leaves its words where they are, and after the broom
    /// there is none to correct.
    pub(crate) fn correct_chosen(&mut self) {
        let Some(chosen) = &mut self.chosen else {
            return;
        };
        let (Some(words), Some(now)) = (&chosen.song.current, self.stage.current()) else {
            return;
        };
        if *words != now {
            Arc::make_mut(chosen).song.current = Some(now);
        }
    }

    pub(crate) fn to_keep(&self) -> Kept {
        Kept {
            place: self.stage.place(),
            driver: self.start.driver,
            layout: self.layout.code.clone(),
            text_mode: self.text_mode,
            timers: self.timers.clone(),
            verse: self.wall.to_keep(),
        }
    }

    pub(crate) fn set_layout(&mut self, layout: StageDisplayLayout, marker: bool) {
        if self.layout.code == layout.code {
            return;
        }
        // A display on a wrong layout is looked up here by the time (#793).
        tracing::info!(
            target: "presenter::stage::layout",
            from = %self.layout.code,
            to = %layout.code,
            marker,
            "stage layout switched"
        );
        self.layout = layout;
    }

    pub(crate) fn set_text_mode(&mut self, mode: StageTextMode) {
        if self.text_mode == mode {
            return;
        }
        tracing::info!(
            target: "presenter::stage::text_mode",
            from = %self.text_mode,
            to = %mode,
            "stage text mode switched"
        );
        self.text_mode = mode;
    }

    /// # Errors
    /// The command cannot be done; the timers stay as they were.
    pub(crate) fn command_timers(
        &mut self,
        command: &TimerCommand,
        now: DateTime<Utc>,
    ) -> Result<TimersOverview, TimerError> {
        let mut timers = self.timers.clone();
        timers.apply_command(command, now)?;
        self.timers = timers;
        self.ticks += 1;
        Ok(self.timers.overview(now))
    }

    pub(crate) fn tick(&mut self, now: DateTime<Utc>) {
        if self.timers.countdown.state == TimerState::Running {
            self.timers.countdown.update_state(now);
        }
        self.ticks += 1;
    }
}
