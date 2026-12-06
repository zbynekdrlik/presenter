//! Sermon listening (#852 / #850 part C): the shared config and status types.
//! C1a: the microphones ([`mics`]) and `GET /listen/status` ([`status`]).
//! C1b: the recorder's contract ([`recorder`]).
//! C3: the guest's live transcript — token assembly ([`transcript`]), the
//! session state, rows, start decision and cost ([`transcription`]), the
//! `/listen/ws` wire ([`ws`]) and the Soniox context terms ([`context`]).
//! #999: the guests' live translation wire ([`guest`]).
//! #852 T2: a mic's spoken language from its transcript ([`language`]).
//! #1031: the guest preacher's mic for the interpreter's column ([`guest_mic`]).
//! #852 C4: spoken Bible references → verse suggestions ([`detect`]).
//! #1043: the operators' AI-tips switch and who needs the transcript ([`ai_tips`]).
//! #1042: the places the guest named, for the interpreter ([`places`]).

pub mod ai_tips;
pub mod context;
pub mod detect;
pub mod guest;
pub mod guest_mic;
pub mod language;
pub mod mics;
pub mod places;
pub mod recorder;
pub mod status;
pub mod transcript;
pub mod transcription;
pub mod ws;
