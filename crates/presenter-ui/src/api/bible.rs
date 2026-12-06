use super::limited::get_json_within;
use super::{get_json, post_json, post_json_detail, post_json_refusal, post_no_content, ApiError};
use crate::state::wall_tap::TapAction;
use presenter_core::bible::wall_tap::{TapReport, WallState, WallTap};
use presenter_core::bible::SearchOrder;
use presenter_core::{
    BibleBroadcast, BiblePreferences, BiblePreferencesDraft, BibleSlideOutput, BibleTranslation,
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Translations
// ---------------------------------------------------------------------------

/// Fetch available Bible translations.
pub async fn list_translations() -> Result<Vec<BibleTranslation>, ApiError> {
    get_json("/bible/translations").await
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

/// Fetch Bible preferences.
pub async fn get_preferences() -> Result<BiblePreferences, ApiError> {
    get_json("/bible/preferences").await
}

/// Update Bible preferences.
pub async fn update_preferences(draft: &BiblePreferencesDraft) -> Result<(), ApiError> {
    super::put_no_content("/bible/preferences", draft).await
}

// ---------------------------------------------------------------------------
// Books
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleBookDto {
    pub book: String,
    pub code: String,
    pub number: u16,
    pub chapters: Vec<BibleChapterDto>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleChapterDto {
    pub number: u16,
    pub verse_count: u16,
}

/// List books for a given translation.
pub async fn list_books(translation: &str) -> Result<Vec<BibleBookDto>, ApiError> {
    get_json(&format!(
        "/bible/books?translation={}",
        urlencoding::encode(translation)
    ))
    .await
}

/// Preferences and, when the server could read them, the books of
/// `books_translation` (#850 S8).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStart {
    pub preferences: BiblePreferences,
    pub books_translation: Option<String>,
    pub books: Option<Vec<BibleBookDto>>,
}

/// The first read of a console: `translation` is this browser's own choice.
pub async fn console_start(translation: Option<&str>) -> Result<ConsoleStart, ApiError> {
    let url = match translation {
        Some(code) => format!(
            "/bible/console-start?translation={}",
            urlencoding::encode(code)
        ),
        None => "/bible/console-start".to_string(),
    };
    get_json(&url).await
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSearchHit {
    pub reference: BibleSearchReference,
    pub translation: BibleTranslation,
    pub text: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSearchReference {
    pub book: String,
    #[serde(default)]
    pub book_code: Option<String>,
    #[serde(default)]
    pub book_number: Option<u16>,
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
}

impl BibleSearchReference {
    pub fn to_human_readable(&self) -> String {
        if self.verse_start == self.verse_end {
            format!("{} {}:{}", self.book, self.chapter, self.verse_start)
        } else {
            format!(
                "{} {}:{}-{}",
                self.book, self.chapter, self.verse_start, self.verse_end
            )
        }
    }
}

/// Search Bible text. Server endpoint:
/// GET /bible/search?query=&translation=&limit=&scope=&order=
/// `SearchOrder::Relevance` (the console) names no order; Study asks for the
/// Bible's order (#983).
pub async fn search(
    query: &str,
    translation: &str,
    (limit, scope): (Option<u32>, Option<&str>),
    order: SearchOrder,
) -> Result<Vec<BibleSearchHit>, ApiError> {
    get_json(&search_path(query, translation, (limit, scope), order)).await
}

fn search_path(
    query: &str,
    translation: &str,
    (limit, scope): (Option<u32>, Option<&str>),
    order: SearchOrder,
) -> String {
    let limit_param = limit.map(|l| format!("&limit={l}")).unwrap_or_default();
    let scope_param = scope
        .map(|s| format!("&scope={}", urlencoding::encode(s)))
        .unwrap_or_default();
    let order_param = match order {
        SearchOrder::Relevance => String::new(),
        SearchOrder::Bible => format!("&order={}", order.as_param()),
    };
    format!(
        "/bible/search?query={}&translation={}{limit_param}{scope_param}{order_param}",
        urlencoding::encode(query),
        urlencoding::encode(translation),
    )
}

// ---------------------------------------------------------------------------
// Active broadcast
// ---------------------------------------------------------------------------

/// Get the current Bible broadcast state. Server endpoint: GET /bible/active
pub async fn get_broadcast() -> Result<Option<BibleBroadcast>, ApiError> {
    get_json("/bible/active").await
}

/// [`get_broadcast`] with a time limit (#1009: the tablet's resync).
pub async fn get_broadcast_within(limit_ms: u32) -> Result<Option<BibleBroadcast>, ApiError> {
    get_json_within("/bible/active", limit_ms).await
}

pub async fn get_active_slide_output() -> Result<Option<BibleSlideOutput>, ApiError> {
    get_json("/bible/active-slide").await
}

/// A verse shown on the wall today ("Táto bohoslužba", #850 B2d).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownVerse {
    pub label: String,
    pub book: String,
    pub book_code: String,
    pub book_number: u16,
    pub chapter: u16,
    pub verse_start: u16,
    pub verse_end: u16,
    pub translation_code: String,
}

/// Today's shown verses, newest first. Server endpoint: GET /bible/shown-today
pub async fn shown_today() -> Result<Vec<ShownVerse>, ApiError> {
    get_json("/bible/shown-today").await
}

/// #852 C4: the verse suggestions heard from the mics, newest first.
/// Server endpoint: GET /bible/suggestions
pub async fn suggestions(
) -> Result<Vec<presenter_core::listen::detect::suggestions::SuggestionDto>, ApiError> {
    get_json("/bible/suggestions").await
}

/// #1043: who needs the transcript (the AI-tips switches, the interpreter
/// screens). Server endpoint: GET /bible/suggestions/tips
pub async fn ai_tips() -> Result<presenter_core::listen::ai_tips::TranscriptionDemand, ApiError> {
    get_json("/bible/suggestions/tips").await
}

/// #1043: switch this operator's AI tips (422 = the Slovak rule).
/// Server endpoint: PUT /bible/suggestions/tips
pub async fn set_ai_tips(
    switch: &presenter_core::listen::ai_tips::AiTipsSwitch,
) -> Result<presenter_core::listen::ai_tips::TranscriptionDemand, ApiError> {
    super::put_json_refusal("/bible/suggestions/tips", switch).await
}

/// The wall's newest change (#1009). Server endpoint: GET /bible/wall
pub async fn get_wall(limit_ms: u32) -> Result<WallState, ApiError> {
    get_json_within("/bible/wall", limit_ms).await
}

/// Where a tap is sent: the prepared slide's trigger, or Clear.
pub fn tap_path(action: &TapAction) -> String {
    match action {
        TapAction::Show {
            presentation_id,
            slide_id,
        } => format!("/bible/presentations/{presentation_id}/slides/{slide_id}/trigger"),
        TapAction::Clear => "/bible/clear".to_string(),
    }
}

/// The body of a tap's request.
pub fn tap_body(tap: &WallTap, previous: Option<&TapReport>) -> serde_json::Result<String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct TapBody<'a> {
        tap: &'a WallTap,
        #[serde(skip_serializing_if = "Option::is_none")]
        previous_tap: Option<&'a TapReport>,
    }
    serde_json::to_string(&TapBody {
        tap,
        previous_tap: previous,
    })
}

/// Clear the current Bible broadcast. Server endpoint: POST /bible/clear
pub async fn clear_broadcast() -> Result<(), ApiError> {
    post_no_content("/bible/clear", &serde_json::json!({})).await
}

// ---------------------------------------------------------------------------
// Trigger (structured reference)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRequest {
    pub translation: String,
    pub book: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_number: Option<u16>,
    pub chapter: u16,
    pub verse_start: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_text: Option<String>,
}

