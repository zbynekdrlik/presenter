//! What the page can PROVE about the server's clock (#1009), without ever
//! comparing the two devices' clocks.
//!
//! A message the server stamped `now` proves one thing when it arrives: the
//! server's clock is at least `now`. How long it was on its way is unknown,
//! so this is a lower bound, and everything built on it stays one. A message
//! that was late only makes the bound weaker, never wrong.
//!
//! Which server runs (second review of #1009): one presenter process serves
//! at a time. An ANSWER to a request sent while the page knew server K came
//! from a server that ran after K had sent its message, so if it is another
//! one, that one is newer. Only such an answer switches the server, and only
//! while K is still the one the page knows. Anything else from another server
//! (a live event, an answer to a request sent before a switch) is late or
//! unproven: it changes nothing and puts the page in doubt, which a read of
//! the wall sent after it settles. Arrival order and wall clocks prove
//! nothing and are never used.

/// Off by this much at most: both clocks tick in whole milliseconds, and a
/// few changes in the same millisecond move the server's a little ahead.
pub const CLOCK_SLACK_MS: f64 = 5.0;

/// Two clocks may run apart by at most this share (0.1 %; real ones stay
/// below 0.02 %). Every time the page measures is counted with it, in the
/// direction that claims less.
///
/// What the proofs need: the server's clock runs while it serves (the server
/// host never sleeps; a sleeping TABLET is allowed for), and the page's
/// clocks stay within this share of it while they run.
pub const DRIFT: f64 = 0.001;

/// The page's time, from two clocks: `performance.now()` may stand still
/// while the tablet sleeps, `Date.now()` may be set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTime {
    pub monotonic: f64,
    pub wall: f64,
}

impl PageTime {
    /// Both elapsed times; which one is right is unknown.
    fn since(self, earlier: Self) -> (f64, f64) {
        (
            (self.monotonic - earlier.monotonic).max(0.0),
            (self.wall - earlier.wall).max(0.0),
        )
    }

    /// The shorter one: where too much time would claim too much.
    pub fn at_least_since(self, earlier: Self) -> f64 {
        let (monotonic, wall) = self.since(earlier);
        monotonic.min(wall)
    }

    /// The longer one: a tap's age, where too little would claim too much.
    pub fn at_most_since(self, earlier: Self) -> f64 {
        let (monotonic, wall) = self.since(earlier);
        monotonic.max(wall)
    }
}

/// Which server start a message came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// The one the page knows.
    Same,
    /// A newer one (a restart), or the first message.
    New,
    /// Another one that is not proven newer: late, or not known yet. Its
    /// message means nothing now.
    Old,
}

/// What the page knew when it SENT a request; its answer is heard with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    server_id: String,
    /// How many messages of other servers the page had heard then.
    doubts: u64,
}

#[derive(Debug, Default)]
pub struct ServerClock {
    server_id: String,
    /// A server time and when the page received it.
    stamp: Option<(u64, PageTime)>,
    /// Messages of other servers heard so far, and the newest of them that a
    /// read has not settled yet (0: none).
    doubts: u64,
    unsettled: u64,
}

impl ServerClock {
    /// Empty until the first message.
    pub fn server_id(&self) -> &str {
        &self.server_id
    }

    /// For a request the page sends now.
    pub fn asking(&self) -> Asked {
        Asked {
            server_id: self.server_id.clone(),
            doubts: self.doubts,
        }
    }

    /// Another server has been heard, and it is not known which one runs.
    pub fn in_doubt(&self) -> bool {
        self.unsettled > 0
    }

