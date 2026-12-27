//! What the wall shows of the Bible.

use super::bible_labels::{legacy_slide_output, TriggerSecondary};
use super::bible_show_log::{log_bible_show, BibleShowOrigin};
use super::AppState;
use crate::live::LiveEvent;
use crate::resolume::BibleUpdate;
use chrono::Utc;
use presenter_core::bible::wall_order::WallOrder;
use presenter_core::bible::wall_tap::{TapSource, WallState};
use presenter_core::{BibleBroadcast, BibleReference, BibleSlideOutput};
use presenter_persistence::RepositoryError;

pub(crate) mod wall_tap;

/// What a wall change does.
enum WallChange {
    Show {
        output: BibleSlideOutput,
        broadcast: Box<BibleBroadcast>,
        origin: BibleShowOrigin,
    },
    Clear,
}

/// Optional text overrides for triggered Bible slides (when the user edits text in the UI).
#[derive(Debug, Default)]
pub struct BibleTriggerOverrides {
    pub main_text: Option<String>,
    pub translation_text: Option<String>,
}

/// Returns a safe placeholder BibleReference for legacy broadcast fallback.
/// The hardcoded values (empty book, chapter=1, verses 1-1) are guaranteed valid.
fn placeholder_bible_reference() -> BibleReference {
    // These values always satisfy validation: chapter > 0, verse_start <= verse_end
    BibleReference::new("", 1, 1, 1).unwrap_or_else(|e| {
        // This branch should never execute with valid hardcoded values,
        // but we log and create a minimal reference just in case.
        tracing::error!(
            ?e,
            "placeholder_bible_reference: unexpected validation failure"
        );
        // Last resort: create reference with same values - if this fails too,
        // something is fundamentally broken in the validation logic
        // Direct construction bypasses validation — safe because values are hardcoded valid.
        BibleReference {
            book: "Genesis".to_string(),
            book_code: None,
            book_number: None,
            chapter: 1,
            verse_start: 1,
            verse_end: 1,
        }
    })
}

/// Optional reference metadata for the legacy broadcast (backwards compatibility)
#[derive(Debug, Default)]
pub struct BibleSlideReferenceMetadata {
    pub translation_code: Option<String>,
    pub book: Option<String>,
    pub book_code: Option<String>,
    pub book_number: Option<u16>,
    pub chapter: Option<u16>,
    pub verse_start: Option<u16>,
    pub verse_end: Option<u16>,
}

impl AppState {
    pub async fn active_bible_broadcast(&self) -> Option<BibleBroadcast> {
        self.bible.broadcast.read().await.clone()
    }

    /// The legacy reference trigger (`/bible/trigger`, Companion, the AI
    /// `trigger_bible_verse` tool): reads the passage and the secondary text,
    /// then shows them through the one wall path (#850 A2b) and returns the
    /// passage broadcast (the `/bible/trigger` + Companion contract).
    pub async fn trigger_bible_passage(
        &self,
        translation_code: &str,
        reference: &BibleReference,
        overrides: BibleTriggerOverrides,
        origin: BibleShowOrigin,
    ) -> anyhow::Result<BibleBroadcast> {
        let translation = self.scripture.translation(translation_code).await?;
        let passage = self
            .trigger_main_passage(&translation.code, reference, overrides.main_text)
            .await?;
        let secondary = self
            .trigger_secondary_text(reference, overrides.translation_text)
            .await?;

        let broadcast = BibleBroadcast::new(passage, Utc::now());
        let output = legacy_slide_output(&broadcast, &secondary);
        self.show_bible_on_wall(output, broadcast.clone(), &origin)
            .await;
        Ok(broadcast)
    }

    /// The main passage of a legacy trigger: the client's edited text, else
    /// the verse range as numbered paragraphs, else the exact passage row.
    async fn trigger_main_passage(
        &self,
        translation_code: &str,
        reference: &BibleReference,
        main_text: Option<String>,
    ) -> anyhow::Result<presenter_core::BiblePassage> {
        // Try to find a range of verses first (for multi-verse slides)
        let range = self.scripture.verses(translation_code, reference).await?;
        let found = match range.first() {
            Some(first) => first.clone(),
            // Fall back to exact match for single-verse passages
            None => {
                let exact = self
                    .scripture
                    .passage(translation_code, reference)
                    .await?
                    .ok_or(RepositoryError::NotFound("passage not found"))?;
                if main_text.is_none() {
                    return Ok(exact);
                }
                exact
            }
        };
        // The edited text from the client wins; otherwise combine the verses.
        // The range is the request's; the book is what the translation calls it,
        // never what was typed (`zid` shows as "Hebrejom").
        let text = main_text.unwrap_or_else(|| numbered_verse_text(&range));
        let shown = BibleReference {
            book: found.reference.book,
            ..reference.clone()
        };
        Ok(presenter_core::BiblePassage::new(
            shown,
            found.translation,
            text,
        ))
    }

