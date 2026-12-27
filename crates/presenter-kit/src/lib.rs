//! What every part of the server that runs by itself needs, and nothing about
//! presenter: its settings from the environment ([`Env`]), what repeats by the
//! clock ([`ticker`]), how a thing that keeps failing is tried again
//! ([`retry_pause`]) and logged ([`worth_a_line`]), and how another server of
//! ours is asked ([`Peer`]).

#[cfg(any(test, feature = "test-helpers"))]
pub mod capture;
mod clock;
mod env;
mod failures;
mod peer;

pub use clock::{every, ticker, ticker_after};
pub use env::{parse_bool_flag, ApiKey, Env};
pub use failures::{retry_pause, worth_a_line, FailureStreak};
pub use peer::Peer;
