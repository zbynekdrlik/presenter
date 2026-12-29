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

use leptos::html::Section;
use leptos::prelude::*;

/// On a phone the side column scrolls: what he has just opened comes to its
/// top once it is drawn. Elsewhere it is in sight already and nothing moves.
fn show(part: NodeRef<Section>) {
    request_animation_frame(move || {
        if let Some(part) = part.try_get_untracked().flatten() {
            part.scroll_into_view();
        }
    });
}
