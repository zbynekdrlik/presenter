//! The state machine on its own; `scenarios.rs` has it with the real server.

use super::*;
use crate::state::test_ids;
use presenter_core::bible::wall_order::{TapVerdict, WallOrder};
use presenter_core::bible::wall_tap::TapSource;

const PAGE: &str = "page-a1b2c3d4";
const SERVER: &str = "server-1";

fn at(ms: f64) -> PageTime {
    PageTime {
        monotonic: ms,
        wall: 1.8e12 + ms,
    }
}

fn show(slide: &str) -> TapAction {
    TapAction::Show {
        presentation_id: test_ids::presentation("p"),
        slide_id: test_ids::slide(slide),
        is_empty: false,
    }
}

fn wall(now: u64, changed_at: u64, seq: Option<u64>) -> WallState {
    WallState {
        server_id: SERVER.to_string(),
        now,
        changed_at,
        source: seq.map(|seq| TapSource {
            page_id: PAGE.to_string(),
            seq,
        }),
    }
}

/// At page time 0 the page hears that the server's clock is at 100 000 and
/// that another device made the last change at 90 000.
fn taps() -> WallTaps {
    let mut taps = WallTaps::new(PAGE.to_string());
    taps.wall_news(&wall(100_000, 90_000, None), at(0.0));
    taps
}

fn answer(now: u64, changed_at: u64) -> TapAnswer {
    TapAnswer {
        applied: true,
        refusal: None,
        server_id: SERVER.to_string(),
        now,
        changed_at,
        other_changed_at: 90_000,
    }
}

fn applied(now: u64, changed_at: u64) -> AttemptEnd {
    AttemptEnd::Answered(answer(now, changed_at))
}

fn refused(refusal: TapRefusal, now: u64, other_changed_at: u64) -> AttemptEnd {
    AttemptEnd::Answered(TapAnswer {
        applied: false,
        refusal: Some(refusal),
        other_changed_at,
        ..answer(now, other_changed_at)
    })
}

fn failed(action: TapAction, failure: TapFailure) -> Step {
    Step::Failed { action, failure }
}

fn send(after: u32, wait_ms: u32) -> Step {
    Step::Send { after, wait_ms }
}

#[test]
fn a_tap_waits_until_its_answer_and_the_next_one_reports_it() {
    let mut taps = taps();
    let first = taps.begin(show("a"), at(1_000.0));
    assert_eq!(taps.pending(), Some(&show("a")));
    let sent = taps.attempt(first, 0, at(1_000.0)).expect("an attempt");
    assert_eq!((sent.number, &sent.action), (1, &show("a")));
    assert_eq!((sent.limit_ms, &sent.previous), (ATTEMPT_LIMIT_MS, &None));
    assert_eq!((sent.tap.seq, sent.tap.server_id.as_str()), (1, SERVER));
    // 100 000 + 1 000, less 0.1 % and 5 ms.
    assert_eq!(sent.tap.tapped_after, 100_994);
    assert!(sent.tap.is_valid());

    let step = taps.finish(first, 1, applied(101_020, 101_010), at(1_042.4));
    let confirmed = Step::Confirmed {
        action: show("a"),
        on_wall: true,
    };
    assert_eq!(step, confirmed);
    assert_eq!(taps.pending(), None);

    let second = taps.begin(show("b"), at(5_000.0));
    let sent = taps.attempt(second, 0, at(5_000.0)).expect("an attempt");
    let report = sent.previous.expect("the first tap's measurement");
    assert!(report.is_valid_before(&sent.tap));
    assert_eq!((report.seq, report.round_trip_ms), (1, 42));
    assert_eq!(
        (report.attempts, report.outcome),
        (1, TapOutcome::Confirmed)
    );
}

