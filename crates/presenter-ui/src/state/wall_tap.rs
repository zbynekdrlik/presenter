//! The tablet's taps as a pure state machine (#1009): which request goes out,
//! when it is tried again, what an answer or a live event means. No browser
//! types, so all of it is host-tested; `pages/tablet/wall_sender.rs` is the
//! thin driver that owns the requests and timers.
//!
//! The newest tap wins. A tap keeps its number and the wall revision it knew
//! WHEN IT WAS TAPPED through all its attempts, and the server orders by
//! them. Times come from this page's own monotonic clock and only ever
//! measure this page.

use presenter_core::bible::wall_tap::{
    TapAnswer, TapOutcome, TapRefusal, TapReport, WallState, WallTap, MAX_REPORTED_MS,
};
use std::collections::VecDeque;

/// The time limit of one attempt. The server needs 0–3 ms and a good link
/// well under 300 ms, so 2 s means "stalled", not "slow".
pub const ATTEMPT_TIMEOUT_MS: u32 = 2_000;

/// The pauses before attempts 2, 3 and 4. With four attempts a tap ends after
/// 4 × 2 000 + 1 750 = 9 750 ms at the latest: it outlives a short stall, and
/// the user is told before he forgets what he tapped.
pub const RETRY_PAUSES_MS: [u32; 3] = [250, 500, 1_000];

/// How old a tap refused with `WallChanged` may be to be sent again. The page
/// only missed the revision; an older tap may have been overtaken.
pub const RESEND_WITHIN_MS: f64 = 1_000.0;

/// How many sent taps are remembered for their live events.
const REMEMBERED_TAPS: usize = 8;

/// What a tap asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapAction {
    Show {
        presentation_id: String,
        slide_id: String,
    },
    Clear,
}

impl TapAction {
    /// The slide of a show.
    pub fn slide_id(&self) -> Option<&str> {
        match self {
            Self::Show { slide_id, .. } => Some(slide_id),
            Self::Clear => None,
        }
    }
}

/// How one attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    Answered(TapAnswer),
    /// An error a retry cannot change (a 4xx: the slide is gone).
    Rejected(String),
    /// Nothing is known: the time limit, no network, a 5xx, an unreadable body.
    Lost,
}

impl Attempt {
    /// What an HTTP response says about the tap.
    pub fn of_response(status: u16, body: &str) -> Self {
        match status {
            200..=299 => serde_json::from_str(body).map_or(Self::Lost, Self::Answered),
            // 408, 425, 429: "try again". The rest of the 4xx stays as it is.
            400..=499 if !matches!(status, 408 | 425 | 429) => {
                Self::Rejected(format!("HTTP {status}"))
            }
            _ => Self::Lost,
        }
    }
}

/// Why a tap ended without being on the wall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapFailure {
    NoAnswer,
    OtherDevice,
    Rejected(String),
}

/// What the driver does after an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A newer tap or a live event already ended this one: do nothing.
    Stale,
    SendAfter(u32),
    /// Applied. `on_wall` is false when a newer change is already known.
    Confirmed {
        action: TapAction,
        on_wall: bool,
    },
    Failed {
        action: TapAction,
        failure: TapFailure,
    },
}

/// What a wall change means for this page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WallNews {
    /// Nothing newer than what the page knows.
    Old,
    /// One of this page's taps. `ends_pending`: it is the one still waiting.
    Own {
        action: Option<TapAction>,
        ends_pending: bool,
    },
    OtherDevice,
}

#[derive(Debug)]
struct Pending {
    seq: u64,
    action: TapAction,
    wall_revision: u64,
    tapped_at: f64,
    /// Attempts sent; also the attempt whose end counts.
    attempts: u32,
    /// Attempts of the current round (a resend starts a new one).
    round: usize,
    resent: bool,
    other_device_changes: u32,
    report: Option<TapReport>,
}

#[derive(Debug)]
pub struct WallTaps {
    page_id: String,
    last_seq: u64,
    known_revision: u64,
    other_device_changes: u32,
    pending: Option<Pending>,
    sent: VecDeque<(u64, TapAction)>,
    report: Option<TapReport>,
}

