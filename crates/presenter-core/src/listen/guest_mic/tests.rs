use super::*;
use crate::listen::language::SpokenLanguage::{Foreign, Slovak};

const SECOND: u64 = 1_000;
const MIC_1: &str = "dante-mic-1";
const MIC_2: &str = "dante-mic-2";

/// One mic at one second: its language and whether it was streaming.
type At = (Option<SpokenLanguage>, bool);

/// Feed `timeline(second) -> [mic-1, mic-2]` once per second over
/// `0..seconds` and return the chosen mic after each second.
fn replay(seconds: u64, timeline: impl Fn(u64) -> [At; 2]) -> Vec<Option<String>> {
    let mut choice = GuestMicChoice::default();
    (0..seconds)
        .map(|second| {
            let [one, two] = timeline(second);
            let mics = [
                MicSample {
                    mic_id: MIC_1,
                    language: one.0,
                    streaming: one.1,
                },
                MicSample {
                    mic_id: MIC_2,
                    language: two.0,
                    streaming: two.1,
                },
            ];
            let _change = choice.observe(second * SECOND, &mics);
            choice.chosen().map(str::to_owned)
        })
        .collect()
}

/// The interpreter's mic on 2.12.2026 (comment 7457953197): it hears the
/// guest too, so its language flips every few seconds — foreign 42 % of the
/// time here (44 % measured), runs of 2–8 s foreign and 3–12 s Slovak.
fn interpreter_flipping(second: u64) -> Option<SpokenLanguage> {
    const RUNS: [(u64, u64); 7] = [(3, 4), (2, 3), (5, 6), (3, 4), (8, 12), (3, 4), (4, 5)];
    let cycle: u64 = RUNS.iter().map(|(f, s)| f + s).sum();
    let mut at = second % cycle;
    for (foreign, slovak) in RUNS {
        if at < foreign {
            return Some(Foreign);
        }
        if at < foreign + slovak {
            return Some(Slovak);
        }
        at -= foreign + slovak;
    }
    Some(Slovak)
}

const SERMON_START: u64 = 600;
const SERMON_END: u64 = SERMON_START + 102 * 60;
const AFTER: u64 = SERMON_END + 480;

/// A synthetic 2.12 service: 10 min before the sermon another speaker talks
/// Slovak on mic 2 (mic 1 silent); the guest then preaches on mic 2 for
/// 102 min (pausing 15 s every 4 min) while the interpreter's mic 1 flips;
/// after it the pastor speaks Slovak on mic 2.
fn service(second: u64) -> [At; 2] {
    if second < SERMON_START {
        [(None, false), (Some(Slovak), true)]
    } else if second < SERMON_END {
        let pausing = (second - SERMON_START) % 240 >= 225;
        [
            (interpreter_flipping(second), true),
            (Some(Foreign), !pausing),
        ]
    } else {
        [(Some(Slovak), false), (Some(Slovak), true)]
    }
}

#[test]
fn the_fixture_flips_like_the_interpreters_mic_on_2_12() {
    let sermon = SERMON_START..SERMON_END;
    let foreign = sermon
        .clone()
        .filter(|s| interpreter_flipping(*s) == Some(Foreign))
        .count();
    let ratio = foreign as f64 / sermon.clone().count() as f64;
    assert!((0.40..0.46).contains(&ratio), "foreign {ratio}");
    let flips = sermon
        .clone()
        .zip(sermon.skip(1))
        .filter(|(a, b)| interpreter_flipping(*a) != interpreter_flipping(*b))
        .count();
    assert!(flips > 1_000, "{flips} flips in 102 min (1135 measured)");
}

#[test]
fn on_the_2_12_service_the_guests_mic_is_chosen_for_the_whole_sermon() {
    let chosen = replay(AFTER, service);
    assert!(
        chosen.iter().all(|c| c.as_deref() != Some(MIC_1)),
        "the interpreter's flipping mic is never the guest's"
    );
    let settled = SERMON_START + 4 * 60;
    assert!(
        chosen[settled as usize..SERMON_END as usize]
            .iter()
            .all(|c| c.as_deref() == Some(MIC_2)),
        "mic 2 from at most 4 min into the sermon to its end, never let go"
    );
    assert!(
        chosen[..SERMON_START as usize].iter().all(Option::is_none),
        "a Slovak speaker before the sermon is nobody's guest"
    );
    assert_eq!(
        chosen.last().cloned().flatten(),
        None,
        "the pastor speaking Slovak on mic 2 after the sermon lets it go"
    );
}

#[test]
fn a_mic_that_flips_is_never_chosen_even_when_mostly_foreign() {
    // foreign 30 s, Slovak 5 s: 86 % foreign, but it changes all the time
    let chosen = replay(900, |second| {
        let language = if second % 35 < 30 { Foreign } else { Slovak };
        [(Some(language), true), (Some(Slovak), true)]
    });
    assert!(chosen.iter().all(Option::is_none), "{:?}", chosen.last());
}

#[test]
fn only_streaming_time_counts_so_a_silent_mics_old_language_never_qualifies() {
    // mic 1 kept the language of yesterday's English speaker but nobody
    // speaks into it; mic 2 is the guest who starts at 300 s
    let chosen = replay(900, |second| {
        [(Some(Foreign), false), (Some(Foreign), second >= 300)]
    });
    assert!(chosen.iter().all(|c| c.as_deref() != Some(MIC_1)));
    assert_eq!(chosen[299], None);
    assert_eq!(chosen[300 + 59], None, "observed for less than a minute");
    assert_eq!(chosen[300 + 60].as_deref(), Some(MIC_2));
}

