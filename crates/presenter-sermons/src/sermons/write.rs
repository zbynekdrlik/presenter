//! The preacher's own changes (#851 spec §7.5, §11, #1150). Each names the
//! revision its page has seen, is refused as stale at any other, makes the new
//! text in memory and answers the whole sermon as it is stored.

use std::time::Instant;

use chrono::NaiveDate;
use presenter_api::bible::sermons::{
    NewPassage, NewSermon, PlaceChange, PlaceEdit, Seen, Sermon, SermonEdit, SermonPassage,
    SermonText,
};
use presenter_core::bible::is_remote;
use presenter_core::bible::running_text::{own_text, Side};
use presenter_core::bible::sermon::{
    default_sermon_title, default_service_date, source_text, Document, Place,
};
use presenter_core::missing;
use presenter_core::{BiblePreferences, BiblePresentationId};
use presenter_kit::Refusal;
use presenter_persistence::{RepositoryError, SermonRecord, SERMON_CONFLICT};

use super::commit::Line;
use super::passage::Online;
use super::reading::Reading;
use super::Sermons;
use crate::{slides_changed, Writer};

/// About a hundred pages.
const MAX_TEXT_CHARS: usize = 200_000;

impl Sermons {
    /// A new, empty sermon (revision 0). What it does not name is the next
    /// Sunday, "Kázeň D. M. YYYY" and the main translation of the preferences
    /// (spec §7.6). The second language is none: that of the preferences is the
    /// live console's, the preacher picks one in the editor (#937).
    ///
    /// # Errors
    /// A translation is not installed or cannot be a sermon's, or it could not
    /// be stored.
    pub async fn add(
        &self,
        new: NewSermon,
        today: NaiveDate,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let started = Instant::now();
        let default_translation = match new.default_translation.as_deref() {
            Some(named) => self.translation(named, Online::Refused).await?.code,
            None => {
                let preferences = self.scripture.preferences().await?;
                self.usual_translation(preferences).await?
            }
        };
        let secondary = self
            .second_language(new.secondary_translation.as_deref())
            .await?;
        let service_date = new
            .service_date
            .unwrap_or_else(|| default_service_date(today));
        let title = new.title.as_deref().map(str::trim);
        let title = title.filter(|title| !title.is_empty());
        let decided = presenter_persistence::NewSermon {
            title: title.map_or_else(|| default_sermon_title(service_date), str::to_string),
            service_date,
            default_translation_code: default_translation,
            secondary_translation_code: secondary,
            author_email: by.author.clone(),
        };
        let id = self.repository.create_sermon(&decided).await?.id;
        (self.tell)(slides_changed(id));
        let line = Line {
            op: "create",
            sermon: id,
            revision: 0,
            places: 0,
            slides: 0,
            by,
            took: started.elapsed(),
            warning: None,
        };
        line.log();
        self.answer(id).await
    }

    /// The whole text.
    ///
    /// # Errors
    /// There is none, somebody has written meanwhile, or the text is too long.
    pub async fn write(
        &self,
        id: BiblePresentationId,
        new: SermonText,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let mut sermon = self.seen(id, new.expected_revision).await?;
        if new.text.chars().count() > MAX_TEXT_CHARS {
            let refusal = format!("Kázeň môže mať najviac {MAX_TEXT_CHARS} znakov");
            return Err(Refusal::unfit(refusal).into());
        }
        sermon.text = new.text.replace("\r\n", "\n");
        self.change("write", sermon, by).await
    }

    /// A passage at the end, with the preacher's own text of it when there is
    /// one (a bookmark), else the Bible's.
    ///
    /// # Errors
    /// There is none, somebody has written meanwhile, or the verses cannot be a
    /// sermon's.
    pub async fn add_passage(
        &self,
        id: BiblePresentationId,
        new: NewPassage,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let mut sermon = self.seen(id, new.expected_revision).await?;
        let own = own_text(new.passage.text.as_deref());
        let own = own.map_err(|refusal| Refusal::unfit(refusal.to_string()))?;
        let (place, verses) = self.passage(&new.passage).await?;
        let mut document = Document::read(&sermon.text);
        document.append(match own {
            Some(own) => Document::of_place(&place, &own),
            None => Document::of_passage(&place, &verses),
        });
        sermon.text = document.text();
        self.change("add", sermon, by).await
    }

