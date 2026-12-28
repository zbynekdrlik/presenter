//! The start of a song from AbleSet (#1010): what the screens show while it is
//! undecided which song a note belongs to, what a change of the song does to
//! the stage, and why a late answer never overwrites the operator. WHEN a note
//! is decided is not decided here, but where the notes come in.
//!
//! The stage belongs to whoever showed the slide. A change of the song clears
//! only what AbleSet's notes showed, never the operator's.

use std::fmt;
use std::str::FromStr;

use presenter_core::{PresentationId, StageDisplayLayout, StageState};
use tokio::time::Instant;
use uuid::Uuid;

use crate::memory::Memory;
use crate::playing::STEADY;
use crate::song::OnStage;

#[cfg(test)]
mod tests;

const LOG: &str = "presenter::song_start";

/// Who put the current slide on the stage. The broom does not change it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum StageDriver {
    /// No owner was ever stored.
    #[default]
    Unknown,
    /// An AbleSet note, or a change of AbleSet's song that cleared the stage.
    AbleSet,
    /// The operator, the tablet, Companion or an AI tool.
    Manual,
}

impl fmt::Display for StageDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown",
            Self::AbleSet => "ableset",
            Self::Manual => "manual",
        })
    }
}

impl FromStr for StageDriver {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "ableset" => Ok(Self::AbleSet),
            "manual" => Ok(Self::Manual),
            _ => Err("not an owner of the stage"),
        }
    }
}

/// How often the operator had acted when a note arrived. A number that moved
/// since means that the operator's choice is newer than the note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoteStamp {
    /// Slides chosen, and the broom: an older note shows nothing.
    actions: u64,
    /// Layouts chosen, also the one that is on already: an older note shows its
    /// slide, but the slide does not switch the layout.
    layouts: u64,
}

/// What a note was resolved from.
#[derive(Debug, Clone)]
pub struct NoteOrigin {
    pub stamp: NoteStamp,
    /// AbleSet's id of the song the note was resolved to.
    pub song_id: Option<String>,
}

/// What became of a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteOutcome {
    Shown,
    /// The operator chose a slide after the note arrived.
    ManualNewer,
    /// AbleSet moved to another song before the slide was shown.
    SongMoved,
    /// Presenter has no slide for AbleSet's song.
    NoSong,
    /// It could not be shown (logged on its own).
    Failed,
}

/// AbleSet's song the stage was last settled for.
#[derive(Debug, Clone)]
struct SettledSong {
    id: String,
    /// The one Presenter had for it then.
    ours: Option<PresentationId>,
}

/// What a change of the song cleared. AbleSet can name another song for a
/// moment in the middle of one (A, B, A); then this comes back.
#[derive(Debug, Clone)]
struct ClearedSlide {
    /// AbleSet's id of the song the slide belongs to.
    song_id: String,
    at: Instant,
    stage: OnStage,
    /// What the stage was cleared to. Anything else there now = not back.
    cleared_to: StageState,
}

impl ClearedSlide {
    /// AbleSet names the slide's song again, soon enough for the song between
    /// to have been no real one, and nothing else changed the stage. A song
    /// named for [`STEADY`] is real, and coming back from it a new start.
    fn is_back(&self, song_id: &str, stage: &StageState, now: Instant) -> bool {
        self.song_id == song_id
            && now.saturating_duration_since(self.at) < STEADY
            && stage == &self.cleared_to
    }
}

#[derive(Debug, Default)]
pub(crate) struct Start {
    /// A song start waits for AbleSet: the screens show no song.
    pub(crate) undecided: bool,
    pub(crate) driver: StageDriver,
    by_hand: NoteStamp,
    /// Not moved on while a song start is undecided: what was left before the
    /// wait decides what the stage may show after it.
    settled: Option<SettledSong>,
    cleared: Option<ClearedSlide>,
}

/// The layout a slide switches to when it is shown (#515).
pub(crate) struct Marker(pub(crate) StageDisplayLayout);

impl Memory {
    /// By hand: it ends the wait of a song start, and every older note shows
    /// nothing any more.
    pub(crate) fn choose(&mut self, stage: OnStage, marker: Option<Marker>, chosen: Uuid) {
        self.start.by_hand.actions += 1;
        self.start.driver = StageDriver::Manual;
        self.put(stage, marker, chosen);
    }

    /// The slide of a note, unless the operator acted after the note, or
    /// AbleSet has moved to another song (`active`) than the note's.
    pub(crate) fn note(
        &mut self,
        stage: OnStage,
        marker: Option<Marker>,
        origin: &NoteOrigin,
        active: Option<&str>,
        chosen: Uuid,
    ) -> NoteOutcome {
        if self.start.by_hand.actions != origin.stamp.actions {
            return NoteOutcome::ManualNewer;
        }
        if active != origin.song_id.as_deref() {
            return NoteOutcome::SongMoved;
        }
        let marker = marker.filter(|marker| {
            let newer = self.start.by_hand.layouts != origin.stamp.layouts;
            if newer {
                let layout = marker.0.code.as_str();
                tracing::info!(target: LOG, layout, "a newer layout was chosen by hand");
            }
            !newer
        });
        // The changes of the song during a wait were not settled; this ends it.
        self.start.settled = origin.song_id.clone().map(|id| SettledSong {
            id,
            ours: stage.song_id(),
        });
        self.start.driver = StageDriver::AbleSet;
        self.put(stage, marker, chosen);
        NoteOutcome::Shown
    }

