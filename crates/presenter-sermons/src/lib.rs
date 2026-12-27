//! What is prepared for the wall before a service: the preachers' sermons and
//! the presentations with verses (#851, #1142).
//!
//! [`Preparation`] is the only way in. It takes the contract's questions and
//! gives its answers; what it does not do it says as a
//! [`presenter_kit::Refusal`] with the words the page shows. Each part uses only
//! those above it: [`Passages`], then [`Sermons`], then [`Presentations`].

mod compose;
#[cfg(test)]
mod fixture;
mod passages;
mod presentations;
mod sermons;
mod slide;

use std::sync::Arc;

use presenter_core::{BiblePreferencesDraft, BiblePresentationId, LiveEvent};
use presenter_kit::{local_today, Refusal};
use presenter_persistence::{Repository, RepositoryError};
use presenter_scripture::Scripture;
use tracing::Instrument;

pub use compose::{compose_bible_items_into_slides, BibleItem, ComposedBibleSlide};
pub use passages::Passages;
pub use presentations::Presentations;
pub use sermons::Sermons;

/// How the open pages hear of a change.
pub type Tell = Arc<dyn Fn(LiveEvent) + Send + Sync>;

/// The page with this presentation reads it again.
fn slides_changed(id: BiblePresentationId) -> LiveEvent {
    LiveEvent::BibleSlidesChanged {
        presentation_id: id.to_string(),
    }
}

const NO_PRESENTATION: RepositoryError = RepositoryError::NotFound("bible presentation not found");

fn no_slide() -> Refusal {
    Refusal::not_there("slide not found in presentation")
}

/// Who writes, for the journal and a new sermon's author; never a permission
/// (#851 spec §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writer {
    /// The e-mail of the login, when there was one.
    pub author: Option<String>,
    pub client_ip: String,
}

const SERVER: &str = "system";

impl Writer {
    /// The server by itself, nobody asked for it.
    #[must_use]
    pub fn server() -> Self {
        Self::inside(SERVER)
    }

    /// The AI chat, for whoever talks to it.
    #[must_use]
    pub fn chat() -> Self {
        Self::inside("ai")
    }

    fn inside(name: &str) -> Self {
        Self {
            author: None,
            client_ip: name.to_string(),
        }
    }

    fn is_server(&self) -> bool {
        self.client_ip == SERVER
    }

    fn author(&self) -> &str {
        self.author.as_deref().unwrap_or("-")
    }
}

#[derive(Clone)]
pub struct Preparation {
    pub passages: Passages,
    pub sermons: Sermons,
    pub presentations: Presentations,
    scripture: Scripture,
    tell: Tell,
}

impl Preparation {
    #[must_use]
    pub fn new(repository: Repository, scripture: Scripture, tell: Tell) -> Self {
        let passages = Passages::new(scripture.clone());
        let sermons = Sermons::new(
            repository.clone(),
            scripture.clone(),
            passages.clone(),
            Arc::clone(&tell),
        );
        Self {
            presentations: Presentations::new(repository, sermons.clone(), Arc::clone(&tell)),
            passages,
            sermons,
            scripture,
            tell,
        }
    }

    /// A new character limit divides the slides of the sermons from today on
    /// anew (#851 spec §7.4). It is a task of its own: when the page leaves, its
    /// request ends, and the limit may be stored by then. A sermon that fails is
    /// only logged.
    ///
    /// # Errors
    /// The preferences could not be read or stored.
    pub async fn change_preferences(&self, draft: BiblePreferencesDraft) -> anyhow::Result<()> {
        let preparation = self.clone();
        let work = async move { preparation.store_preferences(draft).await };
        tokio::spawn(work.in_current_span()).await?
    }

    async fn store_preferences(&self, draft: BiblePreferencesDraft) -> anyhow::Result<()> {
        let told = |stored: &presenter_core::BiblePreferences| {
            (self.tell)(LiveEvent::BiblePreferencesChanged {
                character_limit: stored.character_limit,
            });
        };
        let (before, after) = self.scripture.change_preferences(draft, told).await?;
        if before.character_limit != after.character_limit {
            self.sermons.divide_again_from(local_today()).await;
        }
        Ok(())
    }
}
