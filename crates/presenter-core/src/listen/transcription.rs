//! The live transcription (#852 C3, spec §22.5): the per-mic session state
//! carried by `GET /listen/status` and the `/listen/ws` wire
//! ([`crate::listen::ws`]), the three `app_settings` rows, the start decision,
//! the daily cap and the cost (plan Decisions 9–11).
//!
//! #852 T1 (ROZHODNUTÉ 28.11.2026, option b): the transcript runs at EVERY
//! service on EACH handheld ([`transcribed_mics`]: every published Dante mic,
//! plus the chosen guest mic), one session per mic, each connected only while
//! its mic is voiced (the session's own gate / park) — no Kázeň layout gate
//! any more; the switch, today's choice and ONE daily cap over all mics stay
//! the cost guard.
//!
//! Rows (absent = the default, so a box nobody set up runs nothing):
//! `listen.transcription` `{enabled, guestMic, dailyCapMinutes}` (the paid
//! switch, off by default); `listen.session` `{day, mode, extraMinutes}`
//! (today's choice, it overrides the automatic mode for the rest of the
//! day); `listen.usage` `{day, mics}` (today's metered time, so the cap
//! survives a restart).

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::listen::language::SpokenLanguage;
use crate::listen::mics::MicConfig;

/// The `app_settings` key of [`TranscriptionSetting`].
pub const TRANSCRIPTION_KEY: &str = "listen.transcription";
/// The `app_settings` key of [`SessionOverride`].
pub const SESSION_KEY: &str = "listen.session";
/// The `app_settings` key of [`UsageRow`].
pub const USAGE_KEY: &str = "listen.usage";
/// Connected minutes a day before the cap stops the guest session.
pub const DEFAULT_DAILY_CAP_MINUTES: u32 = 240;
/// The daily caps the setting accepts, in minutes.
pub const DAILY_CAP_MINUTES_RANGE: RangeInclusive<u32> = 10..=600;
/// A start after the cap is reached adds this many minutes to today's cap.
pub const START_EXTRA_MINUTES: u32 = 60;
/// Soniox real-time price (docs, pricing), per connected hour.
pub const SONIOX_USD_PER_HOUR: f64 = 0.12;

const MS_PER_MINUTE: u64 = 60_000;
const MS_PER_HOUR: f64 = 3_600_000.0;

/// A transcription session's life cycle for one mic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TranscriptionState {
    /// Not running; [`MicTranscription::reason`] says why.
    #[default]
    Off,
    /// Allowed to run; connects on the first voiced frame (lazy connect).
    Armed,
    Connecting,
    Streaming,
    /// Connected, no voice for 10 s: no audio sent, keepalives only.
    Gated,
    /// No voice for 5 min: the connection ended, the next voice reconnects.
    Parked,
    /// The connection was lost; retried with a growing pause (the banner).
    Reconnecting,
    /// The provider refused for good (key, account, request); a person must
    /// change something before it runs again.
    Stopped,
}

/// Why a mic's transcription is not running (spec §22.5, plan Decision 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OffReason {
    /// The paid switch is off.
    Disabled,
    /// No handheld (Dante) mic is published and no guest mic is chosen.
    NoGuestMic,
    /// The chosen guest mic is not in the published list.
    GuestMicMissing,
    /// No Soniox key on this box.
    NoKey,
    /// Today's cap of connected minutes is reached.
    CapReached,
    /// Today's choice is "stopped".
    OverrideOff,
    /// The key was refused (401 / 403).
    Auth,
    /// The account cannot pay (402).
    Payment,
    /// The request was refused (400).
    Refused,
    /// More than 20 connections in 10 minutes.
    TooManyConnections,
    /// Nobody needs the transcript now (#1043): no interpreter screen is
    /// open and no operator has AI tips on today.
    NoDemand,
}

/// One mic's transcription as `GET /listen/status` and `/listen/ws` show it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicTranscription {
    pub mic_id: String,
    pub state: TranscriptionState,
    pub reason: Option<OffReason>,
    /// The provider's last error, Slovak or quoted, never the key.
    pub error: Option<String>,
    pub audio_ms_today: u64,
    pub connected_ms_today: u64,
    pub cap_ms: u64,
    pub cost_usd_today: f64,
    pub connections: u32,
    pub reconnects: u32,
    pub latency_last_ms: Option<u32>,
    pub latency_p50_ms: Option<u32>,
    pub latency_p90_ms: Option<u32>,
    /// The mic's spoken language (#1031): its transcript's, else its
    /// configured one; `None` = not known yet. The interpreter's column shows
    /// only a foreign mic's text. Absent from an older server.
    #[serde(default)]
    pub spoken_language: Option<SpokenLanguage>,
    /// The interpreter's column follows this mic: the guest preacher's,
    /// chosen by [`crate::listen::guest_mic::GuestMicChoice`] (#1031 round
    /// 2). At most one session says so; `false` from an older server.
    #[serde(default)]
    pub guest: bool,
}

