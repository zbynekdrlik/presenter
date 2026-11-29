//! Interpreter display areas (#852 spec §8.2). S1b ships the šepkár tips
//! area; C3-9 the EN transcript column; C5a the pause, the Bible area and the
//! "Čísla a mená" strip (the SK rows wait for the Slovak suggestion, §22.10).
mod bible_area;
mod numbers_strip;
mod tips;
mod transcript;
mod tv;

pub use bible_area::{BibleArea, BibleAreaModel};
pub use numbers_strip::NumbersStrip;
pub use tips::{TipsArea, TipsModel};
pub use transcript::{TranscriptColumn, TranscriptModel};
pub use tv::TvLayout;