/// Trigger a Bible broadcast (structured reference). Server: POST /bible/trigger
pub async fn trigger(req: &TriggerRequest) -> Result<BibleBroadcast, ApiError> {
    post_json("/bible/trigger", req).await
}

// ---------------------------------------------------------------------------
// Trigger slide (single-source-of-truth)
// ---------------------------------------------------------------------------

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSlideRequest {
    pub main_text: String,
    pub main_reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_number: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verse_start: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    /// #850 B2a: `console` from the verse console (the show log's source).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `touch` / `desktop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSlideResponse {
    pub success: bool,
    pub output: BibleSlideOutput,
}

/// Trigger a slide via single-source-of-truth. Server: POST /bible/trigger-slide
pub async fn trigger_slide(req: &TriggerSlideRequest) -> Result<TriggerSlideResponse, ApiError> {
    post_json("/bible/trigger-slide", req).await
}

/// Trigger a specific slide from a presentation by ID.
/// Server: POST /bible/presentations/{id}/slides/{slide_id}/trigger
pub async fn trigger_presentation_slide(
    presentation_id: &str,
    slide_id: &str,
) -> Result<TriggerSlideResponse, ApiError> {
    let url = format!(
        "/bible/presentations/{}/slides/{}/trigger",
        presentation_id, slide_id
    );
    post_json(&url, &serde_json::json!({})).await
}