#[test]
fn lost_attempts_are_followed_once_until_the_deadline() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    let first = taps.attempt(seq, 0, at(0.0)).expect("attempt 1");
    assert_eq!(taps.attempt(seq, 0, at(0.0)), None, "only once");
    for (number, pause) in [(1, 250), (2, 500), (3, 1_000), (4, 1_000)] {
        let step = taps.finish(seq, number, AttemptEnd::Lost, at(1_000.0));
        assert_eq!(step, send(number, pause));
        let again = taps.finish(seq, number, AttemptEnd::Lost, at(1_000.0));
        assert_eq!(again, Step::Nothing, "followed once");
        let retry = taps.attempt(seq, number, at(1_000.0)).expect("a retry");
        assert_eq!((retry.number, &retry.tap), (number + 1, &first.tap));
    }

    assert_eq!(taps.time_left(seq, at(9_999.0)), Some(1));
    assert_eq!(taps.check(at(9_999.0)), Step::Nothing);
    assert_eq!(taps.attempt(seq, 5, at(10_000.0)), None, "too late");
    let step = taps.check(at(10_000.0));
    assert_eq!(step, failed(show("a"), TapFailure::NoAnswer));
    assert_eq!(taps.time_left(seq, at(10_000.0)), None);

    let next = taps.begin(show("b"), at(20_000.0));
    let sent = taps.attempt(next, 0, at(20_000.0));
    let expected = TapReport {
        seq,
        round_trip_ms: 10_000,
        attempts: 5,
        outcome: TapOutcome::Failed,
    };
    assert_eq!(sent.and_then(|sent| sent.previous), Some(expected));
}

#[test]
fn every_end_of_an_attempt_checks_the_deadline() {
    let no_answer = failed(show("a"), TapFailure::NoAnswer);
    let ends = [
        AttemptEnd::Lost,
        refused(TapRefusal::Expired, 110_500, 90_000),
    ];
    for end in ends {
        let mut taps = taps();
        let seq = taps.begin(show("a"), at(0.0));
        taps.attempt(seq, 0, at(0.0));
        assert_eq!(taps.finish(seq, 1, end, at(10_500.0)), no_answer);
    }
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    assert_eq!(taps.overdue(seq, 1, at(10_500.0)), no_answer);
}

#[test]
fn either_clock_can_pass_the_deadline() {
    for (monotonic, wall) in [(10_000.0, 0.0), (10.0, 10_000.0)] {
        let mut taps = taps();
        let start = at(0.0);
        let seq = taps.begin(show("a"), start);
        let now = PageTime {
            monotonic: start.monotonic + monotonic,
            wall: start.wall + wall,
        };
        assert_eq!(taps.attempt(seq, 0, now), None);
        let step = taps.check(now);
        assert_eq!(step, failed(show("a"), TapFailure::NoAnswer));
    }
}

#[test]
fn an_overdue_attempt_is_followed_but_still_listened_to() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    assert_eq!(taps.overdue(seq, 1, at(2_000.0)), send(1, 0));
    assert_eq!(taps.overdue(seq, 1, at(2_000.0)), Step::Nothing);
    taps.attempt(seq, 1, at(2_000.0));
    let step = taps.finish(seq, 1, applied(102_200, 100_100), at(2_200.0));
    assert!(matches!(step, Step::Confirmed { on_wall: true, .. }));
    assert_eq!(taps.overdue(seq, 2, at(4_000.0)), Step::Nothing);
}

#[test]
fn a_newer_tap_replaces_the_waiting_one_and_its_late_end_does_nothing() {
    let mut taps = taps();
    let first = taps.begin(show("a"), at(0.0));
    taps.attempt(first, 0, at(0.0));
    let second = taps.begin(TapAction::Clear, at(700.0));
    assert_eq!(taps.attempt(first, 1, at(800.0)), None);
    assert_eq!(taps.time_left(first, at(800.0)), None);
    for late in [
        applied(100_800, 100_700),
        AttemptEnd::Lost,
        AttemptEnd::Rejected("x".into()),
    ] {
        assert_eq!(taps.finish(first, 1, late, at(800.0)), Step::Nothing);
    }
    // Not even when the NEW tap's deadline has passed.
    assert_eq!(taps.overdue(first, 1, at(60_000.0)), Step::Nothing);
    assert_eq!(taps.pending(), Some(&TapAction::Clear));
    let sent = taps.attempt(second, 0, at(800.0)).expect("the Clear");
    let report = sent.previous.map(|tap| (tap.round_trip_ms, tap.outcome));
    assert_eq!(report, Some((700, TapOutcome::Replaced)));
}

#[test]
fn the_live_event_confirms_a_tap_whose_answer_never_came() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    let news = taps.wall_news(&wall(100_050, 100_050, Some(seq)), at(90.0));
    let own = WallNews::Own {
        action: Some(show("a")),
        confirms: Confirms::Pending,
    };
    assert_eq!(news, own);
    assert_eq!(taps.pending(), None);
    let end = taps.finish(seq, 1, AttemptEnd::Lost, at(2_000.0));
    assert_eq!(end, Step::Nothing);
}

