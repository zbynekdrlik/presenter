//! What must happen on the wall (#1009 review). Each scenario plays the real
//! server ordering against the real page logic (`sim.rs`).

use super::sim::{link, Change, End, Link, Sim, LOST};

/// From here on the link of the random restarts is good again.
const CALM: f64 = 45_000.0;

/// A tap lives this long; after it nothing may bring its verse up.
const LIFETIME: f64 = 10_000.0;

fn only(sim: &Sim) -> &super::sim::Tap {
    assert_eq!(sim.taps.len(), 1);
    &sim.taps[0]
}

// ── Finding 1: a newer tap never loses to an older change ──────────────────

#[test]
fn a_newer_tap_wins_after_a_lost_first_attempt_and_a_missed_change() {
    let mut sim = Sim::new();
    sim.other_clear(1_000.0, None);
    sim.tap("a", 11_000.0);
    sim.link(|t| {
        if t < 11_500.0 {
            LOST
        } else {
            link(150.0, 150.0)
        }
    });
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
    assert_eq!(only(&sim).end, End::Shown);
}

#[test]
fn a_newer_tap_wins_when_the_old_changes_event_arrives_after_it() {
    let mut sim = Sim::new();
    // Changed at 1 s; the stalled socket delivers it 50 ms after the tap.
    sim.other_clear(1_000.0, Some(10_050.0));
    sim.tap("a", 11_000.0);
    sim.link(|_| link(30.0, 30.0));
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
    assert_eq!(only(&sim).end, End::Shown);
}

#[test]
fn the_first_tap_of_a_page_wins_over_a_slow_link() {
    let mut sim = Sim::new_page();
    sim.tap("a", 100.0);
    sim.link(|_| link(550.0, 550.0));
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
    assert_eq!(only(&sim).end, End::Shown);
}

#[test]
fn a_newer_clear_wins_like_a_newer_verse() {
    let mut sim = Sim::new();
    sim.tap("a", 500.0);
    sim.other_clear(1_000.0, Some(10_050.0));
    sim.tap_clear(11_000.0);
    sim.run();
    assert_eq!(sim.wall, None);
    assert_eq!(sim.taps[1].end, End::Shown);
}

#[test]
fn several_changes_before_the_tap_do_not_stop_it() {
    let mut sim = Sim::new();
    for at in [1_000.0, 2_000.0, 5_000.0, 9_000.0] {
        sim.other_clear(at, None);
    }
    sim.other_clear(10_000.0, Some(1_020.0));
    sim.tap("a", 11_000.0);
    sim.link(|_| link(200.0, 200.0));
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
}

#[test]
fn a_refusal_never_makes_the_page_forget_what_it_knows() {
    // A page that has not heard from the server yet, so the tap is refused.
    let mut sim = Sim::new_page();
    // The first change is not known, the second one's event overtakes the
    // refusal of the tap between them. The tap loses (it is older).
    sim.other_clear(1_000.0, None);
    sim.tap("a", 2_000.0);
    sim.link(|t| {
        if t < 3_000.0 {
            link(10.0, 400.0)
        } else {
            link(600.0, 600.0)
        }
    });
    sim.other_clear(2_100.0, Some(50.0));
    // The next tap knows both changes; its slow link must not matter.
    sim.tap("b", 60_000.0);
    sim.run();
    assert_eq!(sim.taps[0].end, End::NotShown);
    assert_eq!(sim.wall.as_deref(), Some("b"));
    assert_eq!(sim.taps[1].end, End::Shown);
}

// ── An older tap never beats a newer change ────────────────────────────────

#[test]
fn an_older_tap_never_beats_a_newer_change() {
    for event in [None, Some(5.0), Some(3_000.0)] {
        let mut sim = Sim::new();
        sim.tap("a", 1_000.0);
        sim.other_clear(1_200.0, event);
        // It arrives after the Clear; the first answer is lost as well.
        let mut attempt = 0;
        sim.link(move |_| {
            attempt += 1;
            if attempt == 1 {
                Link {
                    up: Some(700.0),
                    down: None,
                }
            } else {
                link(20.0, 20.0)
            }
        });
        sim.run();
        assert_eq!(sim.wall, None, "event {event:?}");
        assert_eq!(only(&sim).end, End::NotShown, "event {event:?}");
    }
}

