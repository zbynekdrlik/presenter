use super::*;
use crate::listen::transcription::OffReason;
use serde_json::json;

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

fn switch(id: &str, enabled: bool) -> AiTipsSwitch {
    AiTipsSwitch {
        operator_id: id.into(),
        enabled,
    }
}

#[test]
fn an_absent_row_and_yesterdays_row_mean_every_switch_off() {
    assert!(tips_operators(None, day(6)).is_empty());
    let yesterday = AiTipsRow {
        day: day(5),
        operators: ["operator-a1".to_string()].into(),
    };
    assert!(
        tips_operators(Some(&yesterday), day(6)).is_empty(),
        "a switch left on is off after midnight"
    );
    assert_eq!(
        tips_operators(Some(&yesterday), day(5)),
        vec!["operator-a1".to_string()]
    );
}

#[test]
fn a_switch_adds_or_removes_only_that_operator_and_drops_another_days() {
    let yesterday = AiTipsRow {
        day: day(5),
        operators: ["operator-old".to_string()].into(),
    };
    let on = switch_tips(Some(&yesterday), day(6), &switch("operator-a1", true)).unwrap();
    assert_eq!(on.day, day(6));
    assert_eq!(on.operators, ["operator-a1".to_string()].into());
    let two = switch_tips(Some(&on), day(6), &switch("operator-b2", true)).unwrap();
    assert_eq!(two.operators.len(), 2);
    let off = switch_tips(Some(&two), day(6), &switch("operator-a1", false)).unwrap();
    assert_eq!(off.operators, ["operator-b2".to_string()].into());
    let again = switch_tips(Some(&off), day(6), &switch("operator-b2", true)).unwrap();
    assert_eq!(again, off, "switching on twice changes nothing");
}

#[test]
fn operator_ids_and_the_operator_count_are_bounded() {
    for bad in ["short", "has space here", "ünicode-id", &"x".repeat(65)] {
        assert_eq!(
            switch_tips(None, day(6), &switch(bad, true)),
            Err(AiTipsError::BadOperatorId),
            "{bad}"
        );
    }
    assert_eq!(validate_operator_id("a1b2c3d4-e5f6"), Ok(()));
    let mut row = AiTipsRow {
        day: day(6),
        operators: BTreeSet::new(),
    };
    for n in 0..MAX_TIPS_OPERATORS {
        row = switch_tips(
            Some(&row),
            day(6),
            &switch(&format!("operator-{n:03}"), true),
        )
        .unwrap();
    }
    assert_eq!(
        switch_tips(Some(&row), day(6), &switch("operator-one-more", true)),
        Err(AiTipsError::TooManyOperators)
    );
    assert!(switch_tips(Some(&row), day(6), &switch("operator-000", false)).is_ok());
}

#[test]
fn the_wire_shapes_are_camel_case() {
    let row = AiTipsRow {
        day: day(6),
        operators: ["operator-a1".to_string()].into(),
    };
    assert_eq!(
        serde_json::to_value(&row).unwrap(),
        json!({"day": "2026-12-06", "operators": ["operator-a1"]})
    );
    let demand = TranscriptionDemand {
        day: Some(day(6)),
        tips_operators: vec!["operator-a1".into()],
        interpreter_screens: 1,
        recording: true,
        needed: true,
        active: false,
        reason: Some(OffReason::CapReached),
    };
    assert_eq!(
        serde_json::to_value(&demand).unwrap(),
        json!({"day": "2026-12-06", "tipsOperators": ["operator-a1"], "interpreterScreens": 1, "recording": true, "needed": true, "active": false, "reason": "capReached"})
    );
    assert!(demand.tips_on("operator-a1"));
    assert!(!demand.tips_on("operator-b2"));
    let parsed: AiTipsSwitch =
        serde_json::from_value(json!({"operatorId": "operator-a1", "enabled": true})).unwrap();
    assert_eq!(parsed, switch("operator-a1", true));
    assert_eq!(
        serde_json::to_value(Speaker::Interpreter).unwrap(),
        "interpreter"
    );
}

#[test]
fn the_speaker_follows_the_guest_mic_and_the_spoken_language() {
    use SpokenLanguage::{Foreign, Slovak};
    assert_eq!(speaker_of(true, true, Some(Slovak)), Some(Speaker::Guest));
    assert_eq!(
        speaker_of(false, false, Some(Foreign)),
        Some(Speaker::Guest)
    );
    assert_eq!(
        speaker_of(false, true, Some(Slovak)),
        Some(Speaker::Interpreter)
    );
    assert_eq!(
        speaker_of(false, false, Some(Slovak)),
        Some(Speaker::Preacher)
    );
    assert_eq!(speaker_of(false, true, None), None);
    assert_eq!(Speaker::Guest.slovak(), "hosť");
    assert_eq!(Speaker::Interpreter.slovak(), "tlmočník");
    assert_eq!(Speaker::Preacher.slovak(), "kazateľ");
}
