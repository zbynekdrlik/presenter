//! The verse on the wall: what is shown, what was, what the microphones
//! suggest, and the commands that show and clear it.

use serde::{Deserialize, Deserializer, Serialize};

use presenter_core::bible::wall_tap::{TapAnswer, TapReport, WallState, WallTap};
use presenter_core::listen::ai_tips::{AiTipsSwitch, TranscriptionDemand};
use presenter_core::listen::detect::suggestions::SuggestionDto;
use presenter_core::{BibleBroadcast, BiblePresentationId, BibleSlideId, BibleSlideOutput};

crate::endpoints! {
    ReadBroadcast = Get "/bible/active" () => Option<BibleBroadcast>;
    ReadShownSlide = Get "/bible/active-slide" () => Option<BibleSlideOutput>;
    /// The server's time and the wall's newest change, for a page that orders
    /// its taps (#1009). Never from a cache: it says which server runs now.
    ReadWall = Get "/bible/wall" () => WallState;
    /// „Táto bohoslužba“: the verses shown today, the newest first.
    ReadShownToday = Get "/bible/shown-today" () => Vec<ShownVerse>;
    /// The verses heard from the microphones, the newest first.
    ReadSuggestions = Get "/bible/suggestions" () => Vec<SuggestionDto>;
    ReadTips = Get "/bible/suggestions/tips" () => TranscriptionDemand;
    SwitchTips = Put "/bible/suggestions/tips" (ask: AiTipsSwitch) => TranscriptionDemand;
    /// A verse by its place; the server finds its text.
    ShowVerse = Post "/bible/trigger" (ask: VerseAsk) => BibleBroadcast;
    /// A slide exactly as it is sent.
    ShowSlide = Post "/bible/trigger-slide" (ask: SlideAsk) => ShownSlide;
    /// A slide of a prepared presentation.
    ShowPreparedSlide = Post "/bible/presentations/{id}/slides/{slide_id}/trigger" (at: (BiblePresentationId, BibleSlideId), ask: TapAsk) => ShownPrepared;
    /// Only a tap is answered.
    ClearWall = Post "/bible/clear" (ask: TapAsk) => Option<TapAnswer>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownVerse {
    /// `Hebrejom 11:1`, in the words of the translation it was shown in.
    pub label: String,
    pub book: String,
    pub book_code: String,
    pub book_number: u16,
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
    pub translation_code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerseAsk {
    pub translation: String,
    pub book: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_number: Option<u16>,
    pub chapter: u16,
    pub verse_start: u16,
    /// None = the one verse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    /// Shown instead of the Bible's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideAsk {
    pub main_text: String,
    /// `Ján 3:16 (SEB)`.
    pub main_reference: String,
    #[serde(default)]
    pub secondary_text: String,
    #[serde(default)]
    pub secondary_reference: String,
    // Where the verse is, for the pages that go on from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_number: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_start: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    /// `console` from the verse console (#850 B2a); only that value counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `touch` / `desktop`, for the show log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownSlide {
    pub success: bool,
    pub output: BibleSlideOutput,
}

/// The tablet orders its commands (#1009); without a `tap` it is an ordinary one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TapAsk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tap: Option<WallTap>,
    /// How the tap before this one went.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "a_report"
    )]
    pub previous_tap: Option<TapReport>,
}

/// A measurement that cannot be read is only left out, it never costs the verse.
fn a_report<'de, D: Deserializer<'de>>(sent: D) -> Result<Option<TapReport>, D::Error> {
    let sent = serde_json::Value::deserialize(sent)?;
    Ok(serde_json::from_value(sent).ok())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShownPrepared {
    Tapped(TapAnswer),
    Shown(ShownSlide),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_wrong_measurement_does_not_cost_the_verse() {
        let sent =
            json!({ "tap": { "pageId": "page-one", "seq": 2 }, "previousTap": { "seq": "x" } });
        let ask: TapAsk = serde_json::from_value(sent).unwrap();
        assert_eq!(ask.tap.map(|tap| tap.seq), Some(2));
        assert_eq!(ask.previous_tap, None);
    }
}