#[test]
fn a_change_between_the_refusal_and_the_second_send_wins() {
    // A page that has not heard from the server yet, so the tap is refused.
    let mut sim = Sim::new_page();
    sim.other_clear(1_000.0, None);
    sim.tap("a", 5_000.0);
    sim.link(|_| link(100.0, 100.0));
    // The refusal leaves at 5.1 s, the second request arrives at 5.3 s.
    sim.other_clear(5_250.0, None);
    sim.run();
    assert_eq!(sim.wall, None);
    assert_eq!(only(&sim).end, End::NotShown);
}

#[test]
fn clocks_at_the_drift_limit_never_let_an_older_tap_win() {
    for rate in [0.999, 1.001] {
        for set in [-3_600_000.0, 0.0, 3_600_000.0] {
            // Another device's change 1 ms before or after the tap; the first
            // attempt is lost, the next ones go out 9 s later.
            for gap in [-1.0, 1.0] {
                let mut sim = Sim::new();
                sim.drift(rate);
                sim.set_wall_clock(500.0, set);
                sim.tap("a", 1_000.0);
                sim.other_clear(1_000.0 + gap, None);
                sim.link(|t| if t < 9_900.0 { LOST } else { link(5.0, 5.0) });
                sim.run();
                let what = format!("rate {rate}, set {set}, gap {gap}");
                if gap > 0.0 {
                    assert_eq!(sim.wall, None, "{what}");
                }
                assert_ne!(only(&sim).end, End::Waiting, "{what}");
            }
        }
    }
}

#[test]
fn a_tap_made_before_a_newer_change_stays_refused_after_the_tablet_sleeps() {
    let mut sim = Sim::new();
    sim.tap("a", 1_000.0);
    sim.sleep(1_010.0, 6_000.0);
    sim.other_clear(3_000.0, None);
    sim.link(|t| if t < 1_500.0 { LOST } else { link(10.0, 10.0) });
    sim.run();
    // Its own monotonic clock says the tap is 10 ms old at 6 s.
    assert_eq!(sim.wall, None);
    assert_eq!(only(&sim).end, End::NotShown);
}

// ── Finding 2: a restart is not another device's change ────────────────────

#[test]
fn a_tap_during_a_restart_is_shown_by_the_new_server() {
    for downtime in [1_000.0, 3_000.0, 6_000.0] {
        let mut sim = Sim::new();
        sim.restart(1_000.0, 1_000.0 + downtime);
        sim.tap("a", 1_100.0);
        sim.run();
        assert_eq!(sim.wall.as_deref(), Some("a"), "{downtime} ms down");
        assert_eq!(only(&sim).end, End::Shown, "{downtime} ms down");
    }
}

#[test]
fn a_tap_before_a_restart_loses_to_a_change_on_the_new_server() {
    let mut sim = Sim::new();
    sim.restart(1_000.0, 2_000.0);
    sim.tap("a", 1_100.0);
    sim.other_clear(2_005.0, None);
    sim.run();
    assert_eq!(sim.wall, None);
    assert_eq!(only(&sim).end, End::NotShown);
}

#[test]
fn a_known_newer_change_is_not_lost_with_the_old_server() {
    let mut sim = Sim::new();
    sim.tap("a", 1_000.0);
    sim.other_clear(1_500.0, Some(20.0));
    sim.link(|t| if t < 3_500.0 { LOST } else { link(10.0, 10.0) });
    sim.restart(2_000.0, 3_000.0);
    sim.run();
    assert_eq!(sim.wall, None);
    assert_eq!(only(&sim).end, End::NotShown);
}

#[test]
fn a_request_for_the_old_server_never_applies_on_the_new_one() {
    let mut sim = Sim::new();
    let mut attempt = 0;
    sim.link(move |_| {
        attempt += 1;
        if attempt == 1 {
            link(4_000.0, 10.0)
        } else {
            link(10.0, 10.0)
        }
    });
    // "a" is still on its way when the server restarts and "b" is shown.
    sim.tap("a", 1_000.0);
    sim.restart(1_200.0, 2_000.0);
    sim.tap("b", 2_700.0);
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("b"));
    let shown: Vec<u64> = sim.changes.iter().filter_map(|change| change.tap).collect();
    assert_eq!(shown, [sim.taps[1].seq]);
}

// ── A late message of an earlier server (second review, A) ────────────────