#[test]
fn a_late_live_event_confirms_the_tap_that_was_reported_as_failed_once() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    assert!(matches!(taps.check(at(10_000.0)), Step::Failed { .. }));
    let news = taps.wall_news(&wall(109_000, 109_000, Some(seq)), at(10_500.0));
    let own = WallNews::Own {
        action: Some(show("a")),
        confirms: Confirms::Failed,
    };
    assert_eq!(news, own);

    // A new tap has its own message.
    let seq = taps.begin(show("b"), at(20_000.0));
    assert!(matches!(taps.check(at(30_000.0)), Step::Failed { .. }));
    taps.begin(show("c"), at(31_000.0));
    let news = taps.wall_news(&wall(129_000, 129_000, Some(seq)), at(31_500.0));
    let own = WallNews::Own {
        action: Some(show("b")),
        confirms: Confirms::Nothing,
    };
    assert_eq!(news, own);
    assert_eq!(taps.pending(), Some(&show("c")));
}

#[test]
fn an_answer_that_proves_the_tap_newer_sends_it_again_at_once() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(60_000.0));
    taps.attempt(seq, 0, at(60_000.0));
    // Another device changed the wall 39 ms before the tap (the bound from
    // before it, 159 935, cannot tell). The answer was stamped 30 ms after
    // the tap and took 10 ms back: the tap is proven newer.
    let end = refused(TapRefusal::NotNewest, 160_030, 159_961);
    let step = taps.finish(seq, 1, end, at(60_040.0));
    assert_eq!(step, send(1, 0));
    let again = taps.attempt(seq, 1, at(60_040.0)).expect("sent again");
    // The age counts 0.1 % longer (the drift), rounded down.
    assert_eq!(again.tap.tapped_after, 160_030 - 40 - 5 - 1);
    assert!(again.tap.tapped_after >= 159_961);
}

#[test]
fn an_answer_that_proves_the_tap_older_ends_it() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(60_000.0));
    taps.attempt(seq, 0, at(60_000.0));
    assert_eq!(
        taps.finish(seq, 1, AttemptEnd::Lost, at(60_100.0)),
        send(1, 250)
    );
    // Sent 350 ms after the tap, so made at 160 020 - 350 (and 6 ms) at the
    // latest. The change came right after that.
    taps.attempt(seq, 1, at(60_350.0));
    let end = refused(TapRefusal::NotNewest, 160_020, 159_677);
    let step = taps.finish(seq, 2, end, at(60_400.0));
    assert_eq!(
        step,
        failed(show("a"), TapFailure::OtherDevice { is_told: false })
    );
}

/// The second review's case: the page's clock 0.1 % slow (the limit), the
/// tap at server time 100 000, another device's change 1 ms later. A message
/// 9.9 s later must not prove the tap newer than that change.
#[test]
fn a_slow_page_clock_never_makes_a_tap_newer_than_it_is() {
    let mut order = WallOrder::new(SERVER.to_string());
    let mut taps = WallTaps::new(PAGE.to_string());
    let seq = taps.begin(show("a"), at(0.0));
    let change = order.record(None, 100_001).changed_at;
    let page = 9_900.0 * (1.0 - 0.001);
    taps.wall_news(&order.state(109_900), at(page));
    let sent = taps.attempt(seq, 0, at(page)).expect("an attempt");
    assert!(
        sent.tap.tapped_after < change as i64,
        "{}",
        sent.tap.tapped_after
    );
    assert!(order.judge(&sent.tap, 109_900) != TapVerdict::Apply);
}

/// The other bound: the page's clock 0.1 % fast. Another device's change
/// 1 ms before the tap must not prove the tap older.
#[test]
fn a_fast_page_clock_never_makes_a_tap_older_than_it_is() {
    let mut taps = taps();
    // At page time 0 the server's clock is at 100 000: the tap.
    let seq = taps.begin(show("a"), at(0.0));
    let page = 9_000.0 * (1.0 + 0.001);
    taps.attempt(seq, 0, at(page));
    let end = refused(TapRefusal::NotNewest, 109_000, 99_999);
    assert_eq!(taps.finish(seq, 1, end, at(page)), send(1, 0));
    let (_, _, _, before) = taps.proven().expect("still waiting");
    assert!(before >= 100_000.0, "{before}");
}

