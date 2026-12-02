//! Half-rate WHEP session watchdog (#1021, INTERIM mitigation).
//!
//! The PP stage TV (Sharp Google TV, Android 11 WebView) sometimes gets a WHEP
//! session that receives ~30 fps but decodes only ~15–17 and drops the rest
//! (`framesDropped` grows ~14/s), like a coin flip per session; a new session
//! is usually fine. The root cause is still open on #1021. Until it is found,
//! a CONNECTED session that decodes well below its expected rate with a high
//! drop share for a sustained window starts a new WHEP session the same way
//! the frame watchdog reconnects — bounded per mount, never a page reload and
//! never a profile-mode flip.
//!
//! Pure, clock-free decision core (host-tested) — `classify_interval`,
//! `HalfRateDetector`, `HalfRateBudget`, `reconnect_reason`.

/// Cumulative inbound-rtp video counters from ONE `getStats()` sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DecodeCounters {
    /// `now_ms()` when the sample was taken.
    pub(crate) at_ms: f64,
    pub(crate) frames_decoded: f64,
    pub(crate) frames_dropped: f64,
    /// `framesReceived` when the WebView reports it.
    pub(crate) frames_received: Option<f64>,
}

/// Rates over one judged interval.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct IntervalRates {
    pub(crate) decoded_fps: f64,
    /// The rate the session SHOULD decode: the larger of received and
    /// decoded + dropped per second.
    pub(crate) expected_fps: f64,
    /// dropped / (decoded + dropped) over the interval.
    pub(crate) drop_share: f64,
}

/// Verdict on one interval between two samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Interval {
    Good,
    HalfRate(IntervalRates),
    /// Too short, counters went backwards, or too few frames offered to judge
    /// (a stall is the frame watchdog's job, a trickle the source's).
    Unknown,
}

/// Verdict of the session detector after a sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Verdict {
    /// No frame yet, inside the settle period, or the first baseline sample.
    Settling,
    /// The last interval was good; the session has been good this long.
    Good { good_for_ms: f64 },
    /// Half-rate for less than `BAD_WINDOW_MS` so far.
    Watching { bad_for_ms: f64 },
    /// Half-rate for at least `BAD_WINDOW_MS`: rates over the whole window.
    HalfRate(IntervalRates),
    /// The interval could not be judged; the window restarts.
    Unknown,
}

/// After the first presented frame, judge nothing for this long (start-up
/// burst, jitter-buffer settle).
pub(crate) const SETTLE_MS: f64 = 5_000.0;
/// Half-rate must hold this long without a break.
pub(crate) const BAD_WINDOW_MS: f64 = 10_000.0;
/// Decoded below this share of the expected rate …
pub(crate) const MAX_DECODE_RATIO: f64 = 0.7;
/// … AND at least this share of the offered frames dropped.
pub(crate) const MIN_DROP_SHARE: f64 = 0.3;
/// Below this offered rate nothing is judged.
pub(crate) const MIN_EXPECTED_FPS: f64 = 10.0;
/// Shortest interval that is judged.
pub(crate) const MIN_INTERVAL_MS: f64 = 1_000.0;
/// At most this many half-rate reconnects per budget.
pub(crate) const MAX_RECONNECTS: u32 = 3;
/// Minimum wait since the previous half-rate reconnect before the n-th
/// (index = reconnects already used).
pub(crate) const BACKOFF_MS: [f64; MAX_RECONNECTS as usize] = [0.0, 30_000.0, 120_000.0];
/// A session good for this long refills the budget.
pub(crate) const RESET_AFTER_GOOD_MS: f64 = 5.0 * 60_000.0;

/// Classify the interval `prev → now`. Pure.
pub(crate) fn classify_interval(_prev: &DecodeCounters, _now: &DecodeCounters) -> Interval {
    Interval::Good
}

/// Per-WHEP-session detector: fed one `getStats()` sample at a time.
#[derive(Debug, Default)]
pub(crate) struct HalfRateDetector {}

impl HalfRateDetector {
    /// `first_frame_at` = `now_ms()` of the session's first presented frame,
    /// `None` before one.
    pub(crate) fn observe(
        &mut self,
        _sample: DecodeCounters,
        _first_frame_at: Option<f64>,
    ) -> Verdict {
        Verdict::Settling
    }
}

/// Half-rate reconnect budget of one `<NdiVideo>` mount (survives reconnects).
#[derive(Debug, Default)]
pub(crate) struct HalfRateBudget {}

impl HalfRateBudget {
    pub(crate) fn used(&self) -> u32 {
        0
    }

    pub(crate) fn may_reconnect(&self, _now_ms: f64) -> bool {
        false
    }

