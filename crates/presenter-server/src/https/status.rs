//! What `/healthz` says about the local HTTPS listener (#1011): a failure there
//! never touches port 80, so this is where it shows. No secret ever gets here
//! (the errors pass through `redact` first).

use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Value};

const DAY_SECS: i64 = 24 * 60 * 60;

/// The state shared by the listener, the certificate keeper and `/healthz`.
#[derive(Clone)]
pub struct HttpsStatus(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    name: Option<String>,
    port: Option<u16>,
    /// Why HTTPS is off although a name is set.
    misconfigured: Option<String>,
    listening: bool,
    listen_error: Option<String>,
    /// Until when the certificate is good (Unix seconds).
    until: Option<i64>,
    /// Why there is no certificate, no newer one, or one that old devices do
    /// not trust: the words of `wstack_https`.
    certificate_error: Option<String>,
    /// Why the listener last stopped, and when (Unix seconds).
    task_failure: Option<(String, i64)>,
}

impl HttpsStatus {
    pub(super) fn new(name: &str, port: u16) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            name: Some(name.to_string()),
            port: Some(port),
            ..Inner::default()
        })))
    }

    pub(super) fn misconfigured(reason: &str) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            misconfigured: Some(reason.to_string()),
            ..Inner::default()
        })))
    }

    fn update(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// `Ok` = listening; `Err` = why not.
    pub(super) fn set_listening(&self, result: Result<(), String>) {
        self.update(|inner| {
            inner.listening = result.is_ok();
            inner.listen_error = result.err();
        });
    }

    /// What `wstack_https` says of the certificate.
    pub(super) fn set_certificate(&self, until: Option<u64>, error: Option<String>) {
        self.update(|inner| {
            inner.until = until.and_then(|until| i64::try_from(until).ok());
            inner.certificate_error = error;
        });
    }

    /// Shown for a day, also after the listener runs again: it may be a loop.
    pub(super) fn set_task_failure(&self, why: &str, now: i64) {
        self.update(|inner| inner.task_failure = Some((why.to_string(), now)));
    }

    /// The `https` object of `/healthz` at `now` (Unix seconds).
    pub(crate) fn to_json(&self, now: i64) -> Value {
        let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reason) = &inner.misconfigured {
            return json!({
                "state": "misconfigured",
                "states": ["misconfigured"],
                "ok": false,
                "problem": format!("misconfigured: {reason}"),
                "error": reason,
            });
        }
        let certificate = inner.until.map(|until| {
            json!({
                "notAfter": rfc3339(until),
                "daysLeft": (until - now).div_euclid(DAY_SECS),
            })
        });
        let problems = inner.problems(now);
        let texts: Vec<String> = problems
            .iter()
            .map(|(state, detail)| match detail {
                Some(detail) => format!("{state}: {detail}"),
                None => (*state).to_string(),
            })
            .collect();
        json!({
            "state": problems.first().map_or("serving", |(state, _)| *state),
            // Every problem, the worst first: a check must read all of them.
            "states": problems.iter().map(|(state, _)| *state).collect::<Vec<_>>(),
            // For a monitor: whether a person is needed, and why.
            "ok": texts.is_empty(),
            "problem": (!texts.is_empty()).then(|| texts.join("; ")),
            "name": inner.name,
            "port": inner.port,
            "listenError": inner.listen_error,
            "certificate": certificate,
        })
    }
}

impl Inner {
    /// Everything that is wrong, the worst first: one problem never hides
    /// another. Each is a state with its detail.
    fn problems(&self, now: i64) -> Vec<(&'static str, Option<String>)> {
        let mut problems = Vec::new();
        if let Some((why, at)) = &self.task_failure {
            if now < at + DAY_SECS {
                problems.push(("taskFailed", Some(why.clone())));
            }
        }
        let error = self.certificate_error.clone();
        let Some(until) = self.until else {
            problems.push(("noCertificate", error));
            return problems;
        };
        if !self.listening {
            problems.push(("notListening", self.listen_error.clone()));
        }
        if now >= until {
            problems.push(("certificateNotValid", error));
        } else if error.is_some() {
            problems.push(("certificateProblem", error));
        }
        problems
    }
}

fn rfc3339(unix: i64) -> Option<String> {
    DateTime::from_timestamp(unix, 0).map(|at| at.to_rfc3339_opts(SecondsFormat::Secs, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    const END: i64 = NOW + 10 * DAY_SECS + 5;

    fn with_certificate(error: Option<&str>) -> HttpsStatus {
        let status = HttpsStatus::new("app.example.org", 443);
        status.set_certificate(u64::try_from(END).ok(), error.map(Into::into));
        status
    }

    #[test]
    fn the_state_goes_from_no_certificate_to_serving_to_expired() {
        let status = HttpsStatus::new("app.example.org", 443);
        status.set_certificate(None, Some("nobody gave one".into()));
        let body = status.to_json(NOW);
        assert_eq!(body["problem"], "noCertificate: nobody gave one");
        assert_eq!(body["certificate"], Value::Null);
        let status = with_certificate(None);
        assert_eq!(status.to_json(NOW)["state"], "notListening");
        status.set_listening(Err("address in use".into()));
        let body = status.to_json(NOW);
        assert_eq!(body["problem"], "notListening: address in use");
        assert_eq!(body["listenError"], "address in use");
        status.set_listening(Ok(()));
        assert_eq!(
            status.to_json(NOW),
            json!({
                "state": "serving", "states": [], "ok": true, "problem": null,
                "name": "app.example.org", "port": 443, "listenError": null,
                "certificate": { "notAfter": "2027-01-25T08:00:05Z", "daysLeft": 10 },
            })
        );
        assert_eq!(status.to_json(END - 1)["state"], "serving");
        let ended = status.to_json(END);
        assert_eq!(ended["state"], "certificateNotValid");
        assert_eq!(ended["certificate"]["daysLeft"], 0);
    }

    #[test]
    fn every_problem_is_listed_not_only_the_worst() {
        let status = with_certificate(Some("old devices do not trust it"));
        let body = status.to_json(NOW);
        assert_eq!(body["ok"], false);
        assert_eq!(
            body["states"],
            json!(["notListening", "certificateProblem"])
        );
        assert_eq!(
            body["problem"],
            "notListening; certificateProblem: old devices do not trust it"
        );
        status.set_listening(Ok(()));
        assert_eq!(status.to_json(NOW)["state"], "certificateProblem");
        status.set_certificate(u64::try_from(END).ok(), None);
        assert_eq!(status.to_json(NOW)["state"], "serving");
    }

    #[test]
    fn a_bad_setting_shows_its_reason_only() {
        assert_eq!(
            HttpsStatus::misconfigured("the port").to_json(NOW),
            json!({
                "state": "misconfigured", "states": ["misconfigured"], "ok": false,
                "problem": "misconfigured: the port", "error": "the port",
            })
        );
    }
}