/// A new tap at 60 s: does the page know the running server again, and was
/// the tap shown at once? `Err` says what went wrong.
fn a_new_tap(sim: &mut Sim) -> Result<(), String> {
    sim.tap("new", 60_000.0);
    sim.run();
    let tap = sim.taps.last().ok_or("no tap")?;
    let took = tap.ended_at - tap.at;
    match (sim.knows_the_server(), sim.wall.as_deref(), &tap.end) {
        (true, Some("new"), End::Shown) if took <= 100.0 => Ok(()),
        (knows, wall, end) => Err(format!(
            "knows the server: {knows}, wall {wall:?}, tap {end:?} after {took} ms"
        )),
    }
}

#[test]
fn a_late_read_from_before_a_restart_does_not_bring_the_old_server_back() {
    // The page opens before the restart, the answer takes 5 s.
    let mut sim = Sim::new_page();
    sim.open(1_000.0);
    sim.read_link(|t| link(10.0, if t < 1_500.0 { 5_000.0 } else { 10.0 }));
    sim.restart(1_500.0, 2_000.0);
    assert_eq!(a_new_tap(&mut sim), Ok(()), "one restart");
}

#[test]
fn a_late_read_from_between_two_restarts_does_not_replace_the_newest_server() {
    // Server 2 answers the read after the first reconnect, 5 s late.
    let mut sim = Sim::new();
    sim.restart(1_000.0, 1_500.0);
    sim.read_link(|t| link(10.0, if t < 2_500.0 { 5_000.0 } else { 10.0 }));
    sim.restart(2_500.0, 3_000.0);
    assert_eq!(a_new_tap(&mut sim), Ok(()), "two restarts");
}

#[test]
fn a_late_event_from_between_two_restarts_does_not_replace_the_newest_server() {
    for delay in [100.0, 1_000.0, 7_000.0] {
        let mut sim = Sim::new();
        sim.restart(1_000.0, 1_100.0);
        sim.other_clear(1_200.0, Some(delay));
        sim.restart(1_300.0, 1_400.0);
        assert_eq!(a_new_tap(&mut sim), Ok(()), "an event {delay} ms late");
    }
}

#[test]
fn the_server_may_be_replaced_while_the_page_asks_which_one_runs() {
    // The event of server 2 makes the page ask. Server 2 answers, 900 ms on
    // its way back; server 3 starts in between, and the reconnect read fails.
    let mut sim = Sim::new();
    sim.restart(1_000.0, 1_100.0);
    sim.other_clear(1_200.0, Some(10.0));
    sim.restart(1_300.0, 1_400.0);
    sim.other_clear(1_500.0, Some(10.0));
    sim.read_link(|t| match t {
        t if t < 1_300.0 => link(10.0, 900.0),
        t if t < 2_000.0 => LOST,
        _ => link(10.0, 10.0),
    });
    assert_eq!(
        a_new_tap(&mut sim),
        Ok(()),
        "replaced while the read was on its way"
    );
}

#[test]
fn a_tap_waiting_during_two_restarts_is_shown_by_the_newest_server() {
    let mut sim = Sim::new();
    sim.restart(1_000.0, 1_500.0);
    sim.tap("a", 1_600.0);
    // The first answer comes from server 2, after it has been replaced.
    let mut attempt = 0;
    sim.link(move |_| {
        attempt += 1;
        link(10.0, if attempt == 1 { 1_500.0 } else { 10.0 })
    });
    sim.restart(1_700.0, 2_200.0);
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
    assert_eq!(only(&sim).end, End::Shown);
    assert!(sim.knows_the_server());
}

// ── Finding 3: one absolute deadline ───────────────────────────────────────

#[test]
fn fast_errors_are_retried_until_the_deadline() {
    let mut sim = Sim::new();
    sim.restart(500.0, 60_000.0);
    sim.tap("a", 1_000.0);
    sim.run();
    let tap = only(&sim);
    assert_eq!(tap.end, End::NotShown);
    let age = tap.ended_at - tap.at;
    assert!((9_000.0..=LIFETIME + 100.0).contains(&age), "{age} ms");
}

#[test]
fn a_tap_is_never_sent_after_the_tablet_slept_past_its_deadline() {
    for wake in [12_000.0, 1_800_000.0] {
        let mut sim = Sim::new();
        sim.tap("a", 1_000.0);
        sim.sleep(1_010.0, wake);
        sim.link(|t| if t < 1_500.0 { LOST } else { link(10.0, 10.0) });
        sim.run();
        assert_eq!(sim.wall, None, "awake at {wake}");
        assert_eq!(only(&sim).end, End::NotShown, "awake at {wake}");
    }
}

