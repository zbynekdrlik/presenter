//! The live check of the two listening providers (#852 C7a), run after each
//! site's deploy (`POST /listen/providers/check`, `scripts/deploy/
//! check_listen_providers.py`): Soniox connects only when a mic is voiced and
//! Gemini only when a guest listens, so without it a bad key or a removed
//! model would show only during a service.
//!
//! One short connection per configured provider, through the sessions' own
//! `conn` / `wire` code (same URL, key, model, start message and error
//! classes) and no audio at all. What counts as accepted is what the raw
//! probe proved (#852 "FINDING C7a"):
//! - Soniox: config + end is answered 400 "No audio received."
//!   ([`SonioxError::is_no_audio`]), in the probe only once the key, the model
//!   and the sample rate were accepted. Neither the upgrade (it succeeds
//!   with a bad key) nor the empty first response (a bad sample rate gets one)
//!   is a pass.
//! - Gemini: `setupComplete`.
//!
//! **`ok` does not prove that the account has a balance.** Soniox answering a
//! 402 to this check is [`Outcome::Rejected`], but nothing proves that it
//! checks the balance before it answers "No audio received.": an empty
//! account cannot be produced on purpose, and its recorded 402 (27.11.2026)
//! came from the text-to-speech socket. Gemini's balance is unproven too.
//!
//! The check shares no state with the running sessions and touches neither
//! the daily caps nor the cost meter. One check runs at a time, in its own
//! task (a caller that goes away does not stop it), and its result is reused
//! for [`REUSE`]: repeated calls cannot open many connections.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use presenter_core::listen::context::{context_terms, ContextInputs, ContextTerms};
use serde::Serialize;
use tokio::sync::{mpsc, Mutex};
use tokio::task::{AbortHandle, JoinError};
use tokio::time::Instant;

use super::soniox::config::SonioxEnv;
use super::soniox::conn::{self as soniox_conn, ConnCommand, ConnectError, Connector};
use super::soniox::machine::Report;
use super::soniox::wire::{self as soniox_wire, redact, ErrorClass};
use super::translate::config::GeminiEnv;
use super::translate::conn::{self as gemini_conn, ConnEvent};
use super::translate::stats::SegmentTimes;
use super::translate::wire::{self as gemini_wire, CloseClass};

const TARGET: &str = "presenter::listen::providers";
/// The longest check of one provider; both run at the same time.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest wait for the Soniox context (a busy database), then the fixed
/// terms are sent. It is part of [`CHECK_TIMEOUT`], so Soniox may then have
/// only 8 s to answer.
const CONTEXT_TIMEOUT: Duration = Duration::from_secs(2);
/// A result (good or bad) answers the calls of this long after it.
const REUSE: Duration = Duration::from_secs(60);
/// The offered language the Gemini setup names.
const GEMINI_LANGUAGE: &str = "en";
/// The longest error text in a result (characters).
const ERROR_CHARS: usize = 200;
/// Events of one connection (a check reads only the first few).
const EVENTS: usize = 16;

/// What one provider answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Outcome {
    /// The start was accepted. It does not prove a balance (module doc).
    Ok,
    /// No key on this box: nothing was opened.
    NotConfigured,
    /// The provider refused the key, the model, the balance or our request:
    /// a person must fix it.
    Rejected,
    /// The network, a timeout, a rate limit or quota, or a provider fault.
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderResult {
    pub(crate) result: Outcome,
    pub(crate) model: String,
    /// What the provider said, short, on one line and without the key.
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProvidersReport {
    pub(crate) soniox: ProviderResult,
    pub(crate) gemini: ProviderResult,
}

/// The check (a cheap clone of one `Arc`).
#[derive(Clone)]
pub(crate) struct ProviderChecks {
    inner: Arc<Inner>,
}

struct Inner {
    soniox: SonioxEnv,
    soniox_connector: Arc<dyn Connector>,
    gemini: GeminiEnv,
    gemini_connector: Arc<dyn Connector>,
    /// The last result and when it came; held for the whole check, so the
    /// callers meanwhile wait for it and take its result.
    last: Mutex<Option<(Instant, ProvidersReport)>>,
}

/// The outcome and, unless it is `Ok`, what happened (key not removed yet).
type Answer = (Outcome, Option<String>);

impl ProviderChecks {
    /// The real providers over TCP + TLS.
    pub(crate) fn production(soniox: SonioxEnv, gemini: GeminiEnv) -> Self {
        let connector: Arc<dyn Connector> = Arc::new(soniox_conn::TlsConnector);
        Self::new(soniox, Arc::clone(&connector), gemini, connector)
    }

    pub(crate) fn new(
        soniox: SonioxEnv,
        soniox_connector: Arc<dyn Connector>,
        gemini: GeminiEnv,
        gemini_connector: Arc<dyn Connector>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                soniox,
                soniox_connector,
                gemini,
                gemini_connector,
                last: Mutex::new(None),
            }),
        }
    }

    /// The result of the check running now, of one in the last [`REUSE`], or
    /// of a new one. `context` = the Soniox context, read only for a new one
    /// with a Soniox key.
    pub(crate) async fn check(
        &self,
        context: impl Future<Output = ContextTerms> + Send + 'static,
    ) -> Result<ProvidersReport, JoinError> {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move { inner.check(context).await }).await
    }
}

