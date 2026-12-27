use super::*;
use serde_json::json;

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

/// The switch on, 240 min.
fn enabled() -> TranscriptionSetting {
    TranscriptionSetting {
        enabled: true,
        daily_cap_minutes: DEFAULT_DAILY_CAP_MINUTES,
    }
}

fn over(d: u32, mode: SessionMode, extra_minutes: u32) -> SessionOverride {
    SessionOverride {
        day: day(d),
        mode,
        extra_minutes,
    }
}

/// Everything allowed: microphones, a key, under the cap.
fn inputs(setting: &TranscriptionSetting) -> StartInputs<'_> {
    StartInputs {
        setting,
        mics: true,
        key: true,
        today: day(15),
        over: None,
        connected_ms_today: 0,
        needed: true,
    }
}

#[test]
fn absent_rows_mean_off() {
    let setting: TranscriptionSetting = serde_json::from_value(json!({})).unwrap();
    assert_eq!(setting, TranscriptionSetting::default());
    assert!(!setting.enabled, "absent = the paid switch off");
    assert_eq!(setting.daily_cap_minutes, 240);
    let session: SessionOverride =
        serde_json::from_value(json!({"day": "2026-11-15", "mode": "on"})).unwrap();
    assert_eq!(session, over(15, SessionMode::On, 0));
    let usage: UsageRow = serde_json::from_value(json!({"day": "2026-11-15"})).unwrap();
    assert!(usage.mics.is_empty());
    let status = TranscriptionStatus::default();
    assert!(!status.key_configured);
    assert_eq!(status.mode, SessionMode::Auto);
    assert_eq!(
        serde_json::to_value(enabled()).unwrap(),
        json!({"enabled": true, "dailyCapMinutes": 240})
    );
    let older: TranscriptionSetting =
        serde_json::from_value(json!({"enabled": true, "guestMic": null, "dailyCapMinutes": 240}))
            .unwrap();
    assert_eq!(older, enabled(), "a row stored before 1.4.2 still reads");
    let mut row = UsageRow {
        day: day(15),
        mics: BTreeMap::new(),
    };
    row.mics.insert(
        "guest".into(),
        MicUsage {
            audio_ms: 1_000,
            connected_ms: 2_000,
        },
    );
    assert_eq!(
        serde_json::to_value(&row).unwrap(),
        json!({"day": "2026-11-15", "mics": {"guest": {"audioMs": 1000, "connectedMs": 2000}}})
    );
    assert_eq!(
        serde_json::to_value(over(15, SessionMode::Off, 60)).unwrap(),
        json!({"day": "2026-11-15", "mode": "off", "extraMinutes": 60})
    );
}

#[test]
fn the_decision_checks_switch_mics_key_cap_then_override_in_that_order() {
    let all_on = enabled();
    assert_eq!(start_decision(&inputs(&all_on)), Ok(()));

    // Each case breaks one condition AND every later one: the earliest wins.
    let off_today = over(15, SessionMode::Off, 0);
    let switched_off = TranscriptionSetting {
        enabled: false,
        ..enabled()
    };
    let case = StartInputs {
        setting: &switched_off,
        mics: false,
        key: false,
        today: day(15),
        over: Some(&off_today),
        connected_ms_today: u64::MAX,
        needed: false,
    };
    assert_eq!(start_decision(&case), Err(OffReason::Disabled));

    let case = StartInputs {
        setting: &all_on,
        ..case
    };
    assert_eq!(start_decision(&case), Err(OffReason::NoMics));

    let case = StartInputs { mics: true, ..case };
    assert_eq!(start_decision(&case), Err(OffReason::NoKey));

    let case = StartInputs { key: true, ..case };
    assert_eq!(start_decision(&case), Err(OffReason::CapReached));

    let case = StartInputs {
        connected_ms_today: 0,
        ..case
    };
    assert_eq!(start_decision(&case), Err(OffReason::OverrideOff));

    let case = StartInputs { over: None, ..case };
    assert_eq!(start_decision(&case), Err(OffReason::NoDemand));

    let case = StartInputs {
        needed: true,
        ..case
    };
    assert_eq!(
        start_decision(&case),
        Ok(()),
        "automatic runs at every service — no Kázeň layout gate (#852 T1)"
    );
}

#[test]
fn nobody_needing_the_transcript_stops_it_last_and_also_for_on() {
    let all_on = enabled();
    let unwanted = StartInputs {
        needed: false,
        ..inputs(&all_on)
    };
    assert_eq!(start_decision(&unwanted), Err(OffReason::NoDemand));
    let on_today = over(15, SessionMode::On, 60);
    let forced = StartInputs {
        over: Some(&on_today),
        ..unwanted
    };
    assert_eq!(
        start_decision(&forced),
        Err(OffReason::NoDemand),
        "`on` only runs past the cap, never for nobody (#1043)"
    );
    let off_today = over(15, SessionMode::Off, 0);
    let stopped = StartInputs {
        over: Some(&off_today),
        ..unwanted
    };
    assert_eq!(
        start_decision(&stopped),
        Err(OffReason::OverrideOff),
        "today's stop is the more fundamental reason"
    );
    let capped = StartInputs {
        connected_ms_today: u64::MAX,
        ..unwanted
    };
    assert_eq!(start_decision(&capped), Err(OffReason::CapReached));
    let needed = StartInputs {
        needed: true,
        ..forced
    };
    assert!(start_decision(&needed).is_ok());
}