#[test]
fn a_chosen_mic_stays_through_silence_until_another_qualifies() {
    // the guest speaks on mic 1 for 5 min, then is silent; later another
    // foreign speaker talks on mic 2
    let chosen = replay(1_500, |second| {
        let one = (Some(Foreign), second < 300);
        let two = (Some(Foreign), second >= 900);
        [one, two]
    });
    assert_eq!(chosen[299].as_deref(), Some(MIC_1));
    assert_eq!(
        chosen[899].as_deref(),
        Some(MIC_1),
        "a pause keeps the guest's mic"
    );
    assert_eq!(
        chosen[1_499].as_deref(),
        Some(MIC_2),
        "a silent guest's mic is replaced"
    );
}

#[test]
fn a_change_is_reported_once_and_a_mic_no_longer_shown_is_let_go() {
    let mut choice = GuestMicChoice::default();
    let guest = [MicSample {
        mic_id: MIC_2,
        language: Some(Foreign),
        streaming: true,
    }];
    let changes: Vec<GuestMicChange> = (0..=60)
        .filter_map(|second| choice.observe(second * SECOND, &guest))
        .collect();
    assert_eq!(
        changes,
        [GuestMicChange {
            from: None,
            to: Some(MIC_2.to_string()),
        }]
    );
    assert_eq!(
        choice.observe(61 * SECOND, &[]),
        Some(GuestMicChange {
            from: Some(MIC_2.to_string()),
            to: None,
        })
    );
    assert_eq!(choice.chosen(), None);
}

#[test]
fn a_reset_forgets_the_choice_and_what_was_observed() {
    let mut choice = GuestMicChoice::default();
    let guest = [MicSample {
        mic_id: MIC_2,
        language: Some(Foreign),
        streaming: true,
    }];
    for second in 0..=60 {
        let _change = choice.observe(second * SECOND, &guest);
    }
    assert_eq!(choice.chosen(), Some(MIC_2));
    choice.reset();
    assert_eq!(choice.chosen(), None);
    assert_eq!(
        choice.observe(61 * SECOND, &guest),
        None,
        "a fresh minute is needed again"
    );
}

#[test]
fn a_few_slovak_words_after_a_long_pause_never_let_the_guest_go() {
    // review of #1031 round 2: the guest pauses 4 min (a video), someone says
    // one Slovak sentence into his handheld, then he preaches on
    let chosen = replay(900, |second| {
        let mic_2 = match second {
            0..300 => (Some(Foreign), true),
            300..540 => (Some(Foreign), false),
            540..545 => (Some(Slovak), true),
            545..560 => (Some(Slovak), false),
            _ => (Some(Foreign), true),
        };
        [(Some(Slovak), false), mic_2]
    });
    assert_eq!(chosen[299].as_deref(), Some(MIC_2));
    assert!(
        chosen[300..].iter().all(|c| c.as_deref() == Some(MIC_2)),
        "a pause and a few words decide nothing"
    );
}

fn session(mic: &str, language: Option<SpokenLanguage>, guest: bool) -> MicTranscription {
    MicTranscription {
        mic_id: mic.to_string(),
        spoken_language: language,
        guest,
        ..MicTranscription::default()
    }
}

use crate::listen::transcription::MicTranscription;

/// #1031 / #1042: the ONE rule for the guest's text (the column and the
/// interpreter's Bible places).
#[test]
fn the_interpreter_hears_the_chosen_guest_without_its_slovak_bleed() {
    let sessions = [
        session(MIC_1, Some(Foreign), true),
        session(MIC_2, Some(Foreign), false),
    ];
    assert!(interpreter_hears(&sessions, MIC_1, Some("en")));
    assert!(
        interpreter_hears(&sessions, MIC_1, None),
        "an untagged text counts"
    );
    assert!(
        !interpreter_hears(&sessions, MIC_1, Some("sk")),
        "the interpreter's bleed"
    );
    assert!(!interpreter_hears(&sessions, MIC_1, Some("cs")));
    assert!(
        !interpreter_hears(&sessions, MIC_2, Some("en")),
        "only the chosen guest, even another foreign mic"
    );
    // a switch: the new guest is sent first, the newest received wins
    let switching = [
        session(MIC_1, Some(Foreign), true),
        session(MIC_2, Some(Foreign), true),
    ];
    assert!(interpreter_hears(&switching, MIC_2, Some("en")));
    assert!(!interpreter_hears(&switching, MIC_1, Some("en")));
}

#[test]
fn without_a_chosen_guest_a_foreign_speaking_mic_is_heard() {
    let sessions = [
        session(MIC_1, Some(Foreign), false),
        session(MIC_2, Some(Slovak), false),
    ];
    assert!(interpreter_hears(&sessions, MIC_1, Some("en")));
    assert!(
        interpreter_hears(&sessions, MIC_1, None),
        "an untagged text counts"
    );
    // #1031 round 3 (ROZHODNUTÉ 15.12.2026, option A): the interpreter heard
    // on a foreign-speaking mic is never the guest, chosen or not.
    assert!(
        !interpreter_hears(&sessions, MIC_1, Some("sk")),
        "the interpreter's bleed on a foreign mic"
    );
    assert!(!interpreter_hears(&sessions, MIC_1, Some("cs")));
    assert!(
        !interpreter_hears(&sessions, MIC_2, Some("en")),
        "the interpreter's own mic"
    );
    assert!(
        !interpreter_hears(&sessions, "guest", Some("en")),
        "a mic with no session"
    );
    let unknown = [session(MIC_1, None, false)];
    assert!(
        !interpreter_hears(&unknown, MIC_1, Some("en")),
        "an unknown speaker"
    );
}
