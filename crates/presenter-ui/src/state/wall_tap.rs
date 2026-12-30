//! The tablet's taps as a pure state machine (#1009): which request goes out
//! and when, and what an answer or a live event means. No browser types, so
//! all of it is host-tested, also against the server's real ordering
//! (`scenarios.rs`). `pages/tablet/wall_sender.rs` is the thin driver.
//!
//! The newest tap wins. A tap carries `tapped_after`, a server time it is
//! PROVEN to come after (`server_clock.rs`). The page raises it with what the
//! answers prove; when an answer proves that another device's change is
//! newer, the tap has lost. WHEN a live event arrives says nothing.

use super::server_clock::{Asked, Heard, PageTime, ServerClock, CLOCK_SLACK_MS, DRIFT};
use presenter_api::Refusal;
use presenter_core::bible::wall_tap::{
    TapAnswer, TapOutcome, TapRefusal, TapReport, WallState, WallTap, MAX_REPORTED_ATTEMPTS,
    MAX_REPORTED_MS, TAP_LIFETIME_MS,
};
use presenter_core::{BiblePresentationId, BibleSlideId};
use std::collections::VecDeque;

/// One absolute deadline for a tap and all its attempts. The server holds
/// the same one for a request that is still on its way then.
pub const TAP_LIFETIME: f64 = TAP_LIFETIME_MS as f64;

/// Without an answer for this long the next attempt goes out. The server
/// needs 0–3 ms and a good link well under 300 ms: 2 s means "stalled".
pub const ATTEMPT_PATIENCE_MS: u32 = 2_000;

/// How long an attempt is listened to. A link slightly slower than the
/// patience is no failure. At most three attempts of a tap are open at once:
/// two for a slow link, and one sent again at once after an answer
/// (`MAX_ASKS`); the simulation checks it.
pub const ATTEMPT_LIMIT_MS: u32 = 2 * ATTEMPT_PATIENCE_MS;

/// The pauses after a lost attempt; the last one repeats.
const RETRY_PAUSES_MS: [u32; 3] = [250, 500, 1_000];

/// How often a refused tap is sent again at once with what its answer proved.
/// More than one answer is needed only when the first one was slow.
const MAX_ASKS: u32 = 3;

/// How often a switch to a newer server gives a tap its asks back. Two cover
/// two restarts during one tap; more happen only when two server processes
/// answer one address (outside the assumption, `server_clock.rs`), and then
/// the tap goes on with the pauses of a lost attempt.
const MAX_SWITCHES: u32 = 2;

/// How many sent taps are remembered for their live events.
const REMEMBERED_TAPS: usize = 8;

/// What a tap asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapAction {
    Show {
        presentation_id: BiblePresentationId,
        slide_id: BibleSlideId,
        /// It takes the verse away (#1150). Known from the card that was tapped:
        /// the slides are read again after each cut of the line.
        is_empty: bool,
    },
    Clear,
}

impl TapAction {
    /// The slide of a show.
    pub fn slide_id(&self) -> Option<BibleSlideId> {
        match self {
            Self::Show { slide_id, .. } => Some(*slide_id),
            Self::Clear => None,
        }
    }
}

/// How one attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptEnd {
    Answered(TapAnswer),
    /// An older server (after a rollback) has shown it without checking the
    /// order: it is final.
    Unordered,
    /// An error a retry cannot change (a 4xx: the slide is gone), in the server's
    /// words.
    Rejected(String),
    /// Nothing is known: the time limit, no network, a 5xx, an unreadable body.
    Lost,
}

impl AttemptEnd {
    /// What an HTTP response says about the tap.
    pub fn of_response(status: u16, body: &str) -> Self {
        match status {
            200..=299 => match serde_json::from_str(body) {
                Ok(answer) => Self::Answered(answer),
                Err(_) if is_older_servers_answer(status, body) => Self::Unordered,
                Err(_) => Self::Lost,
            },
            // 408, 425, 429: "try again". The rest of the 4xx stays as it is.
            400..=499 if !matches!(status, 408 | 425 | 429) => {
                let told = serde_json::from_str::<Refusal>(body);
                Self::Rejected(told.map_or_else(
                    |_| format!("server odpovedal chybou {status}"),
                    |refusal| refusal.message,
                ))
            }
            _ => Self::Lost,
        }
    }
}