#[test]
fn a_tap_that_can_be_proven_neither_is_asked_about_three_times_and_refused() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(60_000.0));
    // A change within the 400 ms the answer is on its way back.
    let end = || refused(TapRefusal::NotNewest, 160_000, 159_990);
    for number in 1..=3 {
        taps.attempt(seq, number - 1, at(60_000.0));
        let step = taps.finish(seq, number, end(), at(60_400.0));
        assert_eq!(step, send(number, 0), "{number}");
    }
    taps.attempt(seq, 3, at(60_000.0));
    let step = taps.finish(seq, 4, end(), at(60_400.0));
    assert_eq!(
        step,
        failed(show("a"), TapFailure::OtherDevice { is_told: false })
    );
}

/// Outside the documented assumption: two server processes answer one
/// address in turn. Every answer then "proves" a newer server; a tap must
/// still send only a few requests, not one per round trip for 10 s.
#[test]
fn servers_that_answer_in_turn_never_make_a_tap_send_without_pause() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    let (mut now, mut after, mut sent) = (0.0, 0, 0);
    while let Some(attempt) = taps.attempt(seq, after, at(now)) {
        sent += 1;
        now += 20.0;
        let server_id = if sent % 2 == 1 { "server-2" } else { SERVER };
        let answer = TapAnswer {
            applied: false,
            refusal: Some(TapRefusal::OtherServer),
            server_id: server_id.to_string(),
            now: 200_000 + now as u64,
            changed_at: 0,
            other_changed_at: 0,
        };
        let end = AttemptEnd::Answered(answer);
        match taps.finish(seq, attempt.number, end, at(now)) {
            Step::Send {
                after: next,
                wait_ms,
            } => {
                after = next;
                now += f64::from(wait_ms);
            }
            _ => break,
        }
    }
    assert!(sent <= 20, "{sent} requests in {now} ms");
}

#[test]
fn a_tap_that_lost_says_whether_the_wall_was_told_of_before() {
    let lost = |news: &[u64]| {
        let mut taps = taps();
        let seq = taps.begin(show("a"), at(0.0));
        taps.attempt(seq, 0, at(0.0));
        for changed_at in news {
            taps.wall_news(&wall(100_005, *changed_at, None), at(10.0));
        }
        let end = refused(TapRefusal::Superseded, 100_010, 100_004);
        match taps.finish(seq, 1, end, at(20.0)) {
            Step::Failed { failure, .. } => failure,
            step => panic!("{step:?}"),
        }
    };
    assert_eq!(lost(&[]), TapFailure::OtherDevice { is_told: false });
    assert_eq!(lost(&[90_000]), TapFailure::OtherDevice { is_told: false });
    assert_eq!(lost(&[100_004]), TapFailure::OtherDevice { is_told: true });
}

/// The line tells what is on the wall first and when that changed right after it.
/// An answer that comes between them must not hide what was just told.
#[test]
fn what_the_line_showed_since_the_tap_counts_as_told() {
    let lost = |shown_before: bool, shown_after: bool| {
        let mut taps = taps();
        if shown_before {
            taps.shown();
        }
        let seq = taps.begin(show("a"), at(0.0));
        taps.attempt(seq, 0, at(0.0));
        if shown_after {
            taps.shown();
        }
        let end = refused(TapRefusal::Superseded, 100_010, 100_004);
        taps.finish(seq, 1, end, at(20.0))
    };
    let other = |is_told| failed(show("a"), TapFailure::OtherDevice { is_told });
    assert_eq!(lost(false, false), other(false));
    assert_eq!(lost(true, false), other(false));
    assert_eq!(lost(false, true), other(true));
}

