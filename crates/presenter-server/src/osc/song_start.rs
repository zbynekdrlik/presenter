//! WHEN a first-slide note is decided (#1010). Pure: times and AbleSet reads
//! in, a decision out; the listener (`handler.rs`) does the rest.
//!
//! A first-slide note (index 0) while AbleSet still names the same song is
//! either a restart of it or the start of another song whose change is late.
//! Nothing tells the two apart at that moment, so the note waits. AbleSet's
//! delay is not documented: the times below bound it, they do not prove it.

use std::time::Duration;

use tokio::time::Instant;

use crate::ableset::SongObservation;
use crate::state::song_start::LATE_CHANGE_WINDOW;

/// How long AbleSet must keep naming the same song before the note counts as
/// a restart of it. Also how young a song change before the note must be to
/// count as THIS note's song: one that stands longer may be only parked there
/// while another song is started (29.11, 10:02:31: parked on 077, 085 played).
///
/// 1.5 s: in the 17 221 notes of 16.–29.11 no text slide came sooner than
/// 2.4 s after a first slide (and no next song sooner than 2 s), so the wait
/// delays the singers' name at most, never a text.
pub(super) const SETTLE: Duration = Duration::from_millis(1500);

/// The longest wait after the last first-slide note, for an AbleSet that
/// answers slowly (a request times out after 2 s).
pub(super) const MAX_WAIT: Duration = Duration::from_millis(2500);

/// Notes kept during a wait; a real song sends a handful.
const MAX_WAITING_NOTES: usize = 64;

#[derive(Debug, Clone, Copy)]
pub(super) struct Note {
    pub(super) velocity: u8,
    pub(super) index: usize,
    pub(super) received: Instant,
    /// `AppState::manual_stage_actions` when it arrived.
    pub(super) manual_actions: u64,
}

/// A song start that waits for AbleSet, with every note since it, in order.
#[derive(Debug)]
pub(super) struct Waiting {
    /// The last first-slide note.
    started: Instant,
    /// First-slide notes in this wait. With more than one, the first song
    /// change may belong to the first note, so no change decides at once.
    starts: u32,
    notes: Vec<Note>,
}

/// A start that was decided without any sign of a change: the song AbleSet
/// named all along. A late change corrects it.
#[derive(Debug)]
struct Assumed {
    note: Note,
    song_id: Option<String>,
    prefix: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    /// AbleSet changed the song around the note.
    SongChanged,
    /// AbleSet kept naming the same song.
    SameSong,
    /// AbleSet did not answer in time: the last known song.
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    /// Look again at this time at the latest, and after every AbleSet read.
    WaitUntil(Instant),
    Decide(Reason),
}

#[derive(Debug)]
pub(super) struct Correction {
    pub(super) note: Note,
    pub(super) from: String,
}

#[derive(Debug, Default)]
pub(super) struct SongStart {
    waiting: Option<Waiting>,
    assumed: Option<Assumed>,
    /// `song_since` of the song the last shown note belongs to: that song has
    /// started, its change decides no further first-slide note.
    started_since: Option<Instant>,
}

impl SongStart {
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// An AbleSet read can still change something.
    pub(super) fn watches_ableset(&self) -> bool {
        self.waiting.is_some() || self.assumed.is_some()
    }

    /// The last note of the wait, for the duplicate check.
    pub(super) fn last_waiting(&self) -> Option<&Note> {
        self.waiting.as_ref().and_then(|w| w.notes.last())
    }

    /// Add a note to the wait; a first-slide note starts one.
    pub(super) fn push(&mut self, note: Note) {
        if note.index == 0 {
            self.assumed = None;
        }
        let waiting = self.waiting.get_or_insert_with(|| Waiting {
            started: note.received,
            starts: 0,
            notes: Vec::new(),
        });
        if note.index == 0 {
            waiting.started = note.received;
            waiting.starts = waiting.starts.saturating_add(1);
        }
        if waiting.notes.len() >= MAX_WAITING_NOTES {
            waiting.notes.remove(0);
        }
        waiting.notes.push(note);
    }

