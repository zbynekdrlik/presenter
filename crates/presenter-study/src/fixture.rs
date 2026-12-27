//! A study over a database in memory.

use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleTranslation};
use presenter_kit::{Env, Refusal};
use presenter_persistence::Repository;
use presenter_scripture::{NltConfig, Scripture};

use crate::{Bookmarks, Reader};

pub(crate) struct Site {
    pub(crate) repository: Repository,
    pub(crate) scripture: Scripture,
    pub(crate) reader: Reader,
    pub(crate) bookmarks: Bookmarks,
}

impl Site {
    /// Nothing is installed and the NLT is off.
    pub(crate) async fn empty() -> Self {
        let repository = Repository::connect_in_memory().await.expect("database");
        Self::over(repository, NltConfig::read(&Env::of(&[])))
    }

    fn over(repository: Repository, nlt: NltConfig) -> Self {
        let scripture = Scripture::new(repository.clone(), nlt);
        Self {
            reader: Reader::new(repository.clone(), scripture.clone()),
            bookmarks: Bookmarks::new(repository.clone(), scripture.clone()),
            repository,
            scripture,
        }
    }

    /// The same data, the NLT asked at `nlt`.
    pub(crate) fn with_nlt(self, nlt: NltConfig) -> Self {
        Self::over(self.repository, nlt)
    }

    pub(crate) async fn install(&self, code: &str, verses: Vec<BiblePassage>) {
        let translation = BibleTranslation::new(code, code, "sk");
        let batch = BibleIngestionBatch::new(translation, verses).expect("batch");
        self.store(&batch).await;
    }

    pub(crate) async fn store(&self, batch: &BibleIngestionBatch) {
        let stored = self.repository.replace_bible_translation_passages(batch);
        stored.await.expect("seed");
    }
}

pub(crate) fn refusal(err: &anyhow::Error) -> &Refusal {
    err.downcast_ref()
        .unwrap_or_else(|| panic!("not a refusal: {err:#}"))
}
