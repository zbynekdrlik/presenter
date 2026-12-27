//! The slides of a song. A change of their number or order answers with all of
//! them, as they are after it.

use std::collections::HashMap;

use presenter_core::slide::SlideMetadata;
use presenter_core::{PresentationId, Slide, SlideId};
use serde::{Deserialize, Serialize};

/// A slide of a song.
pub type Place = (PresentationId, SlideId);

crate::endpoints! {
    AddSlide = Post "/presentations/{presentation_id}/slides" (at: PresentationId, ask: Position) => Vec<Slide>;
    EditSlide = Patch "/presentations/{presentation_id}/slides/{slide_id}" (at: Place, ask: SlideTexts) => Slide;
    DuplicateSlide = Post "/presentations/{presentation_id}/slides/{slide_id}/duplicate" (at: Place) => Vec<Slide>;
    DeleteSlide = Delete "/presentations/{presentation_id}/slides/{slide_id}" (at: Place) => Vec<Slide>;
    OrderSlides = Post "/presentations/{presentation_id}/slides/reorder" (at: PresentationId, ask: SlideOrder) => Vec<Slide>;
    /// Copies of the slides, together, in one place (#554). A copied slide that
    /// is gone is a 422, a place that is gone a 409: the page reads the song again.
    PasteSlides = Post "/presentations/{presentation_id}/slides/paste" (at: PresentationId, ask: Paste) => Vec<Slide>;
    /// The stage layout a slide switches to (#515).
    SetSlideLayout = Put "/presentations/{presentation_id}/slides/{slide_id}/stage-layout" (at: Place, ask: SlideLayout);
    /// Only the slides that have one.
    ReadSlideLayouts = Get "/presentations/{presentation_id}/slide-stage-layouts" (at: PresentationId) => HashMap<SlideId, String>;
    /// The colour of every group of slides, by its name.
    ReadGroupColors = Get "/group-colors" () => HashMap<String, String>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// None = at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlideTexts {
    pub main: String,
    pub translation: String,
    pub stage: String,
    /// None or empty = it has no group of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// None = as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<SlideMetadata>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideOrder {
    pub slide_ids: Vec<SlideId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Paste {
    pub slide_ids: Vec<SlideId>,
    /// They go before this slide; None = at the end. Never a number: another
    /// page may have moved the slides meanwhile (#558).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_slide_id: Option<SlideId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideLayout {
    /// None = the slide leaves the layout as it is.
    #[serde(default)]
    pub layout_code: Option<String>,
}
