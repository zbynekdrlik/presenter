//! What survives a restart. One task writes it, always the newest, after the
//! screens have it: a slow database holds up nobody, and one that fails does not
//! stop a service.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use presenter_core::{StageState, StageTextMode, TimersState};
use presenter_kit::{retry_pause, worth_a_line};
use presenter_persistence::{Repository, StoredSetting};
use tokio::sync::{watch, Mutex};

use crate::start::StageDriver;
use crate::verse::KeptVerse;

/// They are changed during a service like a slide, so nobody audits them.
pub(crate) const LAYOUT: StoredSetting<String> = StoredSetting::text("feature.stage.layout");
pub(crate) const TEXT_MODE: StoredSetting<StageTextMode> =
    StoredSetting::text("feature.stage.text_mode");
pub(crate) const DRIVER: StoredSetting<StageDriver> = StoredSetting::text("feature.stage.driver");
pub(crate) const VERSE: StoredSetting<Option<KeptVerse>> =
    StoredSetting::json("feature.stage.verse");

/// After a failure the database is tried again, after each one later.
pub(crate) const RETRY: Duration = Duration::from_millis(250);
pub(crate) const LONGEST_RETRY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    pub(crate) place: StageState,
    pub(crate) driver: StageDriver,
    pub(crate) layout: String,
    pub(crate) text_mode: StageTextMode,
    pub(crate) timers: TimersState,
    pub(crate) verse: Option<KeptVerse>,
}

pub(crate) struct Keeper {
    store: Arc<Store>,
    /// What is on, and which one it is.
    newest: watch::Sender<(u64, Kept)>,
    /// The newest one that was written, or could not be.
    tried: watch::Sender<u64>,
}

impl Keeper {
    /// `now` = what a start with an empty database has. It writes as long as
    /// anybody has the keeper.
    pub(crate) fn new(repository: Repository, now: Kept) -> Self {
        let keeper = Self {
            store: Arc::new(Store {
                repository,
                stored: Mutex::new(Some(now.clone())),
            }),
            newest: watch::channel((0, now)).0,
            tried: watch::channel(0).0,
        };
        let newest = keeper.newest.subscribe();
        tokio::spawn(Arc::clone(&keeper.store).keep_up(newest, keeper.tried.clone()));
        keeper
    }

    pub(crate) fn repository(&self) -> &Repository {
        &self.store.repository
    }

    /// This is what was read: only what changes from now on is written.
    pub(crate) async fn read(&self, kept: Kept) {
        *self.store.stored.lock().await = Some(kept.clone());
        self.keep(kept);
    }

    /// This is on now. It is written soon.
    pub(crate) fn keep(&self, kept: Kept) {
        self.newest.send_if_modified(|(number, newest)| {
            let another = *newest != kept;
            if another {
                *number += 1;
                *newest = kept;
            }
            another
        });
    }

    /// Wait until what is on now was written, or could not be.
    pub(crate) async fn tried(&self) {
        let number = self.newest.borrow().0;
        let mut tried = self.tried.subscribe();
        // It ends with the task that writes; nobody waits for that.
        let _ = tried.wait_for(|tried| *tried >= number).await;
    }
}

struct Store {
    repository: Repository,
    /// As the database has it; `None` = a write failed, so nobody knows.
    stored: Mutex<Option<Kept>>,
}

impl Store {
    async fn keep_up(
        self: Arc<Self>,
        mut newest: watch::Receiver<(u64, Kept)>,
        tried: watch::Sender<u64>,
    ) {
        let mut failures = 0;
        loop {
            let pause = retry_pause(RETRY, failures, LONGEST_RETRY);
            let changed = tokio::select! {
                changed = newest.changed() => changed,
                () = tokio::time::sleep(pause), if failures > 0 => Ok(()),
            };
            if changed.is_err() {
                return;
            }
            let (number, kept) = newest.borrow_and_update().clone();
            match self.store(kept).await {
                Ok(()) if failures > 0 => {
                    tracing::info!(failures, "what is on the stage is stored again");
                    failures = 0;
                }
                Ok(()) => {}
                Err(err) => {
                    failures += 1;
                    if worth_a_line(failures) {
                        tracing::error!(
                            ?err,
                            failures,
                            "a restart would not know what is on the stage"
                        );
                    }
                }
            }
            tried.send_replace(number);
        }
    }

    /// Write what the database does not have. What fails is written whole the
    /// next time, because a failed write may be there or not.
    async fn store(&self, newest: Kept) -> anyhow::Result<()> {
        let mut stored = self.stored.lock().await;
        if stored.as_ref() == Some(&newest) {
            return Ok(());
        }
        let before = stored.take();
        self.write(before.as_ref(), &newest).await?;
        *stored = Some(newest);
        Ok(())
    }

    async fn write(&self, before: Option<&Kept>, newest: &Kept) -> anyhow::Result<()> {
        let repository = &self.repository;
        self.write_place(before, newest).await?;
        if before.is_none_or(|before| before.layout != newest.layout) {
            let written = repository.store_setting(&LAYOUT, &newest.layout).await;
            written.context("the layout")?;
        }
        if before.is_none_or(|before| before.text_mode != newest.text_mode) {
            let written = repository.store_setting(&TEXT_MODE, &newest.text_mode);
            written.await.context("the text mode")?;
        }
        if before.is_none_or(|before| before.timers != newest.timers) {
            let written = repository.upsert_timers_state(&newest.timers).await;
            written.context("the timers")?;
        }
        if before.is_none_or(|before| before.verse != newest.verse) {
            let written = repository.store_setting(&VERSE, &newest.verse).await;
            written.context("the verse")?;
        }
        Ok(())
    }

    /// The operator's ownership is stored before the slide and AbleSet's after
    /// it: a server that dies between them keeps a slide rather than clears one
    /// of the operator's.
    async fn write_place(&self, before: Option<&Kept>, newest: &Kept) -> anyhow::Result<()> {
        let driver = before.is_none_or(|before| before.driver != newest.driver);
        let write_driver = async || {
            let written = self.repository.store_setting(&DRIVER, &newest.driver);
            written.await.context("who owns the stage")
        };
        if driver && newest.driver == StageDriver::Manual {
            write_driver().await?;
        }
        if before.is_none_or(|before| before.place != newest.place) {
            let written = self.repository.upsert_stage_state(&newest.place).await;
            written.context("the slide")?;
        }
        if driver && newest.driver != StageDriver::Manual {
            write_driver().await?;
        }
        Ok(())
    }
}
