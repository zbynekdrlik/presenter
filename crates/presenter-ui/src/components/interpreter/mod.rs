//! Interpreter display areas (#852 spec §8.2). S1b ships the šepkár tips
//! area; C3-9 the EN transcript column; C5a the pause and the "Čísla a mená"
//! strip (the SK rows wait for the Slovak suggestion, §22.10); #1042 the
//! places the guest named and the interpreter's own reader (the wall-driven
//! Bible area is gone: the interpreter does not see the wall); #852 the
//! tapped word's sentence in Slovak (`words`).
mod numbers_strip;
mod places;
mod reader;
mod tips;
mod transcript;
mod tv;
mod words;

pub use numbers_strip::NumbersStrip;
pub use places::{PlacesList, PlacesModel, TvPlaces};
pub use reader::PlaceReader;
pub use tips::{TipsArea, TipsModel};
pub use transcript::{TranscriptColumn, TranscriptModel};
pub use tv::TvLayout;
pub use words::{WordCard, WordsModel};
