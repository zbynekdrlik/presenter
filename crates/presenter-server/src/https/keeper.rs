//! Keeps the certificate for the life of the process (#1011): serves the
//! stored one at once, decides when a new one is due, and spaces the attempts.
//!
//! - Due: at a random moment of the CA's suggested window (ARI, RFC 9773, asked
//!   every [`CHECK_EVERY`]), else when a third of the lifetime is left (the
//!   backstop Let's Encrypt recommends). Lifetimes are getting shorter, so it
//!   is never a fixed number of days.
//! - A failed attempt waits as Let's Encrypt recommends once the CA counted it
//!   (1, 10, 100 min, then a day, and never less than its `Retry-After`), or
//!   1, 10, 60 min when the CA counted nothing (DNS, the network).
//! - **Held back:** in production a new chain must lead to ISRG Root X1, the
//!   only root iOS 12.5 trusts (`trust`). One that does not is kept in
//!   `held.pem`, and the served one stays while it is valid and trusted. The
//!   CA is asked again once a week. [`TAKE_OVER`] before the served one ends,
//!   the held one takes over: an expired certificate fails on every device,
//!   an untrusted one only on the old ones. Without a valid trusted one
//!   (the first certificate, a broken file) the new one is served at once.
//!   Either way an ERROR a day and `/healthz` say so.
//! - The wait is on disk BEFORE the attempt, so no restart shortens it, and
//!   when it cannot be written there is no attempt. The limit this protects is
//!   5 certificates for the same name in 7 days.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use instant_acme::SuggestedWindow;

use super::acme::{redact, AcmeClient, Failure};
use super::cert::{CertInfo, CertSlot, Certificate};
use super::config::Secret;
use super::status::{HttpsStatus, Renewal};
use super::store::{Ari, Attempts, Store};
use super::trust::Trust;
use super::LOG_TARGET;
use crate::listen::should_log_event;

/// How often everything is looked at again: at least twice a day for ARI.
pub(super) const CHECK_EVERY: i64 = 6 * 60 * 60;
const MINUTE: i64 = 60;
const DAY: i64 = 24 * 60 * MINUTE;
/// What an attempt leaves when its process ends in the middle.
const INTERRUPTED: &str = "the attempt was interrupted";
/// No second certificate sooner than this after one was obtained.
const AFTER_SUCCESS: i64 = DAY;
/// While a new one is held back, the CA is asked again after this: its chain
/// may have changed back (its limit is 5 for one name in 7 days).
const WHILE_HELD: i64 = 7 * DAY;
/// When the held one replaces a served one that is about to end. An hour
/// leaves room for a device whose clock is ahead.
const TAKE_OVER: i64 = 60 * MINUTE;
/// The longest wait after a failure (the CA's longest limit refills within it).
const LONGEST_WAIT: i64 = 7 * DAY;
/// A stored wait further away than this comes from a wrong clock and is
/// ignored. Longer than any wait the code stores (at most [`LONGEST_WAIT`] and
/// [`WHILE_HELD`]), so a small step of the clock back never skips one.
const CLOCK_ERROR: i64 = 8 * DAY;

/// The wait after `failures` failed attempts in a row (at least 1).
fn retry_delay(failures: u32, counted_by_ca: bool) -> i64 {
    match (failures, counted_by_ca) {
        (0 | 1, _) => MINUTE,
        (2, _) => 10 * MINUTE,
        (_, false) => 60 * MINUTE,
        (3, true) => 100 * MINUTE,
        (_, true) => DAY,
    }
}

/// The wait after `failure`, the last of `attempts`.
fn wait_after(failure: &Failure, attempts: &Attempts) -> i64 {
    let failures = if failure.counted_by_ca {
        attempts.ca_failures
    } else {
        attempts.failures
    };
    let asked = failure
        .retry_after
        .map_or(0, |seconds| i64::try_from(seconds).unwrap_or(LONGEST_WAIT))
        .min(LONGEST_WAIT);
    retry_delay(failures, failure.counted_by_ca).max(asked)
}