#[test]
fn what_was_told_before_a_restart_says_nothing_of_the_wall_after_it() {
    let mut taps = taps();
    taps.wall_news(&wall(900_000, 900_000, None), at(0.0));
    let restarted = WallState {
        server_id: "server-2".to_string(),
        ..wall(40, 0, None)
    };
    taps.wall_read(&restarted, &taps.asking(), at(1_000.0));
    let seq = taps.begin(show("a"), at(1_000.0));
    taps.attempt(seq, 0, at(1_000.0));
    let end = AttemptEnd::Answered(TapAnswer {
        applied: false,
        refusal: Some(TapRefusal::Superseded),
        server_id: "server-2".to_string(),
        now: 80,
        changed_at: 60,
        other_changed_at: 60,
    });
    let step = taps.finish(seq, 1, end, at(1_020.0));
    assert_eq!(
        step,
        failed(show("a"), TapFailure::OtherDevice { is_told: false })
    );
}

#[test]
fn superseded_is_final() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    let end = refused(TapRefusal::Superseded, 100_010, 90_000);
    let step = taps.finish(seq, 1, end, at(20.0));
    assert_eq!(
        step,
        failed(show("a"), TapFailure::OtherDevice { is_told: true })
    );
}

#[test]
fn an_old_bound_expires_but_the_answer_proves_the_tap_young() {
    let mut taps = taps();
    // Three hours without a message: 0.1 % is more than ten seconds.
    let now = 3.0 * 3_600_000.0;
    let seq = taps.begin(show("a"), at(now));
    let sent = taps.attempt(seq, 0, at(now)).expect("an attempt");
    let server_now = 100_000 + now as i64;
    assert!(server_now - sent.tap.tapped_after > TAP_LIFETIME_MS);
    let end = refused(TapRefusal::Expired, (server_now + 20) as u64, 90_000);
    assert_eq!(taps.finish(seq, 1, end, at(now + 40.0)), send(1, 0));
    let again = taps.attempt(seq, 1, at(now + 40.0)).expect("sent again");
    assert_eq!(again.tap.tapped_after, server_now + 20 - 40 - 5 - 1);
}

#[test]
fn an_error_a_retry_cannot_change_fails_at_once() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    let end = AttemptEnd::Rejected("HTTP 404".into());
    let failure = TapFailure::Rejected("HTTP 404".into());
    let step = taps.finish(seq, 1, end, at(20.0));
    assert_eq!(step, failed(show("a"), failure));
}

#[test]
fn a_response_is_an_answer_a_final_error_or_worth_a_retry() {
    let body = serde_json::to_string(&answer(10, 9)).expect("json");
    assert_eq!(AttemptEnd::of_response(200, &body), applied(10, 9));
    // Half a body, or a login page in its place.
    for body in ["", r#"{"applied":tr"#, "<html>"] {
        assert_eq!(AttemptEnd::of_response(200, body), AttemptEnd::Lost);
    }
    let refused = r#"{"message":"Slajd už neexistuje"}"#;
    for (status, body, words) in [
        (404, refused, "Slajd už neexistuje"),
        // No words of the server: another program on its address.
        (404, "<html>", "server odpovedal chybou 404"),
        (422, "", "server odpovedal chybou 422"),
    ] {
        let rejected = AttemptEnd::Rejected(words.to_string());
        assert_eq!(AttemptEnd::of_response(status, body), rejected);
    }
    for status in [0, 302, 408, 425, 429, 500, 502, 530] {
        let end = AttemptEnd::of_response(status, &body);
        assert_eq!(end, AttemptEnd::Lost, "{status}");
    }
}

/// After a rollback the server is older than the page: a show answers
/// `{"success":true,…}`, a Clear 204. It was shown, its order unchecked.
#[test]
fn an_older_servers_answer_is_final_and_never_sent_again() {
    let old_show = r#"{"success":true,"output":{"mainText":"A"}}"#;
    for (action, status, body) in [(show("a"), 200, old_show), (TapAction::Clear, 204, "")] {
        let mut taps = taps();
        let seq = taps.begin(action, at(0.0));
        taps.attempt(seq, 0, at(0.0));
        let end = AttemptEnd::of_response(status, body);
        let confirmed = Step::Confirmed {
            action,
            on_wall: true,
        };
        assert_eq!(taps.finish(seq, 1, end, at(20.0)), confirmed, "{status}");
        assert_eq!(taps.pending(), None);
        assert_eq!(taps.attempt(seq, 1, at(20.0)), None, "sent once");
    }
    // Nothing else is taken for it.
    for (status, body) in [(200, r#"{"success":false}"#), (200, "{}"), (204, "{}")] {
        assert_eq!(AttemptEnd::of_response(status, body), AttemptEnd::Lost);
    }
}

#[test]
fn an_applied_tap_is_not_on_the_wall_when_a_newer_change_is_known() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    let news = taps.wall_news(&wall(100_020, 100_020, None), at(30.0));
    assert_eq!(news, WallNews::OtherDevice);
    let confirmed = Step::Confirmed {
        action: show("a"),
        on_wall: false,
    };
    let end = applied(100_010, 100_010);
    assert_eq!(taps.finish(seq, 1, end, at(40.0)), confirmed);
    // And the older change is not taken for news afterwards.
    let late = taps.wall_news(&wall(100_010, 100_010, Some(seq)), at(50.0));
    assert_eq!(late, WallNews::Old);
}

