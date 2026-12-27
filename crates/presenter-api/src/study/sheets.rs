//! What a tapped place, person or thing opens.

use presenter_core::bible::people::{Family, PersonYears, Sex};
use presenter_core::bible::places::{PlaceFact, PlacePhoto, PlaceVerse};
use presenter_core::bible::things::ThingKind;
use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// A place: where it lies, its photos and its verses (#1048).
    ReadPlace = Get "/bible/study/places/{id}" (at: String, ask: Reader) => Place;
    /// A person: who it is, the years, the family tree and the verses (#1102).
    ReadPerson = Get "/bible/study/people/{id}" (at: String, ask: Reader) => Person;
    /// A plant, a metal, an animal … and its verses (#1129).
    ReadThing = Get "/bible/study/things/{id}" (at: String, ask: Reader) => Thing;
}

/// Who asks: the verses come numbered as this translation numbers them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reader {
    /// None = the KJV's numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

impl Reader {
    #[must_use]
    pub fn of(translation: &str) -> Self {
        Self {
            translation: Some(translation.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub id: String,
    pub name: String,
    pub english: String,
    pub kind: String,
    pub facts: Vec<PlaceFact>,
    /// `[longitude, latitude]`; none = no location known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lonlat: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sure: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<String>,
    pub photos: Vec<PlacePhoto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikidata: Option<String>,
    pub verses: Vec<PlaceVerse>,
    /// Whom the sheet credits.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub name: String,
    pub english: String,
    pub sex: Sex,
    pub other_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tribe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub years: Option<PersonYears>,
    pub family: Family,
    pub verses: Vec<PlaceVerse>,
    /// Whom the sheet credits.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thing {
    pub id: String,
    pub name: String,
    pub english: String,
    pub kind: ThingKind,
    /// „kov“, „zviera“.
    pub kind_label: String,
    /// Other words of the Slovak Bibles for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    pub verses: Vec<PlaceVerse>,
}