impl OffReason {
    /// The operator's line for the reason (Settings, the interpreter's banner).
    pub fn slovak(&self) -> &'static str {
        match self {
            Self::Disabled => "Prepis je vypnutý",
            Self::NoGuestMic => "Nie je žiadny ručný mikrofón ani mikrofón hosťa",
            Self::GuestMicMissing => "Mikrofón hosťa nie je v zozname mikrofónov",
            Self::NoKey => "Chýba kľúč služby prepisu (Soniox)",
            Self::CapReached => "Denný limit prepisu dosiahnutý",
            Self::OverrideOff => "Prepis je dnes zastavený",
            Self::Auth => "Prepis vypnutý — služba odmietla kľúč",
            Self::Payment => "Prepis vypnutý — problém s účtom služby",
            Self::Refused => "Prepis vypnutý — služba odmietla požiadavku",
            Self::TooManyConnections => "Prepis zastavený — príliš veľa pripojení za 10 minút",
            Self::NoDemand => {
                "Prepis nikto nepotrebuje (tlmočník nie je otvorený, AI tipy sú vypnuté)"
            }
        }
    }
}

/// The stored `listen.transcription` row; absent = off, no guest mic, 240 min.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TranscriptionSetting {
    /// The paid switch.
    pub enabled: bool,
    /// A mic transcribed besides the handhelds (any published mic, e.g. a
    /// VBAN guest mic; a Dante one is transcribed anyway).
    pub guest_mic: Option<String>,
    pub daily_cap_minutes: u32,
}

impl Default for TranscriptionSetting {
    fn default() -> Self {
        Self {
            enabled: false,
            guest_mic: None,
            daily_cap_minutes: DEFAULT_DAILY_CAP_MINUTES,
        }
    }
}

/// Today's choice: run now (also past the cap: [`next_override`]), stay
/// stopped, or automatic (runs whenever a mic is voiced).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionMode {
    On,
    Off,
    #[default]
    Auto,
}

/// The stored `listen.session` row: valid only on its `day`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOverride {
    pub day: NaiveDate,
    /// Absent = `auto`.
    #[serde(default)]
    pub mode: SessionMode,
    /// Minutes added to the cap by starts after the cap was reached.
    #[serde(default)]
    pub extra_minutes: u32,
}

/// One mic's metered time of a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MicUsage {
    /// Audio sent to the provider.
    pub audio_ms: u64,
    /// Time a connection was open (what the cap counts).
    pub connected_ms: u64,
}

/// The stored `listen.usage` row: valid only on its `day`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    pub day: NaiveDate,
    #[serde(default)]
    pub mics: BTreeMap<String, MicUsage>,
}

/// The transcription part of `GET /listen/status`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TranscriptionStatus {
    /// A Soniox key exists on this box (never the key itself).
    pub key_configured: bool,
    pub model: String,
    pub setting: TranscriptionSetting,
    /// Today's mode (`auto` when no choice was made today).
    pub mode: SessionMode,
    pub mics: Vec<MicTranscription>,
}

/// What [`start_decision`] reads.
#[derive(Debug, Clone, Copy)]
pub struct StartInputs<'a> {
    pub setting: &'a TranscriptionSetting,
    /// The published mic list (saved VBAN mics and the fixed Dante mics).
    pub published: &'a [MicConfig],
    /// A provider key exists.
    pub key: bool,
    pub today: NaiveDate,
    pub over: Option<&'a SessionOverride>,
    /// Every transcribed mic's connected time today (ONE cap for all).
    pub connected_ms_today: u64,
    /// Someone needs the transcript now (#1043): an interpreter screen is
    /// open or an operator has AI tips on today.
    pub needed: bool,
}

/// The mics a session runs for (#852 T1): every published Dante mic in
/// channel order, then the chosen guest mic when it is published and not one
/// of them.
pub fn transcribed_mics(setting: &TranscriptionSetting, published: &[MicConfig]) -> Vec<String> {
    let mut mics: Vec<String> = published
        .iter()
        .filter(|mic| mic.is_dante())
        .map(|mic| mic.id.clone())
        .collect();
    if let Some(guest) = setting.guest_mic.as_deref() {
        if !mics.iter().any(|id| id == guest) && published.iter().any(|mic| mic.id == guest) {
            mics.push(guest.to_string());
        }
    }
    mics
}