/// The refusal was overtaken by the live event of a newer change.
#[test]
fn a_late_refusal_never_lowers_the_newest_change_the_page_knows() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(0.0));
    taps.attempt(seq, 0, at(0.0));
    let newer = wall(100_300, 100_300, None);
    assert_eq!(taps.wall_news(&newer, at(320.0)), WallNews::OtherDevice);
    let end = refused(TapRefusal::NotNewest, 100_100, 100_090);
    taps.finish(seq, 1, end, at(400.0));
    // Its event a second time (a read of the wall) is no news.
    assert_eq!(taps.wall_news(&newer, at(500.0)), WallNews::Old);
}

#[test]
fn a_restart_is_no_change_by_another_device_and_moves_the_tap_over() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(1_000.0));
    taps.attempt(seq, 0, at(1_000.0));
    let step = taps.finish(seq, 1, AttemptEnd::Lost, at(1_020.0));
    assert_eq!(step, send(1, 250));
    // Another start, up for 40 ms when the tap is 500 ms old.
    let news = WallState {
        server_id: "server-2".to_string(),
        ..wall(40, 0, None)
    };
    let read = taps.wall_read(&news, &taps.asking(), at(1_500.0));
    assert_eq!(read, WallNews::OtherDevice);
    assert_eq!(taps.check(at(1_500.0)), Step::Nothing);
    let sent = taps.attempt(seq, 1, at(1_500.0)).expect("a retry");
    assert_eq!(sent.tap.server_id, "server-2");
    assert_eq!(sent.tap.tapped_after, 40 - 500 - 5 - 1);

    // Again, before any answer. Nobody else changed anything in between.
    let news = WallState {
        server_id: "server-3".to_string(),
        ..wall(10, 0, None)
    };
    taps.wall_read(&news, &taps.asking(), at(2_000.0));
    assert_eq!(taps.check(at(2_000.0)), Step::Nothing);
    // A late message from before the restarts changes nothing.
    let late = taps.wall_news(&wall(101_500, 101_400, None), at(2_010.0));
    assert_eq!(late, WallNews::Old);
    let sent = taps.attempt(seq, 2, at(2_010.0)).expect("a retry");
    assert_eq!(sent.tap.server_id, "server-3");
}

#[test]
fn a_restart_ends_a_tap_that_may_be_older_than_a_change_the_page_knew() {
    let mut taps = taps();
    let seq = taps.begin(show("a"), at(1_000.0));
    taps.attempt(seq, 0, at(1_000.0));
    taps.wall_news(&wall(101_400, 101_400, None), at(1_420.0));
    assert_eq!(taps.check(at(1_420.0)), Step::Nothing);
    let news = WallState {
        server_id: "server-2".to_string(),
        ..wall(40, 0, None)
    };
    taps.wall_read(&news, &taps.asking(), at(3_000.0));
    assert_eq!(taps.attempt(seq, 1, at(3_000.0)), None);
    let step = taps.check(at(3_000.0));
    assert_eq!(
        step,
        failed(show("a"), TapFailure::OtherDevice { is_told: true })
    );
}

#[test]
fn only_a_few_sent_taps_are_remembered() {
    let mut taps = taps();
    for n in 0..50 {
        taps.begin(show("a"), at(f64::from(n)));
    }
    assert_eq!(taps.sent.len(), REMEMBERED_TAPS);
    let forgotten = WallNews::Own {
        action: None,
        confirms: Confirms::Nothing,
    };
    let news = taps.wall_news(&wall(100_060, 100_060, Some(1)), at(60.0));
    assert_eq!(news, forgotten);
}
