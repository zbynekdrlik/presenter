//! The sermon writes of the preacher's page (#851 spec §7.5, §11, #1150):
//! create, write the text, add a passage, change a place, title and date,
//! delete. Each write loads the sermon, refuses a stale `expected_revision`
//! with 409, computes the new text in memory and commits it through
//! `commit_sermon` (which re-checks the revision inside the transaction). The
//! answer is the full `SermonDetail`.

use std::time::Instant;

use chrono::NaiveDate;
use presenter_api::bible::sermons::PlaceChange;
use presenter_core::bible::running_text::Side;
use presenter_core::bible::sermon::{
    default_sermon_title, default_service_date, source_text, Document, Place,
};
use presenter_core::{BiblePresentationId, BibleTranslation};
use presenter_persistence::{
    NewSermon, RepositoryError, SermonRecord, SERMON_CONFLICT, SERMON_NOT_FOUND,
};

use super::super::study_bookmarks::check_text;
use super::super::AppState;
use super::commit::{log_sermon_write, SermonChange, SermonLine};
use super::passage::VerseRange;
use super::reading::Reading;
use super::view::SermonDetail;
use super::{SermonDraft, SermonOp, SermonOrigin, SermonRefusal};
use crate::bible_remote;
use crate::live::LiveEvent;

/// About a hundred pages.
const MAX_TEXT_CHARS: usize = 200_000;
const PLACE_NOT_FOUND: &str = "place not found in sermon";

/// `PATCH /bible/sermons/{id}`: `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SermonPatch {
    pub(crate) title: Option<String>,
    pub(crate) service_date: Option<NaiveDate>,
    pub(crate) secondary_translation: Option<Option<String>>,
}

fn non_empty_title(title: &str) -> Result<String, SermonRefusal> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(SermonRefusal::new("Názov kázne nesmie byť prázdny"));
    }
    Ok(trimmed.to_string())
}

/// An installed translation's own code; the NLT only when `allow_remote`.
fn installed(
    translations: &[BibleTranslation],
    code: &str,
    allow_remote: bool,
) -> Result<String, SermonRefusal> {
    if !allow_remote && bible_remote::is_remote_translation(code) {
        return Err(SermonRefusal::new(
            "NLT sa do kázne neukladá — vyber iný preklad",
        ));
    }
    translations
        .iter()
        .find(|translation| translation.code.eq_ignore_ascii_case(code.trim()))
        .map(|translation| translation.code.clone())
        .ok_or_else(|| SermonRefusal::new(format!("Preklad {code} nie je nainštalovaný")))
}

impl AppState {
    pub(super) async fn load_sermon(
        &self,
        id: BiblePresentationId,
    ) -> anyhow::Result<SermonRecord> {
        Ok(self
            .repository
            .fetch_sermon(id)
            .await?
            .ok_or(RepositoryError::NotFound(SERMON_NOT_FOUND))?)
    }

    /// The sermon at the revision its page has seen, else 409.
    async fn seen_sermon(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
    ) -> anyhow::Result<SermonRecord> {
        let sermon = self.load_sermon(id).await?;
        if sermon.revision != expected_revision {
            return Err(RepositoryError::Conflict(SERMON_CONFLICT).into());
        }
        Ok(sermon)
    }

    /// Commit, then answer the stored sermon with the write's warnings.
    async fn commit_and_view(&self, change: SermonChange<'_>) -> anyhow::Result<SermonDetail> {
        let id = change.sermon.id;
        let committed = self.commit_sermon(change).await?;
        let mut detail = self
            .sermon_detail(id)
            .await?
            .ok_or(RepositoryError::NotFound(SERMON_NOT_FOUND))?;
        detail.warnings = committed.warnings;
        Ok(detail)
    }

