//! What every part of the server that runs by itself needs, and nothing about
//! presenter: its settings from the environment ([`Env`]), what repeats by the
//! clock ([`ticker`]), how a thing that keeps failing is tried again
//! ([`retry_pause`]) and logged ([`worth_a_line`]), how another server of ours
//! is asked ([`Peer`]), how work is finished whose page has left
//! ([`to_the_end`]), and how a no is said ([`Refusal`]).

#[cfg(any(test, feature = "test-helpers"))]
pub mod capture;
mod clock;
#[cfg(any(test, feature = "test-helpers"))]
mod closed_port;
mod digest;
mod env;
mod failures;
mod finish;
#[cfg(any(test, feature = "test-helpers"))]
mod left_after;
mod peer;
mod refusal;

pub use clock::{every, local_today, ticker, ticker_after};
#[cfg(any(test, feature = "test-helpers"))]
pub use closed_port::ClosedPort;
pub use digest::{sha256_hex, Sha256InPieces};
pub use env::{parse_bool_flag, Account, ApiKey, Env};
pub use failures::{retry_pause, worth_a_line, FailureStreak};
pub use finish::to_the_end;
#[cfg(any(test, feature = "test-helpers"))]
pub use left_after::left_after;
pub use peer::{why_not_sent, NoAnswer, Peer};
pub use refusal::{Refusal, Why};
