//! What ← / → send on Piesne, moved out of `pages/operator.rs` unchanged.

/// What the arrows need to know about the stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageSlide<'a> {
    /// A song start waits for AbleSet: which song plays is not known.
    Undecided,
    /// No slide: cleared, swept, or nothing was shown yet.
    Empty,
    /// This slide, of whatever song.
    Shown(&'a str),
}

/// The index of the slide an arrow sends, `None` = the arrow does nothing.
/// `may_start`: the operator opened the song to start it.
pub fn arrow_target(
    forward: bool,
    open_song_slides: &[String],
    stage: StageSlide<'_>,
    may_start: bool,
) -> Option<usize> {
    let _ = may_start;
    let count = open_song_slides.len();
    let shown = match stage {
        StageSlide::Undecided | StageSlide::Empty => return (count > 0).then_some(0),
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
                let target = arrow_target(forward, &slides(), StageSlide::Shown(shown), may_start);
                assert_eq!(target, expected, "{shown} forward={forward}");
            }
        }
    }

    #[test]
    fn with_another_song_on_the_stage_an_arrow_starts_the_open_one() {
        for forward in [true, false] {
            let target = arrow_target(forward, &slides(), StageSlide::Shown("b4"), false);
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
            let target = arrow_target(forward, &slides(), StageSlide::Empty, may_start);
            assert_eq!(target, expected, "forward={forward} may_start={may_start}");
        }
    }

    #[test]
    fn while_a_song_start_is_undecided_the_arrows_do_nothing() {
        for forward in [true, false] {
            for may_start in [true, false] {
                let stage = StageSlide::Undecided;
                assert_eq!(arrow_target(forward, &slides(), stage, may_start), None);
            }
        }
    }

    #[test]
    fn an_empty_song_sends_nothing() {
        for stage in [StageSlide::Empty, StageSlide::Shown("b4")] {
            assert_eq!(arrow_target(true, &[], stage, true), None);
        }
    }
}
