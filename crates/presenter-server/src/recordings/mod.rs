//! What every command does on every output, written down (#1142).
//!
//! A test sends commands to a whole server the way the pages and the buttons
//! send them, and compares what reached the TVs, the stream pages, the LED
//! wall and the buttons with the text committed next to it. The tests know
//! only the addresses and messages of the server, never its modules, so code
//! can move freely and the recordings say whether anybody would notice.
//! The server is started from its configuration, and a restart really ends it.
//!
//! An entry has the command, what changed on each screen, and what a screen
//! switched on at that moment would show differently from one that was on all
//! the time.
//!
//! A wanted change: run the tests with `PRESENTER_RECORD=1` and read the diff
//! of the `.txt` files.

mod ableset;
mod answers;
mod bible;
mod buttons;
mod church;
mod fake_resolume;
mod library;
mod recorder;
mod render;
mod service;
mod song_starts;
mod songs;
mod stage;
mod stream;
mod text;
mod timers;
