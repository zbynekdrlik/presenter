//! The microphones that are listened to, what is written down of them, and the
//! guests who read it in their language.

use presenter_core::listen::guest::GuestLanguages;
use presenter_core::listen::mics::MicConfig;
use presenter_core::listen::recorder::{RecorderSetting, RecorderToggle};
use presenter_core::listen::status::ListenStatus;
use presenter_core::listen::transcription::{
    SessionMode, TranscriptionSetting, TranscriptionStatus,
};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ReadMics = Get "/listen/mics" () => Vec<MicConfig>;
    /// The whole list; answers with what was stored.
    WriteMics = Put "/listen/mics" (ask: Vec<MicConfig>) => Vec<MicConfig>;
    /// What is heard now.
    ReadListening = Get "/listen/status" () => ListenStatus;
    /// Recording to files, for today only.
    SwitchRecorder = Put "/listen/recorder" (ask: RecorderToggle) => RecorderSetting;
    /// Whether the paid transcription may run, and how long a day.
    SetTranscription = Put "/listen/transcription" (ask: TranscriptionSetting) => TranscriptionStatus;
    ChooseSession = Put "/listen/session" (ask: SessionChoice) => TranscriptionStatus;
    /// What a guest may choose from, and whether it works now.
    ReadGuestLanguages = Get "/listen/guest/languages" () => GuestLanguages;
    ReadGuestCode = Get "/listen/guest/qr" () => GuestCode;
}

/// Today's: on, off, or by itself when somebody speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionChoice {
    pub mode: SessionMode,
}

/// The address of the guests' page and its QR code as an SVG; both None where the
/// guests have no address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestCode {
    pub url: Option<String>,
    pub svg: Option<String>,
}