impl Inner {
    async fn check(&self, context: impl Future<Output = ContextTerms>) -> ProvidersReport {
        let mut last = self.last.lock().await;
        if let Some((at, report)) = last.as_ref().filter(|(at, _)| at.elapsed() < REUSE) {
            tracing::info!(target: TARGET, age_ms = millis(at.elapsed()), "provider check asked again, the last result is reused");
            return report.clone();
        }
        let (soniox, gemini) = tokio::join!(
            finish(
                "soniox",
                &self.soniox.model,
                self.soniox.key.as_deref(),
                check_soniox(&self.soniox, &self.soniox_connector, context),
            ),
            finish(
                "gemini",
                &self.gemini.model,
                self.gemini.key.as_deref(),
                check_gemini(&self.gemini, &self.gemini_connector),
            ),
        );
        let report = ProvidersReport { soniox, gemini };
        *last = Some((Instant::now(), report.clone()));
        report
    }
}

/// Runs one provider's check within [`CHECK_TIMEOUT`], cleans its text and
/// logs it.
async fn finish(
    provider: &'static str,
    model: &str,
    key: Option<&str>,
    check: impl Future<Output = Answer>,
) -> ProviderResult {
    let started = Instant::now();
    let (result, error) = match tokio::time::timeout(CHECK_TIMEOUT, check).await {
        Ok(answer) => answer,
        Err(_) => (
            Outcome::Unreachable,
            Some(format!("no answer within {} s", CHECK_TIMEOUT.as_secs())),
        ),
    };
    let error = error.map(|text| short(&text, key));
    let text = error.as_deref().unwrap_or("");
    let took_ms = millis(started.elapsed());
    match result {
        Outcome::Ok | Outcome::NotConfigured => {
            tracing::info!(target: TARGET, provider, model, result = ?result, took_ms, error = text, "listening provider checked");
        }
        Outcome::Rejected | Outcome::Unreachable => {
            tracing::warn!(target: TARGET, provider, model, result = ?result, took_ms, error = text, "listening provider check failed");
        }
    }
    ProviderResult {
        result,
        model: model.to_string(),
        error,
    }
}

/// Config, end, then the first answer that decides.
async fn check_soniox(
    env: &SonioxEnv,
    connector: &Arc<dyn Connector>,
    context: impl Future<Output = ContextTerms>,
) -> Answer {
    let req = match soniox_conn::request(env) {
        Ok(req) => req,
        Err(error) => return no_request(&error, |status| soniox_class(status_class(status))),
    };
    let context = match tokio::time::timeout(CONTEXT_TIMEOUT, context).await {
        Ok(context) => context,
        Err(_) => {
            tracing::warn!(target: TARGET, limit_ms = millis(CONTEXT_TIMEOUT), "today's references and tips were not read in time — the check sends the fixed terms only");
            context_terms(&ContextInputs::default())
        }
    };
    let (reports_tx, mut reports) = mpsc::channel(EVENTS);
    let (commands, abort) =
        soniox_conn::spawn_connection(1, Arc::clone(connector), req, reports_tx);
    let _connection = Connection(abort);
    // An unbounded send fails only once the task ended; its report says why.
    let _ = commands.send(ConnCommand::Config(env.start_message(context)));
    let _ = commands.send(ConnCommand::End);
    while let Some(report) = reports.recv().await {
        match report {
            Report::Connected { .. } => {}
            Report::ConnectFailed { status, error, .. } => {
                return (soniox_class(status_class(status)), Some(error));
            }
            Report::Response { resp, .. } => match &resp.error {
                Some(error) if error.is_no_audio() => return (Outcome::Ok, None),
                Some(error) => {
                    let class = soniox_wire::classify(error);
                    return (soniox_class(class), Some(error.describe()));
                }
                None if resp.finished => return (Outcome::Ok, None),
                // The empty first response: not a pass yet.
                None => {}
            },
            Report::Closed { code, reason, .. } => {
                let class = code.map_or(ErrorClass::Unknown, |code| {
                    soniox_wire::classify_close(code, &reason)
                });
                return (soniox_class(class), Some(closed(code, &reason)));
            }
        }
    }
    ended()
}

