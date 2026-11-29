//! Keeps the two HTTPS tasks going (#1011): one that panics or ends is logged,
//! shown on `/healthz`, and started again after a growing delay. The keeper
//! starts from its STORED waits, so no crash loop can get past the CA's limits.
//!
//! This works only where a panic unwinds (tests, dev builds). Release builds
//! use `panic = "abort"`: there a panic ends the whole server, port 80 too, and
//! systemd starts it again. So what could make instant-acme panic is refused
//! before it gets there (`config::is_request_url`, `acme::CaHttp`), and a wait
//! is stored before every question to the CA.

use std::any::Any;
use std::future::Future;
use std::time::Duration;

use super::acme::redact;
use super::config::Secret;
use super::status::HttpsStatus;
use super::LOG_TARGET;

const FIRST_DELAY: Duration = Duration::from_secs(60);
const LONGEST_DELAY: Duration = Duration::from_secs(60 * 60);

pub(super) struct Supervisor {
    pub(super) task: &'static str,
    pub(super) status: HttpsStatus,
    /// Hidden in a panic's text.
    pub(super) secrets: Vec<Secret>,
}

impl Supervisor {
    /// Run what `make` makes, for the life of the process. `failed` is told
    /// every time a run ends.
    pub(super) async fn run<F>(self, mut make: impl FnMut() -> F, failed: impl Fn(&str))
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut delay = FIRST_DELAY;
        let mut runs = 1u32;
        loop {
            let why = match tokio::spawn(make()).await {
                Ok(()) => "it ended".to_string(),
                Err(err) => match err.try_into_panic() {
                    Ok(panic) => format!("a bug: {}", panic_text(panic.as_ref())),
                    Err(_) => "it was cancelled".to_string(),
                },
            };
            let why = redact(&format!("the {} stopped: {why}", self.task), &self.secrets);
            failed(&why);
            self.status
                .set_task_failure(&why, chrono::Utc::now().timestamp());
            tracing::error!(
                target: LOG_TARGET, %why, runs, restart_in_s = delay.as_secs(),
                "a task of the local HTTPS stopped (port 80 is not affected)"
            );
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(LONGEST_DELAY);
            runs = runs.saturating_add(1);
        }
    }
}

fn panic_text(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no text")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::time::Instant;

    #[tokio::test(start_paused = true)]
    async fn a_stopped_task_starts_again_after_a_growing_bounded_delay() {
        let starts = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::new(Mutex::new(Vec::new()));
        let status = HttpsStatus::new("app.example.org", 443);
        let supervisor = Supervisor {
            task: "test task",
            status: status.clone(),
            secrets: vec![Secret::new("tttt")],
        };
        let (made, heard) = (starts.clone(), told.clone());
        let make = move || {
            let mut starts = made.lock().expect("starts");
            starts.push(Instant::now());
            let run = starts.len();
            async move {
                match run {
                    1 => panic!("with tttt in it"),
                    2 => {}
                    3 => std::panic::panic_any(7),
                    _ => panic!("{}", "again"),
                }
            }
        };
        let failed = move |why: &str| heard.lock().expect("told").push(why.to_string());
        let task = tokio::spawn(supervisor.run(make, failed));
        tokio::time::sleep(Duration::from_secs(5 * 60 * 60)).await;
        task.abort();
        let starts = starts.lock().expect("starts").clone();
        let delays: Vec<u64> = starts
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_secs())
            .collect();
        assert_eq!(delays[..8], [60, 120, 240, 480, 960, 1920, 3600, 3600]);
        assert_eq!(
            told.lock().expect("told")[..4],
            [
                "the test task stopped: a bug: with <hidden> in it",
                "the test task stopped: it ended",
                "the test task stopped: a bug: no text",
                "the test task stopped: a bug: again",
            ]
        );
        let now = chrono::Utc::now().timestamp();
        assert_eq!(status.to_json(now)["state"], "taskFailed");
        let next_day = status.to_json(now + 25 * 60 * 60);
        assert_eq!(next_day["state"], "noCertificate", "shown for a day");
    }
}