    /// AbleSet changed the song just before the (only) first-slide note and
    /// nothing of that song was shown yet: one fresh read decides the note,
    /// so the stage (already cleared for the new song) need not change first.
    pub(super) fn follows_a_change(&self, observation: &SongObservation) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| {
            waiting.starts == 1
                && observation.song.is_some()
                && observation
                    .song_since
                    .is_some_and(|since| since + SETTLE >= waiting.started)
                && observation.song_since != self.started_since
        })
    }

    /// Decide the waiting start. `None` = nothing waits.
    pub(super) fn decide(&self, observation: &SongObservation, now: Instant) -> Option<Decision> {
        let waiting = self.waiting.as_ref()?;
        let decide = |reason| Some(Decision::Decide(reason));
        if observation.read_since(waiting.started) && self.follows_a_change(observation) {
            return decide(Reason::SongChanged);
        }
        let deadline = waiting.started + MAX_WAIT;
        let steady_from = match observation.song_since {
            Some(since) if waiting.starts > 1 => since.max(waiting.started),
            _ => waiting.started,
        };
        let settled = (steady_from + SETTLE).min(deadline);
        if observation.read_since(settled) {
            return decide(Reason::SameSong);
        }
        if now >= deadline || (now >= settled && !observation.ok) {
            return decide(Reason::Unconfirmed);
        }
        let next = if now < settled { settled } else { deadline };
        Some(Decision::WaitUntil(next))
    }

    /// The notes of the wait, which ends here.
    pub(super) fn take_waiting(&mut self) -> Vec<Note> {
        self.waiting.take().map(|w| w.notes).unwrap_or_default()
    }

    /// Put the notes back: AbleSet moved to another song before they were
    /// shown, so the start is undecided again.
    pub(super) fn restore(&mut self, notes: Vec<Note>) {
        for note in notes {
            self.push(note);
        }
    }

    /// A note of the song of `observation` was shown.
    pub(super) fn shown(&mut self, observation: &SongObservation) {
        self.started_since = observation.song_since;
    }

    /// A later slide was shown: replaying it for another song could put
    /// lyrics of a song that does not play on the walls, so a late change
    /// only clears the stage.
    pub(super) fn forget_assumed(&mut self) {
        self.assumed = None;
    }

    /// The notes of a decided start were shown for the song of `observation`.
    pub(super) fn decided(
        &mut self,
        reason: Reason,
        notes: &[Note],
        observation: &SongObservation,
    ) {
        let only_first_slide = notes.iter().all(|note| note.index == 0);
        self.assumed = match notes.last() {
            Some(note) if only_first_slide && reason != Reason::SongChanged => Some(Assumed {
                note: *note,
                song_id: observation.song_id.clone(),
                prefix: observation.prefix().to_string(),
            }),
            _ => None,
        };
    }

    /// The first-slide note that a late song change resolves again.
    pub(super) fn take_correction(
        &mut self,
        observation: &SongObservation,
        now: Instant,
    ) -> Option<Correction> {
        let assumed = self.assumed.as_ref()?;
        if now > assumed.note.received + LATE_CHANGE_WINDOW {
            self.assumed = None;
            return None;
        }
        let changed = observation.song.is_some() && observation.song_id != assumed.song_id;
        if !changed {
            return None;
        }
        self.assumed.take().map(|assumed| Correction {
            note: assumed.note,
            from: assumed.prefix,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::AbleSetSongSnapshot;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    fn note(index: usize, received: Instant) -> Note {
        Note {
            velocity: index as u8 + 1,
            index,
            received,
            manual_actions: 0,
        }
    }

    /// A read asked at `asked` that names `id`, active since `since`.
    fn read(id: &str, since: Option<Instant>, asked: Instant, ok: bool) -> SongObservation {
        let song = AbleSetSongSnapshot::new(format!("{id} Song"), id.to_string(), None, None);
        SongObservation {
            enabled: true,
            ok,
            requested_at: Some(asked),
            song_id: Some(id.to_string()),
            song: Some(song),
            song_since: since,
            ..SongObservation::default()
        }
    }

    /// The rig's clock starts an hour in, so "long ago" has room.
    fn base() -> Instant {
        Instant::now() + Duration::from_secs(3600)
    }

    fn started(t0: Instant) -> SongStart {
        let mut start = SongStart::default();
        start.push(note(0, t0));
        start
    }

    #[tokio::test]
    async fn a_read_from_before_the_note_decides_nothing() {
        let t0 = base();
        let start = started(t0);
        let stale = read("a", None, t0 - Duration::from_millis(1), true);
        let decision = start.decide(&stale, at(t0, 30));
        assert_eq!(decision, Some(Decision::WaitUntil(at(t0, 1500))));
    }

    #[tokio::test]
    async fn a_change_after_the_note_decides_at_once() {
        let t0 = base();
        let start = started(t0);
        let changed = read("b", Some(at(t0, 640)), at(t0, 600), true);
        assert_eq!(
            start.decide(&changed, at(t0, 640)),
            Some(Decision::Decide(Reason::SongChanged))
        );
    }

    #[tokio::test]
    async fn a_fresh_change_before_the_note_needs_one_read_after_it() {
        let t0 = base();
        let start = started(t0);
        let since = Some(t0 - Duration::from_millis(1400));
        let before = read("b", since, t0 - Duration::from_millis(50), true);
        assert!(start.follows_a_change(&before));
        assert!(matches!(
            start.decide(&before, at(t0, 1)),
            Some(Decision::WaitUntil(_))
        ));
        let after = read("b", since, at(t0, 1), true);
        assert_eq!(
            start.decide(&after, at(t0, 30)),
            Some(Decision::Decide(Reason::SongChanged))
        );
    }

    #[tokio::test]
    async fn a_song_parked_longer_or_already_started_must_settle() {
        let t0 = base();
        let parked = Some(t0 - Duration::from_millis(1501));
        let fresh = Some(t0 - Duration::from_millis(300));
        for (since, already_started) in [(parked, None), (fresh, fresh), (None, None)] {
            let mut start = started(t0);
            start.started_since = already_started;
            let early = read("b", since, at(t0, 900), true);
            assert_eq!(
                start.decide(&early, at(t0, 930)),
                Some(Decision::WaitUntil(at(t0, 1500)))
            );
            // After the wait, only a read asked after it counts.
            assert_eq!(
                start.decide(&early, at(t0, 1510)),
                Some(Decision::WaitUntil(at(t0, 2500)))
            );
            let late = read("b", since, at(t0, 1505), true);
            assert_eq!(
                start.decide(&late, at(t0, 1540)),
                Some(Decision::Decide(Reason::SameSong))
            );
        }
    }

    #[tokio::test]
    async fn without_answers_the_last_known_song_is_used_in_the_end() {
        let t0 = base();
        let start = started(t0);
        let failed = read("a", None, at(t0, 10), false);
        assert!(matches!(
            start.decide(&failed, at(t0, 1499)),
            Some(Decision::WaitUntil(_))
        ));
        assert_eq!(
            start.decide(&failed, at(t0, 1500)),
            Some(Decision::Decide(Reason::Unconfirmed))
        );
        let silent = read("a", None, t0 - Duration::from_millis(20), true);
        assert!(matches!(
            start.decide(&silent, at(t0, 2499)),
            Some(Decision::WaitUntil(_))
        ));
        assert_eq!(
            start.decide(&silent, at(t0, 2500)),
            Some(Decision::Decide(Reason::Unconfirmed))
        );
    }

    #[tokio::test]
    async fn with_two_starts_the_song_must_be_steady_after_its_change() {
        let t0 = base();
        let mut start = started(t0);
        start.push(note(0, at(t0, 250)));
        let first_change = read("b", Some(at(t0, 400)), at(t0, 380), true);
        assert_eq!(
            start.decide(&first_change, at(t0, 400)),
            Some(Decision::WaitUntil(at(t0, 1900)))
        );
        let second_change = read("c", Some(at(t0, 650)), at(t0, 2155), true);
        assert_eq!(
            start.decide(&second_change, at(t0, 2180)),
            Some(Decision::Decide(Reason::SameSong))
        );
    }

    #[tokio::test]
    async fn the_notes_of_a_wait_keep_their_order_and_are_bounded() {
        let t0 = base();
        let mut start = started(t0);
        start.push(note(1, at(t0, 100)));
        start.push(note(2, at(t0, 200)));
        let indexes: Vec<_> = start.take_waiting().iter().map(|n| n.index).collect();
        assert_eq!(indexes, [0, 1, 2]);
        assert!(!start.is_waiting());

        for index in 0..200 {
            start.push(note(index, at(t0, index as u64)));
        }
        let kept = start.take_waiting();
        assert_eq!(kept.len(), MAX_WAITING_NOTES);
        assert_eq!(kept.last().map(|n| n.index), Some(199));
    }

    #[tokio::test]
    async fn only_an_assumed_first_slide_is_corrected_and_only_for_a_while() {
        let t0 = base();
        let first = [note(0, t0)];
        let text = [note(0, t0), note(1, at(t0, 300))];
        let same = read("a", None, at(t0, 1000), true);
        let other = read("b", Some(at(t0, 1500)), at(t0, 1490), true);
        let cases: [(Reason, &[Note], u64, bool); 5] = [
            (Reason::SameSong, &first, 1500, true),
            (Reason::Unconfirmed, &first, 3999, true),
            (Reason::SameSong, &first, 4001, false),
            (Reason::SongChanged, &first, 1500, false),
            (Reason::SameSong, &text, 1500, false),
        ];
        for (reason, notes, now, corrected) in cases {
            let mut start = SongStart::default();
            start.decided(reason, notes, &same);
            assert!(start.take_correction(&same, at(t0, 1100)).is_none());
            let correction = start.take_correction(&other, at(t0, now));
            assert_eq!(correction.is_some(), corrected, "{reason:?} at {now} ms");
            assert_eq!(
                correction.map(|c| c.from).unwrap_or_default(),
                if corrected { "a" } else { "" }
            );
            // Once at most.
            assert!(start.take_correction(&other, at(t0, now)).is_none());
        }
    }

    #[tokio::test]
    async fn a_new_start_replaces_the_assumed_one() {
        let t0 = base();
        let mut start = SongStart::default();
        let same = read("a", None, at(t0, 1000), true);
        start.decided(Reason::SameSong, &[note(0, t0)], &same);
        start.push(note(0, at(t0, 1400)));
        let other = read("b", Some(at(t0, 1500)), at(t0, 1490), true);
        assert!(start.take_correction(&other, at(t0, 1500)).is_none());
        assert!(start.is_waiting());
    }
}
