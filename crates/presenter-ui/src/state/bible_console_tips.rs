//! "AI tipy" on the console (#1043, mockup v1 approved 6.12.2026): this
//! browser's operator id, the switch's explanation line, the card's chips
//! and the split of the history into recent cards and the folded older ones.
//! Pure — host-tested (the storage read is the only browser call).

use presenter_core::listen::ai_tips::TranscriptionDemand;
use presenter_core::listen::detect::suggestions::SuggestionDto;

/// Where this browser keeps its operator id.
const OPERATOR_KEY: &str = "presenter.aiTips.operator";
/// Cards heard longer ago than this fold under "Staršie návrhy".
pub const RECENT_MS: f64 = 30.0 * 60_000.0;

/// This browser's operator id: kept in localStorage, made once (a private
/// window gets a new one each time — its switch is simply off).
pub fn operator_id() -> String {
    if let Some(id) = crate::state::session::get_persistent(OPERATOR_KEY) {
        if presenter_core::listen::ai_tips::validate_operator_id(&id).is_ok() {
            return id;
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    crate::state::session::set_persistent(OPERATOR_KEY, &id);
    id
}

/// The line under the switch: what the switch costs and who the
/// transcription runs for now.
pub fn demand_line(demand: &TranscriptionDemand, me: &str) -> String {
    let mine = demand.tips_on(me);
    let others = demand.tips_operators.iter().any(|id| id != me);
    let interpreter = demand.interpreter_screens > 0;
    if mine {
        if !demand.active {
            return match demand.reason {
                Some(reason) => format!("Prepis teraz nebeží — {}.", reason.slovak()),
                None => "Prepis teraz nebeží.".to_string(),
            };
        }
        let whom = match (demand.recording, interpreter) {
            (true, _) => "pre teba a aj preto, že sa nahráva",
            (false, true) => "pre teba a pre tlmočníka",
            (false, false) => "pre teba",
        };
        return format!("Prepis beží {whom}. Vypnuté = kvôli tvojim tipom sa nič neprepisuje.");
    }
    let now = match (demand.active, interpreter, others) {
        (true, _, _) if demand.recording => "Prepis teraz beží, lebo sa nahráva.",
        (true, true, true) => "Prepis teraz beží pre tlmočníka a iného operátora.",
        (true, true, false) => "Prepis teraz beží len pre tlmočníka.",
        (true, false, _) => "Prepis teraz beží pre iného operátora.",
        (false, false, false) if !demand.needed => {
            "Prepis teraz nebeží (nevidno nahrávanie, žiadny operátor nemá tipy zapnuté, tlmočník nie je otvorený)."
        }
        (false, _, _) => "Prepis teraz nebeží.",
    };
    format!("Vypnuté = kvôli tvojim tipom sa nič neprepisuje a nič sa neplatí. {now}")
}

/// `pred 20 s`, `pred 4 min`, `pred 2 h` — when the card was last heard.
pub fn ago_label(detected_ms: f64, now_ms: f64) -> String {
    let seconds = ((now_ms - detected_ms) / 1000.0).max(0.0) as u64;
    match seconds {
        0..=59 => format!("pred {seconds} s"),
        60..=3599 => format!("pred {} min", seconds / 60),
        _ => format!("pred {} h", seconds / 3600),
    }
}

/// The card's source chip: the speaker's role, else the mic.
pub fn source_chip(item: &SuggestionDto) -> (String, &'static str) {
    match item.speaker {
        Some(speaker) => (
            speaker.slovak().to_string(),
            match speaker {
                presenter_core::listen::ai_tips::Speaker::Guest => "guest",
                presenter_core::listen::ai_tips::Speaker::Interpreter => "interpreter",
                presenter_core::listen::ai_tips::Speaker::Preacher => "preacher",
            },
        ),
        None => (item.mic_label.clone(), "mic"),
    }
}

/// `počul som: „…“` (the speaker is the chip; the mic only when unknown).
pub fn heard_text(item: &SuggestionDto) -> String {
    match item.speaker {
        Some(_) => format!("počul som: „{}“", item.heard),
        None => crate::state::bible_console_suggested::heard_line(item),
    }
}

/// The history split by [`RECENT_MS`]: (recent, older), both newest first.
pub fn split_recent(
    items: &[SuggestionDto],
    now_ms: f64,
) -> (Vec<SuggestionDto>, Vec<SuggestionDto>) {
    items
        .iter()
        .cloned()
        .partition(|item| now_ms - item.detected_at.timestamp_millis() as f64 <= RECENT_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::listen::ai_tips::Speaker;
    use presenter_core::listen::detect::Confidence;

    fn demand(ops: &[&str], screens: u32, needed: bool, active: bool) -> TranscriptionDemand {
        TranscriptionDemand {
            day: None,
            tips_operators: ops.iter().map(|s| s.to_string()).collect(),
            interpreter_screens: screens,
            recording: false,
            needed,
            active,
            reason: None,
        }
    }

    fn item(minutes_ago: i64, speaker: Option<Speaker>) -> SuggestionDto {
        let at = chrono::DateTime::from_timestamp_millis(10_000_000 - minutes_ago * 60_000)
            .expect("a time");
        SuggestionDto {
            id: 1,
            book_code: "JHN".into(),
            book_number: 43,
            book: "Ján".into(),
            chapter: 3,
            verse_start: Some(16),
            verse_end: Some(16),
            label: "Ján 3:16".into(),
            text: String::new(),
            translation_code: "slk-seb".into(),
            confidence: Confidence::Medium,
            heard: "John three sixteen".into(),
            mic_ids: vec!["dante-mic-2".into()],
            mic_label: "mic 2".into(),
            language: None,
            numbering_may_differ: false,
            already_shown: false,
            detected_at: at,
            expires_at: at,
            speaker,
        }
    }

    #[test]
    fn the_line_says_who_the_transcription_runs_for() {
        assert_eq!(
            demand_line(&demand(&["me-123456"], 1, true, true), "me-123456"),
            "Prepis beží pre teba a pre tlmočníka. Vypnuté = kvôli tvojim tipom sa nič neprepisuje."
        );
        assert!(
            demand_line(&demand(&["me-123456"], 0, true, true), "me-123456")
                .starts_with("Prepis beží pre teba.")
        );
        assert_eq!(
            demand_line(&demand(&["me-123456"], 0, true, false), "me-123456"),
            "Prepis teraz nebeží."
        );
        let capped = TranscriptionDemand {
            reason: Some(presenter_core::listen::transcription::OffReason::CapReached),
            ..demand(&["me-123456"], 0, true, false)
        };
        assert_eq!(
            demand_line(&capped, "me-123456"),
            "Prepis teraz nebeží — Denný limit prepisu dosiahnutý."
        );
        let off_nobody = demand_line(&demand(&[], 0, false, false), "me-123456");
        assert!(off_nobody.ends_with(
            "Prepis teraz nebeží (nevidno nahrávanie, žiadny operátor nemá tipy zapnuté, tlmočník nie je otvorený)."
        ));
        assert!(off_nobody.starts_with("Vypnuté = kvôli tvojim tipom sa nič neprepisuje"));
        assert!(demand_line(&demand(&[], 1, true, true), "me-123456")
            .ends_with("Prepis teraz beží len pre tlmočníka."));
        assert!(
            demand_line(&demand(&["other-1234"], 1, true, true), "me-123456")
                .ends_with("Prepis teraz beží pre tlmočníka a iného operátora.")
        );
        assert!(
            demand_line(&demand(&["other-1234"], 0, true, true), "me-123456")
                .ends_with("Prepis teraz beží pre iného operátora.")
        );
        assert!(demand_line(&demand(&[], 1, true, false), "me-123456")
            .ends_with("Prepis teraz nebeží."));
    }

    #[test]
    fn the_line_names_the_recording_before_the_others() {
        let recorded = |ops: &[&str], active| TranscriptionDemand {
            recording: true,
            ..demand(ops, 1, true, active)
        };
        assert_eq!(
            demand_line(&recorded(&["me-123456"], true), "me-123456"),
            "Prepis beží pre teba a aj preto, že sa nahráva. Vypnuté = kvôli tvojim tipom sa nič neprepisuje."
        );
        assert!(demand_line(&recorded(&["other-1234"], true), "me-123456")
            .ends_with("Prepis teraz beží, lebo sa nahráva."));
        assert!(demand_line(&recorded(&[], false), "me-123456").ends_with("Prepis teraz nebeží."));
    }

    #[test]
    fn the_age_reads_in_seconds_minutes_then_hours() {
        assert_eq!(ago_label(0.0, 20_400.0), "pred 20 s");
        assert_eq!(ago_label(0.0, 240_000.0), "pred 4 min");
        assert_eq!(ago_label(0.0, 7_300_000.0), "pred 2 h");
        assert_eq!(
            ago_label(5_000.0, 0.0),
            "pred 0 s",
            "a clock behind the server"
        );
    }

    #[test]
    fn the_chip_names_the_speaker_else_the_mic() {
        assert_eq!(
            source_chip(&item(0, Some(Speaker::Interpreter))),
            ("tlmočník".to_string(), "interpreter")
        );
        assert_eq!(source_chip(&item(0, None)), ("mic 2".to_string(), "mic"));
        assert_eq!(
            heard_text(&item(0, Some(Speaker::Guest))),
            "počul som: „John three sixteen“"
        );
        assert_eq!(
            heard_text(&item(0, None)),
            "počul som: „John three sixteen“ (mic 2)"
        );
    }

    #[test]
    fn cards_older_than_thirty_minutes_fold() {
        let items = vec![
            item(1, None),
            item(30, None),
            item(31, None),
            item(90, None),
        ];
        let (recent, older) = split_recent(&items, 10_000_000.0);
        assert_eq!(recent.len(), 2, "exactly 30 min is still recent");
        assert_eq!(older.len(), 2);
    }
}