impl WallTaps {
    pub fn new(page_id: String) -> Self {
        Self {
            page_id,
            last_seq: 0,
            known_revision: 0,
            other_device_changes: 0,
            pending: None,
            sent: VecDeque::new(),
            report: None,
        }
    }

    /// A tap: it replaces the one still waiting. Returns its number.
    pub fn begin(&mut self, action: TapAction, now: f64) -> u64 {
        self.end_pending(TapOutcome::Replaced, now);
        self.last_seq += 1;
        if self.sent.len() == REMEMBERED_TAPS {
            self.sent.pop_front();
        }
        self.sent.push_back((self.last_seq, action.clone()));
        self.pending = Some(Pending {
            seq: self.last_seq,
            action,
            wall_revision: self.known_revision,
            tapped_at: now,
            attempts: 0,
            round: 0,
            resent: false,
            other_device_changes: self.other_device_changes,
            report: self.report.clone(),
        });
        self.last_seq
    }

    /// The next attempt of tap `seq`: its action, its wire fields and the
    /// previous tap's measurement; `None` once the tap has ended.
    pub fn attempt(&mut self, seq: u64) -> Option<(TapAction, WallTap, Option<TapReport>)> {
        let pending = self.pending.as_mut().filter(|tap| tap.seq == seq)?;
        pending.attempts += 1;
        pending.round += 1;
        let tap = WallTap {
            page_id: self.page_id.clone(),
            seq,
            wall_revision: pending.wall_revision,
        };
        Some((pending.action.clone(), tap, pending.report.clone()))
    }

    /// The end of tap `seq`'s running attempt.
    pub fn finish(&mut self, seq: u64, attempt: Attempt, now: f64) -> Step {
        let Some(pending) = self.pending.as_mut().filter(|tap| tap.seq == seq) else {
            return Step::Stale;
        };
        match attempt {
            Attempt::Answered(answer) if answer.applied => {
                let on_wall = answer.wall_revision >= self.known_revision;
                self.known_revision = self.known_revision.max(answer.wall_revision);
                match self.end_pending(TapOutcome::Confirmed, now) {
                    Some(action) => Step::Confirmed { action, on_wall },
                    None => Step::Stale,
                }
            }
            Attempt::Answered(answer) => {
                let other_device = self.other_device_changes != pending.other_device_changes;
                let missed_a_revision = answer.refusal == Some(TapRefusal::WallChanged)
                    && !pending.resent
                    && !other_device
                    && now - pending.tapped_at <= RESEND_WITHIN_MS;
                // Not a maximum: after a server restart the numbers may be lower.
                self.known_revision = answer.wall_revision;
                if missed_a_revision {
                    pending.resent = true;
                    pending.round = 0;
                    pending.wall_revision = answer.wall_revision;
                    return Step::SendAfter(0);
                }
                self.fail(TapOutcome::Refused, TapFailure::OtherDevice, now)
            }
            Attempt::Rejected(message) => {
                self.fail(TapOutcome::Failed, TapFailure::Rejected(message), now)
            }
            Attempt::Lost => match RETRY_PAUSES_MS.get(pending.round.saturating_sub(1)) {
                Some(pause) => Step::SendAfter(*pause),
                None => self.fail(TapOutcome::Failed, TapFailure::NoAnswer, now),
            },
        }
    }

    /// The newest wall change the server told the page about: the live event,
    /// or the read at the start and after a reconnect.
    pub fn wall_news(&mut self, wall: &WallState, now: f64) -> WallNews {
        if wall.revision <= self.known_revision {
            return WallNews::Old;
        }
        // The first revision the page learns says nothing about WHEN it was
        // made: it must not end a tap that came before the page knew any.
        let first = self.known_revision == 0;
        self.known_revision = wall.revision;
        match &wall.source {
            Some(source) if source.page_id == self.page_id => {
                let pending = self.pending.as_ref().map(|tap| tap.seq);
                let ends_pending = pending == Some(source.seq);
                if ends_pending {
                    self.end_pending(TapOutcome::Confirmed, now);
                }
                let sent = self.sent.iter().find(|(seq, _)| *seq == source.seq);
                WallNews::Own {
                    action: sent.map(|(_, action)| action.clone()),
                    ends_pending,
                }
            }
            _ => {
                if !first {
                    self.other_device_changes = self.other_device_changes.wrapping_add(1);
                }
                WallNews::OtherDevice
            }
        }
    }

