//! What an article, its photos and their captions are about.

use std::fmt;

use presenter_core::bible::place_story::StoryKey;
use presenter_core::bible::places::{PlacePhoto, PlaceRecord};
use presenter_core::bible::things::ThingRecord;
use presenter_kit::Refusal;

use crate::tables;

/// By its id in the tables.
#[derive(Debug, Clone, Copy)]
pub enum About<'a> {
    Place(&'a str),
    /// A plant, a metal, an animal … (#1129).
    Thing(&'a str),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Subject {
    Place(&'static PlaceRecord),
    Thing(&'static ThingRecord),
}

/// `a0a52ec` / `thing:cedar`, for the paid call's row and the log.
impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Place(place) => f.write_str(&place.id),
            Self::Thing(_) => f.write_str(&self.article().as_text()),
        }
    }
}

impl Subject {
    pub(super) fn of(about: About<'_>) -> Result<Self, Refusal> {
        Ok(match about {
            About::Place(id) => Self::Place(tables::place(id)?),
            About::Thing(id) => Self::Thing(tables::thing(id)?),
        })
    }

    /// Its article's key.
    pub(super) fn article(self) -> StoryKey {
        match self {
            Self::Place(place) => StoryKey::Article {
                place_id: place.id.clone(),
            },
            Self::Thing(thing) => StoryKey::Thing {
                thing_id: thing.id.clone(),
            },
        }
    }

    /// Slovak and English.
    pub(super) fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Place(place) => (&place.name, &place.english),
            Self::Thing(thing) => (&thing.name, &thing.english),
        }
    }

    /// The photos of our own table.
    pub(super) fn photos(self) -> &'static [PlacePhoto] {
        match self {
            Self::Place(place) => &place.photos,
            Self::Thing(_) => &[],
        }
    }
}
