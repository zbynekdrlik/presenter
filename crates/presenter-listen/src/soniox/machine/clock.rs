//! When the sound was heard (#1163). A session ms is a place in the sound that
//! was SENT, and silence is not sent: after the first pause it says nothing
//! about the clock. Here each stretch of sound sent without a gap keeps the
//! moment its first frame arrived.

use super::*;

/// Frames arrive a little early or late. A stretch ends only when its next frame
/// is this far from where the stretch would have it.
const JITTER: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy)]
struct Stretch {
    start_ms: u64,
    heard: Instant,
}

impl Stretch {
    fn at(&self, ms: u64) -> Instant {
        self.heard + Duration::from_millis(ms.saturating_sub(self.start_ms))
    }
}

/// The stretches a word may still come from, oldest first.
#[derive(Debug, Default)]
pub(super) struct SoundClock(VecDeque<Stretch>);

impl SoundClock {
    /// A frame that starts at `start_ms` was heard from `heard` on.
    pub(super) fn sent(&mut self, start_ms: u64, heard: Instant) {
        let goes_on = self.0.back().is_some_and(|stretch| {
            let expected = stretch.at(start_ms);
            let late = heard.saturating_duration_since(expected);
            let early = expected.saturating_duration_since(heard);
            late.max(early) < JITTER
        });
        if !goes_on {
            self.0.push_back(Stretch { start_ms, heard });
        }
    }

    /// When the sound at `ms` was heard; `None` before any was sent.
    pub(super) fn heard(&self, ms: u64) -> Option<Instant> {
        let stretch = self.0.iter().rev().find(|one| one.start_ms <= ms);
        stretch.or(self.0.front()).map(|stretch| stretch.at(ms))
    }

    /// Every word before `ms` has come.
    pub(super) fn forget_before(&mut self, ms: u64) {
        while self.0.get(1).is_some_and(|next| next.start_ms <= ms) {
            self.0.pop_front();
        }
    }

    #[cfg(test)]
    pub(super) fn stretches(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: u64 = 100;

    /// Frames in a row from session ms `from`, heard from `at` on.
    fn sent(clock: &mut SoundClock, from: u64, at: Instant, frames: u64) {
        for i in 0..frames {
            clock.sent(from + i * FRAME, at + Duration::from_millis(i * FRAME));
        }
    }

    #[test]
    fn a_gap_starts_a_new_stretch_and_a_late_frame_does_not() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut clock = SoundClock::default();
        assert_eq!(clock.heard(0), None);
        sent(&mut clock, 0, at(0), 20);
        clock.sent(2_000, at(2_200));
        assert_eq!(clock.stretches(), 1, "200 ms late");
        sent(&mut clock, 2_100, at(9_000), 20);
        assert_eq!(clock.stretches(), 2);
        assert_eq!(clock.heard(500), Some(at(500)));
        assert_eq!(clock.heard(2_050), Some(at(2_050)));
        assert_eq!(clock.heard(2_600), Some(at(9_500)));

        clock.forget_before(2_099);
        assert_eq!(clock.stretches(), 2, "a word may still come from the first");
        clock.forget_before(2_100);
        assert_eq!(clock.stretches(), 1);
        clock.forget_before(99_999);
        assert_eq!(clock.heard(2_600), Some(at(9_500)), "the last one stays");
    }
}