#[test]
fn the_cap_is_reached_at_exactly_the_cap() {
    let setting = enabled();
    let mut i = inputs(&setting);
    i.connected_ms_today = 240 * 60_000 - 1;
    assert!(start_decision(&i).is_ok());
    i.connected_ms_today = 240 * 60_000;
    assert_eq!(start_decision(&i), Err(OffReason::CapReached));
}

#[test]
fn an_override_from_yesterday_is_ignored() {
    let setting = enabled();
    let yesterday_off = over(14, SessionMode::Off, 60);
    let mut i = inputs(&setting);
    i.over = Some(&yesterday_off);
    assert!(
        start_decision(&i).is_ok(),
        "yesterday's stop does not stop today"
    );
    assert_eq!(today_mode(Some(&yesterday_off), day(15)), SessionMode::Auto);
    assert_eq!(
        cap_ms(&setting, Some(&yesterday_off), day(15)),
        240 * 60_000,
        "yesterday's extra hour is not today's"
    );
}

#[test]
fn on_and_auto_both_run_and_off_stops() {
    let setting = enabled();
    for (mode, runs) in [
        (SessionMode::On, true),
        (SessionMode::Auto, true),
        (SessionMode::Off, false),
    ] {
        let today = over(15, mode, 0);
        let mut i = inputs(&setting);
        i.over = Some(&today);
        assert_eq!(start_decision(&i).is_ok(), runs, "{mode:?}");
    }
}
#[test]
fn a_start_after_the_cap_adds_an_hour() {
    let setting = enabled();
    let first = next_override(None, day(15), SessionMode::On, true);
    assert_eq!(first, over(15, SessionMode::On, 60));
    assert_eq!(cap_ms(&setting, Some(&first), day(15)), 300 * 60_000);
    let second = next_override(Some(&first), day(15), SessionMode::On, true);
    assert_eq!(
        second.extra_minutes, 120,
        "a second start adds another hour"
    );
    let stop = next_override(Some(&second), day(15), SessionMode::Off, true);
    assert_eq!(
        stop,
        over(15, SessionMode::Off, 120),
        "a stop keeps today's hours"
    );
    let auto = next_override(Some(&stop), day(15), SessionMode::Auto, false);
    assert_eq!(auto, over(15, SessionMode::Auto, 120));
    let start_under_cap = next_override(Some(&auto), day(15), SessionMode::On, false);
    assert_eq!(
        start_under_cap.extra_minutes, 120,
        "under the cap a start adds nothing"
    );
    let next_day = next_override(Some(&second), day(16), SessionMode::On, false);
    assert_eq!(
        next_day,
        over(16, SessionMode::On, 0),
        "a new day starts at 0"
    );
}

#[test]
fn cost_is_twelve_cents_per_connected_hour() {
    assert!((cost_usd(3_600_000) - 0.12).abs() < 1e-12);
    assert!((cost_usd(30 * 60_000) - 0.06).abs() < 1e-12);
    assert!((cost_usd(240 * 60_000) - 0.48).abs() < 1e-12);
    assert_eq!(cost_usd(0), 0.0);
}

#[test]
fn a_cap_outside_ten_to_six_hundred_minutes_is_refused() {
    for (cap, ok) in [
        (9, false),
        (10, true),
        (600, true),
        (601, false),
        (0, false),
    ] {
        let setting = TranscriptionSetting {
            daily_cap_minutes: cap,
            ..enabled()
        };
        let expected = if ok { Ok(()) } else { Err(CapOutOfRange(cap)) };
        assert_eq!(validate_transcription(&setting), expected, "cap {cap}");
    }
    assert_eq!(
        CapOutOfRange(5).to_string(),
        "Denný limit prepisu môže byť 10 až 600 minút (zadané 5)."
    );
}

#[test]
fn a_stored_choice_without_a_mode_is_automatic() {
    let session: SessionOverride = serde_json::from_value(json!({"day": "2026-11-15"})).unwrap();
    assert_eq!(session.mode, SessionMode::Auto);
}

#[test]
fn every_off_reason_has_its_own_slovak_line() {
    let all = [
        OffReason::Disabled,
        OffReason::NoMics,
        OffReason::NoKey,
        OffReason::CapReached,
        OffReason::OverrideOff,
        OffReason::Auth,
        OffReason::Payment,
        OffReason::Refused,
        OffReason::TooManyConnections,
        OffReason::NoDemand,
    ];
    let lines: std::collections::HashSet<_> = all.iter().map(OffReason::slovak).collect();
    assert_eq!(lines.len(), all.len());
    assert_eq!(
        OffReason::NoKey.slovak(),
        "Chýba kľúč služby prepisu (Soniox)"
    );
    assert_eq!(
        OffReason::Payment.slovak(),
        "Prepis vypnutý — problém s účtom služby"
    );
}