    /// The place `index` of the text changed by what the Bible has.
    ///
    /// # Errors
    /// There is no such sermon or place, somebody has written meanwhile, or the
    /// Bible has no such verses.
    pub async fn change_place(
        &self,
        (id, index): (BiblePresentationId, usize),
        edit: PlaceEdit,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let mut sermon = self.seen(id, edit.expected_revision).await?;
        let mut reading = self.read_text(&sermon).await?;
        let place = reading.document.places.get(index).cloned();
        let place = place.ok_or_else(|| Refusal::not_there(missing::SERMON_PLACE))?;
        match edit.change {
            PlaceChange::OneMoreVerse(side) => {
                self.extend_place(&mut reading, index, &place, side).await?;
            }
            PlaceChange::BibleText { translation } => {
                let own = reading.places.get(index);
                let own = || own.map(|bible| bible.translation.code.clone());
                let asked = SermonPassage {
                    translation: translation.or_else(own).unwrap_or_default(),
                    book_code: place.book_code.to_string(),
                    chapter: place.chapter,
                    verse_start: place.verses.0,
                    verse_end: place.verses.1,
                    text: None,
                };
                let (named, verses) = self.passage(&asked).await?;
                let text = source_text(named.verses, &verses);
                reading.document.rewrite_place(index, named, text);
            }
        }
        sermon.text = reading.document.text();
        self.change("place", sermon, by).await
    }

    /// The title (it is the presentation's name), the date and the second
    /// language.
    ///
    /// # Errors
    /// There is none, somebody has written meanwhile, the title is empty or the
    /// translation is not installed.
    pub async fn edit(
        &self,
        id: BiblePresentationId,
        edit: SermonEdit,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let mut sermon = self.seen(id, edit.expected_revision).await?;
        if let Some(title) = edit.title.as_deref().map(str::trim) {
            if title.is_empty() {
                return Err(Refusal::unfit("Názov kázne nesmie byť prázdny").into());
            }
            sermon.title = title.to_string();
        }
        if let Some(date) = edit.service_date {
            sermon.service_date = date;
        }
        if let Some(secondary) = edit.secondary_translation {
            sermon.secondary_translation_code = self.second_language(secondary.as_deref()).await?;
        }
        self.change("update", sermon, by).await
    }

    /// The slides made again from the same text: after the NLT was out, the
    /// second language comes with them.
    ///
    /// # Errors
    /// There is none, or somebody has written meanwhile.
    pub async fn remake(
        &self,
        id: BiblePresentationId,
        seen: Seen,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let sermon = self.seen(id, seen.expected_revision).await?;
        self.change("regenerate", sermon, by).await
    }

    /// Only a sermon: a plain presentation is not found here.
    ///
    /// # Errors
    /// There is none, or it could not be deleted.
    pub async fn delete(&self, id: BiblePresentationId, by: &Writer) -> anyhow::Result<()> {
        let started = Instant::now();
        let sermon = self.load(id).await?;
        self.repository.delete_bible_presentation(id).await?;
        (self.tell)(slides_changed(id));
        let line = Line {
            op: "delete",
            sermon: id,
            revision: sermon.revision,
            places: Document::read(&sermon.text).places.len(),
            slides: 0,
            by,
            took: started.elapsed(),
            warning: None,
        };
        line.log();
        Ok(())
    }

    /// The sermon at the revision its page has seen.
    async fn seen(&self, id: BiblePresentationId, revision: i64) -> anyhow::Result<SermonRecord> {
        let sermon = self.load(id).await?;
        if sermon.revision != revision {
            return Err(RepositoryError::Conflict(SERMON_CONFLICT).into());
        }
        Ok(sermon)
    }

    /// Stores it and answers it with the warnings of this write.
    async fn change(
        &self,
        op: &'static str,
        sermon: SermonRecord,
        by: &Writer,
    ) -> anyhow::Result<Sermon> {
        let id = sermon.id;
        let warnings = self.commit(op, sermon, by).await?.warnings;
        Ok(Sermon {
            warnings,
            ..self.answer(id).await?
        })
    }

    async fn answer(&self, id: BiblePresentationId) -> anyhow::Result<Sermon> {
        let sermon = self.find(id).await?;
        Ok(sermon.ok_or(RepositoryError::NotFound(missing::SERMON))?)
    }

    async fn second_language(&self, named: Option<&str>) -> anyhow::Result<Option<String>> {
        Ok(match named {
            Some(named) => Some(self.translation(named, Online::Allowed).await?.code),
            None => None,
        })
    }

    /// The preference's main translation, else the first whose text is here.
    async fn usual_translation(&self, preferences: BiblePreferences) -> anyhow::Result<String> {
        let mut here = self.scripture.translations().await?;
        here.retain(|one| !is_remote(&one.code));
        let main = preferences.main_translation.unwrap_or_default();
        let usual = here
            .iter()
            .find(|one| one.code.eq_ignore_ascii_case(main.trim()))
            .or(here.first());
        let usual = usual.map(|one| one.code.clone());
        Ok(usual.ok_or_else(|| Refusal::unfit("Žiadny preklad nie je nainštalovaný"))?)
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
        let added = added.ok_or_else(|| Refusal::unfit("Ďalší verš sa pridať nedá"))?;
        let added = (added.verse_start, added.text.as_str());
        reading.document.extend_place(index, side, added);
        Ok(())
    }
}
