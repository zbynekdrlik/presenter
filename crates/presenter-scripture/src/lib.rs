//! The Bible's text. Whoever reads a verse, the chapters of a translation or
//! searches goes through [`Scripture`], so nobody has to know that the NLT is
//! read over the internet and everything else from the database, or that a
//! person writes `zid` for Hebrews and `KJV` for `eng-kjv`.

mod nlt;
mod numbering;
mod read;
#[cfg(test)]
mod tests;

pub use nlt::{is_remote, structure_source, NltConfig, RemoteBibleError, NLT, STRUCTURE};
pub use numbering::Numbering;

use std::sync::Arc;

use presenter_persistence::Repository;

use nlt::NltClient;
use numbering::Numberings;

/// Cheap to clone: the NLT's verses and the numberings are kept once.
#[derive(Clone)]
pub struct Scripture {
    repository: Repository,
    nlt: Arc<NltClient>,
    numberings: Arc<Numberings>,
}

impl Scripture {
    pub fn new(repository: Repository, nlt: NltConfig) -> Self {
        Self {
            repository,
            nlt: Arc::new(NltClient::new(nlt)),
            numberings: Arc::default(),
        }
    }
}
