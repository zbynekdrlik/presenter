//! What ← / → send on Piesne (#1010).
//!
//! The arrows step through the open song from the slide on the stage. With no
//! slide of that song there, → also STARTS a song: open it, press →. That is
//! a wanted use. But the stage can lose its slide without the operator (an
//! AbleSet song change, a song start that waits for AbleSet) or by the broom,
//! and Follow can open a song without them. The next → then meant "the next
//! line", and sending slide 0 put the wrong text on the walls. So from an
//! empty stage → starts only a song the operator opened and has not started
//! yet, and ← starts nothing.

use presenter_core::StageDisplaySnapshot;

/// The song ← / → may start from an empty stage: the one the operator opened
/// last, until the stage shows it or Follow opens another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongToStart(Option<String>);

impl SongToStart {
    /// The operator opened `song` (a list or playlist click, a search result)
    /// while the stage showed a slide of `on_stage`.
    pub fn opened(&mut self, song: &str, on_stage: Option<&str>) {
        self.0 = (on_stage != Some(song)).then(|| song.to_string());
    }

    /// The stage shows a slide of `song`: it has started.
    pub fn on_stage(&mut self, song: &str) {
        if self.0.as_deref() == Some(song) {
            self.0 = None;
        }
    }

    /// Follow opened a song, not the operator.
    pub fn followed(&mut self) {
        self.0 = None;
    }

    pub fn may_start(&self, song: &str) -> bool {
        self.0.as_deref() == Some(song)
    }
}

/// What the arrows need to know about the stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageSlide {
    /// A song start waits for AbleSet: which song plays is not known.
    Undecided,
    /// No slide: cleared, swept, or nothing was shown yet.
    Empty,
    /// This slide, of whatever song.
    Shown(String),
}

impl StageSlide {
    pub fn of(snapshot: Option<&StageDisplaySnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self::Empty;
        };
        if snapshot.song_start_pending {
            return Self::Undecided;
        }
        snapshot
            .current_slide_id
            .map_or(Self::Empty, |id| Self::Shown(id.to_string()))
    }
}

/// The index of the slide an arrow sends, `None` = the arrow does nothing.
/// `may_start`: [`SongToStart::may_start`] of the open song.
pub fn arrow_target(
    forward: bool,
    open_song_slides: &[String],
    stage: &StageSlide,
    may_start: bool,
) -> Option<usize> {
    let count = open_song_slides.len();
    let shown = match stage {
        StageSlide::Undecided => return None,
        StageSlide::Empty => return (forward && may_start && count > 0).then_some(0),
        StageSlide::Shown(id) => id,
    };
    match open_song_slides.iter().position(|slide| slide == shown) {
        Some(index) if forward => (index + 1 < count).then_some(index + 1),
        Some(index) => index.checked_sub(1),
        // Another song is on the stage: the operator has the next one open.
        None => (count > 0).then_some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slides() -> Vec<String> {
        ["a0", "a1", "a2"].map(String::from).to_vec()
    }

    #[test]
    fn the_arrows_step_inside_the_open_song_and_stop_at_its_ends() {
        let cases = [
            (true, "a0", Some(1)),
            (true, "a1", Some(2)),
            (true, "a2", None),
            (false, "a2", Some(1)),
            (false, "a1", Some(0)),
            (false, "a0", None),
        ];
        for (forward, shown, expected) in cases {
            for may_start in [true, false] {
                let target = arrow_target(
                    forward,
                    &slides(),
                    &StageSlide::Shown(shown.to_string()),
                    may_start,
                );
                assert_eq!(target, expected, "{shown} forward={forward}");
            }
        }
    }

    #[test]
    fn with_another_song_on_the_stage_an_arrow_starts_the_open_one() {
        for forward in [true, false] {
            let target = arrow_target(
                forward,
                &slides(),
                &StageSlide::Shown("b4".to_string()),
                false,
            );
            assert_eq!(target, Some(0));
        }
    }

    #[test]
    fn on_an_empty_stage_only_right_starts_and_only_a_song_opened_to_start() {
        let cases = [
            (true, true, Some(0)),
            (true, false, None),
            (false, true, None),
            (false, false, None),
        ];
        for (forward, may_start, expected) in cases {
            let target = arrow_target(forward, &slides(), &StageSlide::Empty, may_start);
            assert_eq!(target, expected, "forward={forward} may_start={may_start}");
        }
    }

    #[test]
    fn while_a_song_start_is_undecided_the_arrows_do_nothing() {
        for forward in [true, false] {
            for may_start in [true, false] {
                let stage = StageSlide::Undecided;
                assert_eq!(arrow_target(forward, &slides(), &stage, may_start), None);
            }
        }
    }

    #[test]
    fn an_empty_song_sends_nothing() {
        for stage in [StageSlide::Empty, StageSlide::Shown("b4".to_string())] {
            assert_eq!(arrow_target(true, &[], &stage, true), None);
        }
    }

    #[test]
    fn a_song_is_to_start_from_its_opening_until_the_stage_shows_it() {
        let mut song = SongToStart::default();
        assert!(!song.may_start("a"), "a song of the last session");
        song.opened("a", Some("b"));
        assert!(song.may_start("a"));
        assert!(!song.may_start("b"));
        song.on_stage("b");
        assert!(song.may_start("a"), "another song moved on the stage");
        song.on_stage("a");
        assert!(!song.may_start("a"), "cleared after it started");
        song.opened("a", None);
        assert!(song.may_start("a"), "opened again on an empty stage");
    }

    #[test]
    fn opening_the_song_on_the_stage_is_no_start() {
        let mut song = SongToStart::default();
        song.opened("a", Some("a"));
        assert!(!song.may_start("a"));
    }

    /// The operator opened `a`, Follow went to `b`, later back to `a`: the
    /// song on the screen is Follow's choice now.
    #[test]
    fn a_follow_open_ends_the_operators_choice() {
        let mut song = SongToStart::default();
        song.opened("a", None);
        song.followed();
        assert!(!song.may_start("a"));
    }
}