/// Exactly what a server without tap fields answers: `{"success":true,…}` to
/// a show, an empty 204 to a Clear.
fn is_older_servers_answer(status: u16, body: &str) -> bool {
    match status {
        204 => body.is_empty(),
        200 => serde_json::from_str::<serde_json::Value>(body)
            .is_ok_and(|answer| answer.get("success") == Some(&serde_json::Value::Bool(true))),
        _ => false,
    }
}

/// One request to send now.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub number: u32,
    pub action: TapAction,
    pub tap: WallTap,
    pub previous: Option<TapReport>,
    pub limit_ms: u32,
}

/// Why a tap ended without being on the wall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapFailure {
    NoAnswer,
    /// Somebody else changed the wall. `is_told`: the live line said so before
    /// this answer did, so the page knows what is on it.
    OtherDevice {
        is_told: bool,
    },
    Rejected(String),
}

/// What the driver does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Nothing: the tap has ended, or another attempt decides.
    Nothing,
    /// Send the attempt after attempt `after` in `wait_ms`.
    Send { after: u32, wait_ms: u32 },
    /// Applied. `on_wall` is false when a newer change is already known.
    Confirmed { action: TapAction, on_wall: bool },
    Failed {
        action: TapAction,
        failure: TapFailure,
    },
}

/// Which tap a live event (or a read of the wall) has just confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirms {
    Pending,
    /// The last one, already reported as a failure.
    Failed,
    Nothing,
}

/// What a wall state means for this page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WallNews {
    /// Nothing newer than what the page knows.
    Old,
    /// One of this page's taps.
    Own {
        action: Option<TapAction>,
        confirms: Confirms,
    },
    /// Another device's change, or what a restarted server has on.
    OtherDevice,
}

#[derive(Debug)]
struct Pending {
    seq: u64,
    action: TapAction,
    tapped_at: PageTime,
    /// The server start `after` and `before` are about.
    server_id: String,
    /// Proven: tapped at or after this server time …
    after: i64,
    /// … and at or before this one.
    before: f64,
    /// It may be older than a change the page knew of when its server ended.
    lost_with_server: bool,
    /// When each attempt was sent and what the page knew then; attempt 1
    /// is the first.
    sent: Vec<(PageTime, Asked)>,
    /// The newest attempt that another one already follows.
    followed: u32,
    lost: usize,
    asks: u32,
    switches: u32,
    report: Option<TapReport>,
}

impl Pending {
    fn attempts(&self) -> u32 {
        u32::try_from(self.sent.len()).unwrap_or(u32::MAX)
    }

    fn age(&self, now: PageTime) -> f64 {
        now.at_most_since(self.tapped_at)
    }

    /// What a message stamped `server_now`, received `now`, proves. The age
    /// may be short by the drift.
    fn raise_after(&mut self, server_now: u64, now: PageTime) {
        let age = self.age(now) * (1.0 + DRIFT);
        let proven = server_now as f64 - age - CLOCK_SLACK_MS;
        self.after = self.after.max(proven.floor() as i64);
    }

    /// When attempt `number` was sent and what the page knew then.
    fn sent(&self, number: u32) -> Option<&(PageTime, Asked)> {
        let index = number.checked_sub(1)?;
        self.sent.get(usize::try_from(index).ok()?)
    }

    /// Follow attempt `number` with the next one, once.
    fn follow(&mut self, number: u32, wait_ms: u32) -> Step {
        if number != self.attempts() || number <= self.followed {
            return Step::Nothing;
        }
        self.followed = number;
        Step::Send {
            after: number,
            wait_ms,
        }
    }
}

#[derive(Debug)]
pub struct WallTaps {
    page_id: String,
    clock: ServerClock,
    /// The newest change known on this start of the server, and the newest
    /// one by another device.
    changed_at: u64,
    other_changed_at: u64,
    /// The newest change that the wall itself was heard of with, not only in the
    /// answer to a tap: what is on it is known up to here.
    told_at: u64,
    /// The line said what is on the wall after the last tap began. When that
    /// changed comes in a message of its own, right after it.
    is_shown: bool,
    last_seq: u64,
    pending: Option<Pending>,
    failed_seq: Option<u64>,
    sent: VecDeque<(u64, TapAction)>,
    report: Option<TapReport>,
}

