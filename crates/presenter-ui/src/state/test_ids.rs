//! Ids for tests, by name: the same name is the same id.

use presenter_core::{BiblePresentationId, BibleSlideId, PresentationId, SlideId};
use uuid::Uuid;

/// The name's letters are the id's bytes, so a failed test shows them too.
pub fn uuid(name: &str) -> Uuid {
    let mut bytes = [0; 16];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    Uuid::from_bytes(bytes)
}

pub fn slide(name: &str) -> BibleSlideId {
    BibleSlideId::from_uuid(uuid(name))
}

pub fn presentation(name: &str) -> BiblePresentationId {
    BiblePresentationId::from_uuid(uuid(name))
}

pub fn song(name: &str) -> PresentationId {
    PresentationId::from_uuid(uuid(name))
}

pub fn song_slide(name: &str) -> SlideId {
    SlideId::from_uuid(uuid(name))
}

/// The name [`slide`] made the id of.
pub fn slide_name(id: BibleSlideId) -> String {
    let bytes = id.into_uuid().into_bytes();
    let letters = bytes.into_iter().take_while(|byte| *byte != 0);
    letters.map(char::from).collect()
}