/// When it is due: the chosen moment of the CA's window, never later than with
/// a sixth of the lifetime left (a window may be wrong, or old).
fn due_at(info: &CertInfo, suggested: Option<i64>) -> i64 {
    let latest = info.not_after - info.lifetime() / 6;
    suggested.map_or_else(|| info.backstop(), |at| at.min(latest))
}

/// A uniformly random moment of the window (RFC 9773 section 4.2).
fn pick(window: &SuggestedWindow, random: u64) -> i64 {
    let (start, end) = (window.start.unix_timestamp(), window.end.unix_timestamp());
    let length = u64::try_from(end - start).unwrap_or(0);
    start + i64::try_from(random % (length + 1)).unwrap_or(0)
}

impl Ari {
    /// Note the CA's window; a new one gets a random moment.
    fn note(&mut self, window: &SuggestedWindow) {
        let bounds = (window.start.unix_timestamp(), window.end.unix_timestamp());
        let mut random = [0u8; 8];
        if self.window != Some(bounds) && getrandom::getrandom(&mut random).is_ok() {
            self.chosen = Some(pick(window, u64::from_le_bytes(random)));
            self.window = Some(bounds);
        }
    }
}

pub(super) struct Keeper {
    name: String,
    store: Store,
    slot: Arc<CertSlot>,
    status: HttpsStatus,
    /// `None` without a DNS token: the stored certificate is served, no more.
    client: Option<AcmeClient>,
    /// Hidden in every error.
    secrets: Vec<Secret>,
    /// The root a new chain must lead to (`None` = not checked).
    trust: Option<Trust>,
    current: Option<Certificate>,
    /// A new certificate that could not be stored: served, stored later.
    unsaved: bool,
    /// A new one that old devices would not trust, and why.
    held: Option<(Certificate, String)>,
    /// The held one could not be stored yet.
    held_unsaved: bool,
    /// The held one is served, from memory: the trusted one is outside its
    /// time (its end is near, or the clock is wrong). Its file stays.
    serving_held: bool,
    /// Unix seconds of the last ERROR about an untrusted chain.
    chain_logged: Option<i64>,
    ari: Ari,
    no_token_logged: bool,
    /// Unix seconds of the last ERROR about the certificate's end.
    expiry_logged: Option<i64>,
    /// Problems with the stored files, for `/healthz`.
    certificate_error: Option<String>,
    attempts_error: Option<String>,
}

impl Keeper {
    pub(super) fn new(
        name: &str,
        store: Store,
        slot: Arc<CertSlot>,
        status: HttpsStatus,
        client: Option<AcmeClient>,
        secrets: Vec<Secret>,
    ) -> Self {
        Self {
            name: name.to_string(),
            store,
            slot,
            status,
            client,
            secrets,
            trust: None,
            current: None,
            unsaved: false,
            held: None,
            held_unsaved: false,
            serving_held: false,
            chain_logged: None,
            ari: Ari::default(),
            no_token_logged: false,
            expiry_logged: None,
            certificate_error: None,
            attempts_error: None,
        }
    }

    /// Hold back a new chain that does not lead to this root.
    pub(super) fn with_trust(mut self, trust: Option<Trust>) -> Self {
        self.trust = trust;
        self
    }

