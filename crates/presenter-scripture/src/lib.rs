//! The Bible's text. Whoever reads a verse, the chapters of a translation or
//! searches goes through [`Scripture`], so nobody has to know that the NLT is
//! read over the internet and everything else from the database, or that a
//! person writes `zid` for Hebrews and `KJV` for `eng-kjv`. Which translations
//! the site prefers is kept here too.

mod nlt;
mod numbering;
mod preferences;
mod read;
#[cfg(test)]
mod tests;

pub use nlt::{is_remote, structure_source, NltConfig, RemoteBibleError, KJV, NLT};
pub use numbering::Numbering;
pub use preferences::slide_limit;

use std::sync::Arc;

use presenter_persistence::Repository;
use tokio::sync::Mutex;

use nlt::NltClient;
use numbering::Numberings;

/// Cheap to clone: the NLT's verses and the numberings are kept once.
#[derive(Clone)]
pub struct Scripture {
    repository: Repository,
    nlt: Arc<NltClient>,
    numberings: Arc<Numberings>,
    changing_preferences: Arc<Mutex<()>>,
}

impl Scripture {
    pub fn new(repository: Repository, nlt: NltConfig) -> Self {
        Self {
            repository,
            nlt: Arc::new(NltClient::new(nlt)),
            numberings: Arc::default(),
            changing_preferences: Arc::default(),
        }
    }
}