#[test]
fn a_request_already_on_its_way_never_applies_after_the_deadline() {
    for late in [LIFETIME + 1.0, 60_000.0] {
        let mut sim = Sim::new();
        sim.tap("a", 1_000.0);
        sim.link(move |_| link(late, 10.0));
        sim.run();
        assert_eq!(sim.wall, None, "{late} ms on its way");
        assert_eq!(only(&sim).end, End::NotShown);
    }
}

// ── A slow link is no failure ──────────────────────────────────────────────

#[test]
fn answers_slightly_over_the_attempt_limit_are_still_a_success() {
    let mut sim = Sim::new();
    sim.tap("a", 1_000.0);
    sim.link(|_| link(1_100.0, 1_100.0));
    sim.run();
    assert_eq!(sim.wall.as_deref(), Some("a"));
    assert_eq!(only(&sim).end, End::Shown);
    assert_eq!(sim.changes.len(), 1, "shown once");
}

// ── The rules, against random timelines ────────────────────────────────────

/// A small fixed generator: the same timelines on every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> f64 {
        (self.next() % limit) as f64
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.next() % n == 0
    }
}

fn random_link(seed: u64) -> impl FnMut(f64) -> Link {
    let mut random = Random(seed | 1);
    move |_| {
        let mut way = || match random.next() % 10 {
            0 => None,
            1 => Some(random.below(15_000)),
            2 | 3 => Some(random.below(3_000)),
            _ => Some(random.below(200)),
        };
        Link {
            up: way(),
            down: way(),
        }
    }
}

/// Taps, other devices' changes and a sleep at random times.
fn random_timeline(seed: u64) -> (Sim, Random) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut sim = if random.one_in(4) {
        Sim::new_page()
    } else {
        Sim::new()
    };
    for n in 0..(1 + random.next() % 4) {
        let at = 100.0 + random.below(20_000);
        sim.tap(&format!("{n}"), at);
    }
    for _ in 0..(random.next() % 4) {
        let news = (!random.one_in(3)).then(|| random.below(4_000));
        sim.other_clear(100.0 + random.below(25_000), news);
    }
    // Clocks within the limit, and either a sleep or a wall clock that is
    // set either way. Both at once is beyond what two clocks can tell
    // (`server_clock.rs`).
    sim.drift(1.0 + (random.below(2_001) - 1_000.0) / 1_000_000.0);
    if random.one_in(4) {
        let from = 100.0 + random.below(20_000);
        sim.sleep(from, from + random.below(20_000));
    } else if random.one_in(3) {
        let by = random.below(7_200_000) - 3_600_000.0;
        sim.set_wall_clock(random.below(25_000), by);
    }
    sim.link(random_link(seed));
    (sim, random)
}

/// No tap was applied too late, nor after a newer change on the same start of
/// the server, and each one has ended. How many were applied and refused.
fn check_the_rules(seed: u64, sim: &Sim) -> (usize, usize) {
    let mut applied = 0;
    for (n, change) in sim.changes.iter().enumerate() {
        let Some(seq) = change.tap else { continue };
        let tap = sim.taps.iter().find(|tap| tap.seq == seq);
        let tap = tap.unwrap_or_else(|| panic!("seed {seed}: no tap {seq}"));
        applied += 1;
        assert!(
            change.at - tap.at <= LIFETIME,
            "seed {seed}: tap {} applied {} ms after it",
            tap.name,
            change.at - tap.at
        );
        let same_server = |earlier: &&Change| earlier.server == change.server;
        for earlier in sim.changes[..n].iter().filter(same_server) {
            let newer = match earlier.tap {
                None => earlier.at > tap.at,
                Some(other) => other >= seq,
            };
            assert!(!newer, "seed {seed}: tap {} beat {earlier:?}", tap.name);
        }
    }
    assert!(
        sim.most_open <= 3,
        "seed {seed}: {} attempts open",
        sim.most_open
    );
    let mut refused = 0;
    for tap in &sim.taps {
        assert_ne!(tap.end, End::Waiting, "seed {seed}: {tap:?}");
        refused += usize::from(tap.end == End::NotShown);
    }
    (applied, refused)
}

