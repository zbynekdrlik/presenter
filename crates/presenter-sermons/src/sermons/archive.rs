//! #940 (owner 2026-11-12: "kázne staršie ako mesiac by sa mali do archívu
//! presúvať samy"): a sermon whose service date is more than a month past
//! leaves the active list on its own — into the #874 archive, never a delete,
//! so the Prepared tab can bring it back. The date is a parameter, so tests
//! choose "today".
//!
//! A sermon is archived automatically ONCE, when its date crosses the cutoff:
//! the cutoff of the last complete pass is kept (`sermons.autoArchivedThrough`,
//! a site-local app setting) and the next pass takes only the dates from there
//! on. So a sermon the preacher restored stays restored.

use chrono::{Days, NaiveDate};
use presenter_kit::{local_today, ticker_after};
use presenter_persistence::StoredSetting;
use tokio::time::Duration;
use tracing::{info, warn};

use super::{Sermons, LOG_TARGET};
use crate::slides_changed;

/// "More than a month": a sermon older than this many days is archived
/// (31 days → archived, 30 → kept).
const ARCHIVE_AFTER_DAYS: u64 = 30;

/// The cutoff of the last complete pass: dates before it were handled.
pub(super) const ARCHIVED_THROUGH: StoredSetting<NaiveDate> =
    StoredSetting::text("sermons.autoArchivedThrough");

/// How often the task looks whether the local date moved on.
const DAY_CHECK: Duration = Duration::from_secs(3600);

/// The first service date that stays active on `today`.
fn archive_cutoff(today: NaiveDate) -> NaiveDate {
    today
        .checked_sub_days(Days::new(ARCHIVE_AFTER_DAYS))
        .unwrap_or(NaiveDate::MIN)
}

impl Sermons {
    /// Archive every active sermon dated before [`archive_cutoff`]`(today)`
    /// that no earlier pass handled. Answers how many were archived; one that
    /// fails is logged, the rest still go, and the mark stays where it was so
    /// the next pass tries it again.
    ///
    /// # Errors
    /// The database could not be read, or the mark not stored.
    pub async fn archive_old(&self, today: NaiveDate) -> anyhow::Result<usize> {
        let cutoff = archive_cutoff(today);
        // An unreadable mark counts as none: every older sermon is looked at once more.
        let from = self
            .repository
            .setting_if_readable(&ARCHIVED_THROUGH)
            .await?;
        if from.is_some_and(|from| from >= cutoff) {
            return Ok(0);
        }
        let old = self.repository.active_sermons_dated(from, cutoff).await?;
        let mut archived = 0;
        let mut failed = false;
        for (id, service_date) in old {
            match self.repository.archive_bible_presentation(id).await {
                Ok(()) => {
                    (self.tell)(slides_changed(id));
                    archived += 1;
                    info!(
                        target: LOG_TARGET,
                        sermon_id = %id,
                        %service_date,
                        %today,
                        "sermon archived automatically (older than a month)"
                    );
                }
                Err(err) => {
                    failed = true;
                    warn!(
                        target: LOG_TARGET,
                        sermon_id = %id,
                        %service_date,
                        ?err,
                        "automatic sermon archive failed"
                    );
                }
            }
        }
        if !failed {
            self.repository
                .store_setting(&ARCHIVED_THROUGH, &cutoff)
                .await?;
        }
        Ok(archived)
    }

    async fn archive_old_logged(&self, today: NaiveDate) {
        if let Err(err) = self.archive_old(today).await {
            warn!(target: LOG_TARGET, %today, ?err, "sermon archive pass failed");
        }
    }

    /// One pass at once, then one whenever the server's date has changed (it
    /// looks every hour). Never ends.
    pub async fn keep_archive(self) {
        let mut last = local_today();
        self.archive_old_logged(last).await;
        let mut ticker = ticker_after(DAY_CHECK, DAY_CHECK);
        loop {
            ticker.tick().await;
            let today = local_today();
            if today != last {
                last = today;
                self.archive_old_logged(today).await;
            }
        }
    }
}