    /// A new, empty sermon (revision 0) with the spec §7.6 defaults: the next
    /// Sunday, "Kázeň D. M. YYYY", the Bible preference's MAIN translation and
    /// no second language unless the request names one (#937: never the
    /// preference's secondary, which is the live console's; the preacher picks
    /// one in the editor).
    pub(crate) async fn create_sermon(
        &self,
        draft: SermonDraft,
        today: NaiveDate,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let started = Instant::now();
        let preferences = self.get_bible_preferences().await?;
        let translations = self.list_bible_translations().await?;
        let default_translation = match draft.default_translation.as_deref() {
            Some(code) => installed(&translations, code, false)?,
            None => preferences
                .main_translation
                .as_deref()
                .and_then(|code| installed(&translations, code, false).ok())
                .or_else(|| {
                    translations
                        .iter()
                        .find(|t| !bible_remote::is_remote_translation(&t.code))
                        .map(|t| t.code.clone())
                })
                .ok_or_else(|| SermonRefusal::new("Žiadny preklad nie je nainštalovaný"))?,
        };
        let secondary = match draft.secondary_translation.as_deref() {
            Some(code) => Some(installed(&translations, code, true)?),
            None => None,
        };
        let service_date = draft
            .service_date
            .unwrap_or_else(|| default_service_date(today));
        let title = match draft
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            Some(title) => title.to_string(),
            None => default_sermon_title(service_date),
        };
        let sermon = self
            .repository
            .create_sermon(&NewSermon {
                title,
                service_date,
                default_translation_code: default_translation,
                secondary_translation_code: secondary,
                author_email: origin.author.clone(),
            })
            .await?;
        self.live_hub.publish(LiveEvent::BibleSlidesChanged {
            presentation_id: sermon.id.to_string(),
        });
        log_sermon_write(&SermonLine::new(
            SermonOp::Create,
            sermon.id,
            origin,
            started,
        ));
        self.sermon_detail(sermon.id)
            .await?
            .ok_or_else(|| RepositoryError::NotFound(SERMON_NOT_FOUND).into())
    }

    /// The preacher's whole text of the sermon.
    pub(crate) async fn write_sermon_text(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
        text: &str,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let mut sermon = self.seen_sermon(id, expected_revision).await?;
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(SermonRefusal::new(format!(
                "Kázeň môže mať najviac {MAX_TEXT_CHARS} znakov"
            ))
            .into());
        }
        sermon.text = text.replace("\r\n", "\n");
        self.commit_and_view(SermonChange {
            op: SermonOp::Write,
            origin,
            expected_revision,
            sermon,
        })
        .await
    }

    /// Add `range` at the end, with the preacher's own `text` of it when he
    /// has one (a saved place), else the Bible's.
    pub(crate) async fn add_sermon_passage(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
        range: &VerseRange,
        text: Option<&str>,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let mut sermon = self.seen_sermon(id, expected_revision).await?;
        let own = check_text(text).map_err(|refusal| SermonRefusal::new(refusal.0))?;
        let (place, verses) = self.sermon_passage(range).await?;
        let mut document = Document::read(&sermon.text);
        document.append(match own {
            Some(own) => Document::of_place(&place, &own),
            None => Document::of_passage(&place, &verses),
        });
        sermon.text = document.text();
        self.commit_and_view(SermonChange {
            op: SermonOp::Add,
            origin,
            expected_revision,
            sermon,
        })
        .await
    }

    /// Change the place `index` of the text by what the Bible has.
    pub(crate) async fn change_sermon_place(
        &self,
        id: BiblePresentationId,
        index: usize,
        expected_revision: i64,
        change: &PlaceChange,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let mut sermon = self.seen_sermon(id, expected_revision).await?;
        let mut reading = self.read_sermon_text(&sermon).await?;
        let place = reading
            .document
            .places
            .get(index)
            .cloned()
            .ok_or(RepositoryError::NotFound(PLACE_NOT_FOUND))?;
        match change {
            PlaceChange::OneMoreVerse(side) => {
                self.extend_place(&mut reading, index, &place, *side)
                    .await?;
            }
            PlaceChange::BibleText { translation } => {
                let own = reading.places.get(index).map(|bible| &bible.translation);
                let range = VerseRange {
                    translation: translation
                        .clone()
                        .or_else(|| own.map(|own| own.code.clone()))
                        .unwrap_or_default(),
                    book_code: place.book_code.to_string(),
                    chapter: place.chapter,
                    verse_start: place.verses.0,
                    verse_end: place.verses.1,
                };
                let (named, verses) = self.sermon_passage(&range).await?;
                let text = source_text(named.verses, &verses);
                reading.document.rewrite_place(index, named, text);
            }
        }
        sermon.text = reading.document.text();
        self.commit_and_view(SermonChange {
            op: SermonOp::Place,
            origin,
            expected_revision,
            sermon,
        })
        .await
    }

    async fn extend_place(
        &self,
        reading: &mut Reading,
        index: usize,
        place: &Place,
        side: Side,
    ) -> anyhow::Result<()> {
        let added = match reading.places.get(index) {
            Some(bible) => self.neighbour_of(place, bible, side).await?,
            None => None,
        };
        let added = added.ok_or_else(|| SermonRefusal::new("Ďalší verš sa pridať nedá"))?;
        reading
            .document
            .extend_place(index, side, (added.verse_start, &added.text));
        Ok(())
    }

    /// Title (= the presentation name), service date, secondary translation.
    pub(crate) async fn update_sermon(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
        patch: SermonPatch,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let mut sermon = self.seen_sermon(id, expected_revision).await?;
        if let Some(title) = patch.title.as_deref() {
            sermon.title = non_empty_title(title)?;
        }
        if let Some(date) = patch.service_date {
            sermon.service_date = date;
        }
        if let Some(secondary) = patch.secondary_translation {
            let translations = self.list_bible_translations().await?;
            sermon.secondary_translation_code = match secondary {
                Some(code) => Some(installed(&translations, &code, true)?),
                None => None,
            };
        }
        self.commit_and_view(SermonChange {
            op: SermonOp::Update,
            origin,
            expected_revision,
            sermon,
        })
        .await
    }

    /// `POST /bible/sermons/{id}/regenerate`: the same text, the slides
    /// generated again (retries the secondary line after an NLT failure).
    pub(crate) async fn regenerate_sermon(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
        origin: &SermonOrigin,
    ) -> anyhow::Result<SermonDetail> {
        let sermon = self.seen_sermon(id, expected_revision).await?;
        self.commit_and_view(SermonChange {
            op: SermonOp::Regenerate,
            origin,
            expected_revision,
            sermon,
        })
        .await
    }

    /// Delete the sermon's presentation; the sermon cascades.
    /// Only a sermon: a plain presentation is not found here.
    pub(crate) async fn delete_sermon(
        &self,
        id: BiblePresentationId,
        origin: &SermonOrigin,
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        let sermon = self.load_sermon(id).await?;
        self.repository.delete_bible_presentation(id).await?;
        self.live_hub.publish(LiveEvent::BibleSlidesChanged {
            presentation_id: id.to_string(),
        });
        let mut line = SermonLine::new(SermonOp::Delete, id, origin, started);
        line.revision = sermon.revision;
        line.places = Document::read(&sermon.text).places.len();
        log_sermon_write(&line);
        Ok(())
    }
}
