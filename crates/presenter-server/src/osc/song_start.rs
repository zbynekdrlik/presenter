//! WHEN a first-slide note is decided (#1010), and how long the notes of a song
//! can still turn out to belong to another one (#1095). Pure: times and AbleSet
//! reads in, a decision out; the listener (`handler.rs`) does the rest.
//!
//! A first-slide note (index 0) while AbleSet still names the same song is
//! either a restart of it or the start of another song whose change is late.
//! Nothing tells the two apart at that moment, so the note waits a moment.
//!
//! Once it is shown, the song is confirmed by a later read that names it again.
//! Until then AbleSet may still say that another song plays, also minutes later
//! after an outage; then the last note is shown for that song.

use std::time::Duration;

use tokio::time::Instant;

use crate::ableset::{ReadPace, SongObservation, SONG_PLAYS, STEADY};
use crate::state::song_start::NoteStamp;

/// How long AbleSet must keep naming the same song before the note counts as
/// a restart of it.
///
/// Measured at SNV, 16.–19.12: in 24 of 24 song starts a read asked 4–16 ms
/// after the first note already named the new song, so AbleSet itself is not
/// late, and 0.4 s is a wide margin. A song reported later than that corrects
/// the note ([`Unconfirmed`]).
pub(super) const SETTLE: Duration = Duration::from_millis(400);

/// How young a song change before the note must be to count as THIS note's
/// song. AbleSet's change normally comes a moment before the note, but one
/// that stands longer may be only parked there while another song is started
/// (29.11, 10:02:31: parked on 077, 085 played). Not [`SETTLE`]: a change that
/// is too old costs only the wait, one that counts wrongly shows a wrong song.
const CHANGE_BEFORE_NOTE: Duration = Duration::from_millis(1500);

/// How long after a first-slide note AbleSet may still report that another
/// song began with it, although it named the old one again meanwhile. Only
/// while no later slide came: a song that was confirmed and has gone on is not
/// replayed for the next one.
const LATE_REPORT: Duration = Duration::from_secs(4);

/// How long a correction that failed is tried again.
const RETRY: Duration = Duration::from_secs(4);

/// The longest wait after the LAST first-slide note, for an AbleSet that
/// answers slowly (one that sends nothing for 2 s has failed).
pub(super) const MAX_WAIT: Duration = Duration::from_millis(2500);

/// The longest wait after the FIRST one, however many follow: two that overlap
/// still get a whole [`SETTLE`] each and a slow read. Also the limit while the
/// body of an answer is on its way (2.5 s at SNV on a bad day). At either limit
/// the latest song AbleSet named is used, which is the last known one when no
/// read since the last first-slide note succeeded; a late change corrects it.
pub(super) const MAX_TOTAL: Duration = Duration::from_secs(4);

/// Notes kept during a wait; a real song sends a handful.
const MAX_WAITING_NOTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Note {
    pub(super) velocity: u8,
    pub(super) index: usize,
    pub(super) received: Instant,
    /// What the operator had done when it arrived.
    pub(super) stamp: NoteStamp,
}

/// A song start that waits for AbleSet, with every note since it, in order.
#[derive(Debug)]
pub(super) struct Waiting {
    /// The first first-slide note.
    first: Instant,
    /// The last first-slide note.
    started: Instant,
    /// First-slide notes in this wait. With more than one, the first song
    /// change may belong to the first note, so no change decides at once.
    starts: u32,
    notes: Vec<Note>,
}

