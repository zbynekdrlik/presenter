//! For the tests of the server: a stand-in for yt-dlp and recordings of silence.

pub use crate::aloud::mp3::{audio_frames, silent_frames};
pub use crate::talks::test_support::{fake_ytdlp, fake_ytdlp_lasting, AUDIO, JSON3};
