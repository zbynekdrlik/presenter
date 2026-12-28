//! What survives a restart. It is stored after the screens have it, so a slow
//! database holds up nobody and one that fails does not stop a service.

use anyhow::Context;
use presenter_core::{StageState, StageTextMode, TimersState};
use presenter_kit::FailureStreak;
use presenter_persistence::{Repository, StoredSetting};
use tokio::sync::Mutex;

use crate::start::StageDriver;

/// They are changed during a service like a slide, so nobody audits them.
pub(crate) const LAYOUT: StoredSetting<String> = StoredSetting::text("feature.stage.layout");
pub(crate) const TEXT_MODE: StoredSetting<StageTextMode> =
    StoredSetting::text("feature.stage.text_mode");
pub(crate) const DRIVER: StoredSetting<StageDriver> = StoredSetting::text("feature.stage.driver");

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    pub(crate) place: StageState,
    pub(crate) driver: StageDriver,
    pub(crate) layout: String,
    pub(crate) text_mode: StageTextMode,
    pub(crate) timers: TimersState,
}

pub(crate) struct Keeper {
    repository: Repository,
    /// As the database has it. Held while it is written, so an older picture is
    /// never written over a newer one.
    stored: Mutex<Kept>,
    failures: FailureStreak,
}

impl Keeper {
    /// `now` = what a start with an empty database has.
    pub(crate) fn new(repository: Repository, now: Kept) -> Self {
        Self {
            repository,
            stored: Mutex::new(now),
            failures: FailureStreak::new(),
        }
    }

    pub(crate) fn repository(&self) -> &Repository {
        &self.repository
    }

    /// This is what was read: only what changes from now on is written.
    pub(crate) async fn read(&self, kept: Kept) {
        *self.stored.lock().await = kept;
    }

    /// Write what differs from the database. What fails stays different, and the
    /// next command or the next second tries it again.
    pub(crate) async fn store(&self, newest: impl Fn() -> Kept) {
        let mut stored = self.stored.lock().await;
        let newest = newest();
        if *stored == newest {
            return;
        }
        match self.write(&mut stored, newest).await {
            Ok(()) => {
                if let Some(failures) = self.failures.recovered() {
                    tracing::info!(failures, "what is on the stage is stored again");
                }
            }
            Err(err) => {
                if let Some(failures) = self.failures.failed() {
                    tracing::error!(
                        ?err,
                        failures,
                        "a restart would not know what is on the stage"
                    );
                }
            }
        }
    }

    /// The operator's ownership is stored before the slide and AbleSet's after
    /// it: a server that dies between them keeps a slide rather than clears one
    /// of the operator's.
    async fn write(&self, stored: &mut Kept, newest: Kept) -> anyhow::Result<()> {
        let repository = &self.repository;
        if newest.driver == StageDriver::Manual {
            self.write_driver(stored, newest.driver).await?;
        }
        if stored.place != newest.place {
            let written = repository.upsert_stage_state(&newest.place).await;
            written.context("the slide")?;
            stored.place = newest.place;
        }
        if newest.driver == StageDriver::AbleSet {
            self.write_driver(stored, newest.driver).await?;
        }
        if stored.layout != newest.layout {
            let written = repository.store_setting(&LAYOUT, &newest.layout).await;
            written.context("the layout")?;
            stored.layout = newest.layout;
        }
        if stored.text_mode != newest.text_mode {
            let written = repository.store_setting(&TEXT_MODE, &newest.text_mode);
            written.await.context("the text mode")?;
            stored.text_mode = newest.text_mode;
        }
        if stored.timers != newest.timers {
            let written = repository.upsert_timers_state(&newest.timers).await;
            written.context("the timers")?;
            stored.timers = newest.timers;
        }
        Ok(())
    }

    async fn write_driver(&self, stored: &mut Kept, driver: StageDriver) -> anyhow::Result<()> {
        if stored.driver != driver {
            let written = self.repository.store_setting(&DRIVER, &driver).await;
            written.context("who owns the stage")?;
            stored.driver = driver;
        }
        Ok(())
    }
}