/// The notes since the last first-slide note, while AbleSet may still say that
/// they belong to another song than the one they were shown for. That song
/// began with the first-slide note, so its last note is the slide it is on.
///
/// A song that did not begin with one is never kept: a change found late then
/// says nothing about which slide is on, and only clears the stage.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unconfirmed {
    /// When the first-slide note came.
    first: Instant,
    /// The last note since, the first-slide note itself included.
    last: Note,
    /// The highest slide index of them.
    highest: usize,
    /// Another slide came after the first one.
    went_on: bool,
    /// The song they were shown for (or would have been); a change away from
    /// it is the late one.
    song_id: Option<String>,
    /// That song, for the log.
    prefix: String,
    /// AbleSet has named it again since the first-slide note. Only a late
    /// report can still change it ([`LATE_REPORT`]).
    named_again: bool,
    /// A correction failed; not tried again after this.
    retry_until: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    /// AbleSet changed the song around the note.
    SongChanged,
    /// AbleSet kept naming the same song.
    SameSong,
    /// The longest wait is over and AbleSet's song has not been steady for
    /// [`SETTLE`]: the one it names now.
    Unsettled,
    /// AbleSet did not answer in time: the last known song.
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    /// Look again at this time at the latest, and after every AbleSet read.
    WaitUntil(Instant),
    Decide(Reason),
}

/// The last note of a song that turned out to be another one. How showing it
/// ends goes back through one of the `correction_*` methods, or it is dropped.
#[derive(Debug)]
pub(super) struct Correction(Unconfirmed);

impl Correction {
    pub(super) fn note(&self) -> &Note {
        &self.0.last
    }

    /// The song it was shown for.
    pub(super) fn from(&self) -> &str {
        &self.0.prefix
    }

    /// The notes can be those of a song with that many slides. If not, they
    /// were played for another one, which ended before AbleSet could name it.
    pub(super) fn fits(&self, slides: usize) -> bool {
        self.0.highest < slides
    }
}

#[derive(Debug, Default)]
pub(super) struct SongStart {
    waiting: Option<Waiting>,
    unconfirmed: Option<Unconfirmed>,
    /// `song_since` of the song the last shown note belongs to: that song has
    /// started, its change decides no further first-slide note.
    started_since: Option<Instant>,
}

impl SongStart {
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// How often AbleSet must be read now: often only while a start waits.
    pub(super) fn read_pace(&self) -> ReadPace {
        match &self.waiting {
            Some(waiting) => ReadPace::Waiting(waiting.deadline()),
            None => ReadPace::Normal,
        }
    }

    /// An AbleSet read can still change something.
    pub(super) fn watches_ableset(&self) -> bool {
        self.waiting.is_some() || self.unconfirmed.is_some()
    }

    /// The last note of the wait, for the duplicate check.
    pub(super) fn last_waiting(&self) -> Option<&Note> {
        self.waiting.as_ref().and_then(|w| w.notes.last())
    }

