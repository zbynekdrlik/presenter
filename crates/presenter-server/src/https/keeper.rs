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
/// A stored wait beyond this comes from a wrong clock and is ignored (the CA's
/// longest limit refills within it).
const LONGEST_WAIT: i64 = 7 * DAY;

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

    /// Do what is due at `now` (Unix seconds): the seconds until the next look.
    pub(super) async fn step(&mut self, now: i64) -> i64 {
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
        let start = due.unwrap_or(now).max(not_before(&attempts, now));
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
            .then(|| self.current.as_ref().and_then(Certificate::ari_id))
            .flatten();
        let started = std::time::Instant::now();
        let result = client.obtain(replaces).await;
        let now = now + i64::try_from(started.elapsed().as_secs()).unwrap_or(0);
        let wait = match result {
            Ok(certificate) => {
                attempts = Attempts {
                    failures: 0,
                    ca_failures: 0,
                    not_before: now + AFTER_SUCCESS,
                    last_error: None,
                    last_success: Some(now),
                };
                self.obtained(certificate);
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

    fn obtained(&mut self, certificate: Certificate) {
        tracing::info!(
            target: LOG_TARGET, name = %self.name, root = %certificate.info.root,
            not_after = certificate.info.not_after, "a new certificate is served"
        );
        self.serve(certificate);
        self.unsaved = true;
        self.save_unsaved();
    }

    /// Store the new certificate. Until that works it is served from memory
    /// (and never ordered again: the next attempt is at least a day away).
    fn save_unsaved(&mut self) {
        let Some(certificate) = self.current.as_ref().filter(|_| self.unsaved) else {
            return;
        };
        match self.store.save_certificate(certificate) {
            Ok(()) => {
                self.unsaved = false;
                self.certificate_error = None;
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
    if attempts.not_before > now + LONGEST_WAIT {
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
