//! The study of the Bible: what the study page reads, the reader's bookmarks,
//! what the AI writes about a place, a person or a thing, the summaries of
//! recorded talks and the chapters read aloud (#851, #1142).
//!
//! [`Study`] is the only way in. Each part answers with the contract's own
//! types; what it does not do it says as a [`Refusal`] with the words the page
//! shows. The text of the Bible is `presenter-scripture`'s.

mod aloud;
mod bookmarks;
#[cfg(test)]
mod fixture;
mod jobs;
mod reader;
mod refusal;
mod stories;
mod tables;
mod talks;
#[cfg(any(test, feature = "test-helpers"))]
pub mod testing;

use std::path::PathBuf;
use std::sync::Arc;

use presenter_ai::AiInUse;
use presenter_kit::{ApiKey, Env, Peer};
use presenter_persistence::Repository;
use presenter_scripture::Scripture;

pub use aloud::{Aloud, AloudConfig, ChapterTiming};
pub use bookmarks::Bookmarks;
pub use reader::Reader;
pub use refusal::{Refusal, Why};
pub use stories::{About, Stories, StoriesConfig};
pub use talks::{SpeechConfig, Talks, TalksConfig};

/// What others need too, so the server reads it once and gives it.
#[derive(Debug, Clone, Default)]
pub struct Given {
    /// Where the database is; the recordings lie beside it.
    pub folder: PathBuf,
    /// The other hall's server: asked for its copy before anything is paid.
    pub peer: Option<Peer>,
    pub soniox_key: Option<ApiKey>,
}

/// Read once, at start.
#[derive(Debug, Clone)]
pub struct StudyConfig {
    pub stories: StoriesConfig,
    pub talks: TalksConfig,
    pub aloud: AloudConfig,
}

impl StudyConfig {
    #[must_use]
    pub fn read(env: &Env, given: &Given) -> Self {
        Self {
            stories: StoriesConfig::read(env, given),
            talks: TalksConfig::read(env, given),
            aloud: AloudConfig::read(env, given),
        }
    }
}

pub struct Study {
    pub reader: Reader,
    pub bookmarks: Bookmarks,
    pub stories: Arc<Stories>,
    pub talks: Arc<Talks>,
    pub aloud: Aloud,
}

impl Study {
    #[must_use]
    pub fn new(
        config: StudyConfig,
        repository: Repository,
        scripture: Scripture,
        ai: Arc<dyn AiInUse>,
    ) -> Self {
        let reader = Reader::new(repository.clone(), scripture.clone());
        let stories = Stories::new(
            config.stories,
            repository.clone(),
            scripture.clone(),
            Arc::clone(&ai),
        );
        let talks = Talks::new(config.talks, repository.clone(), scripture.clone(), ai);
        Self {
            aloud: Aloud::new(config.aloud, reader.clone(), scripture.clone()),
            bookmarks: Bookmarks::new(repository, scripture),
            reader,
            stories: Arc::new(stories),
            talks: Arc::new(talks),
        }
    }

    /// At start: a restart ended every job, so what is stored as running is
    /// closed as failed. A database error is logged, never a reason not to serve.
    pub async fn close_cut_off(&self) {
        self.stories.close_cut_off().await;
        self.talks.close_cut_off().await;
    }
}