    fn put(&mut self, stage: OnStage, marker: Option<Marker>, chosen: Uuid) {
        self.start.undecided = false;
        self.start.cleared = None;
        self.stage = stage;
        self.chosen = Some(chosen);
        if let Some(Marker(layout)) = marker {
            self.set_layout(layout, true);
        }
    }

    /// The broom: like an empty slide of the song that is on (#566). It ends the
    /// wait of a song start and is newer than every note so far, but the stage
    /// keeps its owner.
    pub(crate) fn sweep(&mut self, chosen: Uuid, now: Instant) {
        self.start.by_hand.actions += 1;
        self.start.cleared = None;
        self.stage.slide = None;
        self.chosen = Some(chosen);
        if std::mem::take(&mut self.start.undecided) {
            self.settle(now);
        }
    }

    pub(crate) fn choose_layout(&mut self, layout: StageDisplayLayout) {
        self.start.by_hand.layouts += 1;
        self.set_layout(layout, false);
    }

    /// From here on the stage is the note's matter, so nothing cleared before
    /// comes back.
    pub(crate) fn note_arrived(&mut self) -> NoteStamp {
        self.start.cleared = None;
        self.start.by_hand
    }

    /// A song start waits for AbleSet: no song until it is decided. Not when the
    /// operator chose a slide after the note, and not over a slide AbleSet did
    /// not put there unless Presenter has AbleSet's song: otherwise the note may
    /// well show nothing.
    pub(crate) fn hold(&mut self, stamp: NoteStamp) {
        let wanted = self.reading.ours.is_some() || self.start.driver == StageDriver::AbleSet;
        if wanted && self.start.by_hand.actions == stamp.actions {
            self.start.undecided = true;
        }
    }

    /// The wait is over and no slide was shown for it: the stage is what it was,
    /// settled for the song AbleSet plays now.
    pub(crate) fn end_wait(&mut self, now: Instant) {
        if std::mem::take(&mut self.start.undecided) {
            self.settle(now);
        }
    }

    /// Bring the stage in line with AbleSet's song when it is another one: clear
    /// the slide the notes showed for the last one, or bring it back when the
    /// song between was named only for a moment. Never the operator's slide.
    /// With no stored owner the stage counts as AbleSet's only when it shows
    /// exactly the song AbleSet left.
    ///
    /// Cleared = the new song without a slide, or no song at all when Presenter
    /// does not have it.
    pub(crate) fn settle(&mut self, now: Instant) {
        let reading = std::sync::Arc::clone(&self.reading);
        let Some(song_id) = reading.now.song_id.as_deref() else {
            return; // AbleSet names no song: nothing to settle for.
        };
        let start = &mut self.start;
        let known = start.settled.as_ref().map(|settled| settled.id.as_str());
        if start.undecided || known == Some(song_id) {
            return; // The end of the wait settles it, or it is settled.
        }
        let left = start.settled.replace(SettledSong {
            id: song_id.to_string(),
            ours: reading.ours.as_ref().map(|song| song.id),
        });
        let place = self.stage.place();
        let back = |cleared: &mut ClearedSlide| cleared.is_back(song_id, &place, now);
        if let Some(cleared) = start.cleared.take_if(back) {
            self.bring_back(cleared, now);
            return;
        }

        let on_stage = self.stage.song_id();
        let ours = reading.ours.as_ref().map(|song| song.id);
        if on_stage.is_none() || on_stage == ours {
            return;
        }
        let left_song_is_on = left.as_ref().is_some_and(|left| left.ours == on_stage);
        let is_ablesets = match start.driver {
            StageDriver::AbleSet => true,
            StageDriver::Manual => false,
            StageDriver::Unknown => left_song_is_on,
        };
        if !is_ablesets {
            return;
        }
        let new = OnStage::without_a_slide(reading.ours.clone());
        let cleared_to = new.place();
        let old = std::mem::replace(&mut self.stage, new);
        // Several songs in a moment (A, B, C, A): A's slide is still the one to
        // bring back, from the moment it was cleared.
        start.cleared = match start.cleared.take() {
            Some(first) if old.slide.is_none() => Some(ClearedSlide {
                cleared_to,
                ..first
            }),
            _ => left
                .filter(|_| left_song_is_on && old.slide.is_some())
                .map(|left| ClearedSlide {
                    song_id: left.id,
                    at: now,
                    stage: old,
                    cleared_to,
                }),
        };
        start.driver = StageDriver::AbleSet;
        tracing::debug!(target: LOG, song_id, "stage cleared for the new AbleSet song");
    }

    /// AbleSet is back on the song of `cleared`: its slide again, unless it or
    /// the one after it was edited or deleted meanwhile.
    fn bring_back(&mut self, cleared: ClearedSlide, now: Instant) {
        let ours = self.reading.ours.clone();
        let same = ours.as_deref();
        let same = same.is_some_and(|song| cleared.stage.same_slides_in(song));
        self.stage = if same {
            OnStage {
                song: ours,
                ..cleared.stage
            }
        } else {
            OnStage::without_a_slide(ours)
        };
        let away = now.saturating_duration_since(cleared.at);
        let away_ms = u64::try_from(away.as_millis()).unwrap_or(u64::MAX);
        tracing::info!(target: LOG, restored = same, away_ms, "AbleSet named another song for a moment");
    }
}