    /// The secondary side of a legacy trigger: the client's edited text (under
    /// the saved secondary translation), else the saved secondary
    /// translation's verses — plus the book name that translation uses (#824).
    /// A secondary translation that cannot be read right now (e.g. the NLT API
    /// is down, #826) is logged and left out — the main passage still goes on
    /// air.
    async fn trigger_secondary_text(
        &self,
        reference: &BibleReference,
        translation_text: Option<String>,
    ) -> anyhow::Result<TriggerSecondary> {
        let prefs = self.scripture.preferences().await?;
        let Some(code) = prefs.secondary_translation else {
            return Ok(TriggerSecondary {
                text: translation_text.filter(|text| !text.is_empty()),
                ..TriggerSecondary::default()
            });
        };
        // The main reference may carry only the MAIN book name ("1 Ján" from
        // the AI tool); the secondary rows are found by the canonical code.
        let reference = &BibleReference {
            book_code: reference.canonical_book().map(|book| book.code.to_string()),
            ..reference.clone()
        };
        if let Some(text) = translation_text {
            let book = if text.is_empty() {
                None
            } else {
                self.scripture.book_name(&code, reference).await
            };
            return Ok(TriggerSecondary {
                text: (!text.is_empty()).then_some(text),
                translation_code: Some(code),
                book,
            });
        }
        let range = self
            .scripture
            .verses(&code, reference)
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(
                    translation = %code,
                    reference = %reference.to_human_readable(),
                    error = %err,
                    "secondary Bible translation unavailable — triggering without it"
                );
                Vec::new()
            });
        let Some(first) = range.first() else {
            return Ok(TriggerSecondary::default());
        };
        Ok(TriggerSecondary {
            book: Some(first.reference.book.clone()),
            text: Some(numbered_verse_text(&range)),
            translation_code: Some(code),
        })
    }

    /// Trigger a Bible slide using the single-source-of-truth output.
    /// This method does NOT fetch from the database - it uses the provided content directly.
    pub async fn trigger_bible_slide_output(
        &self,
        output: BibleSlideOutput,
        reference_metadata: BibleSlideReferenceMetadata,
        origin: BibleShowOrigin,
    ) {
        let change = slide_change(output, reference_metadata, origin);
        let mut order = self.bible.wall_order.lock().await;
        self.change_wall(&mut order, change, None).await;
    }

    /// The one wall path of every Bible show (#850 A2b) that is not a tap:
    /// always applied.
    async fn show_bible_on_wall(
        &self,
        output: BibleSlideOutput,
        broadcast: BibleBroadcast,
        origin: &BibleShowOrigin,
    ) {
        let change = WallChange::Show {
            output,
            broadcast: Box::new(broadcast),
            origin: origin.clone(),
        };
        let mut order = self.bible.wall_order.lock().await;
        self.change_wall(&mut order, change, None).await;
    }

    /// Make a wall change; the caller holds the order's lock (#1009). A show
    /// is logged, stored (`/bible/active-slide` + `/bible/active`), published
    /// (`Bible` + `BibleSlide`) and sent to Resolume; a Clear likewise
    /// (`BibleCleared`). `BibleWall` follows with the time of the change.
    async fn change_wall(
        &self,
        order: &mut WallOrder,
        change: WallChange,
        source: Option<TapSource>,
    ) -> WallState {
        let output = match change {
            WallChange::Show {
                output,
                broadcast,
                origin,
            } => {
                self.store_and_publish_show(&output, *broadcast, &origin)
                    .await;
                Some(output)
            }
            WallChange::Clear => {
                *self.bible.broadcast.write().await = None;
                *self.bible.slide_output.write().await = None;
                self.live_hub.publish(LiveEvent::BibleCleared);
                None
            }
        };
        let wall = order.record(source, self.bible.uptime_ms());
        self.live_hub
            .publish(LiveEvent::BibleWall { wall: wall.clone() });
        self.resolume_registry
            .bible_update(BibleUpdate::from_slide_output(output))
            .await;
        wall
    }

    async fn store_and_publish_show(
        &self,
        output: &BibleSlideOutput,
        broadcast: BibleBroadcast,
        origin: &BibleShowOrigin,
    ) {
        log_bible_show(origin, output);
        self.record_shown_verse(&broadcast, origin).await;
        {
            let mut guard = self.bible.slide_output.write().await;
            *guard = Some(output.clone());
        }
        {
            let mut guard = self.bible.broadcast.write().await;
            *guard = Some(broadcast.clone());
        }
        self.live_hub.publish(LiveEvent::Bible { broadcast });
        self.live_hub.publish(LiveEvent::BibleSlide {
            output: output.clone(),
        });
    }

    /// Get the current active Bible slide output.
    /// Used by `/bible/active-slide` endpoint (stage page initial load).
    pub async fn active_bible_slide_output(&self) -> Option<BibleSlideOutput> {
        self.bible.slide_output.read().await.clone()
    }

    pub async fn clear_bible_broadcast(&self) {
        let mut order = self.bible.wall_order.lock().await;
        self.change_wall(&mut order, WallChange::Clear, None).await;
    }
}

