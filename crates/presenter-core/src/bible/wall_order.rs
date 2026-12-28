//! The order of the wall's changes (#1009): which tap may still change it.
//! Pure, and here rather than in the server, so the tablet's host tests run
//! against the real one.
//!
//! Every time below is the SERVER's own clock: milliseconds since this start.
//! A tap carries `tapped_after`, a server time it is proven to come after
//! (never an estimate, see the tablet's `server_clock.rs`). It is applied
//! only if
//! 1. it is for this start of the server,
//! 2. no newer tap of its page was applied,
//! 3. `now <= tapped_after + TAP_LIFETIME_MS`: it is proven not too old, so a
//!    request that was on its way for longer is refused,
//! 4. `tapped_after >=` the newest change by any OTHER source: it is proven
//!    newer than all of them. The page's own changes are ordered by rule 2.
//!
//! The server checks and records under one lock (the memory of `presenter-program`).
//! No clock of one device is ever compared with a clock of another.

use super::wall_tap::{TapAnswer, TapRefusal, TapSource, WallState, WallTap, TAP_LIFETIME_MS};
use std::collections::VecDeque;

/// How many pages' newest taps are remembered. Only an APPLIED tap takes a
/// place, so a page is forgotten only after this many other pages changed
/// the wall; whatever it still has on the way then fails rule 4.
const MAX_PAGES: usize = 64;

#[derive(Debug)]
struct Page {
    id: String,
    newest_seq: u64,
    /// When its newest applied tap changed the wall.
    changed_at: u64,
}

#[derive(Debug)]
pub struct WallOrder {
    server_id: String,
    /// The newest change: its time (0: none since the start) and its tap.
    changed_at: u64,
    source: Option<TapSource>,
    /// The newest change NOT made by `source`'s page.
    other_changed_at: u64,
    /// The least recently applied first.
    pages: VecDeque<Page>,
}

/// What to do with a tap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapVerdict {
    Apply,
    /// Already on the wall (a retry) or refused: answer, change nothing.
    Answer(TapAnswer),
}

impl WallOrder {
    /// `server_id` is new for every start of the server.
    pub fn new(server_id: String) -> Self {
        Self {
            server_id,
            changed_at: 0,
            source: None,
            other_changed_at: 0,
            pages: VecDeque::new(),
        }
    }

    /// The newest change and the time now (`elapsed_ms` since the start).
    pub fn state(&self, elapsed_ms: u64) -> WallState {
        WallState {
            server_id: self.server_id.clone(),
            now: self.now(elapsed_ms),
            changed_at: self.changed_at,
            source: self.source.clone(),
        }
    }

    pub fn judge(&self, tap: &WallTap, elapsed_ms: u64) -> TapVerdict {
        let refuse = |refusal| {
            let answer = self.answer(tap, elapsed_ms);
            TapVerdict::Answer(TapAnswer {
                refusal: Some(refusal),
                ..answer
            })
        };
        if tap.server_id != self.server_id {
            return refuse(TapRefusal::OtherServer);
        }
        if let Some(page) = self.pages.iter().find(|page| page.id == tap.page_id) {
            if tap.seq < page.newest_seq {
                return refuse(TapRefusal::Superseded);
            }
            if tap.seq == page.newest_seq {
                // A retry: on the wall only while nothing has changed it since.
                return if page.changed_at == self.changed_at {
                    TapVerdict::Answer(self.applied(tap, elapsed_ms))
                } else {
                    refuse(TapRefusal::Superseded)
                };
            }
        }
        if at(self.now(elapsed_ms)) > tap.tapped_after.saturating_add(TAP_LIFETIME_MS) {
            return refuse(TapRefusal::Expired);
        }
        // 0 is no change at all, not one at time 0: a tap from just before
        // the start (`tapped_after` below 0) has nothing to lose against.
        let other = self.newest_from_others(&tap.page_id);
        if other > 0 && tap.tapped_after < at(other) {
            return refuse(TapRefusal::NotNewest);
        }
        TapVerdict::Apply
    }

