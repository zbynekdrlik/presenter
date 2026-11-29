//! What `/healthz` says about the local HTTPS listener (#1011): a failure there
//! never touches port 80, so this is where it shows. No secret ever gets here
//! (the errors pass through `redact` first).

use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Value};

use super::cert::CertInfo;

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
    certificate: Option<CertInfo>,
    /// Why old devices do not trust the served chain.
    chain_error: Option<String>,
    /// A new certificate that is held back, and why.
    held: Option<(CertInfo, String)>,
    /// Why a task last stopped, and when (Unix seconds).
    task_failure: Option<(String, i64)>,
    /// Unix seconds of the certificate task's last look.
    checked_at: Option<i64>,
    /// A problem with the stored files.
    store_error: Option<String>,
    renewal: Renewal,
}

/// The certificate keeper's side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Renewal {
    pub(super) has_token: bool,
    pub(super) failures: u32,
    pub(super) last_error: Option<String>,
    /// Unix seconds: when the current certificate is due.
    pub(super) due_at: Option<i64>,
    /// Unix seconds: the earliest next attempt, while one is due.
    pub(super) next_attempt_at: Option<i64>,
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

    pub(super) fn set_certificate(&self, info: CertInfo) {
        self.update(|inner| inner.certificate = Some(info));
    }

    pub(super) fn set_chain(&self, error: Option<String>, held: Option<(CertInfo, String)>) {
        self.update(|inner| {
            inner.chain_error = error;
            inner.held = held;
        });
    }

    /// Shown for a day, also after the task runs again: it may be a loop.
    pub(super) fn set_checked(&self, now: i64) {
        self.update(|inner| inner.checked_at = Some(now));
    }

    pub(super) fn set_task_failure(&self, why: &str, now: i64) {
        self.update(|inner| inner.task_failure = Some((why.to_string(), now)));
    }

    pub(super) fn set_store_error(&self, error: Option<String>) {
        self.update(|inner| inner.store_error = error);
    }

    pub(super) fn set_renewal(&self, renewal: Renewal) {
        self.update(|inner| inner.renewal = renewal);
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
        let certificate = inner.certificate.as_ref().map(|info| {
            json!({
                "notAfter": rfc3339(info.not_after),
                "daysLeft": (info.not_after - now).div_euclid(DAY_SECS),
                "root": info.root,
            })
        });
        let problems = inner.problems(now);
        let texts: Vec<String> = problems
            .iter()
            .map(|(state, detail)| match detail {
                Some(detail) => format!("{state}: {detail}"),
                None => (*state).to_string(),
            })
            .chain(inner.store_error.clone())
            .collect();
        json!({
            "state": problems.first().map_or("serving", |(state, _)| *state),
            // Every problem, the worst first: a check must read all of them.
            "states": problems.iter().map(|(state, _)| *state).collect::<Vec<_>>(),
            "checkedAt": inner.checked_at.and_then(rfc3339),
            // For a monitor: whether a person is needed, and why.
            "ok": texts.is_empty(),
            "problem": (!texts.is_empty()).then(|| texts.join("; ")),
            "name": inner.name,
            "port": inner.port,
            "listenError": inner.listen_error,
            "certificate": certificate,
            "held": inner.held.as_ref().map(|(info, reason)| json!({
                "notAfter": rfc3339(info.not_after),
                "root": info.root,
                "reason": reason,
            })),
            "storeError": inner.store_error,
            "renewal": {
                "hasToken": inner.renewal.has_token,
                "failures": inner.renewal.failures,
                "lastError": inner.renewal.last_error,
                "dueAt": inner.renewal.due_at.and_then(rfc3339),
                "nextAttemptAt": inner.renewal.next_attempt_at.and_then(rfc3339),
            },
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
        let last_error = || self.renewal.last_error.clone();
        let Some(info) = &self.certificate else {
            problems.push(("noCertificate", last_error()));
            return problems;
        };
        if !self.listening {
            problems.push(("notListening", self.listen_error.clone()));
        }
        if now >= info.not_after || now < info.not_before {
            problems.push(("certificateNotValid", last_error()));
        } else if now >= info.warn_at(self.renewal.due_at) {
            problems.push(("certificateExpiring", last_error()));
        }
        if let Some(error) = &self.chain_error {
            problems.push(("chainNotTrusted", Some(error.clone())));
        }
        if let Some((_, reason)) = &self.held {
            problems.push(("renewalHeld", Some(reason.clone())));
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

    fn info() -> CertInfo {
        CertInfo {
            not_before: NOW - DAY_SECS,
            not_after: NOW + 10 * DAY_SECS + 5,
            root: "ISRG Root X1".into(),
        }
    }

    #[test]
    fn the_state_goes_from_no_certificate_to_serving_to_expired() {
        let status = HttpsStatus::new("app.example.org", 443);
        let state = |now| status.to_json(now)["state"].clone();
        assert_eq!(state(NOW), "noCertificate");
        assert_eq!(status.to_json(NOW)["certificate"], Value::Null);
        status.set_certificate(info());
        assert_eq!(state(NOW), "notListening");
        status.set_listening(Err("address in use".into()));
        assert_eq!(state(NOW), "notListening");
        assert_eq!(status.to_json(NOW)["listenError"], "address in use");
        status.set_listening(Ok(()));
        let body = status.to_json(NOW);
        assert_eq!(body["state"], "serving");
        assert_eq!(body["listenError"], Value::Null);
        assert_eq!(body["name"], "app.example.org");
        assert_eq!(body["port"], 443);
        assert_eq!(
            body["certificate"],
            json!({ "notAfter": "2027-01-25T08:00:05Z", "daysLeft": 10, "root": "ISRG Root X1" })
        );
        assert_eq!(state(NOW + 11 * DAY_SECS), "certificateNotValid");
        assert_eq!(
            status.to_json(NOW + 11 * DAY_SECS)["certificate"]["daysLeft"],
            -1
        );
        assert_eq!(state(NOW - 2 * DAY_SECS), "certificateNotValid");
    }

    #[test]
    fn the_renewal_and_the_store_problem_show() {
        let status = HttpsStatus::new("app.example.org", 443);
        status.set_store_error(Some("broken".into()));
        status.set_renewal(Renewal {
            has_token: true,
            failures: 2,
            last_error: Some("why".into()),
            due_at: Some(NOW),
            next_attempt_at: Some(NOW + 60),
        });
        let body = status.to_json(NOW);
        assert_eq!(body["storeError"], "broken");
        assert_eq!(
            body["renewal"],
            json!({
                "hasToken": true, "failures": 2, "lastError": "why",
                "dueAt": "2027-01-15T08:00:00Z", "nextAttemptAt": "2027-01-15T08:01:00Z",
            })
        );
        status.set_store_error(None);
        assert_eq!(status.to_json(NOW)["storeError"], Value::Null);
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

    #[test]
    fn a_certificate_that_should_have_been_renewed_is_expiring() {
        let status = HttpsStatus::new("app.example.org", 443);
        status.set_listening(Ok(()));
        let state = |now| status.to_json(now)["state"].clone();
        for (days, due, warn) in [(90, 60, 65), (45, 30, 32), (90, 75, 80), (90, 1, 6)] {
            status.set_certificate(CertInfo {
                not_before: NOW,
                not_after: NOW + days * DAY_SECS,
                root: String::new(),
            });
            status.set_renewal(Renewal {
                due_at: Some(NOW + due * DAY_SECS),
                ..Renewal::default()
            });
            assert_eq!(state(NOW + due * DAY_SECS), "serving", "{days} {due}");
            let warn = NOW + warn * DAY_SECS;
            assert_eq!(state(warn - DAY_SECS / 2 - 1), "serving", "{days} {due}");
            assert_eq!(
                state(warn + DAY_SECS),
                "certificateExpiring",
                "{days} {due}"
            );
            let end = NOW + days * DAY_SECS;
            assert_eq!(state(end - 1), "certificateExpiring");
            assert_eq!(state(end), "certificateNotValid");
        }
    }

    #[test]
    fn one_field_says_whether_a_person_is_needed_and_why() {
        let status = HttpsStatus::new("app.example.org", 443);
        let body = status.to_json(NOW);
        assert_eq!(body["ok"], false);
        assert_eq!(body["problem"], "noCertificate");
        status.set_certificate(info());
        status.set_listening(Err("address in use".into()));
        let body = status.to_json(NOW);
        assert_eq!(body["problem"], "notListening: address in use");
        status.set_listening(Ok(()));
        let body = status.to_json(NOW);
        assert_eq!(
            (&body["ok"], &body["problem"]),
            (&json!(true), &Value::Null)
        );
        status.set_store_error(Some("its mode".into()));
        let body = status.to_json(NOW);
        assert_eq!(
            (&body["ok"], &body["state"]),
            (&json!(false), &json!("serving"))
        );
        assert_eq!(body["problem"], "its mode");
        let bad = HttpsStatus::misconfigured("the port").to_json(NOW);
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["problem"], "misconfigured: the port");
    }

    #[test]
    fn every_state_is_listed_not_only_the_worst() {
        let status = HttpsStatus::new("app.example.org", 443);
        status.set_listening(Ok(()));
        status.set_certificate(info());
        assert_eq!(status.to_json(NOW)["states"], json!([]), "serving");
        status.set_renewal(Renewal {
            due_at: Some(NOW - 9 * DAY_SECS),
            ..Renewal::default()
        });
        status.set_chain(Some("no X1".into()), None);
        let body = status.to_json(NOW);
        assert_eq!(body["state"], "certificateExpiring");
        assert_eq!(
            body["states"],
            json!(["certificateExpiring", "chainNotTrusted"])
        );
        let bad = HttpsStatus::misconfigured("the port").to_json(NOW);
        assert_eq!(bad["states"], json!(["misconfigured"]));
    }
}