/// Whether the sessions run, and for which mics. Checked in this order (plan
/// Decision 9, #852 T1): the switch, a mic to transcribe (none: the chosen
/// guest mic is missing, or none is chosen), a key, today's cap over all
/// mics, today's choice (`off` stops; `on` and `auto` run — each session
/// connects only while its mic is voiced), and last whether anybody needs
/// the transcript (#1043: `on` also needs it — it only means "past the cap").
pub fn start_decision(i: &StartInputs) -> Result<Vec<String>, OffReason> {
    if !i.setting.enabled {
        return Err(OffReason::Disabled);
    }
    let mics = transcribed_mics(i.setting, i.published);
    if mics.is_empty() {
        return Err(if i.setting.guest_mic.is_some() {
            OffReason::GuestMicMissing
        } else {
            OffReason::NoGuestMic
        });
    }
    if !i.key {
        return Err(OffReason::NoKey);
    }
    if i.connected_ms_today >= cap_ms(i.setting, i.over, i.today) {
        return Err(OffReason::CapReached);
    }
    match today_mode(i.over, i.today) {
        SessionMode::Off => Err(OffReason::OverrideOff),
        SessionMode::On | SessionMode::Auto if !i.needed => Err(OffReason::NoDemand),
        SessionMode::On | SessionMode::Auto => Ok(mics),
    }
}

/// Today's mode: the stored choice when it was made today, else `auto`.
pub fn today_mode(over: Option<&SessionOverride>, today: NaiveDate) -> SessionMode {
    todays(over, today).map_or(SessionMode::Auto, |o| o.mode)
}

/// The stored choice only when it was made today.
fn todays(over: Option<&SessionOverride>, today: NaiveDate) -> Option<&SessionOverride> {
    over.filter(|o| o.day == today)
}

/// Today's cap of connected time: the setting plus today's extra minutes.
pub fn cap_ms(
    setting: &TranscriptionSetting,
    over: Option<&SessionOverride>,
    today: NaiveDate,
) -> u64 {
    let extra = todays(over, today).map_or(0, |o| o.extra_minutes);
    (u64::from(setting.daily_cap_minutes) + u64::from(extra)) * MS_PER_MINUTE
}

/// The provider's price of `connected_ms` of connected time, in US dollars.
pub fn cost_usd(connected_ms: u64) -> f64 {
    connected_ms as f64 / MS_PER_HOUR * SONIOX_USD_PER_HOUR
}

/// The row stored when the operator picks `mode` today. Today's extra
/// minutes are kept (a choice from another day starts at 0); a start (`on`)
/// while the cap is reached adds [`START_EXTRA_MINUTES`].
pub fn next_override(
    current: Option<&SessionOverride>,
    today: NaiveDate,
    mode: SessionMode,
    cap_reached: bool,
) -> SessionOverride {
    let kept = todays(current, today).map_or(0, |o| o.extra_minutes);
    let added = if mode == SessionMode::On && cap_reached {
        START_EXTRA_MINUTES
    } else {
        0
    };
    SessionOverride {
        day: today,
        mode,
        extra_minutes: kept.saturating_add(added),
    }
}

/// Why a `listen.transcription` row was refused (HTTP 422, shown as it is).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TranscriptionValidationError {
    #[error("Denný limit prepisu môže byť 10 až 600 minút (zadané {0}).")]
    CapOutOfRange(u32),
    #[error("Mikrofón hosťa „{0}“ nie je v zozname mikrofónov.")]
    UnknownMic(String),
}

/// Validate a new row: the cap in 10–600 minutes, the guest mic one of the
/// published mics (or none).
pub fn validate_transcription(
    s: &TranscriptionSetting,
    published: &[MicConfig],
) -> Result<(), TranscriptionValidationError> {
    validate_transcription_change(s, None, published)
}

/// Validate a row replacing `stored`. A guest mic the stored row already
/// names is kept even while it is not published (spec gap 7: it comes back
/// with the mic, status `GuestMicMissing`), so the switch can still be turned
/// off and the cap changed while it is missing; a NEWLY chosen mic must be
/// published.
pub fn validate_transcription_change(
    s: &TranscriptionSetting,
    stored: Option<&TranscriptionSetting>,
    published: &[MicConfig],
) -> Result<(), TranscriptionValidationError> {
    if !DAILY_CAP_MINUTES_RANGE.contains(&s.daily_cap_minutes) {
        return Err(TranscriptionValidationError::CapOutOfRange(
            s.daily_cap_minutes,
        ));
    }
    let kept = |id: &str| stored.and_then(|row| row.guest_mic.as_deref()) == Some(id);
    match s.guest_mic.as_deref() {
        Some(id) if !kept(id) && !published.iter().any(|mic| mic.id == id) => {
            Err(TranscriptionValidationError::UnknownMic(id.to_string()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