    pub(crate) fn record(&mut self, _now_ms: f64) {}

    pub(crate) fn note_good(&mut self, _good_for_ms: f64) {}
}

/// The reason string the journal shows for the `n`-th reconnect.
pub(crate) fn reconnect_reason(_rates: &IntervalRates, _n: u32) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sample `at_s` seconds in with cumulative counts.
    fn s(at_s: f64, decoded: f64, dropped: f64) -> DecodeCounters {
        DecodeCounters {
            at_ms: at_s * 1000.0,
            frames_decoded: decoded,
            frames_dropped: dropped,
            frames_received: None,
        }
    }

    /// A session whose first frame presented at t=0, at a constant rate,
    /// sampled every 2 s up to `until_s`; every verdict.
    fn run(det: &mut HalfRateDetector, dec_fps: f64, drop_fps: f64, until_s: u32) -> Vec<Verdict> {
        (0..=until_s)
            .step_by(2)
            .map(|t| {
                let t = f64::from(t);
                det.observe(s(t, dec_fps * t, drop_fps * t), Some(0.0))
            })
            .collect()
    }

    fn tripped(v: &[Verdict]) -> Option<usize> {
        v.iter().position(|v| matches!(v, Verdict::HalfRate(_)))
    }

    // ── one interval ────────────────────────────────────────────────────

    #[test]
    fn the_measured_bad_session_is_a_half_rate_interval() {
        // PP TV on SNV 2.12: receives ~30 fps, decodes ~16, drops ~14 a second.
        let got = classify_interval(&s(10.0, 160.0, 140.0), &s(12.0, 192.0, 168.0));
        let Interval::HalfRate(r) = got else {
            panic!("expected HalfRate, got {got:?}");
        };
        assert!((r.decoded_fps - 16.0).abs() < 0.01);
        assert!((r.expected_fps - 30.0).abs() < 0.01);
        assert!((r.drop_share - 14.0 / 30.0).abs() < 0.01);
    }

    #[test]
    fn a_smooth_session_with_a_few_drops_is_good() {
        assert_eq!(
            classify_interval(&s(10.0, 300.0, 5.0), &s(12.0, 360.0, 6.0)),
            Interval::Good
        );
    }

    #[test]
    fn a_low_drop_share_is_good_even_when_fewer_frames_decode_than_arrive() {
        // 20 of 30 received decoded, only 2 dropped a second: not this pattern.
        let mut a = s(10.0, 200.0, 20.0);
        a.frames_received = Some(300.0);
        let mut b = s(12.0, 240.0, 24.0);
        b.frames_received = Some(360.0);
        assert_eq!(classify_interval(&a, &b), Interval::Good);
    }

    #[test]
    fn the_received_rate_is_the_expected_rate_when_it_is_higher() {
        let mut a = s(10.0, 160.0, 100.0);
        a.frames_received = Some(300.0);
        let mut b = s(12.0, 192.0, 120.0);
        b.frames_received = Some(360.0);
        let got = classify_interval(&a, &b);
        let Interval::HalfRate(r) = got else {
            panic!("expected HalfRate, got {got:?}");
        };
        assert!((r.expected_fps - 30.0).abs() < 0.01);
    }

    #[test]
    fn a_stalled_or_trickling_stream_is_not_judged_here() {
        assert_eq!(
            classify_interval(&s(10.0, 300.0, 5.0), &s(12.0, 300.0, 5.0)),
            Interval::Unknown
        );
        assert_eq!(
            classify_interval(&s(10.0, 300.0, 5.0), &s(12.0, 304.0, 9.0)),
            Interval::Unknown
        );
    }

    #[test]
    fn a_short_or_backwards_interval_is_unknown() {
        assert_eq!(
            classify_interval(&s(10.0, 300.0, 5.0), &s(10.5, 315.0, 5.0)),
            Interval::Unknown
        );
        assert_eq!(
            classify_interval(&s(10.0, 300.0, 5.0), &s(12.0, 10.0, 0.0)),
            Interval::Unknown
        );
    }

    // ── the session detector ────────────────────────────────────────────

    #[test]
    fn a_sustained_half_rate_session_trips_after_settle_plus_window() {
        let mut det = HalfRateDetector::default();
        let v = run(&mut det, 16.0, 14.0, 30);
        let at = tripped(&v).expect("a half-rate session must trip");
        let at_ms = (at * 2) as f64 * 1000.0;
        assert!(
            at_ms >= SETTLE_MS + BAD_WINDOW_MS,
            "tripped at {at_ms} ms, before settle + window"
        );
        assert!(
            at_ms <= SETTLE_MS + BAD_WINDOW_MS + 4_000.0,
            "tripped late: {at_ms} ms"
        );
        let Verdict::HalfRate(r) = v[at] else {
            panic!("{:?}", v[at]);
        };
        assert!((r.decoded_fps - 16.0).abs() < 0.5);
        assert!(r.drop_share > 0.4);
    }

    #[test]
    fn a_good_session_never_trips_and_counts_its_good_time() {
        let mut det = HalfRateDetector::default();
        let v = run(&mut det, 30.0, 0.1, 400);
        assert_eq!(tripped(&v), None);
        let Some(Verdict::Good { good_for_ms }) = v.last().copied() else {
            panic!("expected Good, got {:?}", v.last());
        };
        assert!(
            good_for_ms >= 400_000.0 - SETTLE_MS - 4_000.0,
            "{good_for_ms}"
        );
    }

    #[test]
    fn nothing_is_judged_before_the_first_frame() {
        let mut det = HalfRateDetector::default();
        for i in 0..20 {
            let t = f64::from(i) * 2.0;
            assert_eq!(
                det.observe(s(t, 16.0 * t, 14.0 * t), None),
                Verdict::Settling
            );
        }
    }

    #[test]
    fn the_settle_period_after_the_first_frame_is_honoured() {
        let mut det = HalfRateDetector::default();
        let first = 20_000.0;
        let mut t = 20.0;
        while t * 1000.0 < first + SETTLE_MS {
            assert_eq!(
                det.observe(s(t, 16.0 * t, 14.0 * t), Some(first)),
                Verdict::Settling,
                "at {t} s"
            );
            t += 1.0;
        }
        // And the window starts only after it: no trip before
        // first + SETTLE_MS + BAD_WINDOW_MS.
        while t * 1000.0 < first + SETTLE_MS + BAD_WINDOW_MS {
            let v = det.observe(s(t, 16.0 * t, 14.0 * t), Some(first));
            assert!(!matches!(v, Verdict::HalfRate(_)), "tripped at {t} s");
            t += 1.0;
        }
    }

    #[test]
    fn one_good_interval_restarts_the_window() {
        let mut det = HalfRateDetector::default();
        let (mut dec, mut drop) = (0.0, 0.0);
        let mut verdicts = Vec::new();
        // From t=6 s: bad 8 s, good 2 s, bad 8 s — never 10 s in a row.
        for i in 0..=9u32 {
            if i > 0 {
                if i == 5 {
                    dec += 60.0;
                } else {
                    dec += 32.0;
                    drop += 28.0;
                }
            }
            let t = 6.0 + f64::from(i) * 2.0;
            verdicts.push(det.observe(s(t, dec, drop), Some(0.0)));
        }
        assert_eq!(tripped(&verdicts), None, "{verdicts:?}");
        assert!(
            matches!(verdicts[5], Verdict::Good { .. }),
            "{:?}",
            verdicts[5]
        );
    }

    // ── the budget ──────────────────────────────────────────────────────

    #[test]
    fn the_budget_allows_at_most_max_reconnects_with_back_off() {
        let mut b = HalfRateBudget::default();
        assert!(b.may_reconnect(0.0));
        b.record(0.0);
        assert!(!b.may_reconnect(1_000.0), "the second one waits");
        let second = BACKOFF_MS[1];
        assert!(b.may_reconnect(second));
        b.record(second);
        assert!(!b.may_reconnect(second + BACKOFF_MS[2] - 1.0));
        let third = second + BACKOFF_MS[2];
        assert!(b.may_reconnect(third));
        b.record(third);
        assert_eq!(b.used(), MAX_RECONNECTS);
        assert!(!b.may_reconnect(third + 86_400_000.0), "spent for good");
    }

    #[test]
    fn a_session_good_long_enough_refills_the_budget() {
        let mut b = HalfRateBudget::default();
        for i in 0..MAX_RECONNECTS {
            b.record(f64::from(i) * 1_000_000.0);
        }
        assert!(!b.may_reconnect(10_000_000.0));
        b.note_good(RESET_AFTER_GOOD_MS - 1.0);
        assert!(!b.may_reconnect(10_000_000.0), "not good long enough yet");
        b.note_good(RESET_AFTER_GOOD_MS);
        assert_eq!(b.used(), 0);
        assert!(b.may_reconnect(10_000_000.0));
    }

    #[test]
    fn the_reason_names_the_rates_for_the_journal() {
        let r = IntervalRates {
            decoded_fps: 16.04,
            expected_fps: 30.0,
            drop_share: 0.466,
        };
        assert_eq!(
            reconnect_reason(&r, 2),
            "half-rate decode: 16.0 of 30.0 fps decoded, 47% dropped, reconnect 2 of 3"
        );
    }
}