// ---------------------------------------------------------------------------
// Resolve (generate slides from reference)
// ---------------------------------------------------------------------------

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResolveRequest {
    pub main_translation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_translation: Option<String>,
    pub book: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    pub chapter: u16,
    pub verse_start: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_limit: Option<u32>,
    /// #850 B2a: the console's typed text (the server's lookup line).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// `touch` / `desktop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveResponse {
    pub main_translation: BibleTranslation,
    pub secondary_translation: Option<BibleTranslation>,
    pub slides: Vec<BibleSlideDto>,
    /// #826: set when the secondary translation was unreachable (the NLT
    /// API) — the slides carry the main text only.
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSlideDto {
    pub id: String,
    pub order: u32,
    pub bible_main: String,
    pub bible_translation: String,
    pub metadata: Option<BibleSlideMetadataDto>,
    pub bible_main_reference: String,
    pub bible_translation_reference: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSlideMetadataDto {
    pub bible: Option<BibleSlideMetaBible>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSlideMetaBible {
    pub translation_code: Option<String>,
    pub book: Option<String>,
    pub book_code: Option<String>,
    pub book_number: Option<u16>,
    pub chapter: Option<u16>,
    /// Flat verse range (used by trigger-slide API responses)
    pub verse_start: Option<u16>,
    pub verse_end: Option<u16>,
    /// Structured verse ranges (used by resolve/presentation detail responses)
    #[serde(default)]
    pub verses: Vec<BibleSlideVerseRefDto>,
    pub main_reference_label: Option<String>,
    pub translation_reference_label: Option<String>,
}

impl BibleSlideMetaBible {
    /// Get the effective verse start, preferring `verses` array over flat fields.
    pub fn effective_verse_start(&self) -> Option<u16> {
        self.verses.first().map(|v| v.start).or(self.verse_start)
    }

    /// Get the effective verse end, preferring `verses` array over flat fields.
    pub fn effective_verse_end(&self) -> Option<u16> {
        self.verses.last().map(|v| v.end).or(self.verse_end)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSlideVerseRefDto {
    pub start: u16,
    pub end: u16,
}

/// Generate slides from a Bible reference. Server: POST /bible/resolve
///
/// A failure carries the server's message (e.g. #826 "NLT nedostupné — …" when
/// the NLT API is unreachable) so the load-passage toast says WHY, not just
/// "Bad Gateway".
pub async fn resolve_slides(req: &ResolveRequest) -> Result<ResolveResponse, ApiError> {
    post_json_detail("/bible/resolve", req).await
}

// ---------------------------------------------------------------------------
// Presentations
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BiblePresentationSummary {
    pub id: String,
    pub name: String,
    pub slide_count: usize,
    /// Set on a sermon (#851): its service date.
    #[serde(default)]
    pub sermon_date: Option<chrono::NaiveDate>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BiblePresentationDetail {
    pub id: String,
    pub name: String,
    pub slides: Vec<BibleSlideDto>,
}

/// List Bible presentations. Server: GET /bible/presentations
pub async fn list_presentations() -> Result<Vec<BiblePresentationSummary>, ApiError> {
    get_json("/bible/presentations").await
}

/// [`list_presentations`] with a time limit (#1009: the tablet's poll).
pub async fn list_presentations_within(
    limit_ms: u32,
) -> Result<Vec<BiblePresentationSummary>, ApiError> {
    get_json_within("/bible/presentations", limit_ms).await
}

/// The archived presentations, most recently archived first (#874).
/// Server: GET /bible/presentations?archived=true
pub async fn list_archived_presentations() -> Result<Vec<BiblePresentationSummary>, ApiError> {
    get_json("/bible/presentations?archived=true").await
}

/// Put the active list into this order; `ids` = every active presentation
/// once (else 409). Server: PUT /bible/presentations/order
pub async fn reorder_presentations(ids: &[String]) -> Result<(), ApiError> {
    super::put_no_content(
        "/bible/presentations/order",
        &serde_json::json!({ "ids": ids }),
    )
    .await
}

/// Server: POST /bible/presentations/{id}/archive
pub async fn archive_presentation(id: &str) -> Result<(), ApiError> {
    super::post_no_content(
        &format!("/bible/presentations/{id}/archive"),
        &serde_json::json!({}),
    )
    .await
}

/// Server: POST /bible/presentations/{id}/restore
pub async fn restore_presentation(id: &str) -> Result<(), ApiError> {
    super::post_no_content(
        &format!("/bible/presentations/{id}/restore"),
        &serde_json::json!({}),
    )
    .await
}

/// One presentation's result of a re-pack (#1039).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepackedPresentationDto {
    pub name: String,
    pub slides_before: usize,
    pub slides_after: usize,
    pub changed: bool,
}

/// The result of `POST /bible/presentations/repack` (#1039).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepackReportDto {
    pub character_limit: u32,
    pub presentations: Vec<RepackedPresentationDto>,
}

/// Re-pack every active plain presentation to `character_limit` (#1039;
/// archived ones and sermons are skipped). Server: POST /bible/presentations/repack
pub async fn repack_presentations(character_limit: u32) -> Result<RepackReportDto, ApiError> {
    post_json_detail(
        "/bible/presentations/repack",
        &serde_json::json!({ "characterLimit": character_limit }),
    )
    .await
}

/// Create a new Bible presentation. Server: POST /bible/presentations
pub async fn create_presentation(name: &str) -> Result<BiblePresentationDetail, ApiError> {
    post_json("/bible/presentations", &serde_json::json!({ "name": name })).await
}

/// Get a Bible presentation by ID. Server: GET /bible/presentations/{id}
pub async fn get_presentation(id: &str) -> Result<BiblePresentationDetail, ApiError> {
    get_json(&format!("/bible/presentations/{id}")).await
}

/// [`get_presentation`] with a time limit (#1009: the tablet's poll).
pub async fn get_presentation_within(
    id: &str,
    limit_ms: u32,
) -> Result<BiblePresentationDetail, ApiError> {
    get_json_within(&format!("/bible/presentations/{id}"), limit_ms).await
}

/// Rename a Bible presentation. Server: PATCH /bible/presentations/{id}
pub async fn rename_presentation(id: &str, name: &str) -> Result<(), ApiError> {
    super::patch_no_content(
        &format!("/bible/presentations/{id}"),
        &serde_json::json!({ "name": name }),
    )
    .await
}

/// Delete a Bible presentation. Server: DELETE /bible/presentations/{id}
pub async fn delete_presentation(id: &str) -> Result<(), ApiError> {
    super::delete(&format!("/bible/presentations/{id}")).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendSlidesRequest {
    pub slides: Vec<AppendSlideInput>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendSlideInput {
    pub bible_main: String,
    pub bible_translation: String,
    #[serde(default)]
    pub bible_main_reference: String,
    #[serde(default)]
    pub bible_translation_reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<BibleSlideMetadataDto>,
}

/// Append slides to a Bible presentation. Server: POST /bible/presentations/{id}/append
/// A sermon takes them as items; its refusal keeps the server's Slovak reason
/// (`ApiError::Refused`, #917).
pub async fn append_presentation_slides(
    id: &str,
    slides: &[AppendSlideInput],
) -> Result<BiblePresentationDetail, ApiError> {
    post_json_refusal(
        &format!("/bible/presentations/{id}/append"),
        &AppendSlidesRequest {
            slides: slides.to_vec(),
        },
    )
    .await
}

/// Update a Bible slide's text and reference labels.
/// Server: PATCH /bible/presentations/{id}/slides/{slide_id}
pub async fn update_bible_slide(
    presentation_id: &str,
    slide_id: &str,
    bible_main: &str,
    bible_translation: &str,
    bible_main_reference: &str,
    bible_translation_reference: &str,
) -> Result<BibleSlideDto, ApiError> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct UpdateBibleSlideRequest {
        bible_main: String,
        bible_translation: String,
        bible_main_reference: String,
        bible_translation_reference: String,
    }

    super::patch_json(
        &format!("/bible/presentations/{presentation_id}/slides/{slide_id}"),
        &UpdateBibleSlideRequest {
            bible_main: bible_main.to_string(),
            bible_translation: bible_translation.to_string(),
            bible_main_reference: bible_main_reference.to_string(),
            bible_translation_reference: bible_translation_reference.to_string(),
        },
    )
    .await
}

/// Delete a slide from a Bible presentation.
/// Server: DELETE /bible/presentations/{id}/slides/{slide_id}
pub async fn delete_presentation_slide(
    presentation_id: &str,
    slide_id: &str,
) -> Result<(), ApiError> {
    let _detail: BiblePresentationDetail = super::delete_json(&format!(
        "/bible/presentations/{presentation_id}/slides/{slide_id}"
    ))
    .await?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReorderSlidesRequest {
    slide_ids: Vec<String>,
}

/// Reorder slides in a Bible presentation.
/// Server: POST /bible/presentations/{id}/slides/reorder
pub async fn reorder_presentation_slides(
    presentation_id: &str,
    slide_ids: Vec<String>,
) -> Result<(), ApiError> {
    let _detail: BiblePresentationDetail = super::post_json(
        &format!("/bible/presentations/{presentation_id}/slides/reorder"),
        &ReorderSlidesRequest { slide_ids },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{search_path, SearchOrder};

    #[test]
    fn a_search_names_its_scope_only_when_it_has_one() {
        assert_eq!(
            search_path(
                "viera",
                "slk-seb",
                (Some(100), Some("HEB")),
                SearchOrder::Relevance
            ),
            "/bible/search?query=viera&translation=slk-seb&limit=100&scope=HEB"
        );
        assert_eq!(
            search_path("viera", "slk-seb", (Some(20), None), SearchOrder::Relevance),
            "/bible/search?query=viera&translation=slk-seb&limit=20"
        );
    }

    #[test]
    fn a_study_search_asks_for_the_bible_order() {
        assert_eq!(
            search_path("moc", "slk-seb", (Some(1000), None), SearchOrder::Bible),
            "/bible/search?query=moc&translation=slk-seb&limit=1000&order=bible"
        );
    }
}
