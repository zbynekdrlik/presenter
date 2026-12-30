//! The sermons (#851 spec §7, #1150). A sermon is ONE text
//! (`presenter_core::bible::sermon::Document`). A write reads it, makes the new
//! text in memory, reads the Bible beside it (`reading.rs`), makes the slides
//! (`generate.rs`) and stores text and slides in ONE transaction, only at the
//! revision its page has seen (`commit.rs`): a stale write changes nothing. The
//! words are the preacher's, so a Bible imported again never changes a sermon
//! (spec §5.7).

mod archive;
mod commit;
mod generate;
mod passage;
mod reading;
mod slides;
mod view;
mod write;

use std::sync::Arc;

use chrono::NaiveDate;
use presenter_api::bible::sermons::{Sermon, SermonRow, Sermons as SermonList};
use presenter_core::bible::sermon::{default_service_date, Document, Place};
use presenter_core::missing;
use presenter_core::BiblePresentationId;
use presenter_persistence::{Repository, RepositoryError, SermonRecord};
use presenter_scripture::Scripture;
use tokio::sync::Mutex;

use crate::{Passages, Tell};

const LOG_TARGET: &str = "presenter::bible::sermon";

#[derive(Clone)]
pub struct Sermons {
    repository: Repository,
    scripture: Scripture,
    passages: Passages,
    tell: Tell,
    /// One change of a sermon's slides at a time, so two made at once are both
    /// kept (#1150). It may wait for a translation over the internet, which the
    /// plain presentations must not: they have a turn of their own.
    slides_turn: Arc<Mutex<()>>,
}

impl Sermons {
    pub(crate) fn new(
        repository: Repository,
        scripture: Scripture,
        passages: Passages,
        tell: Tell,
    ) -> Self {
        Self {
            repository,
            scripture,
            passages,
            tell,
            slides_turn: Arc::default(),
        }
    }

    /// All of them, with the server's dates: the phone's clock never decides.
    ///
    /// # Errors
    /// The database could not be read.
    pub async fn list(&self, today: NaiveDate) -> anyhow::Result<SermonList> {
        let rows = self.repository.list_sermon_summaries().await?;
        let rows = rows.into_iter().map(|row| SermonRow {
            id: row.id,
            title: row.title,
            service_date: row.service_date,
            author_email: row.author_email,
            place_count: row.place_count,
            slide_count: row.slide_count,
            updated_at: row.updated_at,
            revision: row.revision,
        });
        Ok(SermonList {
            today,
            default_service_date: default_service_date(today),
            sermons: rows.collect(),
        })
    }

    /// The sermons of a day, whole.
    ///
    /// # Errors
    /// The database could not be read.
    pub async fn on(&self, date: NaiveDate) -> anyhow::Result<Vec<Sermon>> {
        let mut sermons = Vec::new();
        for id in self.repository.sermon_ids_on(date).await? {
            sermons.extend(self.find(id).await?);
        }
        Ok(sermons)
    }

    /// The places of the Bible in the sermons of a day, in the order of their
    /// texts.
    ///
    /// # Errors
    /// The database could not be read.
    pub async fn places_on(&self, date: NaiveDate) -> anyhow::Result<Vec<Place>> {
        let mut places = Vec::new();
        for id in self.repository.sermon_ids_on(date).await? {
            if let Some(sermon) = self.repository.fetch_sermon(id).await? {
                places.extend(Document::read(&sermon.text).places);
            }
        }
        Ok(places)
    }

    async fn load(&self, id: BiblePresentationId) -> anyhow::Result<SermonRecord> {
        let sermon = self.repository.fetch_sermon(id).await?;
        Ok(sermon.ok_or(RepositoryError::NotFound(missing::SERMON))?)
    }
}

#[cfg(test)]
mod tests;