    /// A message stamped `now` arrived at `at`. `_asked`: it answers this
    /// request; `None`: the server sent it on its own (a live event).
    pub fn hear(
        &mut self,
        server_id: &str,
        now: u64,
        at: PageTime,
        asked: Option<&Asked>,
    ) -> Heard {
        // Whatever the known server answers to a request sent after a doubt
        // proves that it still runs: the other one was older.
        let current = asked.filter(|asked| asked.server_id == self.server_id);
        if self.stamp.is_some() && server_id == self.server_id {
            if current.is_some_and(|asked| asked.doubts >= self.unsettled) {
                self.unsettled = 0;
            }
            // The better bound stays: a message may have been late.
            if self.at_least(at).is_none_or(|known| now as f64 >= known) {
                self.stamp = Some((now, at));
            }
            return Heard::Same;
        }
        if self.stamp.is_some() && current.is_none() {
            self.doubts += 1;
            self.unsettled = self.doubts;
            return Heard::Old;
        }
        // The first message, or the answer of a newer server.
        if current.is_some_and(|asked| asked.doubts < self.unsettled) {
            // The messages heard since it was sent may be newer still.
            self.doubts += 1;
            self.unsettled = self.doubts;
        } else {
            self.unsettled = 0;
        }
        self.server_id = server_id.to_string();
        self.stamp = Some((now, at));
        Heard::New
    }