#[test]
fn no_random_timeline_lets_an_older_tap_win_or_a_tap_apply_too_late() {
    let (mut shown, mut refused) = (0, 0);
    for seed in 1..=3_000_u64 {
        let (mut sim, _) = random_timeline(seed);
        sim.run();
        let (applied, not_shown) = check_the_rules(seed, &sim);
        shown += applied;
        refused += not_shown;
    }
    // The timelines must exercise both outcomes.
    assert!(shown > 500 && refused > 500, "{shown} / {refused}");
}

/// What nobody knows any more after a restart is the one exception: a newer
/// change on the old server the page never heard of. So the order is checked
/// on each start of the server; the 10 s and the page's proof always hold.
#[test]
fn restarts_at_random_times_keep_the_rules_on_each_start_of_the_server() {
    let (mut shown, mut on_a_new_server) = (0, 0);
    for seed in 1..=3_000_u64 {
        let (mut sim, mut random) = random_timeline(seed);
        let mut at = 100.0 + random.below(15_000);
        for _ in 0..(1 + random.next() % 2) {
            let started = at + 50.0 + random.below(4_000);
            sim.restart(at, started);
            at = started + 50.0 + random.below(8_000);
        }
        sim.run();
        shown += check_the_rules(seed, &sim).0;
        let after_a_restart = |change: &&Change| change.tap.is_some() && change.server > 1;
        on_a_new_server += sim.changes.iter().filter(after_a_restart).count();
    }
    assert!(
        shown > 500 && on_a_new_server > 500,
        "{shown} / {on_a_new_server}"
    );
}

/// Pages that open at any time, up to three restarts, and messages of any
/// server up to 15 s late. After that the page knows the running server, and
/// a tap needs two requests at most.
#[test]
fn a_tap_works_after_any_restarts_and_late_messages() {
    let mut late = 0;
    for seed in 1..=3_000_u64 {
        let (mut sim, mut random) = random_timeline(seed);
        if random.one_in(2) {
            sim.open(random.below(20_000));
        }
        let mut at = 100.0 + random.below(15_000);
        for _ in 0..(1 + random.next() % 3) {
            let started = at + 50.0 + random.below(2_000);
            sim.restart(at, started);
            sim.other_clear(started + random.below(500), Some(random.below(15_000)));
            at = started + 50.0 + random.below(4_000);
        }
        for _ in 0..(random.next() % 4) {
            sim.read(random.below(30_000));
        }
        let (mut taps, mut reads) = (random_link(seed), random_link(seed ^ 0xA5A5));
        sim.link(move |t| if t < CALM { taps(t) } else { link(10.0, 10.0) });
        sim.read_link(move |t| if t < CALM { reads(t) } else { link(10.0, 10.0) });
        // A clock set back took away the time since the page last heard the
        // server: its first tap may be refused (it cannot be proven newer).
        if sim.wall_clock_set_back() {
            sim.tap("first", 59_000.0);
        }
        assert_eq!(a_new_tap(&mut sim), Ok(()), "seed {seed}");
        check_the_rules(seed, &sim);
        late += sim.late;
    }
    // Messages of earlier servers must really come late.
    assert!(late > 500, "{late}");
}

#[test]
fn a_newer_tap_always_wins_when_the_link_is_quicker_than_the_gap() {
    for seed in 1..=2_000_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut sim = Sim::new();
        // Other changes in any number, with any event delay; the last one at
        // least 500 ms before the tap, and every answer needs < 400 ms back.
        let tap_at = 12_000.0 + random.below(30_000);
        for _ in 0..(1 + random.next() % 5) {
            let news = (!random.one_in(3)).then(|| random.below(40_000));
            sim.other_clear(random.below(11_000), news);
        }
        sim.other_clear(
            tap_at - 500.0 - random.below(500),
            Some(random.below(5_000)),
        );
        sim.tap("a", tap_at);
        let dead = random.below(5_000);
        let mut delay = Random(seed | 1);
        sim.link(move |t| {
            if t < tap_at + dead {
                LOST
            } else {
                link(delay.below(1_200), delay.below(400))
            }
        });
        sim.run();
        assert_eq!(sim.wall.as_deref(), Some("a"), "seed {seed}");
        assert_eq!(sim.taps[0].end, End::Shown, "seed {seed}");
    }
}
