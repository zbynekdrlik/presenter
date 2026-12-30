//! Paid work that runs beside the requests ([`JobBoard`]).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, PoisonError};

use tokio::sync::{Mutex, MutexGuard, Semaphore};
use tokio::task::JoinHandle;

/// Which keys have a job in this process: a story, a summary, a chapter.
#[derive(Debug, Clone, Default)]
struct Holders(Arc<std::sync::Mutex<HashMap<String, usize>>>);

impl Holders {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The jobs of one area. Each has a key, so two taps never pay twice, and
/// only some run at once, the others wait for their turn. A job is known here
/// only while this process runs: a stored "running" without a live job was
/// cut off.
#[derive(Debug)]
pub(crate) struct JobBoard {
    deciding: Mutex<()>,
    turns: Arc<Semaphore>,
    holders: Holders,
}

impl JobBoard {
    pub(crate) fn new(at_once: usize) -> Self {
        Self {
            deciding: Mutex::new(()),
            turns: Arc::new(Semaphore::new(at_once)),
            holders: Holders::default(),
        }
    }

    /// Whether a new job is due (nothing stored, nothing running, the day's
    /// limit) is decided by one request at a time. Only the one deciding can
    /// start a job.
    pub(crate) async fn decide(&self) -> Deciding<'_> {
        Deciding {
            board: self,
            _alone: self.deciding.lock().await,
        }
    }

    /// Now. For a row that says "running" ask a [`Watch`] instead.
    pub(crate) fn is_live(&self, key: &str) -> bool {
        self.holders.all().contains_key(key)
    }

    /// Begin it BEFORE the rows are read.
    pub(crate) fn watch(&self) -> Watch<'_> {
        Watch {
            board: self,
            before: self.holders.all().keys().cloned().collect(),
        }
    }
}

/// Whether a row that says "running" has a job. One that ended while the row
/// was read has stored its end since: the next read sees it.
pub(crate) struct Watch<'a> {
    board: &'a JobBoard,
    before: HashSet<String>,
}

impl Watch<'_> {
    pub(crate) fn has_job(&self, key: &str) -> bool {
        self.before.contains(key) || self.board.is_live(key)
    }
}

pub(crate) struct Deciding<'a> {
    board: &'a JobBoard,
    _alone: MutexGuard<'a, ()>,
}

impl Deciding<'_> {
    /// `key` is live from now on. Hold it BEFORE a row says "running": a read
    /// in between would take the job for a cut-off one.
    pub(crate) fn hold(&self, key: impl Into<String>) -> Job {
        let key = key.into();
        *self.board.holders.all().entry(key.clone()).or_insert(0) += 1;
        Job {
            turns: self.board.turns.clone(),
            holders: self.board.holders.clone(),
            key,
        }
    }
}

/// A key held as live, until the job's work ends or the job is dropped.
#[derive(Debug)]
pub(crate) struct Job {
    turns: Arc<Semaphore>,
    holders: Holders,
    key: String,
}

impl Job {
    /// The work in its own task, when its turn comes: it goes on when the
    /// request that asked for it goes away.
    pub(crate) fn run<T: Send + 'static>(
        self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        tokio::spawn(async move {
            // Nobody closes the semaphore, so this is always a turn.
            let _turn = self.turns.acquire().await;
            work.await
        })
    }
}

impl Drop for Job {
    /// Counted: a job at its end must not let go of the next one's key.
    fn drop(&mut self) {
        let mut holders = self.holders.all();
        if let Some(count) = holders.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                holders.remove(&self.key);
            }
        }
    }
}

/// Today's start in the server's local time: the day of a daily limit.
pub(crate) fn local_midnight() -> chrono::DateTime<chrono::FixedOffset> {
    let now = chrono::Local::now();
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|start| start.and_local_timezone(chrono::Local).earliest())
        .map_or_else(|| now.fixed_offset(), |start| start.fixed_offset())
}

#[cfg(test)]
mod tests;