    pub(super) async fn run(mut self) {
        self.load();
        loop {
            let wait = self.step(Utc::now().timestamp()).await;
            let wait = u64::try_from(wait.clamp(1, CHECK_EVERY)).unwrap_or(1);
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    }

    /// Serve the stored certificate, without any network.
    pub(super) fn load(&mut self) {
        match self.store.certificate(&self.name) {
            Ok(Some(certificate)) => {
                tracing::info!(
                    target: LOG_TARGET, name = %self.name, root = %certificate.info.root,
                    not_after = certificate.info.not_after, "the stored certificate is served"
                );
                self.serve(certificate);
            }
            Ok(None) => {
                tracing::info!(target: LOG_TARGET, name = %self.name, "no stored certificate");
            }
            Err(error) => {
                tracing::warn!(target: LOG_TARGET, name = %self.name, %error, "no stored certificate is served");
                self.certificate_error = Some(error);
            }
        }
        match self.store.held(&self.name) {
            Ok(None) => {}
            Ok(Some(held)) => {
                let now = Utc::now().timestamp();
                let reason = self.check(&held, now).err().unwrap_or_default();
                self.held = Some((held, reason));
                self.release_held(now);
            }
            Err(error) => {
                tracing::warn!(target: LOG_TARGET, %error, "a held certificate is left alone");
                self.certificate_error.get_or_insert(error);
            }
        }
        self.show_chain(Utc::now().timestamp());
        // A crash here can only be seen by the next process.
        if let Ok(attempts) = self.store.attempts() {
            if attempts.last_error.as_deref() == Some(INTERRUPTED) {
                tracing::error!(
                    target: LOG_TARGET, failures = attempts.failures,
                    "the process ended during the last certificate attempt (a restart or a crash)"
                );
            }
        }
        self.show_store();
    }

    fn show_store(&self) {
        let account = self.client.as_ref().and_then(AcmeClient::open_files);
        let problems: Vec<String> = [
            self.certificate_error.clone(),
            self.attempts_error.clone(),
            self.store.open_files(),
            account,
        ]
        .into_iter()
        .flatten()
        .collect();
        self.status
            .set_store_error((!problems.is_empty()).then(|| problems.join("; ")));
    }

    fn serve(&mut self, certificate: Certificate) {
        self.slot.set(&certificate);
        self.status.set_certificate(certificate.info.clone());
        let id = certificate.ari_id().map(|id| id.to_string());
        let stored = self.store.ari().unwrap_or_default();
        self.ari = match id.is_some() && stored.certificate == id {
            true => stored,
            false => Ari::default(),
        };
        self.current = Some(certificate);
    }

    /// The certificate that is served now.
    pub(super) fn served(&self) -> Option<&Certificate> {
        match (&self.held, self.serving_held) {
            (Some((held, _)), true) => Some(held),
            _ => self.current.as_ref(),
        }
    }

    /// Whether old devices trust this chain (nothing is checked for a CA whose
    /// certificates no device trusts anyway).
    fn check(&self, certificate: &Certificate, now: i64) -> Result<(), String> {
        match &self.trust {
            Some(trust) => trust
                .verify(certificate, &self.name, now)
                .map_err(|why| format!("the chain does not lead to ISRG Root X1: {why}")),
            None => Ok(()),
        }
    }

    /// Whether the stored one is trusted: then it is never overwritten by an
    /// untrusted one, whatever the clock says.
    fn current_is_trusted(&self, now: i64) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| self.check(current, now).is_ok())
    }

    /// Whether the stored one may be served at `now`.
    fn current_in_time(&self, now: i64) -> bool {
        self.current.as_ref().is_some_and(|current| {
            let info = &current.info;
            (info.not_before..info.not_after - TAKE_OVER).contains(&now)
        })
    }

    /// Decide between the stored and the held one at `now`. A trusted held one
    /// replaces the stored one; so does an untrusted one when the stored one is
    /// not trusted either. Otherwise the held one is served FROM MEMORY only
    /// while the stored one is outside its time, and the stored one again as
    /// soon as it is inside: a wrong clock never replaces a trusted file.
    fn release_held(&mut self, now: i64) {
        let Some((held, _)) = &self.held else {
            return;
        };
        if now >= held.info.not_after {
            self.drop_held();
        } else if self.check(held, now).is_ok() || !self.current_is_trusted(now) {
            let held = held.clone();
            tracing::warn!(
                target: LOG_TARGET, name = %self.name, root = %held.info.root,
                not_after = held.info.not_after, "the held certificate is served from now on"
            );
            self.replace(held);
        } else {
            self.serve_held(!self.current_in_time(now));
        }
    }

    /// Serve the held one (`true`) or the stored one, in memory only.
    fn serve_held(&mut self, held: bool) {
        if held == self.serving_held {
            return;
        }
        self.serving_held = held;
        let Some(served) = self.served().cloned() else {
            return;
        };
        if held {
            tracing::warn!(
                target: LOG_TARGET, name = %self.name, not_after = served.info.not_after,
                "the trusted certificate is outside its time: the held one is served (not stored)"
            );
        } else {
            tracing::info!(target: LOG_TARGET, name = %self.name, "the trusted certificate is served again");
        }
        self.slot.set(&served);
        self.status.set_certificate(served.info.clone());
    }

    fn drop_held(&mut self) {
        self.serve_held(false);
        self.held = None;
        self.held_unsaved = false;
        if let Err(error) = self.store.remove_held() {
            tracing::warn!(target: LOG_TARGET, %error, "the held certificate's file could not be removed");
        }
    }

    /// Serve and store `certificate`, the new current one. A held one is
    /// over: its file goes once this one is stored (it may be the same one).
    fn replace(&mut self, certificate: Certificate) {
        self.held = None;
        self.held_unsaved = false;
        self.serving_held = false;
        self.serve(certificate);
        self.unsaved = true;
        self.save_unsaved();
    }

    /// Put the chain's state on `/healthz`, and log a problem once a day.
    fn show_chain(&mut self, now: i64) {
        let served = self.served();
        let error = served.and_then(|served| self.check(served, now).err());
        let held = self
            .held
            .as_ref()
            .filter(|_| !self.serving_held)
            .map(|(held, reason)| (held.info.clone(), reason.clone()));
        if error.is_none() && held.is_none() {
            self.chain_logged = None;
        } else if once_a_day(&mut self.chain_logged, now) {
            match (&error, &held) {
                (Some(reason), _) => {
                    tracing::error!(target: LOG_TARGET, name = %self.name, reason, "old devices do not trust the served chain");
                }
                (None, held) => {
                    let reason = held.as_ref().map(|(_, reason)| reason.as_str());
                    tracing::error!(
                        target: LOG_TARGET, name = %self.name, reason,
                        "the new certificate is held back: old devices would not trust it (the old one is still served)"
                    );
                }
            }
        }
        self.status.set_chain(error, held);
    }

    /// Do what is due at `now` (Unix seconds): the seconds until the next look,
    /// never later than the moment a held certificate takes over.
    pub(super) async fn step(&mut self, now: i64) -> i64 {
        self.status.set_checked(now);
        self.release_held(now);
        self.show_chain(now);
        let wait = self.renew_when_due(now).await;
        // A look at the moment the held one takes over (or the stored one
        // becomes valid again, after a wrong clock).
        let current = self.held.as_ref().and(self.current.as_ref());
        let change = current.and_then(|current| {
            let info = &current.info;
            [info.not_before - now, info.not_after - TAKE_OVER - now]
                .into_iter()
                .filter(|seconds| *seconds > 0)
                .min()
        });
        change.map_or(wait, |change| wait.min(change))
    }

    async fn renew_when_due(&mut self, now: i64) -> i64 {
        self.save_unsaved();
        self.ask_ari(now).await;
        self.warn_of_expiry(now);
        let attempts = match self.store.attempts() {
            Ok(attempts) => attempts,
            Err(error) => return self.no_store(&error),
        };
        self.show_store();
        // Without a certificate one is due right away.
        let due = self
            .current
            .as_ref()
            .map(|current| due_at(&current.info, self.ari.chosen));
        // An untrusted one in use is ordered again every week (the waits keep
        // it to that), not only when it is due.
        let untrusted = self
            .current
            .as_ref()
            .is_some_and(|current| self.check(current, now).is_err());
        let earliest = if untrusted { now } else { due.unwrap_or(now) };
        let start = earliest.max(not_before(&attempts, now));
        self.show(&attempts, due, (due.unwrap_or(now) <= now).then_some(start));
        if self.client.is_none() {
            if due.is_none_or(|due| due <= now) && !self.no_token_logged {
                self.no_token_logged = true;
                tracing::warn!(
                    target: LOG_TARGET, name = %self.name,
                    "a certificate is due, but there is no DNS token ({})", super::config::TOKEN_VAR
                );
            }
            return CHECK_EVERY;
        }
        if start > now {
            return (start - now).min(CHECK_EVERY);
        }
        self.attempt(attempts, now).await
    }

    /// One ERROR a day while the served certificate should have been renewed.
    fn warn_of_expiry(&mut self, now: i64) {
        let Some(info) = self.current.as_ref().map(|current| &current.info) else {
            return;
        };
        let due = due_at(info, self.ari.chosen);
        if now < info.warn_at(Some(due)) || !once_a_day(&mut self.expiry_logged, now) {
            return;
        }
        tracing::error!(
            target: LOG_TARGET, name = %self.name, not_after = info.not_after,
            days_left = (info.not_after - now).div_euclid(DAY),
            "the served certificate expires soon (or has expired) and was not renewed"
        );
    }

    async fn attempt(&mut self, before: Attempts, now: i64) -> i64 {
        let failures = before.failures.saturating_add(1);
        let mut attempts = Attempts {
            failures,
            ca_failures: before.ca_failures.saturating_add(1),
            not_before: now + retry_delay(before.ca_failures.saturating_add(1), true),
            last_error: Some(INTERRUPTED.to_string()),
            last_success: before.last_success,
        };
        if let Err(error) = self.store.save_attempts(&attempts) {
            return self.no_store(&error);
        }
        self.attempts_error = None;
        self.show_store();
        let Some(client) = &self.client else {
            return CHECK_EVERY;
        };
        // Every second retry leaves out the certificate it renews: a CA that
        // cannot place it must not block the renewal for good.
        let replaces = (before.failures % 2 == 0)
            .then(|| {
                // The held one has already replaced the served one at the CA.
                let held = self.held.as_ref().map(|(held, _)| held);
                held.or(self.current.as_ref()).and_then(Certificate::ari_id)
            })
            .flatten();
        let started = std::time::Instant::now();
        let result = client.obtain(replaces).await;
        let now = now + i64::try_from(started.elapsed().as_secs()).unwrap_or(0);
        let wait = match result {
            Ok(certificate) => {
                attempts = Attempts {
                    failures: 0,
                    ca_failures: 0,
                    not_before: now + self.obtained(certificate, now),
                    last_error: None,
                    last_success: Some(now),
                };
                CHECK_EVERY
            }
            Err(failure) => {
                let reason = redact(&failure.reason, &self.secrets);
                if !failure.counted_by_ca {
                    attempts.ca_failures = before.ca_failures;
                }
                let wait = wait_after(&failure, &attempts);
                log_failure(&before, &reason, failures, wait);
                attempts.not_before = now + wait;
                attempts.last_error = Some(reason);
                wait
            }
        };
        if let Err(error) = self.store.save_attempts(&attempts) {
            self.no_store(&error);
        }
        let due = self
            .current
            .as_ref()
            .map(|current| due_at(&current.info, self.ari.chosen));
        let next = (attempts.failures > 0).then_some(attempts.not_before);
        self.show(&attempts, due, next);
        wait.min(CHECK_EVERY)
    }

    /// Serve a new certificate, or hold it back: the seconds until the CA may
    /// be asked again.
    fn obtained(&mut self, certificate: Certificate, now: i64) -> i64 {
        let checked = self.check(&certificate, now);
        let wait = match checked {
            Err(reason) if self.current_is_trusted(now) => {
                self.serve_held(false);
                self.held = Some((certificate, reason));
                self.held_unsaved = true;
                self.save_unsaved();
                self.release_held(now);
                WHILE_HELD
            }
            _ => {
                tracing::info!(
                    target: LOG_TARGET, name = %self.name, root = %certificate.info.root,
                    not_after = certificate.info.not_after, "a new certificate is served"
                );
                let trusted = self.check(&certificate, now).is_ok();
                self.replace(certificate);
                if trusted {
                    AFTER_SUCCESS
                } else {
                    WHILE_HELD
                }
            }
        };
        self.show_chain(now);
        wait
    }

    /// Store what could not be stored yet. Until that works it is kept in
    /// memory (and never ordered again: the next attempt is a day away).
    fn save_unsaved(&mut self) {
        if let Some((held, _)) = self.held.as_ref().filter(|_| self.held_unsaved) {
            match self.store.save_held(held) {
                Ok(()) => {
                    self.held_unsaved = false;
                    self.certificate_error = None;
                }
                Err(error) => {
                    tracing::error!(target: LOG_TARGET, %error, "the held certificate could not be stored");
                    self.certificate_error =
                        Some(format!("the held certificate could not be stored: {error}"));
                }
            }
            self.show_store();
        }
        let Some(certificate) = self.current.as_ref().filter(|_| self.unsaved) else {
            return;
        };
        match self.store.save_certificate(certificate) {
            Ok(()) => {
                self.unsaved = false;
                self.certificate_error = None;
                // Saved: whatever was held before is over, also after a restart.
                if self.held.is_none() {
                    if let Err(error) = self.store.remove_held() {
                        tracing::warn!(target: LOG_TARGET, %error, "the held certificate's file could not be removed");
                    }
                }
            }
            Err(error) => {
                tracing::error!(target: LOG_TARGET, %error, "the new certificate is served but could not be stored");
                self.certificate_error =
                    Some(format!("the certificate could not be stored: {error}"));
            }
        }
        self.show_store();
    }

    /// Without the attempts' file the waits cannot be kept: ask the CA nothing.
    fn no_store(&mut self, error: &std::io::Error) -> i64 {
        tracing::error!(target: LOG_TARGET, %error, "the attempts cannot be read or stored: the CA is not asked");
        self.attempts_error = Some(format!("the attempts cannot be stored: {error}"));
        self.show_store();
        60 * MINUTE
    }

    /// Ask the CA when it suggests the renewal. The question is stored first
    /// (see [`Ari`]); when that fails, the CA is not asked.
    async fn ask_ari(&mut self, now: i64) {
        let (Some(client), Some(current)) = (&self.client, &self.current) else {
            return;
        };
        let fresh = |at: i64| (0..CHECK_EVERY).contains(&(now - at));
        if self.ari.checked_at.is_some_and(fresh) {
            return;
        }
        let Some(id) = current.ari_id() else {
            return;
        };
        self.ari.certificate = Some(id.to_string());
        self.ari.checked_at = Some(now);
        if let Err(error) = self.store.save_ari(&self.ari) {
            tracing::warn!(target: LOG_TARGET, %error, "the CA is not asked for its renewal window: the question cannot be stored");
            return;
        }
        match client.renewal_window(&id).await {
            Ok(None) => return,
            Ok(Some(window)) => self.ari.note(&window),
            Err(error) => {
                let error = redact(&error, &self.secrets);
                tracing::debug!(target: LOG_TARGET, %error, "no renewal information from the CA");
                return;
            }
        }
        tracing::debug!(target: LOG_TARGET, window = ?self.ari.window, chosen = self.ari.chosen, "the CA's renewal window");
        if let Err(error) = self.store.save_ari(&self.ari) {
            tracing::warn!(target: LOG_TARGET, %error, "the CA's renewal window could not be stored");
        }
    }

    fn show(&self, attempts: &Attempts, due_at: Option<i64>, next_attempt_at: Option<i64>) {
        self.status.set_renewal(Renewal {
            has_token: self.client.is_some(),
            failures: attempts.failures,
            last_error: attempts.last_error.clone(),
            due_at,
            next_attempt_at: next_attempt_at.filter(|_| self.client.is_some()),
        });
    }
}

/// The stored wait, ignored when only a wrong clock explains it.
fn not_before(attempts: &Attempts, now: i64) -> i64 {
    if attempts.not_before > now + CLOCK_ERROR {
        return now;
    }
    attempts.not_before
}

/// Whether a line that is logged once a day is due; notes it when it is.
fn once_a_day(last: &mut Option<i64>, now: i64) -> bool {
    if last.is_some_and(|at| (0..DAY).contains(&(now - at))) {
        return false;
    }
    *last = Some(now);
    true
}

/// The same reason again is a WARN only on the #484 power-of-two gate.
fn log_failure(before: &Attempts, reason: &str, failures: u32, wait: i64) {
    let repeated = before.last_error.as_deref() == Some(reason);
    if !repeated || should_log_event(u64::from(failures)) {
        tracing::warn!(target: LOG_TARGET, reason, failures, retry_in_s = wait, "no new certificate (what is served stays)");
    } else {
        tracing::debug!(target: LOG_TARGET, reason, failures, retry_in_s = wait, "still no new certificate");
    }
}

#[cfg(test)]
mod tests;