    /// Record a change that is being made now; returns the new state.
    pub fn record(&mut self, source: Option<TapSource>, elapsed_ms: u64) -> WallState {
        if page_of(source.as_ref()) != page_of(self.source.as_ref()) {
            self.other_changed_at = self.changed_at;
        }
        // Later than every time handed out before, so "not before this time"
        // can never be taken for "after this change" (and 0 stays "none").
        let changed_at = self.now(elapsed_ms) + 1;
        if let Some(source) = &source {
            self.pages.retain(|page| page.id != source.page_id);
            if self.pages.len() == MAX_PAGES {
                self.pages.pop_front();
            }
            self.pages.push_back(Page {
                id: source.page_id.clone(),
                newest_seq: source.seq,
                changed_at,
            });
        }
        self.changed_at = changed_at;
        self.source = source;
        self.state(elapsed_ms)
    }

    /// The answer to the tap that made the newest change.
    pub fn applied(&self, tap: &WallTap, elapsed_ms: u64) -> TapAnswer {
        TapAnswer {
            applied: true,
            ..self.answer(tap, elapsed_ms)
        }
    }

    fn answer(&self, tap: &WallTap, elapsed_ms: u64) -> TapAnswer {
        TapAnswer {
            applied: false,
            refusal: None,
            server_id: self.server_id.clone(),
            now: self.now(elapsed_ms),
            changed_at: self.changed_at,
            other_changed_at: self.newest_from_others(&tap.page_id),
        }
    }

    /// Never behind a change already made (its time is up to 1 ms ahead).
    fn now(&self, elapsed_ms: u64) -> u64 {
        elapsed_ms.max(self.changed_at)
    }

    fn newest_from_others(&self, page_id: &str) -> u64 {
        if page_of(self.source.as_ref()) == Some(page_id) {
            self.other_changed_at
        } else {
            self.changed_at
        }
    }
}

fn page_of(source: Option<&TapSource>) -> Option<&str> {
    source.map(|source| source.page_id.as_str())
}