/// The setup, then the first answer that decides.
async fn check_gemini(env: &GeminiEnv, connector: &Arc<dyn Connector>) -> Answer {
    let req = match gemini_conn::request(env) {
        Ok(req) => req,
        Err(error) => return no_request(&error, gemini_status),
    };
    let setup = gemini_wire::setup_message(&env.model, GEMINI_LANGUAGE, &env.context, None);
    let (events_tx, mut events) = mpsc::channel(EVENTS);
    // Its own timings: the running sessions' ones are not touched. The sender
    // is kept to the end, as dropping it ends the connection.
    let times = SegmentTimes::default();
    let (_messages, abort) =
        gemini_conn::spawn(1, Arc::clone(connector), req, setup, events_tx, times);
    let _connection = Connection(abort);
    while let Some(event) = events.recv().await {
        match event {
            ConnEvent::Message { message, .. } if message.setup_complete => {
                return (Outcome::Ok, None);
            }
            ConnEvent::Message { .. } => {}
            ConnEvent::Failed { status, error, .. } => {
                return (gemini_status(status), Some(error));
            }
            ConnEvent::Closed { code, reason, .. } => {
                let refused = gemini_wire::classify_close(code, &reason) == CloseClass::Fatal
                    || gemini_wire::names_empty_balance(&reason);
                return (refused_if(refused), Some(closed(code, &reason)));
            }
        }
    }
    ended()
}

/// No key = not configured; a URL or key that makes no request is our
/// config's fault, by its status ([`ConnectError::status`]).
fn no_request(error: &ConnectError, outcome: impl Fn(Option<u16>) -> Outcome) -> Answer {
    match error {
        ConnectError::NoKey => (Outcome::NotConfigured, Some(error.to_string())),
        _ => (outcome(error.status()), Some(error.to_string())),
    }
}

fn status_class(status: Option<u16>) -> ErrorClass {
    soniox_wire::classify_status(status)
}

/// What stops a Soniox session is a refusal; what it retries is not.
fn soniox_class(class: ErrorClass) -> Outcome {
    refused_if(class.stop_reason().is_some())
}

/// The same for Gemini's upgrade; 402 is Google's documented answer to an
/// empty prepaid credit, which a session only retries.
fn gemini_status(status: Option<u16>) -> Outcome {
    refused_if(status == Some(402) || gemini_wire::classify_status(status).is_some())
}

fn refused_if(refused: bool) -> Outcome {
    if refused {
        Outcome::Rejected
    } else {
        Outcome::Unreachable
    }
}

fn closed(code: Option<u16>, reason: &str) -> String {
    match code {
        Some(code) => format!("closed {code} \"{reason}\""),
        None => format!("connection lost \"{reason}\""),
    }
}

/// The connection task ended without a report (it always sends one).
fn ended() -> Answer {
    let text = "the connection ended without an answer".to_string();
    (Outcome::Unreachable, Some(text))
}

/// Without the key (removed before the text is cut), on one line, at most
/// [`ERROR_CHARS`] characters.
fn short(text: &str, key: Option<&str>) -> String {
    redact(text, key.unwrap_or_default())
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(ERROR_CHARS)
        .collect()
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Ends the connection task however the check ends (a timeout too).
struct Connection(AbortHandle);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
pub(crate) mod tests;
