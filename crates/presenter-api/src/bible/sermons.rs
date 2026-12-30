//! The sermons a preacher prepares on the study page (#851). Every write names
//! the revision the page read and answers the whole sermon; a page that has
//! not seen the newest one is refused (409).

use chrono::{DateTime, NaiveDate, Utc};
use presenter_core::bible::running_text::Side;
use presenter_core::{BiblePresentationId, BibleSlideId};
use serde::{Deserialize, Deserializer, Serialize};

crate::endpoints! {
    ListSermons = Get "/bible/sermons" () => Sermons;
    AddSermon = Post "/bible/sermons" (ask: NewSermon) => Sermon;
    /// Those of the server's today.
    ReadTodaysSermons = Get "/bible/sermons/today" () => Vec<Sermon>;
    ReadSermon = Get "/bible/sermons/{id}" (at: BiblePresentationId) => Sermon;
    EditSermon = Patch "/bible/sermons/{id}" (at: BiblePresentationId, ask: SermonEdit) => Sermon;
    DeleteSermon = Delete "/bible/sermons/{id}" (at: BiblePresentationId);
    /// The whole text of the sermon (`presenter_core::bible::sermon::Document`).
    WriteSermon = Put "/bible/sermons/{id}/text" (at: BiblePresentationId, ask: SermonText) => Sermon;
    /// Another passage at the end of the text.
    AddPassage = Post "/bible/sermons/{id}/passages" (at: BiblePresentationId, ask: NewPassage) => Sermon;
    /// What only the Bible knows about a place of the text; the number is its
    /// index in `Sermon::places`.
    ChangePlace = Post "/bible/sermons/{id}/places/{place}" (at: (BiblePresentationId, usize), ask: PlaceEdit) => Sermon;
    /// Make the slides again, by the preferences of now.
    RemakeSlides = Post "/bible/sermons/{id}/regenerate" (at: BiblePresentationId, ask: Seen) => Sermon;
    /// Who is reading: the e-mail of the login, `null` in the church's network.
    ReadIdentity = Get "/bible/study/identity" () => Identity;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sermons {
    /// By the server's clock, never the phone's.
    pub today: NaiveDate,
    pub default_service_date: NaiveDate,
    pub sermons: Vec<SermonRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonRow {
    pub id: BiblePresentationId,
    pub title: String,
    pub service_date: NaiveDate,
    pub author_email: Option<String>,
    pub place_count: usize,
    pub slide_count: usize,
    pub updated_at: DateTime<Utc>,
    pub revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sermon {
    pub id: BiblePresentationId,
    pub title: String,
    pub service_date: NaiveDate,
    pub author_email: Option<String>,
    pub default_translation: String,
    /// The second language under every slide; None = none (#937).
    pub secondary_translation: Option<String>,
    pub revision: i64,
    pub text: String,
    /// The places of the text, in the order of their lines.
    pub places: Vec<SermonPlace>,
    pub slides: Vec<SermonSlide>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub secondary_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonPlace {
    /// `Hebrejom 11:1a (SEB)`, the verses its words show.
    pub label: String,
    /// `slk-seb`; None = it cannot be read here (not installed, the NLT).
    pub translation: Option<String>,
    pub book_code: String,
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
    /// The verses beside the place it may grow by.
    pub verse_before: Option<u16>,
    pub verse_after: Option<u16>,
    /// The words are the Bible's own, uncut.
    pub bible_text: bool,
}

/// A stored slide, as the wall would get it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonSlide {
    pub id: BibleSlideId,
    /// Index in `Sermon::places`; None = the preacher's own words, or an empty
    /// slide.
    pub place: Option<usize>,
    pub main_text: String,
    pub main_reference: String,
    pub secondary_text: String,
    pub secondary_reference: String,
}

/// None = the server's defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSermon {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_date: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_translation: Option<String>,
    /// None = no second language (#937).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_translation: Option<String>,
}

/// The revision the page has seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub expected_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonEdit {
    pub expected_revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_date: Option<NaiveDate>,
    /// Left out = as it is, `null` = no second language.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "null_is_a_value"
    )]
    pub secondary_translation: Option<Option<String>>,
}

fn null_is_a_value<'de, D: Deserializer<'de>>(sent: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(sent).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonText {
    pub expected_revision: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPassage {
    pub expected_revision: i64,
    #[serde(flatten)]
    pub passage: SermonPassage,
}

/// Verses of one chapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SermonPassage {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
    /// The preacher's own text of the verses, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceEdit {
    pub expected_revision: i64,
    pub change: PlaceChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceChange {
    /// The verse right beside it.
    OneMoreVerse(Side),
    /// The Bible's own words instead of the preacher's; None = in the
    /// translation it is in.
    BibleText { translation: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub email: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_second_language_is_not_the_same_as_leaving_it_out() {
        let none = SermonEdit {
            expected_revision: 1,
            title: None,
            service_date: None,
            secondary_translation: Some(None),
        };
        let sent = json!({ "expectedRevision": 1, "secondaryTranslation": null });
        assert_eq!(serde_json::to_value(&none).unwrap(), sent);
        assert_eq!(serde_json::from_value::<SermonEdit>(sent).unwrap(), none);
        let left_out: SermonEdit =
            serde_json::from_value(json!({ "expectedRevision": 1 })).unwrap();
        assert_eq!(left_out.secondary_translation, None);
    }
}