    /// The action still waiting for its answer.
    pub fn pending(&self) -> Option<&TapAction> {
        self.pending.as_ref().map(|tap| &tap.action)
    }

    fn fail(&mut self, outcome: TapOutcome, failure: TapFailure, now: f64) -> Step {
        match self.end_pending(outcome, now) {
            Some(action) => Step::Failed { action, failure },
            None => Step::Stale,
        }
    }

    /// End the waiting tap and keep its measurement for the next one.
    fn end_pending(&mut self, outcome: TapOutcome, now: f64) -> Option<TapAction> {
        let ended = self.pending.take()?;
        let elapsed = (now - ended.tapped_at).clamp(0.0, f64::from(MAX_REPORTED_MS));
        self.report = Some(TapReport {
            seq: ended.seq,
            round_trip_ms: elapsed.round() as u32,
            attempts: ended.attempts.max(1),
            outcome,
        });
        Some(ended.action)
    }
}

#[cfg(test)]
mod scenarios;
#[cfg(test)]
mod sim;
#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::bible::wall_tap::TapSource;

    const PAGE: &str = "page-a1b2c3d4";

    fn show(slide: &str) -> TapAction {
        TapAction::Show {
            presentation_id: "p".to_string(),
            slide_id: slide.to_string(),
        }
    }

    fn taps_knowing(revision: u64) -> WallTaps {
        let mut taps = WallTaps::new(PAGE.to_string());
        taps.wall_news(&wall(revision, None), 0.0);
        taps
    }

    fn wall(revision: u64, seq: Option<u64>) -> WallState {
        WallState {
            revision,
            source: seq.map(|seq| TapSource {
                page_id: PAGE.to_string(),
                seq,
            }),
        }
    }

    fn applied(wall_revision: u64) -> Attempt {
        Attempt::Answered(TapAnswer {
            applied: true,
            refusal: None,
            wall_revision,
        })
    }

    fn refused(refusal: TapRefusal, wall_revision: u64) -> Attempt {
        Attempt::Answered(TapAnswer {
            applied: false,
            refusal: Some(refusal),
            wall_revision,
        })
    }

    fn failed(action: TapAction, failure: TapFailure) -> Step {
        Step::Failed { action, failure }
    }

    #[test]
    fn a_tap_waits_until_its_answer_and_the_next_one_reports_it() {
        let mut taps = taps_knowing(10);
        let first = taps.begin(show("a"), 1_000.0);
        assert_eq!(taps.pending(), Some(&show("a")));
        let (action, tap, report) = taps.attempt(first).expect("an attempt");
        assert_eq!((action, report), (show("a"), None));
        assert_eq!((tap.seq, tap.wall_revision), (1, 10));
        assert!(tap.is_valid());

        let step = taps.finish(first, applied(11), 1_042.4);
        let confirmed = Step::Confirmed {
            action: show("a"),
            on_wall: true,
        };
        assert_eq!(step, confirmed);
        assert_eq!(taps.pending(), None);

        let second = taps.begin(show("b"), 5_000.0);
        let (_, tap, report) = taps.attempt(second).expect("an attempt");
        assert_eq!((tap.seq, tap.wall_revision), (2, 11));
        let report = report.expect("the first tap's measurement");
        assert!(report.is_valid_before(&tap));
        assert_eq!((report.seq, report.round_trip_ms), (1, 42));
        assert_eq!(
            (report.attempts, report.outcome),
            (1, TapOutcome::Confirmed)
        );
    }

    #[test]
    fn lost_attempts_are_retried_with_the_same_fields_and_then_fail() {
        let mut taps = taps_knowing(10);
        let seq = taps.begin(show("a"), 0.0);
        let (_, first, _) = taps.attempt(seq).expect("attempt 1");
        // A newer revision the page hears of meanwhile never changes the tap.
        taps.wall_news(&wall(12, None), 500.0);
        for pause in RETRY_PAUSES_MS {
            let step = taps.finish(seq, Attempt::Lost, 2_000.0);
            assert_eq!(step, Step::SendAfter(pause));
            let (_, retry, _) = taps.attempt(seq).expect("a retry");
            assert_eq!(retry, first);
        }
        let step = taps.finish(seq, Attempt::Lost, 9_750.0);
        assert_eq!(step, failed(show("a"), TapFailure::NoAnswer));
        assert_eq!(taps.pending(), None);
        assert!(taps.attempt(seq).is_none());

        let next = taps.begin(show("b"), 10_000.0);
        let report = taps.attempt(next).and_then(|(_, _, report)| report);
        let expected = TapReport {
            seq,
            round_trip_ms: 9_750,
            attempts: 4,
            outcome: TapOutcome::Failed,
        };
        assert_eq!(report, Some(expected));
    }

    #[test]
    fn a_newer_tap_replaces_the_waiting_one_and_its_late_end_is_stale() {
        let mut taps = taps_knowing(10);
        let first = taps.begin(show("a"), 0.0);
        taps.attempt(first);
        let second = taps.begin(TapAction::Clear, 700.0);
        assert_eq!(taps.pending(), Some(&TapAction::Clear));
        assert!(taps.attempt(first).is_none());
        for late in [applied(11), Attempt::Lost, Attempt::Rejected("x".into())] {
            assert_eq!(taps.finish(first, late, 800.0), Step::Stale);
        }
        assert_eq!(taps.pending(), Some(&TapAction::Clear));
        let (_, tap, report) = taps.attempt(second).expect("the Clear");
        assert_eq!(tap.seq, 2);
        let report = report.map(|report| (report.round_trip_ms, report.outcome));
        assert_eq!(report, Some((700, TapOutcome::Replaced)));
    }

    #[test]
    fn the_live_event_confirms_a_tap_whose_answer_never_came() {
        let mut taps = taps_knowing(10);
        let seq = taps.begin(show("a"), 0.0);
        taps.attempt(seq);
        let own = WallNews::Own {
            action: Some(show("a")),
            ends_pending: true,
        };
        assert_eq!(taps.wall_news(&wall(11, Some(seq)), 90.0), own);
        assert_eq!(taps.pending(), None);
        assert_eq!(taps.finish(seq, Attempt::Lost, 2_000.0), Step::Stale);
    }

    #[test]
    fn an_older_own_tap_on_the_wall_leaves_the_newer_one_waiting() {
        let mut taps = taps_knowing(10);
        let first = taps.begin(show("a"), 0.0);
        taps.begin(show("b"), 100.0);
        let own = WallNews::Own {
            action: Some(show("a")),
            ends_pending: false,
        };
        assert_eq!(taps.wall_news(&wall(11, Some(first)), 150.0), own);
        assert_eq!(taps.pending(), Some(&show("b")));
    }

    #[test]
    fn a_fresh_tap_that_only_missed_a_revision_is_sent_again_once() {
        let mut taps = taps_knowing(10);
        let seq = taps.begin(show("a"), 0.0);
        taps.attempt(seq);
        let refusal = || refused(TapRefusal::WallChanged, 15);
        let step = taps.finish(seq, refusal(), RESEND_WITHIN_MS);
        assert_eq!(step, Step::SendAfter(0));
        let (_, again, _) = taps.attempt(seq).expect("the second send");
        assert_eq!((again.seq, again.wall_revision), (seq, 15));
        let step = taps.finish(seq, refusal(), RESEND_WITHIN_MS);
        assert_eq!(step, failed(show("a"), TapFailure::OtherDevice));
    }

    #[test]
    fn a_tap_before_the_page_knew_the_wall_is_sent_again() {
        let mut taps = WallTaps::new(PAGE.to_string());
        let seq = taps.begin(show("a"), 0.0);
        let revision = taps.attempt(seq).map(|(_, tap, _)| tap.wall_revision);
        assert_eq!(revision, Some(0));
        // The read of the page's start comes back after the tap.
        taps.wall_news(&wall(15, None), 30.0);
        let step = taps.finish(seq, refused(TapRefusal::WallChanged, 15), 60.0);
        assert_eq!(step, Step::SendAfter(0));
    }

    #[test]
    fn an_old_or_overtaken_tap_is_never_sent_again() {
        let mut taps = taps_knowing(10);
        let old = taps.begin(show("a"), 0.0);
        taps.attempt(old);
        let refusal = || refused(TapRefusal::WallChanged, 15);
        let step = taps.finish(old, refusal(), RESEND_WITHIN_MS + 1.0);
        assert_eq!(step, failed(show("a"), TapFailure::OtherDevice));

        // The next tap knows the revision the refusal carried.
        let overtaken = taps.begin(show("b"), 5_000.0);
        let revision = taps.attempt(overtaken).map(|(_, tap, _)| tap.wall_revision);
        assert_eq!(revision, Some(15));
        let news = taps.wall_news(&wall(16, None), 5_010.0);
        assert_eq!(news, WallNews::OtherDevice);
        let refusal = refused(TapRefusal::WallChanged, 16);
        let step = taps.finish(overtaken, refusal, 5_020.0);
        assert_eq!(step, failed(show("b"), TapFailure::OtherDevice));

        let superseded = taps.begin(show("c"), 6_000.0);
        taps.attempt(superseded);
        let refusal = refused(TapRefusal::Superseded, 20);
        let step = taps.finish(superseded, refusal, 6_010.0);
        assert_eq!(step, failed(show("c"), TapFailure::OtherDevice));
    }

    #[test]
    fn a_response_is_an_answer_a_final_error_or_worth_a_retry() {
        let answer = r#"{"applied":true,"wallRevision":11}"#;
        assert_eq!(Attempt::of_response(200, answer), applied(11));
        // Half a body, or a login page in its place.
        for body in ["", r#"{"applied":tr"#, "<html>"] {
            assert_eq!(Attempt::of_response(200, body), Attempt::Lost);
        }
        for status in [400, 404, 422] {
            let rejected = Attempt::Rejected(format!("HTTP {status}"));
            assert_eq!(Attempt::of_response(status, answer), rejected);
        }
        for status in [0, 302, 408, 425, 429, 500, 502, 530] {
            assert_eq!(Attempt::of_response(status, answer), Attempt::Lost);
        }
    }

    #[test]
    fn an_error_a_retry_cannot_change_fails_at_once() {
        let mut taps = taps_knowing(10);
        let seq = taps.begin(show("a"), 0.0);
        taps.attempt(seq);
        let step = taps.finish(seq, Attempt::Rejected("HTTP 404".into()), 20.0);
        let failure = TapFailure::Rejected("HTTP 404".into());
        assert_eq!(step, failed(show("a"), failure));
    }

    #[test]
    fn an_applied_tap_is_not_on_the_wall_when_a_newer_change_is_known() {
        let mut taps = taps_knowing(10);
        let seq = taps.begin(show("a"), 0.0);
        taps.attempt(seq);
        taps.wall_news(&wall(12, None), 10.0);
        let confirmed = Step::Confirmed {
            action: show("a"),
            on_wall: false,
        };
        assert_eq!(taps.finish(seq, applied(11), 20.0), confirmed);
    }

    #[test]
    fn old_news_changes_nothing_and_a_lower_refusal_resets_after_a_restart() {
        let mut taps = taps_knowing(10);
        assert_eq!(taps.wall_news(&wall(10, None), 0.0), WallNews::Old);
        assert_eq!(taps.wall_news(&wall(9, Some(1)), 0.0), WallNews::Old);
        let seq = taps.begin(show("a"), 0.0);
        taps.attempt(seq);
        let refusal = refused(TapRefusal::WallChanged, 3);
        assert_eq!(taps.finish(seq, refusal, 50.0), Step::SendAfter(0));
        let revision = taps.attempt(seq).map(|(_, tap, _)| tap.wall_revision);
        assert_eq!(revision, Some(3));
    }

    #[test]
    fn only_a_few_sent_taps_are_remembered() {
        let mut taps = taps_knowing(10);
        for n in 0..50 {
            taps.begin(show("a"), f64::from(n));
        }
        assert_eq!(taps.sent.len(), REMEMBERED_TAPS);
        let forgotten = WallNews::Own {
            action: None,
            ends_pending: false,
        };
        assert_eq!(taps.wall_news(&wall(11, Some(1)), 60.0), forgotten);
    }
}
