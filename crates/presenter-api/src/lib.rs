//! What the server and its pages say to each other (#1142): every request with
//! its address, what it asks and what it answers, written once for both.
//!
//! The server registers a request with `.serve(Chapter, handler)`, a page makes
//! it with `call(Chapter, at, ask)`. A type here is the wire itself: renaming a
//! field changes it for both sides at once, and the recorded answers
//! (`presenter-server/src/recordings/answers/`) show the change.

pub mod assistant;
pub mod bible;
pub mod devices;
mod endpoint;
pub mod interpreter;
pub mod library;
pub mod listening;
pub mod live;
pub mod pages;
pub mod picture;
pub mod stage;
pub mod stream;
pub mod study;
pub mod timers;

pub use endpoint::{address, Endpoint, Method, OneFile, Refusal, Wire, FAULT};