impl WallTaps {
    pub fn new(page_id: String) -> Self {
        Self {
            page_id,
            clock: ServerClock::default(),
            changed_at: 0,
            other_changed_at: 0,
            told_at: 0,
            is_shown: false,
            last_seq: 0,
            pending: None,
            failed_seq: None,
            sent: VecDeque::new(),
            report: None,
        }
    }

    /// A tap: it replaces the one still waiting. Returns its number.
    pub fn begin(&mut self, action: TapAction, now: PageTime) -> u64 {
        self.end_pending(TapOutcome::Replaced, now);
        self.failed_seq = None;
        self.is_shown = false;
        self.last_seq += 1;
        if self.sent.len() == REMEMBERED_TAPS {
            self.sent.pop_front();
        }
        self.sent.push_back((self.last_seq, action));
        let after = self.clock.at_least(now).unwrap_or(0.0).floor() as i64;
        self.pending = Some(Pending {
            seq: self.last_seq,
            action,
            tapped_at: now,
            server_id: self.clock.server_id().to_string(),
            after,
            before: f64::INFINITY,
            lost_with_server: false,
            sent: Vec::new(),
            followed: 0,
            lost: 0,
            asks: 0,
            switches: 0,
            report: self.report.clone(),
        });
        self.last_seq
    }

    /// The attempt after attempt `after` of tap `seq` (0: the first one);
    /// `None` when the tap has ended, is past its deadline, or that attempt
    /// was already sent.
    pub fn attempt(&mut self, seq: u64, after: u32, now: PageTime) -> Option<Attempt> {
        let page_id = self.page_id.clone();
        let asked = self.clock.asking();
        let pending = self.pending.as_mut().filter(|tap| tap.seq == seq)?;
        let left = TAP_LIFETIME - pending.age(now);
        if left <= 0.0 || pending.lost_with_server || pending.attempts() != after {
            return None;
        }
        pending.sent.push((now, asked));
        Some(Attempt {
            number: pending.attempts(),
            action: pending.action,
            tap: WallTap {
                page_id,
                seq,
                server_id: pending.server_id.clone(),
                tapped_after: pending.after,
            },
            previous: pending.report.clone(),
            limit_ms: (left.ceil() as u32).min(ATTEMPT_LIMIT_MS),
        })
    }

    /// Attempt `number` has had no answer for [`ATTEMPT_PATIENCE_MS`]. It is
    /// still listened to.
    pub fn overdue(&mut self, seq: u64, number: u32, now: PageTime) -> Step {
        if self.pending.as_ref().is_none_or(|tap| tap.seq != seq) {
            return Step::Nothing;
        }
        match (self.check(now), self.pending.as_mut()) {
            (Step::Nothing, Some(pending)) => pending.follow(number, 0),
            (ended, _) => ended,
        }
    }

    /// The end of attempt `number` of tap `seq`.
    pub fn finish(&mut self, seq: u64, number: u32, end: AttemptEnd, now: PageTime) -> Step {
        let Some(pending) = self.pending.as_ref().filter(|tap| tap.seq == seq) else {
            return Step::Nothing;
        };
        match end {
            AttemptEnd::Answered(answer) => {
                let asked = pending.sent(number).map(|(_, asked)| asked.clone());
                match self.hear(&answer.server_id, answer.now, now, asked.as_ref()) {
                    Heard::Old => self.lost(number, now),
                    Heard::Same | Heard::New => self.answered(number, &answer, now),
                }
            }
            AttemptEnd::Unordered => match self.end_pending(TapOutcome::Confirmed, now) {
                Some(action) => Step::Confirmed {
                    action,
                    on_wall: true,
                },
                None => Step::Nothing,
            },
            AttemptEnd::Rejected(message) => {
                self.fail(TapOutcome::Failed, TapFailure::Rejected(message), now)
            }
            AttemptEnd::Lost => self.lost(number, now),
        }
    }