    /// A time the server's clock has certainly reached at `at`; `None`
    /// before the first message.
    pub fn at_least(&self, at: PageTime) -> Option<f64> {
        let (now, heard_at) = self.stamp?;
        let elapsed = at.at_least_since(heard_at) * (1.0 - DRIFT) - CLOCK_SLACK_MS;
        Some(now as f64 + elapsed.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(monotonic: f64, wall: f64) -> PageTime {
        PageTime { monotonic, wall }
    }

    #[test]
    fn a_stopped_or_a_set_clock_only_weakens_the_bound() {
        let start = at(1_000.0, 50_000.0);
        // Slept for 60 s: only the wall clock went on.
        let woke = at(1_100.0, 110_000.0);
        assert_eq!(woke.at_least_since(start), 100.0);
        assert_eq!(woke.at_most_since(start), 60_000.0);
        // Set back by an hour, and forward by one.
        let back = at(1_100.0, 50_100.0 - 3_600_000.0);
        assert_eq!(back.at_least_since(start), 0.0);
        assert_eq!(back.at_most_since(start), 100.0);
        let forward = at(1_100.0, 50_100.0 + 3_600_000.0);
        assert_eq!(forward.at_least_since(start), 100.0);
        assert_eq!(forward.at_most_since(start), 3_600_100.0);
    }

    #[test]
    fn the_bound_grows_slower_than_any_real_clock_and_never_starts_ahead() {
        let mut clock = ServerClock::default();
        assert_eq!(clock.at_least(at(0.0, 0.0)), None);
        assert_eq!(clock.hear("server-1", 700, at(0.0, 0.0), None), Heard::New);
        assert_eq!(clock.at_least(at(0.0, 0.0)), Some(700.0));
        assert_eq!(clock.at_least(at(5.0, 5.0)), Some(700.0));
        assert_eq!(clock.at_least(at(1_000.0, 1_000.0)), Some(1_694.0));
        let hour = clock.at_least(at(3_600_000.0, 3_600_000.0));
        assert_eq!(hour, Some(700.0 + 3_596_400.0 - 5.0));
    }

    #[test]
    fn a_late_message_never_replaces_a_better_bound() {
        let mut clock = ServerClock::default();
        clock.hear("server-1", 1_000, at(0.0, 0.0), None);
        // Stamped 1 500 but ten seconds on its way: the page knows better.
        let now = at(10_500.0, 10_500.0);
        assert_eq!(clock.hear("server-1", 1_500, now, None), Heard::Same);
        assert_eq!(clock.at_least(now), Some(1_000.0 + 10_489.5 - 5.0));
        assert_eq!(clock.hear("server-1", 11_600, now, None), Heard::Same);
        assert_eq!(clock.at_least(now), Some(11_600.0));
    }

    #[test]
    fn a_restart_starts_again_and_late_messages_from_before_it_are_old() {
        let mut clock = ServerClock::default();
        clock.hear("server-1", 900_000, at(0.0, 0.0), None);
        let now = at(100.0, 100.0);
        let asked = clock.asking();
        assert_eq!(clock.hear("server-2", 40, now, Some(&asked)), Heard::New);
        assert_eq!(clock.server_id(), "server-2");
        assert_eq!(clock.at_least(now), Some(40.0));
        assert_eq!(clock.hear("server-1", 900_100, now, None), Heard::Old);
        assert_eq!(clock.server_id(), "server-2");
        assert_eq!(clock.at_least(now), Some(40.0));
    }

    #[test]
    fn any_number_of_restarts_is_followed_by_answers() {
        let mut clock = ServerClock::default();
        for n in 0..50 {
            let (asked, id) = (clock.asking(), format!("server-{n}"));
            let heard = clock.hear(&id, 1, at(0.0, 0.0), Some(&asked));
            assert_eq!((heard, clock.server_id()), (Heard::New, id.as_str()));
        }
        assert!(!clock.in_doubt());
    }

    #[test]
    fn the_overtaken_answer_of_an_old_server_changes_nothing() {
        let now = at(0.0, 0.0);
        let mut clock = ServerClock::default();
        // The page opens and reads the wall. A restart; the new server's
        // live event is there first.
        let first_read = clock.asking();
        assert_eq!(clock.hear("new", 100, now, None), Heard::New);
        let late = clock.hear("old", 900_000, now, Some(&first_read));
        assert_eq!((late, clock.server_id()), (Heard::Old, "new"));
        assert_eq!(clock.at_least(now), Some(100.0));
        assert_eq!(clock.hear("new", 200, now, None), Heard::Same);
    }

    #[test]
    fn a_server_between_two_restarts_never_replaces_a_newer_one() {
        let now = at(0.0, 0.0);
        let mut clock = ServerClock::default();
        clock.hear("server-1", 900_000, now, None);
        // Both reads left while the page knew server 1; the second one was
        // answered by server 3 and is there first.
        let (first, second) = (clock.asking(), clock.asking());
        assert_eq!(clock.hear("server-3", 10, now, Some(&second)), Heard::New);
        assert_eq!(clock.hear("server-2", 500, now, Some(&first)), Heard::Old);
        assert_eq!(clock.server_id(), "server-3");
        // A read from after that shows which one runs.
        assert!(clock.in_doubt());
        let asked = clock.asking();
        let heard = clock.hear("server-3", 600, now, Some(&asked));
        assert_eq!((heard, clock.in_doubt()), (Heard::Same, false));
    }

    #[test]
    fn a_live_event_never_changes_the_server_but_asks_for_a_read() {
        let now = at(0.0, 0.0);
        let mut clock = ServerClock::default();
        // Whatever comes first counts: here a late event of the old server.
        assert_eq!(clock.hear("old", 900_000, now, None), Heard::New);
        assert!(!clock.in_doubt());
        assert_eq!(clock.hear("new", 100, now, None), Heard::Old);
        assert_eq!((clock.server_id(), clock.in_doubt()), ("old", true));
        // Another event of the known server proves nothing either.
        assert_eq!(clock.hear("old", 900_100, now, None), Heard::Same);
        assert!(clock.in_doubt());

        let asked = clock.asking();
        assert_eq!(clock.hear("new", 200, now, Some(&asked)), Heard::New);
        assert_eq!((clock.server_id(), clock.in_doubt()), ("new", false));
        let late = clock.hear("old", 900_200, now, Some(&asked));
        assert_eq!((late, clock.server_id()), (Heard::Old, "new"));
    }

    #[test]
    fn a_read_sent_before_the_doubt_does_not_settle_it() {
        let now = at(0.0, 0.0);
        // The server is replaced while the read is on its way: its answer is
        // newer than what the page knew, the event's sender newer still.
        for answer in ["server-1", "server-2"] {
            let mut clock = ServerClock::default();
            clock.hear("server-1", 900_000, now, None);
            let read = clock.asking();
            assert_eq!(clock.hear("server-3", 10, now, None), Heard::Old);
            clock.hear(answer, 900_100, now, Some(&read));
            assert_eq!((clock.server_id(), clock.in_doubt()), (answer, true));
            let read = clock.asking();
            assert_eq!(clock.hear("server-3", 90, now, Some(&read)), Heard::New);
            assert!(!clock.in_doubt());
        }
    }
}
