//! A verse is made ready for the wall: its passage, the second language, the
//! labels. What is on the wall and in which order it changed is the program's.

use super::bible_labels::{legacy_slide_output, TriggerSecondary};
use super::bible_show_log::{log_bible_show, BibleShowOrigin, BibleShowSource};
use super::AppState;
use chrono::Utc;
use presenter_core::bible::wall_tap::{TapAnswer, TapReport, WallTap};
use presenter_core::missing;
use presenter_core::{BibleBroadcast, BibleReference, BibleSlideOutput};
use presenter_persistence::RepositoryError;
use presenter_program::{Tapped, Verse};

/// A tap with the page's measurement of its previous one.
#[derive(Debug, Clone)]
pub(crate) struct TappedRequest {
    pub(crate) tap: WallTap,
    pub(crate) previous: Option<TapReport>,
    pub(crate) client_ip: String,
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
        let verse = Verse {
            slide: legacy_slide_output(&broadcast, &secondary),
            broadcast: broadcast.clone(),
            cut: false,
        };
        self.show_verse(Some(verse), &origin);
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
                    .ok_or(RepositoryError::NotFound(missing::PASSAGE))?;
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

    /// A slide with its texts as they are; an empty one takes the verse off.
    pub fn trigger_bible_slide_output(
        &self,
        slide: BibleSlideOutput,
        place: BibleSlideReferenceMetadata,
        origin: BibleShowOrigin,
    ) {
        self.show_verse(verse_of(slide, place, &origin), &origin);
    }

    fn show_verse(&self, verse: Option<Verse>, origin: &BibleShowOrigin) {
        if let Some(verse) = &verse {
            log_bible_show(origin, &verse.slide);
        }
        self.program.show_verse(verse);
    }

    /// The same for a tap: only when it is the newest (#1009).
    pub(crate) fn show_tapped_slide(
        &self,
        slide: BibleSlideOutput,
        place: BibleSlideReferenceMetadata,
        origin: &BibleShowOrigin,
        request: &TappedRequest,
    ) -> TapAnswer {
        let shown = slide.clone();
        let verse = verse_of(slide, place, origin);
        let is_verse = verse.is_some();
        let (now, answer) = self.tap(verse, request);
        if now && is_verse {
            log_bible_show(origin, &shown);
        }
        answer
    }

    pub(crate) fn clear_tapped_wall(&self, request: &TappedRequest) -> TapAnswer {
        self.tap(None, request).1
    }

    /// Whether it changed the wall now, and the answer for the page.
    fn tap(&self, verse: Option<Verse>, request: &TappedRequest) -> (bool, TapAnswer) {
        match self.program.tap_verse(verse, &request.tap) {
            Tapped::Now(answer) => {
                log_previous_tap(request);
                (true, answer)
            }
            Tapped::Not(answer) => {
                log_unapplied_tap(request, &answer);
                (false, answer)
            }
        }
    }
}

/// An empty slide is no verse: it takes the one that is on off the wall (#1150).
fn verse_of(
    slide: BibleSlideOutput,
    place: BibleSlideReferenceMetadata,
    origin: &BibleShowOrigin,
) -> Option<Verse> {
    (!slide.is_empty_slide()).then(|| Verse {
        broadcast: slide_broadcast(&slide, place),
        slide,
        cut: origin.source == BibleShowSource::Sermon,
    })
}

/// How long the tablet waited for its previous tap. Logged only with an
/// APPLIED tap: a retry is never applied twice, so this is one line per tap.
fn log_previous_tap(request: &TappedRequest) {
    let Some(previous) = &request.previous else {
        return;
    };
    tracing::info!(
        target: "presenter::bible::tap",
        page_id = request.tap.page_id.as_str(),
        previous_seq = previous.seq,
        round_trip_ms = previous.round_trip_ms,
        attempts = previous.attempts,
        outcome = previous.outcome.as_str(),
        client_ip = request.client_ip.as_str(),
        "previous tap"
    );
}

/// A refused tap, or a retry of one that is already on the wall: both mean
/// that a request was late.
fn log_unapplied_tap(request: &TappedRequest, answer: &TapAnswer) {
    tracing::info!(
        target: "presenter::bible::late_tap",
        page_id = request.tap.page_id.as_str(),
        seq = request.tap.seq,
        refusal = ?answer.refusal,
        client_ip = request.client_ip.as_str(),
        "tap not applied"
    );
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