/// A server time next to `tapped_after`, which may be before the start.
fn at(time: u64) -> i64 {
    i64::try_from(time).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "server-1";

    fn tap(page_id: &str, seq: u64, tapped_after: u64) -> WallTap {
        WallTap {
            page_id: page_id.to_string(),
            seq,
            server_id: SERVER.to_string(),
            tapped_after: at(tapped_after),
        }
    }

    fn order() -> WallOrder {
        WallOrder::new(SERVER.to_string())
    }

    fn refusal(verdict: &TapVerdict) -> Option<TapRefusal> {
        match verdict {
            TapVerdict::Answer(answer) => answer.refusal,
            TapVerdict::Apply => None,
        }
    }

    /// Apply a tap the order accepts; returns the time of its change.
    fn apply(order: &mut WallOrder, tap: &WallTap, now: u64) -> u64 {
        assert_eq!(order.judge(tap, now), TapVerdict::Apply, "{tap:?}");
        order.record(Some(tap.source()), now).changed_at
    }

    #[test]
    fn a_tap_must_be_proven_newer_than_the_newest_change_of_every_other_source() {
        let mut order = order();
        apply(&mut order, &tap("a", 1, 0), 1_000);
        // The page's own change does not count.
        let own = apply(&mut order, &tap("a", 2, 0), 1_500);
        let late = order.judge(&tap("b", 1, own - 1), 2_000);
        assert_eq!(refusal(&late), Some(TapRefusal::NotNewest));
        let by_b = apply(&mut order, &tap("b", 1, own), 2_000);
        assert_eq!(by_b, 2_001);
        apply(&mut order, &tap("b", 2, own), 2_100);

        // For `a` every change of `b` counts, so the newest one does.
        let late = order.judge(&tap("a", 3, 2_100), 2_200);
        assert_eq!(refusal(&late), Some(TapRefusal::NotNewest));
        apply(&mut order, &tap("a", 3, 2_101), 2_200);
        apply(&mut order, &tap("a", 4, 2_101), 2_300);

        let clear = order.record(None, 3_000).changed_at;
        let newest = order.record(None, 3_000).changed_at;
        assert_eq!(
            (clear, newest),
            (3_001, 3_002),
            "each change has its own time"
        );
        for page in ["a", "b", "new"] {
            let late = order.judge(&tap(page, 9, clear), 3_500);
            assert_eq!(refusal(&late), Some(TapRefusal::NotNewest), "{page}");
            let TapVerdict::Answer(answer) = late else {
                panic!("an answer");
            };
            assert_eq!((answer.now, answer.other_changed_at), (3_500, newest));
            let fresh = order.judge(&tap(page, 9, newest), 3_500);
            assert_eq!(fresh, TapVerdict::Apply, "{page}");
        }
    }

    #[test]
    fn a_tap_is_refused_once_it_may_be_older_than_its_lifetime() {
        let mut order = order();
        let lifetime = u64::try_from(TAP_LIFETIME_MS).expect("positive");
        let late = tap("a", 1, 500);
        assert_eq!(order.judge(&late, 500 + lifetime), TapVerdict::Apply);
        let expired = order.judge(&late, 501 + lifetime);
        assert_eq!(refusal(&expired), Some(TapRefusal::Expired));

        // Tapped before this start of the server: fine while it is fresh.
        let mut before = tap("a", 1, 0);
        before.tapped_after = -4_000;
        assert_eq!(order.judge(&before, 6_000), TapVerdict::Apply);
        let expired = order.judge(&before, 6_001);
        assert_eq!(refusal(&expired), Some(TapRefusal::Expired));
        // Any change since the start is newer than it.
        order.record(None, 0);
        let late = order.judge(&before, 10);
        assert_eq!(refusal(&late), Some(TapRefusal::NotNewest));

        // The retry of an applied tap is confirmed however late it comes.
        let applied = tap("b", 1, 1);
        let changed_at = apply(&mut order, &applied, 20);
        let TapVerdict::Answer(retry) = order.judge(&applied, 900_000) else {
            panic!("an answer");
        };
        assert!(retry.applied && retry.refusal.is_none());
        assert_eq!((retry.changed_at, retry.now), (changed_at, 900_000));
    }

    #[test]
    fn another_start_of_the_server_takes_nothing_for_the_old_one() {
        let order = WallOrder::new("server-2".to_string());
        for mut old in [tap("a", 1, 0), tap("a", 1, 5_000)] {
            let refused = order.judge(&old, 5_000);
            assert_eq!(refusal(&refused), Some(TapRefusal::OtherServer));
            old.server_id = String::new();
            let refused = order.judge(&old, 5_000);
            assert_eq!(refusal(&refused), Some(TapRefusal::OtherServer));
            let TapVerdict::Answer(answer) = refused else {
                panic!("an answer");
            };
            assert_eq!(answer.server_id, "server-2");
            assert_eq!((answer.now, answer.other_changed_at), (5_000, 0));
        }
    }

    #[test]
    fn a_time_handed_out_before_a_change_never_proves_a_tap_newer() {
        let mut order = order();
        // All in the same millisecond.
        let before = order.state(700).now;
        let change = order.record(None, 700);
        let late = order.judge(&tap("a", 1, before), 700);
        assert_eq!(refusal(&late), Some(TapRefusal::NotNewest));
        assert_eq!(change.now, change.changed_at);
        let after = order.judge(&tap("a", 1, change.now), 700);
        assert_eq!(after, TapVerdict::Apply);
    }

    #[test]
    fn a_judged_tap_takes_no_place() {
        let mut order = order();
        for n in 0..1_000 {
            order.judge(&tap(&format!("page-{n}"), 1, 0), 10);
        }
        assert!(order.pages.is_empty());
        order.record(None, 10);
        assert!(order.pages.is_empty());
    }

    #[test]
    fn a_forgotten_page_still_cannot_bring_an_old_tap_back() {
        let mut order = order();
        let made = apply(&mut order, &tap("victim", 5, 0), 10);
        for n in 0..MAX_PAGES {
            let page = format!("page-{n}");
            let newest = order.state(0).changed_at;
            apply(&mut order, &tap(&page, 1, newest), 10);
            assert!(order.pages.len() <= MAX_PAGES);
        }
        assert_eq!(order.pages.len(), MAX_PAGES);
        assert!(order.pages.iter().all(|page| page.id != "victim"));
        for seq in [4, 5] {
            let late = order.judge(&tap("victim", seq, made), 20);
            assert_eq!(refusal(&late), Some(TapRefusal::NotNewest), "{seq}");
        }
    }

    #[test]
    fn a_page_that_keeps_tapping_is_not_forgotten() {
        let mut order = order();
        for n in 0..MAX_PAGES as u64 * 2 {
            let newest = order.state(0).changed_at;
            let newest = apply(&mut order, &tap("busy", n + 1, newest), 10);
            apply(&mut order, &tap(&format!("page-{n}"), 1, newest), 10);
        }
        let newest = order.state(0).changed_at;
        let late = order.judge(&tap("busy", 1, newest), 10);
        assert_eq!(refusal(&late), Some(TapRefusal::Superseded));
    }
}