    /// End the waiting tap if its deadline has passed. Called whenever time
    /// may have passed unnoticed: by a timer, after every pause and when the
    /// page becomes visible again.
    pub fn check(&mut self, now: PageTime) -> Step {
        match &self.pending {
            Some(tap) if tap.lost_with_server => self.lost_to_another(now),
            Some(tap) if tap.age(now) >= TAP_LIFETIME => {
                self.fail(TapOutcome::Failed, TapFailure::NoAnswer, now)
            }
            _ => Step::Nothing,
        }
    }

    /// How long tap `seq` may still wait; `None` when it has ended.
    pub fn time_left(&self, seq: u64, now: PageTime) -> Option<u32> {
        let pending = self.pending.as_ref().filter(|tap| tap.seq == seq)?;
        Some((TAP_LIFETIME - pending.age(now)).max(0.0).ceil() as u32)
    }

    /// For a read of the wall that the page sends now.
    pub fn asking(&self) -> Asked {
        self.clock.asking()
    }

    /// The page must read the wall to learn which server runs.
    pub fn in_doubt(&self) -> bool {
        self.clock.in_doubt()
    }

    /// The wall state of a live event. What counts is the time IN it.
    pub fn wall_news(&mut self, wall: &WallState, now: PageTime) -> WallNews {
        self.wall_state(wall, now, None)
    }

    /// The answer to a read of the wall.
    pub fn wall_read(&mut self, wall: &WallState, asked: &Asked, now: PageTime) -> WallNews {
        self.wall_state(wall, now, Some(asked))
    }

    fn wall_state(&mut self, wall: &WallState, now: PageTime, asked: Option<&Asked>) -> WallNews {
        let heard = self.hear(&wall.server_id, wall.now, now, asked);
        if heard == Heard::Old {
            return WallNews::Old;
        }
        self.told_at = self.told_at.max(wall.changed_at);
        if wall.changed_at <= self.changed_at {
            return if heard == Heard::New {
                WallNews::OtherDevice
            } else {
                WallNews::Old
            };
        }
        self.changed_at = wall.changed_at;
        match &wall.source {
            Some(source) if source.page_id == self.page_id => self.own_news(source.seq, now),
            _ => {
                self.other_changed_at = wall.changed_at;
                WallNews::OtherDevice
            }
        }
    }

    /// The action still waiting for its answer.
    pub fn pending(&self) -> Option<&TapAction> {
        self.pending.as_ref().map(|tap| &tap.action)
    }

    /// What the page claims to have proven about the waiting tap: on this
    /// server it was made between these two times.
    #[cfg(test)]
    fn proven(&self) -> Option<(u64, &str, i64, f64)> {
        let tap = self.pending.as_ref()?;
        Some((tap.seq, &tap.server_id, tap.after, tap.before))
    }

    fn own_news(&mut self, seq: u64, now: PageTime) -> WallNews {
        let confirms = if self.pending.as_ref().is_some_and(|tap| tap.seq == seq) {
            self.end_pending(TapOutcome::Confirmed, now);
            Confirms::Pending
        } else if self.failed_seq == Some(seq) {
            self.failed_seq = None;
            Confirms::Failed
        } else {
            Confirms::Nothing
        };
        let sent = self.sent.iter().find(|(sent, _)| *sent == seq);
        WallNews::Own {
            action: sent.map(|(_, action)| *action),
            confirms,
        }
    }

    fn hear(
        &mut self,
        server_id: &str,
        server_now: u64,
        now: PageTime,
        asked: Option<&Asked>,
    ) -> Heard {
        let heard = self.clock.hear(server_id, server_now, now, asked);
        if heard == Heard::New {
            if let Some(pending) = self.pending.as_mut() {
                // Nobody knows the old server's changes any more. The page
                // knows this one and cannot prove the tap newer: stay safe.
                let newest_other = i64::try_from(self.other_changed_at).unwrap_or(i64::MAX);
                pending.lost_with_server |= newest_other > 0 && pending.after < newest_other;
                pending.server_id = server_id.to_string();
                pending.after = i64::MIN;
                pending.before = f64::INFINITY;
                pending.switches += 1;
                if pending.switches <= MAX_SWITCHES {
                    pending.asks = 0;
                }
            }
            self.changed_at = 0;
            self.other_changed_at = 0;
            self.told_at = 0;
        }
        if heard != Heard::Old {
            if let Some(pending) = self.pending.as_mut() {
                pending.raise_after(server_now, now);
            }
        }
        heard
    }

