//! Who needs the live transcript (#1043, owner 6.12.2026): the operators'
//! "AI tipy" switch and the demand view the transcription gate decides on.
//!
//! Each operator (a browser, its own random id) switches its verse tips on
//! or off; the stored `listen.aiTips` row names the operators that switched
//! them on and the DAY they did it. An id counts only while that day is
//! today, so EVERY switch is off after the server's local midnight without a
//! write (owner: "v noci resetovať na vypnuté", a forgotten switch never
//! spends tokens on a later day). Absent row = everybody off.
//!
//! The transcription runs only while someone needs it: an interpreter screen
//! is open, at least one operator has tips on, or the service is recorded
//! (#1163) ([`TranscriptionDemand`]).
//! The speaker of a heard reference ([`Speaker`]) is the card's chip.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::listen::language::SpokenLanguage;
use crate::listen::transcription::OffReason;

/// The `app_settings` key of [`AiTipsRow`].
pub const AI_TIPS_KEY: &str = "listen.aiTips";
/// Operators with tips on at most (a runaway client cannot grow the row).
pub const MAX_TIPS_OPERATORS: usize = 32;
/// An operator id: 8–64 ASCII letters, digits or `-` (a browser's random id).
pub const OPERATOR_ID_LEN: std::ops::RangeInclusive<usize> = 8..=64;

/// The stored `listen.aiTips` row: valid only on its `day`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTipsRow {
    pub day: NaiveDate,
    #[serde(default)]
    pub operators: BTreeSet<String>,
}

/// `PUT /bible/suggestions/tips`: one operator's switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTipsSwitch {
    pub operator_id: String,
    pub enabled: bool,
}

/// Who needs the transcript now — `GET|PUT /bible/suggestions/tips` and
/// `LiveEvent::TranscriptionDemand`. An operator reads its own switch as
/// "my id is in `tipsOperators`".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TranscriptionDemand {
    /// The server's local date the view was made on.
    pub day: Option<NaiveDate>,
    /// The operators with tips on today.
    pub tips_operators: Vec<String>,
    /// Interpreter screens open now (`/listen/ws` readers).
    pub interpreter_screens: u32,
    /// The service is being recorded (#1163).
    pub recording: bool,
    /// Someone needs the transcript (an interpreter screen open now or a
    /// moment ago, an operator's tips on, or a recording).
    pub needed: bool,
    /// The transcription is allowed to run now (needed, and nothing else —
    /// the switch, the key, the cap — stops it).
    pub active: bool,
    /// Why it is not allowed to run (`None` while `active`); the operator's
    /// line says it in Slovak.
    pub reason: Option<OffReason>,
}

impl TranscriptionDemand {
    /// This operator has tips on.
    pub fn tips_on(&self, operator_id: &str) -> bool {
        self.tips_operators.iter().any(|id| id == operator_id)
    }
}

/// Why a switch was refused (HTTP 422, shown as it is).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AiTipsError {
    #[error("Neplatné označenie operátora.")]
    BadOperatorId,
    #[error("AI tipy má zapnuté priveľa operátorov (najviac {MAX_TIPS_OPERATORS}).")]
    TooManyOperators,
}

/// An operator id is 8–64 ASCII letters, digits or `-`.
pub fn validate_operator_id(id: &str) -> Result<(), AiTipsError> {
    let shape = OPERATOR_ID_LEN.contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if shape {
        Ok(())
    } else {
        Err(AiTipsError::BadOperatorId)
    }
}

/// The operators with tips on `today` (another day's row = nobody).
pub fn tips_operators(row: Option<&AiTipsRow>, today: NaiveDate) -> Vec<String> {
    row.filter(|row| row.day == today)
        .map(|row| row.operators.iter().cloned().collect())
        .unwrap_or_default()
}

/// The row stored after `switch` on `today`: another day's operators are
/// dropped first (they are off since midnight).
pub fn switch_tips(
    row: Option<&AiTipsRow>,
    today: NaiveDate,
    switch: &AiTipsSwitch,
) -> Result<AiTipsRow, AiTipsError> {
    validate_operator_id(&switch.operator_id)?;
    let mut operators: BTreeSet<String> = tips_operators(row, today).into_iter().collect();
    if switch.enabled {
        let _new = operators.insert(switch.operator_id.clone());
        if operators.len() > MAX_TIPS_OPERATORS {
            return Err(AiTipsError::TooManyOperators);
        }
    } else {
        let _was = operators.remove(&switch.operator_id);
    }
    Ok(AiTipsRow {
        day: today,
        operators,
    })
}

/// Who said a heard reference (the card's chip).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Speaker {
    /// The guest preacher (the interpreter's column follows the mic, or the
    /// mic speaks a foreign language).
    Guest,
    /// A Slovak mic while a guest preacher speaks.
    Interpreter,
    /// A Slovak mic with no guest: the service's own preacher.
    Preacher,
}

impl Speaker {
    pub fn slovak(self) -> &'static str {
        match self {
            Self::Guest => "hosť",
            Self::Interpreter => "tlmočník",
            Self::Preacher => "kazateľ",
        }
    }
}

/// The speaker of a mic: its session's `guest` flag, whether some mic is the
/// guest's, and the mic's spoken language (`None` = not known yet).
pub fn speaker_of(
    is_guest: bool,
    guest_exists: bool,
    spoken: Option<SpokenLanguage>,
) -> Option<Speaker> {
    match (is_guest, spoken) {
        (true, _) | (false, Some(SpokenLanguage::Foreign)) => Some(Speaker::Guest),
        (false, Some(SpokenLanguage::Slovak)) if guest_exists => Some(Speaker::Interpreter),
        (false, Some(SpokenLanguage::Slovak)) => Some(Speaker::Preacher),
        (false, None) => None,
    }
}

#[cfg(test)]
mod tests;
