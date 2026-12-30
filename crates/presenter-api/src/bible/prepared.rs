//! The prepared presentations with verses, also the slides of a sermon.

use serde::{Deserialize, Serialize};

use chrono::NaiveDate;
use presenter_core::slide::SlideMetadata;
use presenter_core::{BiblePresentationId, BibleSlideId};

use super::console::BibleSlide;

crate::endpoints! {
    ListPrepared = Get "/bible/presentations" (ask: ListAsk) => Vec<PreparedRow>;
    AddPrepared = Post "/bible/presentations" (ask: Name) => Prepared;
    ReadPrepared = Get "/bible/presentations/{id}" (at: BiblePresentationId) => Prepared;
    RenamePrepared = Patch "/bible/presentations/{id}" (at: BiblePresentationId, ask: Name);
    DeletePrepared = Delete "/bible/presentations/{id}" (at: BiblePresentationId);
    /// Every presentation that is not archived, once; another set is a stale view (409).
    OrderPrepared = Put "/bible/presentations/order" (ask: Order);
    ArchivePrepared = Post "/bible/presentations/{id}/archive" (at: BiblePresentationId);
    RestorePrepared = Post "/bible/presentations/{id}/restore" (at: BiblePresentationId);
    /// Divide the text of all of them again (#1039); archived ones and sermons
    /// stay as they are.
    RepackPrepared = Post "/bible/presentations/repack" (ask: RepackAsk) => Repacked;
    /// A sermon takes them into its text (#1150).
    AppendSlides = Post "/bible/presentations/{id}/append" (at: BiblePresentationId, ask: NewSlides) => Prepared;
    OrderSlides = Post "/bible/presentations/{id}/slides/reorder" (at: BiblePresentationId, ask: SlideOrder) => Prepared;
    /// Of a sermon's slide only the main text: the rest is computed.
    EditSlide = Patch "/bible/presentations/{id}/slides/{slide_id}" (at: (BiblePresentationId, BibleSlideId), ask: SlideText) => BibleSlide;
    DeleteSlide = Delete "/bible/presentations/{id}/slides/{slide_id}" (at: (BiblePresentationId, BibleSlideId)) => Prepared;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListAsk {
    /// The archive (#874) instead of the active ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedRow {
    pub id: BiblePresentationId,
    pub name: String,
    pub slide_count: usize,
    /// The service of a sermon (#851).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sermon_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    pub id: BiblePresentationId,
    pub name: String,
    pub slides: Vec<BibleSlide>,
    /// The service of a sermon (#851).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sermon_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub ids: Vec<BiblePresentationId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepackAsk {
    /// None = the one of the preferences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_limit: Option<u32>,
}

/// The limit used and every presentation looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repacked {
    pub character_limit: u32,
    pub presentations: Vec<RepackedPresentation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepackedPresentation {
    pub id: BiblePresentationId,
    pub name: String,
    #[serde(default)]
    pub slides_before: usize,
    #[serde(default)]
    pub slides_after: usize,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSlides {
    pub slides: Vec<NewSlide>,
    /// None = at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<BibleSlideId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSlide {
    #[serde(flatten)]
    pub text: SlideText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<SlideMetadata>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideText {
    pub bible_main: String,
    pub bible_translation: String,
    #[serde(default)]
    pub bible_main_reference: String,
    #[serde(default)]
    pub bible_translation_reference: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideOrder {
    pub slide_ids: Vec<BibleSlideId>,
}