    /// An answer to the waiting tap from the running server.
    fn answered(&mut self, number: u32, answer: &TapAnswer, now: PageTime) -> Step {
        let on_wall = answer.changed_at >= self.changed_at;
        // Never lower: the answer may have been overtaken by a live event.
        self.changed_at = self.changed_at.max(answer.changed_at);
        self.other_changed_at = self.other_changed_at.max(answer.other_changed_at);
        if answer.applied {
            return match self.end_pending(TapOutcome::Confirmed, now) {
                Some(action) => Step::Confirmed { action, on_wall },
                None => Step::Nothing,
            };
        }
        let Some(pending) = self.pending.as_mut() else {
            return Step::Nothing;
        };
        // The server answered after this attempt was sent, so at that time
        // the tap was at least as old as when the attempt left the page.
        let sent = pending.sent(number).map(|(sent, _)| *sent);
        if let Some(sent) = sent {
            // It may be long by the drift.
            let age = sent.at_least_since(pending.tapped_at) * (1.0 - DRIFT);
            let before = answer.now as f64 + 1.0 + CLOCK_SLACK_MS - age;
            pending.before = pending.before.min(before);
        }
        // 0: nobody else has changed the wall since the server started.
        let newest_other = answer.other_changed_at;
        let proven_older = newest_other > 0 && newest_other as f64 > pending.before;
        if proven_older
            || pending.lost_with_server
            || answer.refusal == Some(TapRefusal::Superseded)
        {
            return self.lost_to_another(now);
        }
        if pending.age(now) >= TAP_LIFETIME {
            return self.fail(TapOutcome::Failed, TapFailure::NoAnswer, now);
        }
        let proven_newer =
            newest_other == 0 || pending.after >= i64::try_from(newest_other).unwrap_or(i64::MAX);
        if pending.asks < MAX_ASKS {
            pending.asks += 1;
            // Whatever is still open carries less than this answer proved.
            let newest = pending.attempts();
            pending.followed = newest;
            return Step::Send {
                after: newest,
                wait_ms: 0,
            };
        }
        if proven_newer {
            return self.lost(number, now);
        }
        self.lost_to_another(now)
    }

    /// The line said what is on the wall, a verse or none.
    pub fn shown(&mut self) {
        self.is_shown = true;
    }

    /// Somebody else changed the wall after the tap.
    fn lost_to_another(&mut self, now: PageTime) -> Step {
        let is_told = self.is_shown || self.told_at >= self.other_changed_at;
        self.fail(
            TapOutcome::Refused,
            TapFailure::OtherDevice { is_told },
            now,
        )
    }

    /// Attempt `number` ended without an answer that counts.
    fn lost(&mut self, number: u32, now: PageTime) -> Step {
        let step = self.check(now);
        if step != Step::Nothing {
            return step;
        }
        let Some(pending) = self.pending.as_mut() else {
            return Step::Nothing;
        };
        let pause = RETRY_PAUSES_MS[pending.lost.min(RETRY_PAUSES_MS.len() - 1)];
        let step = pending.follow(number, pause);
        if step != Step::Nothing {
            pending.lost += 1;
        }
        step
    }

    fn fail(&mut self, outcome: TapOutcome, failure: TapFailure, now: PageTime) -> Step {
        let seq = self.pending.as_ref().map(|tap| tap.seq);
        match self.end_pending(outcome, now) {
            Some(action) => {
                self.failed_seq = seq;
                Step::Failed { action, failure }
            }
            None => Step::Nothing,
        }
    }

    /// End the waiting tap and keep its measurement for the next one.
    fn end_pending(&mut self, outcome: TapOutcome, now: PageTime) -> Option<TapAction> {
        let ended = self.pending.take()?;
        let elapsed = now.monotonic - ended.tapped_at.monotonic;
        let elapsed = elapsed.clamp(0.0, f64::from(MAX_REPORTED_MS));
        self.report = Some(TapReport {
            seq: ended.seq,
            round_trip_ms: elapsed.round() as u32,
            attempts: ended.attempts().clamp(1, MAX_REPORTED_ATTEMPTS),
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
mod tests;