/// What a slide does to the wall: an empty one takes the verse off it (#1150).
fn slide_change(
    output: BibleSlideOutput,
    reference_metadata: BibleSlideReferenceMetadata,
    origin: BibleShowOrigin,
) -> WallChange {
    if output.is_empty_slide() {
        return WallChange::Clear;
    }
    WallChange::Show {
        broadcast: Box::new(slide_broadcast(&output, reference_metadata)),
        output,
        origin,
    }
}

/// The `/bible/active` broadcast of a slide show, for backwards
/// compatibility: the reference from the metadata (a placeholder without
/// one), the translation code only, and the slide's main reference as label.
fn slide_broadcast(
    output: &BibleSlideOutput,
    reference_metadata: BibleSlideReferenceMetadata,
) -> BibleBroadcast {
    let reference = if let (Some(book), Some(chapter), Some(verse_start)) = (
        reference_metadata.book.as_deref(),
        reference_metadata.chapter,
        reference_metadata.verse_start,
    ) {
        let verse_end = reference_metadata.verse_end.unwrap_or(verse_start);
        if let (Some(book_code), Some(book_number)) = (
            reference_metadata.book_code.as_deref(),
            reference_metadata.book_number,
        ) {
            // Try with book code first, fall back to without, then to placeholder
            BibleReference::new_with_code(
                book,
                book_code,
                book_number,
                chapter,
                verse_start,
                verse_end,
            )
            .or_else(|_| BibleReference::new(book, chapter, verse_start, verse_end))
            .unwrap_or_else(|_| placeholder_bible_reference())
        } else {
            BibleReference::new(book, chapter, verse_start, verse_end)
                .unwrap_or_else(|_| placeholder_bible_reference())
        }
    } else {
        placeholder_bible_reference()
    };
    let translation = presenter_core::BibleTranslation::new(
        reference_metadata.translation_code.unwrap_or_default(),
        "",
        "",
    );
    BibleBroadcast::new(
        presenter_core::BiblePassage::new(reference, translation, output.main_text.clone()),
        output.triggered_at,
    )
    .with_reference_label(output.main_reference.clone())
}

/// Verses as `"N. text"` continuing in one text, separated by one space
/// (#1039 ROZHODNUTÉ: never a newline) — the legacy trigger's multi-verse
/// text.
fn numbered_verse_text(range: &[presenter_core::BiblePassage]) -> String {
    range
        .iter()
        .map(|entry| format!("{}. {}", entry.reference.verse_start, entry.text))
        .collect::<Vec<_>>()
        .join(presenter_core::bible::verse_text::VERSE_SEPARATOR)
}

#[cfg(test)]
mod legacy_wall_tests;
#[cfg(test)]
mod nlt_tests;
#[cfg(test)]
mod trigger_tests;
#[cfg(test)]
mod wall_tap_tests;