    /// Add a note to the wait; a first-slide note starts one.
    pub(super) fn push(&mut self, note: Note) {
        if note.index == 0 {
            self.unconfirmed = None;
        }
        let waiting = self.waiting.get_or_insert_with(|| Waiting {
            first: note.received,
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
                    .is_some_and(|since| since + CHANGE_BEFORE_NOTE >= waiting.started)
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
        let deadline = waiting.deadline();
        let steady_from = match observation.song_since {
            Some(since) if waiting.starts > 1 => since.max(waiting.started),
            _ => waiting.started,
        };
        let settled = (steady_from + SETTLE).min(deadline);
        let steady = settled == steady_from + SETTLE;
        if steady && observation.read_since(settled) {
            return decide(Reason::SameSong);
        }
        if now >= deadline || (now >= settled && observation.failed_since(waiting.started)) {
            // The setlist changed and its body is on its way: the song in it
            // is worth the rest of the longest wait.
            let last_moment = waiting.first + MAX_TOTAL;
            if observation.arriving && now < last_moment {
                return Some(Decision::WaitUntil(last_moment));
            }
            return decide(if observation.read_since(waiting.started) {
                Reason::Unsettled
            } else {
                Reason::Unconfirmed
            });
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

    /// A note was shown for the song of `observation`. When AbleSet had moved
    /// there meanwhile, that corrects the notes before it as well.
    pub(super) fn shown(&mut self, observation: &SongObservation) {
        self.started_since = observation.song_since;
        if let Some(start) = &mut self.unconfirmed {
            if start.song_id != observation.song_id {
                start.song_id.clone_from(&observation.song_id);
                start.prefix = observation.prefix().to_string();
            }
        }
    }

    /// A later slide came, outside a wait. It belongs to the song of the last
    /// first-slide note: confirmed with it, or corrected with it.
    pub(super) fn went_on(&mut self, note: &Note) {
        let blind = self.unconfirmed.take().filter(|start| !start.named_again);
        self.unconfirmed = blind.map(|start| Unconfirmed {
            last: *note,
            highest: start.highest.max(note.index),
            went_on: true,
            ..start
        });
    }

    /// The notes of a start were decided for the song of `observation`,
    /// whether or not Presenter had a slide to show for it.
    pub(super) fn decided(
        &mut self,
        reason: Reason,
        notes: &[Note],
        observation: &SongObservation,
    ) {
        let first = notes.iter().rposition(|note| note.index == 0);
        let song = first.map_or(&[][..], |first| &notes[first..]);
        self.unconfirmed = match song {
            [first, ..] if reason != Reason::SongChanged => Some(Unconfirmed {
                first: first.received,
                last: *song.last().unwrap_or(first),
                highest: song.iter().map(|note| note.index).max().unwrap_or(0),
                went_on: song.len() > 1,
                song_id: observation.song_id.clone(),
                prefix: observation.prefix().to_string(),
                named_again: false,
                retry_until: None,
            }),
            _ => None,
        };
        self.confirm(observation);
    }

    /// A read that names the same song again, asked late enough to know about
    /// a change, confirms the notes. No active song at all confirms them too:
    /// whatever comes next begins anew.
    fn confirm(&mut self, observation: &SongObservation) {
        let Some(start) = &mut self.unconfirmed else {
            return;
        };
        let same = observation.song_id.is_none() || observation.song_id == start.song_id;
        let (true, true, Some(asked)) = (observation.ok, same, observation.requested_at) else {
            return;
        };
        // A song named for a moment only proves nothing (A → B → A).
        let steady = observation
            .song_since
            .is_none_or(|since| asked >= since + STEADY);
        if !steady || asked < start.first + SETTLE {
            return;
        }
        if start.went_on || asked >= start.first + LATE_REPORT {
            self.unconfirmed = None;
        } else {
            start.named_again = true;
        }
    }

    /// Look at a read of AbleSet's: it confirms the notes since the last
    /// first-slide note, or it names another song, and then the last of them
    /// is to be shown for that one.
    pub(super) fn take_correction(
        &mut self,
        observation: &SongObservation,
        now: Instant,
    ) -> Option<Correction> {
        self.confirm(observation);
        let start = self.unconfirmed.as_mut()?;
        if observation.song_id == start.song_id {
            return None;
        }
        if observation.song.is_none() {
            // A song without a number has no slides here, but the notes may
            // well be its own: once it is confirmed they are over.
            if observation.ok {
                start.song_id.clone_from(&observation.song_id);
            }
            return None;
        }
        let start = self.unconfirmed.take()?;
        let too_late = start.named_again
            && observation
                .requested_at
                .is_none_or(|asked| asked > start.first + LATE_REPORT);
        let given_up = start.retry_until.is_some_and(|until| now > until);
        // Yesterday's last song was never confirmed, and AbleSet stands on
        // another one this morning: that one must not appear on the walls.
        let over = now > start.last.received + SONG_PLAYS;
        (!too_late && !given_up && !over).then_some(Correction(start))
    }

    /// It could not be shown (a database error, or AbleSet moved on
    /// meanwhile): the next read tries again, for the song of that time.
    pub(super) fn correction_again(&mut self, correction: Correction, now: Instant) {
        let start = correction.0;
        self.unconfirmed = Some(Unconfirmed {
            named_again: false,
            retry_until: start.retry_until.or(Some(now + RETRY)),
            ..start
        });
    }

    /// Presenter has no slide for the song of `observation`: that song is
    /// done with, the next change still counts.
    pub(super) fn correction_without_song(
        &mut self,
        correction: Correction,
        observation: &SongObservation,
    ) {
        self.unconfirmed = Some(Unconfirmed {
            song_id: observation.song_id.clone(),
            named_again: false,
            retry_until: None,
            ..correction.0
        });
    }

    /// It was shown for the song of `observation`. That may have been a
    /// moment's wrong song, so a further change corrects it again.
    pub(super) fn correction_shown(
        &mut self,
        correction: Correction,
        observation: &SongObservation,
    ) {
        self.correction_without_song(correction, observation);
        if let Some(start) = &mut self.unconfirmed {
            start.prefix = observation.prefix().to_string();
        }
    }
}

impl Waiting {
    fn deadline(&self) -> Instant {
        (self.started + MAX_WAIT).min(self.first + MAX_TOTAL)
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
            stamp: NoteStamp::default(),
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
        assert_eq!(decision, Some(Decision::WaitUntil(at(t0, 400))));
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
            let early = read("b", since, at(t0, 300), true);
            assert_eq!(
                start.decide(&early, at(t0, 330)),
                Some(Decision::WaitUntil(at(t0, 400)))
            );
            // After the wait, only a read asked after it counts.
            assert_eq!(
                start.decide(&early, at(t0, 410)),
                Some(Decision::WaitUntil(at(t0, 2500)))
            );
            let late = read("b", since, at(t0, 405), true);
            assert_eq!(
                start.decide(&late, at(t0, 440)),
                Some(Decision::Decide(Reason::SameSong))
            );
        }
    }

    /// The last read before the note failed, and the one asked for the note is
    /// still running: only that one says whether AbleSet answers.
    #[tokio::test]
    async fn a_failure_from_before_the_note_does_not_end_the_wait() {
        let t0 = base();
        let start = started(t0);
        let before = read("a", None, t0 - Duration::from_millis(1), false);
        for now in [400, 1900, 2499] {
            let decision = start.decide(&before, at(t0, now));
            assert_eq!(decision, Some(Decision::WaitUntil(at(t0, 2500))));
        }
        let own = read("a", None, t0, false);
        assert_eq!(
            start.decide(&own, at(t0, 400)),
            Some(Decision::Decide(Reason::Unconfirmed))
        );
    }

    #[tokio::test]
    async fn without_answers_the_last_known_song_is_used_in_the_end() {
        let t0 = base();
        let start = started(t0);
        let failed = read("a", None, at(t0, 10), false);
        assert!(matches!(
            start.decide(&failed, at(t0, 399)),
            Some(Decision::WaitUntil(_))
        ));
        assert_eq!(
            start.decide(&failed, at(t0, 400)),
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
            Some(Decision::WaitUntil(at(t0, 800)))
        );
        let second_change = read("c", Some(at(t0, 650)), at(t0, 1055), true);
        assert_eq!(
            start.decide(&second_change, at(t0, 1080)),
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

    /// A start of `a` with `notes`, decided for `reason`.
    fn decided(reason: Reason, notes: &[Note], observation: &SongObservation) -> SongStart {
        let mut start = SongStart::default();
        start.decided(reason, notes, observation);
        start
    }

    /// What a correction shows: the slide, and the song it was shown for.
    fn shows(correction: &Option<Correction>) -> Option<(usize, &str)> {
        correction.as_ref().map(|c| (c.note().index, c.from()))
    }

    /// Decided by a song change there is nothing to correct; named again by
    /// AbleSet, a first slide is corrected for 4 s, and a song that went on
    /// not at all.
    #[tokio::test]
    async fn a_confirmed_start_is_corrected_only_as_a_late_report() {
        let t0 = base();
        let first = [note(0, t0)];
        let text = [note(0, t0), note(1, at(t0, 300))];
        let same = read("a", None, at(t0, 400), true);
        let cases: [(Reason, &[Note], u64, bool); 5] = [
            (Reason::SameSong, &first, 900, true),
            (Reason::Unsettled, &first, 4000, true),
            (Reason::SameSong, &first, 4001, false),
            (Reason::SongChanged, &first, 900, false),
            (Reason::SameSong, &text, 900, false),
        ];
        for (reason, notes, asked, corrected) in cases {
            let mut start = decided(reason, notes, &same);
            assert!(start.take_correction(&same, at(t0, 500)).is_none());
            let other = read("b", Some(at(t0, asked)), at(t0, asked), true);
            let correction = start.take_correction(&other, at(t0, asked + 20));
            let expected = corrected.then_some((0, "a"));
            assert_eq!(shows(&correction), expected, "{reason:?} at {asked} ms");
            // Once at most.
            assert!(start.take_correction(&other, at(t0, asked + 40)).is_none());
        }
        // Shown, then confirmed, then the song goes on: it is this song's.
        let mut start = decided(Reason::SameSong, &first, &same);
        start.went_on(&note(1, at(t0, 600)));
        assert!(!start.watches_ableset());
    }

    /// #1095, the whole song in an outage: the LAST note counts, however long
    /// the first one is ago.
    #[tokio::test]
    async fn a_song_nobody_confirmed_is_corrected_at_its_last_note() {
        let t0 = base();
        let failed = read("a", None, at(t0, 10), false);
        let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
        for index in 1..=17 {
            let came = at(t0, 8000 * index as u64);
            start.went_on(&note(index, came));
            let failed = read("a", None, came, false);
            assert!(start.take_correction(&failed, came).is_none());
        }
        let other = read("b", Some(at(t0, 138_000)), at(t0, 136_500), true);
        let correction = start.take_correction(&other, at(t0, 138_000));
        assert_eq!(shows(&correction), Some((17, "a")));
    }

    /// AbleSet was switched off during the last song. Whatever it stands on
    /// when it comes back does not play.
    #[tokio::test]
    async fn an_old_last_note_is_not_shown_for_the_song_ableset_comes_back_on() {
        let t0 = base();
        let failed = read("a", None, at(t0, 10), false);
        let last = at(t0, 200_000);
        for (after, shown) in [(60_000, Some((2, "a"))), (60_001, None)] {
            let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
            start.went_on(&note(2, last));
            let back = at(last, after);
            let other = read("b", Some(back), back, true);
            assert_eq!(shows(&start.take_correction(&other, back)), shown);
            assert!(!start.watches_ableset());
        }
    }

    /// The notes of the wait itself were never confirmed either.
    #[tokio::test]
    async fn a_queue_decided_without_an_answer_is_corrected_at_its_last_note() {
        let t0 = base();
        let notes = [note(3, t0), note(0, at(t0, 100)), note(1, at(t0, 300))];
        let failed = read("a", None, at(t0, 10), false);
        let mut start = decided(Reason::Unconfirmed, &notes, &failed);
        let other = read("b", Some(at(t0, 9000)), at(t0, 8900), true);
        let correction = start.take_correction(&other, at(t0, 9000));
        assert_eq!(shows(&correction), Some((1, "a")));
    }

    /// Which read confirms a song: one that names it again, asked `SETTLE`
    /// after its first note, and only if it was named long enough.
    #[tokio::test]
    async fn a_read_confirms_the_song_once_it_was_asked_late_enough() {
        let t0 = base();
        let failed = read("a", None, at(t0, 10), false);
        // (id, named since, asked at, read ok) → confirmed
        let cases = [
            ("a", None, 399, true, false),
            ("a", None, 400, true, true),
            ("a", None, 400, false, false),
            ("a", Some(100), 1599, true, false),
            ("a", Some(100), 1600, true, true),
        ];
        for (id, since, asked, ok, confirmed) in cases {
            let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
            start.went_on(&note(1, at(t0, 200)));
            let again = read(id, since.map(|ms| at(t0, ms)), at(t0, asked), ok);
            assert!(start.take_correction(&again, at(t0, asked)).is_none());
            assert_eq!(!start.watches_ableset(), confirmed, "asked at {asked} ms");
        }
        // No active song: the notes are over.
        let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
        start.went_on(&note(1, at(t0, 200)));
        let none = SongObservation {
            song_id: None,
            song: None,
            ..read("a", None, at(t0, 500), true)
        };
        assert!(start.take_correction(&none, at(t0, 510)).is_none());
        assert!(!start.watches_ableset());
    }

    /// What played during the outage has no number ("MODE"). Once AbleSet has
    /// named it long enough the notes were its own, and the next song does not
    /// get them; named for a moment only, it changes nothing.
    #[tokio::test]
    async fn the_notes_of_a_song_without_a_number_are_not_shown_for_the_next_one() {
        let t0 = base();
        for (until, shown) in [(6000, None), (5500, Some((1, "a")))] {
            let failed = read("a", None, at(t0, 10), false);
            let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
            start.went_on(&note(1, at(t0, 3000)));
            for asked in (4500..=until).step_by(250) {
                let unnumbered = SongObservation {
                    song: None,
                    ..read("mode", Some(at(t0, 4500)), at(t0, asked), true)
                };
                let correction = start.take_correction(&unnumbered, at(t0, asked));
                assert!(correction.is_none());
            }
            let next = read("b", Some(at(t0, until + 100)), at(t0, until + 100), true);
            let correction = start.take_correction(&next, at(t0, until + 110));
            assert_eq!(shows(&correction), shown, "named until {until} ms");
        }
    }

    #[tokio::test]
    async fn a_later_slide_without_a_first_one_is_never_kept() {
        let t0 = base();
        let mut start = SongStart::default();
        start.went_on(&note(3, t0));
        assert!(!start.watches_ableset());
        let other = read("b", Some(at(t0, 900)), at(t0, 890), true);
        assert!(start.take_correction(&other, at(t0, 900)).is_none());
    }

    #[tokio::test]
    async fn a_new_start_replaces_the_unconfirmed_one() {
        let t0 = base();
        let same = read("a", None, at(t0, 1000), true);
        let mut start = decided(Reason::SameSong, &[note(0, t0)], &same);
        start.push(note(0, at(t0, 1400)));
        let other = read("b", Some(at(t0, 1500)), at(t0, 1490), true);
        assert!(start.take_correction(&other, at(t0, 1500)).is_none());
        assert!(start.is_waiting());
    }

    /// A note shown for the new song before its change was looked at is the
    /// correction.
    #[tokio::test]
    async fn a_note_shown_for_the_new_song_needs_no_correction() {
        let t0 = base();
        let failed = read("a", None, at(t0, 10), false);
        let mut start = decided(Reason::Unconfirmed, &[note(0, t0)], &failed);
        let moved = read("b", Some(at(t0, 5000)), at(t0, 4990), true);
        start.went_on(&note(1, at(t0, 5001)));
        start.shown(&moved);
        assert!(start.take_correction(&moved, at(t0, 5002)).is_none());
        // B was only a moment's song: the note is A's after all.
        let back = read("a", None, at(t0, 5250), true);
        let correction = start.take_correction(&back, at(t0, 5260));
        assert_eq!(shows(&correction), Some((1, "b")));
    }

    /// The exact edges of the wait. `rig` tests only check what is shown.
    #[tokio::test]
    async fn the_wait_ends_exactly_at_settle() {
        let t0 = base();
        for asked in [0, 1, 399] {
            let start = started(t0);
            let same = read("a", None, at(t0, asked), true);
            for now in [asked, 399, 400, 2499] {
                assert!(
                    matches!(
                        start.decide(&same, at(t0, now)),
                        Some(Decision::WaitUntil(_))
                    ),
                    "asked {asked} ms, now {now} ms"
                );
            }
        }
        let start = started(t0);
        let same = read("a", None, at(t0, 400), true);
        assert_eq!(
            start.decide(&same, at(t0, 400)),
            Some(Decision::Decide(Reason::SameSong))
        );
    }

    /// A change is found up to the last moment of the wait, however late.
    #[tokio::test]
    async fn a_change_decides_at_any_moment_of_the_wait() {
        let t0 = base();
        for seen in [0, 1, 200, 399, 400, 1100, 2499] {
            let start = started(t0);
            let changed = read("b", Some(at(t0, seen)), at(t0, seen), true);
            assert_eq!(
                start.decide(&changed, at(t0, seen)),
                Some(Decision::Decide(Reason::SongChanged)),
                "seen {seen} ms after the note"
            );
        }
    }

    /// How old a change before the note may be: 1.5 s, whatever `SETTLE` is.
    #[tokio::test]
    async fn a_change_before_the_note_counts_for_a_second_and_a_half() {
        let t0 = base();
        for (age, counts) in [(0, true), (1499, true), (1500, true), (1501, false)] {
            let start = started(t0);
            let since = Some(t0 - Duration::from_millis(age));
            let observation = read("b", since, t0, true);
            assert_eq!(start.follows_a_change(&observation), counts, "{age} ms");
        }
    }

    /// #1095: the body of a new setlist is on its way at every moment the wait
    /// would end without an answer. It lasts until that answer, at most 4 s.
    #[tokio::test]
    async fn a_wait_does_not_end_while_the_answer_is_on_its_way() {
        let t0 = base();
        let start = started(t0);
        let on_its_way = |asked: Instant, ok: bool| SongObservation {
            arriving: true,
            ..read("a", None, asked, ok)
        };
        let cap = Some(Decision::WaitUntil(at(t0, 4000)));
        // The read before it failed, or was asked before the note, or named
        // the old song right after the note.
        let failed = on_its_way(at(t0, 10), false);
        let older = on_its_way(t0 - Duration::from_millis(20), true);
        let early = on_its_way(at(t0, 10), true);
        assert_eq!(start.decide(&failed, at(t0, 400)), cap);
        for observation in [&failed, &older, &early] {
            assert_eq!(start.decide(observation, at(t0, 2500)), cap);
            assert_eq!(start.decide(observation, at(t0, 3999)), cap);
        }
        for (observation, reason) in [
            (&failed, Reason::Unconfirmed),
            (&older, Reason::Unconfirmed),
            (&early, Reason::Unsettled),
        ] {
            let decision = start.decide(observation, at(t0, 4000));
            assert_eq!(decision, Some(Decision::Decide(reason)));
        }
        let arrived = read("b", Some(at(t0, 2700)), at(t0, 1), true);
        assert_eq!(
            start.decide(&arrived, at(t0, 2700)),
            Some(Decision::Decide(Reason::SongChanged))
        );
    }

    #[tokio::test]
    async fn first_notes_that_keep_coming_are_decided_four_seconds_after_the_first() {
        let t0 = base();
        let mut start = started(t0);
        for later in [1300, 2600, 3900] {
            start.push(note(0, at(t0, later)));
        }
        // Read after every note, but never steady for long enough.
        let answered = read("a", None, at(t0, 3990), true);
        assert_eq!(
            start.decide(&answered, at(t0, 3999)),
            Some(Decision::WaitUntil(at(t0, 4000)))
        );
        assert_eq!(
            start.decide(&answered, at(t0, 4000)),
            Some(Decision::Decide(Reason::Unsettled))
        );
        // No read since the last note: the last known song.
        let silent = read("a", None, at(t0, 3000), true);
        assert!(matches!(
            start.decide(&silent, at(t0, 3999)),
            Some(Decision::WaitUntil(_))
        ));
        assert_eq!(
            start.decide(&silent, at(t0, 4000)),
            Some(Decision::Decide(Reason::Unconfirmed))
        );
    }

    /// A read asked at the cap is no proof of a song that only just changed.
    #[tokio::test]
    async fn at_the_cap_a_song_is_only_same_when_it_was_steady() {
        let t0 = base();
        let mut start = started(t0);
        start.push(note(0, at(t0, 2400)));
        let fresh = read("b", Some(at(t0, 3700)), at(t0, 4000), true);
        assert_eq!(
            start.decide(&fresh, at(t0, 4010)),
            Some(Decision::Decide(Reason::Unsettled))
        );
        // Steady since the last note, the cap changes nothing.
        let steady = read("b", Some(at(t0, 2000)), at(t0, 3900), true);
        assert_eq!(
            start.decide(&steady, at(t0, 3920)),
            Some(Decision::Decide(Reason::SameSong))
        );
    }

    #[tokio::test]
    async fn ableset_is_read_often_only_during_a_wait() {
        let t0 = base();
        let mut start = SongStart::default();
        assert_eq!(start.read_pace(), ReadPace::Normal);
        start.push(note(0, t0));
        assert_eq!(start.read_pace(), ReadPace::Waiting(at(t0, 2500)));
        start.push(note(0, at(t0, 2000)));
        assert_eq!(start.read_pace(), ReadPace::Waiting(at(t0, 4000)));

        // Decided, with or without something left to correct.
        let same = read("a", None, at(t0, 1500), true);
        let notes = start.take_waiting();
        for reason in [Reason::SongChanged, Reason::SameSong] {
            start.decided(reason, &notes, &same);
            assert_eq!(start.read_pace(), ReadPace::Normal);
        }
    }

    /// A start of `a` that AbleSet's late change to `b` corrects.
    fn correcting(t0: Instant) -> (SongStart, SongObservation, Correction) {
        let same = read("a", None, at(t0, 1500), true);
        let mut start = decided(Reason::SameSong, &[note(0, t0)], &same);
        let changed = read("b", Some(at(t0, 1800)), at(t0, 1790), true);
        let correction = start.take_correction(&changed, at(t0, 1800)).unwrap();
        assert!(!start.watches_ableset());
        (start, changed, correction)
    }

    #[tokio::test]
    async fn a_correction_that_could_not_be_shown_comes_again_until_its_time_is_over() {
        let t0 = base();
        let (mut start, changed, correction) = correcting(t0);
        start.correction_again(correction, at(t0, 1800));
        let again = start.take_correction(&changed, at(t0, 2050)).unwrap();
        assert_eq!((again.from(), again.note().index), ("a", 0));
        // For whatever song AbleSet names then.
        start.correction_again(again, at(t0, 2050));
        let moved = read("c", Some(at(t0, 2300)), at(t0, 2290), true);
        let again = start.take_correction(&moved, at(t0, 5800)).unwrap();
        start.correction_again(again, at(t0, 5800));
        assert!(start.take_correction(&moved, at(t0, 5801)).is_none());
        assert!(!start.watches_ableset());
    }

    #[tokio::test]
    async fn a_song_presenter_lacks_does_not_use_up_the_correction() {
        let t0 = base();
        let (mut start, lacking, correction) = correcting(t0);
        start.correction_without_song(correction, &lacking);
        assert!(start.take_correction(&lacking, at(t0, 2050)).is_none());
        let next = read("c", Some(at(t0, 2300)), at(t0, 2290), true);
        let correction = start.take_correction(&next, at(t0, 2300)).unwrap();
        assert_eq!(correction.from(), "a", "the stage still shows a");
    }

    /// A → B → A around a correction: B was only a moment's song.
    #[tokio::test]
    async fn a_shown_correction_is_itself_corrected_by_a_further_change() {
        let t0 = base();
        let (mut start, changed, correction) = correcting(t0);
        start.correction_shown(correction, &changed);
        assert!(start.take_correction(&changed, at(t0, 2000)).is_none());
        let back = read("a", None, at(t0, 2100), true);
        let correction = start.take_correction(&back, at(t0, 2110)).unwrap();
        assert_eq!(correction.from(), "b");
    }
}
