//! The verse on the wall, and the order of its changes (#1009): a tap that was
//! on its way too long, or that is older than what somebody else showed since,
//! changes nothing.

use std::sync::Arc;

use chrono::NaiveDate;
use presenter_api::bible::wall::ShownVerse;
use presenter_core::bible::wall_order::{TapVerdict, WallOrder};
use presenter_core::bible::wall_tap::{TapAnswer, TapSource, WallState, WallTap};
use presenter_core::{BibleBroadcast, BibleSlideOutput};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use crate::memory::Memory;
use crate::today::Today;

#[cfg(test)]
mod tests;

/// A verse on the wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verse {
    /// Its texts, the same on every output.
    pub slide: BibleSlideOutput,
    /// The passage they are from, for who asks for it and not for the texts.
    pub broadcast: BibleBroadcast,
    /// The preacher's own cut of the passage. It is not among today's verses: a
    /// preview of the passage would lose the cut, and the sermon has its row.
    pub cut: bool,
}

impl Verse {
    /// The passage under the name its translation uses. `None` = a book nobody
    /// knows. Buttons and the AI name only the book, so its code comes from that.
    #[must_use]
    pub fn passage(&self) -> Option<ShownVerse> {
        let passage = &self.broadcast.passage;
        let reference = &passage.reference;
        let book = reference.canonical_book()?;
        Some(ShownVerse {
            label: reference.to_human_readable(),
            book: reference.book.clone(),
            book_code: book.code.to_string(),
            book_number: book.number,
            chapter: reference.chapter,
            verse_start: reference.verse_start,
            verse_end: reference.verse_end,
            translation_code: passage.translation.code.clone(),
        })
    }
}

/// The verse for the next start of the server on the same day. On another day
/// the wall shows something else.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptVerse {
    pub(crate) day: NaiveDate,
    pub(crate) verse: Verse,
}

/// What became of a tap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tapped {
    /// It changed the wall.
    Now(TapAnswer),
    /// It changed nothing: a second try of one that is on already, or it came
    /// too late.
    Not(TapAnswer),
}

pub(crate) struct Wall {
    pub(crate) verse: Option<Arc<Verse>>,
    /// When the wall was changed last: the day of the verse that is on.
    day: Option<NaiveDate>,
    order: WallOrder,
    /// The start of the clock the order is kept in. Nobody can set it.
    started: Instant,
    today: Today,
}

impl Wall {
    /// Every start of the program has another id, so nothing sent to an earlier
    /// one applies here.
    pub(crate) fn new() -> Self {
        Self {
            verse: None,
            day: None,
            order: WallOrder::new(Uuid::new_v4().to_string()),
            started: Instant::now(),
            today: Today::default(),
        }
    }

    pub(crate) fn state(&self) -> WallState {
        self.order.state(self.now_ms())
    }

    pub(crate) fn verses_of(&self, today: NaiveDate) -> Vec<ShownVerse> {
        self.today.read(today)
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn put(&mut self, verse: Option<Verse>, tap: Option<TapSource>, today: NaiveDate) {
        self.hold(verse, today);
        self.order.record(tap, self.now_ms());
    }

    fn hold(&mut self, verse: Option<Verse>, day: NaiveDate) {
        let passage = verse.as_ref().filter(|verse| !verse.cut);
        if let Some(passage) = passage.and_then(Verse::passage) {
            self.today.record(day, passage);
        }
        self.verse = verse.map(Arc::new);
        self.day = Some(day);
    }

    pub(crate) fn to_keep(&self) -> Option<KeptVerse> {
        let verse = self.verse.as_deref()?.clone();
        self.day.map(|day| KeptVerse { day, verse })
    }

    /// The verse that was on when the server stopped. The wall has it already,
    /// so this is no change of it: the first tap has nothing to be older than.
    pub(crate) fn bring_back(&mut self, kept: KeptVerse) {
        self.hold(Some(kept.verse), kept.day);
    }
}

impl Memory {
    /// Whatever was on the wall is replaced; `None` = the verse goes off.
    pub(crate) fn show_verse(&mut self, verse: Option<Verse>, today: NaiveDate) {
        self.wall.put(verse, None, today);
    }

    /// The same for a tap, only when it is the newest.
    pub(crate) fn tap_verse(
        &mut self,
        verse: Option<Verse>,
        tap: &WallTap,
        today: NaiveDate,
    ) -> Tapped {
        match self.wall.order.judge(tap, self.wall.now_ms()) {
            TapVerdict::Apply => {
                self.wall.put(verse, Some(tap.source()), today);
                Tapped::Now(self.wall.order.applied(tap, self.wall.now_ms()))
            }
            TapVerdict::Answer(answer) => Tapped::Not(answer),
        }
    }

    pub(crate) fn set_live(&mut self, live: bool) {
        self.live = live;
    }
}
