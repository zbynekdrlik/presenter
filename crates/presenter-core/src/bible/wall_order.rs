//! The order of the wall's changes (#1009): which tap may still change it.
//!
//! Two rules, checked together with the wall update under one lock
//! (the server's `BibleManager::wall_order`). It is pure, and it is here and
//! not in the server, so the tablet's host tests run against the real one:
//! 1. A page's own taps are ordered by their number.
//! 2. Against everyone else: every change gets a higher revision, and a tap
//!    made before another source's newest change (it did not know that
//!    revision yet) is refused. The page's own changes never count, so quick
//!    taps need no new revision.
//!
//! No device clock is involved. The first revision is the server's own start
//! time only so that it is higher than the ones handed out before a restart.

use super::wall_tap::{TapAnswer, TapRefusal, TapSource, WallState, WallTap};
use std::collections::VecDeque;

/// How many pages' newest taps are remembered. Only an APPLIED tap takes a
/// place, so a page is forgotten only after this many other pages changed
/// the wall; whatever it still has on the way then fails rule 2.
const MAX_PAGES: usize = 64;

#[derive(Debug)]
struct Page {
    id: String,
    newest_seq: u64,
    /// The revision its newest applied tap made.
    revision: u64,
}

#[derive(Debug)]
pub struct WallOrder {
    newest: WallState,
    /// The newest revision NOT made by the source of `newest`.
    other_revision: u64,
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
    pub fn starting_at(revision: u64) -> Self {
        Self {
            newest: WallState {
                revision,
                source: None,
            },
            other_revision: revision,
            pages: VecDeque::new(),
        }
    }

    pub fn newest(&self) -> &WallState {
        &self.newest
    }

    pub fn judge(&self, tap: &WallTap) -> TapVerdict {
        if let Some(page) = self.pages.iter().find(|page| page.id == tap.page_id) {
            if tap.seq < page.newest_seq {
                return self.refuse(TapRefusal::Superseded);
            }
            if tap.seq == page.newest_seq {
                // A retry: on the wall only while nothing has changed it since.
                return if page.revision == self.newest.revision {
                    TapVerdict::Answer(applied(page.revision))
                } else {
                    self.refuse(TapRefusal::Superseded)
                };
            }
        }
        let known = self.newest_from_others(&tap.page_id)..=self.newest.revision;
        if known.contains(&tap.wall_revision) {
            TapVerdict::Apply
        } else {
            self.refuse(TapRefusal::WallChanged)
        }
    }

    /// Record a change that is being made now; returns the new newest one.
    pub fn record(&mut self, source: Option<TapSource>) -> WallState {
        if page_of(source.as_ref()) != page_of(self.newest.source.as_ref()) {
            self.other_revision = self.newest.revision;
        }
        let revision = self.newest.revision + 1;
        if let Some(source) = &source {
            self.pages.retain(|page| page.id != source.page_id);
            if self.pages.len() == MAX_PAGES {
                self.pages.pop_front();
            }
            self.pages.push_back(Page {
                id: source.page_id.clone(),
                newest_seq: source.seq,
                revision,
            });
        }
        self.newest = WallState { revision, source };
        self.newest.clone()
    }

    fn newest_from_others(&self, page_id: &str) -> u64 {
        if page_of(self.newest.source.as_ref()) == Some(page_id) {
            self.other_revision
        } else {
            self.newest.revision
        }
    }

    fn refuse(&self, refusal: TapRefusal) -> TapVerdict {
        TapVerdict::Answer(TapAnswer {
            applied: false,
            refusal: Some(refusal),
            wall_revision: self.newest.revision,
        })
    }
}

/// The answer to the tap that made `wall_revision`.
pub fn applied(wall_revision: u64) -> TapAnswer {
    TapAnswer {
        applied: true,
        refusal: None,
        wall_revision,
    }
}

fn page_of(source: Option<&TapSource>) -> Option<&str> {
    source.map(|source| source.page_id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(page_id: &str, seq: u64, wall_revision: u64) -> WallTap {
        WallTap {
            page_id: page_id.to_string(),
            seq,
            wall_revision,
        }
    }

    fn refusal(verdict: &TapVerdict) -> Option<TapRefusal> {
        match verdict {
            TapVerdict::Answer(answer) => answer.refusal,
            TapVerdict::Apply => None,
        }
    }

    /// Apply a tap the order accepts.
    fn apply(order: &mut WallOrder, tap: &WallTap) -> u64 {
        assert_eq!(order.judge(tap), TapVerdict::Apply, "{tap:?}");
        order.record(Some(tap.source())).revision
    }

    #[test]
    fn a_tap_needs_the_newest_change_of_every_other_source() {
        let mut order = WallOrder::starting_at(100);
        apply(&mut order, &tap("a", 1, 100)); // 101
        apply(&mut order, &tap("a", 2, 100)); // 102
        let other = apply(&mut order, &tap("b", 1, 102)); // 103
        apply(&mut order, &tap("b", 2, 102)); // 104
        assert_eq!(other, 103);

        let late = order.judge(&tap("a", 3, 103));
        assert_eq!(refusal(&late), Some(TapRefusal::WallChanged));
        apply(&mut order, &tap("a", 3, 104)); // 105

        // For `a` the newest other change stays b's 104 whatever `a` does;
        // for `b` it is a's 105, and then the operator's.
        apply(&mut order, &tap("a", 4, 104)); // 106
        let late = order.judge(&tap("b", 3, 105));
        assert_eq!(refusal(&late), Some(TapRefusal::WallChanged));
        assert_eq!(order.record(None).revision, 107);
        assert_eq!(order.record(None).revision, 108);
        for page in ["a", "b", "new"] {
            let late = order.judge(&tap(page, 9, 107));
            assert_eq!(refusal(&late), Some(TapRefusal::WallChanged), "{page}");
            let fresh = order.judge(&tap(page, 9, 108));
            assert_eq!(fresh, TapVerdict::Apply, "{page}");
        }
    }

    #[test]
    fn a_judged_tap_takes_no_place() {
        let mut order = WallOrder::starting_at(100);
        for n in 0..1_000 {
            order.judge(&tap(&format!("page-{n}"), 1, 0));
        }
        assert!(order.pages.is_empty());
        order.record(None);
        assert!(order.pages.is_empty());
    }

    #[test]
    fn a_forgotten_page_still_cannot_bring_an_old_tap_back() {
        let mut order = WallOrder::starting_at(100);
        let mut revision = apply(&mut order, &tap("victim", 5, 100));
        for n in 0..MAX_PAGES {
            let page = format!("page-{n}");
            assert!(order.pages.len() <= MAX_PAGES);
            revision = apply(&mut order, &tap(&page, 1, revision));
        }
        assert_eq!(order.pages.len(), MAX_PAGES);
        assert!(order.pages.iter().all(|page| page.id != "victim"));
        for seq in [4, 5] {
            let late = order.judge(&tap("victim", seq, 101));
            assert_eq!(refusal(&late), Some(TapRefusal::WallChanged), "{seq}");
        }
    }

    #[test]
    fn a_page_that_keeps_tapping_is_not_forgotten() {
        let mut order = WallOrder::starting_at(100);
        let mut revision = 100;
        for n in 0..MAX_PAGES as u64 * 2 {
            revision = apply(&mut order, &tap("busy", n + 1, revision));
            revision = apply(&mut order, &tap(&format!("page-{n}"), 1, revision));
        }
        let late = order.judge(&tap("busy", 1, revision));
        assert_eq!(refusal(&late), Some(TapRefusal::Superseded));
    }
}
