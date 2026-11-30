//! Keeps the two HTTPS tasks going (#1011): one that panics or ends is logged,
//! shown on `/healthz`, and started again after a growing delay. The keeper
//! starts from its STORED waits, so no crash loop can get past the CA's limits.
//!
//! Each run is spawned [`contained`]: in a release build the panic hook
//! (`crate::panic_policy`) lets a panic here unwind into the run's
//! `JoinHandle` instead of ending the server, so port 80 never notices. A
//! task a run spawns itself is not contained (a panic there still ends the
//! server), so what could make instant-acme panic is still refused before it
//! gets there (`config::is_request_url`, `acme::CaHttp`), and a wait is stored
//! before every question to the CA.

use std::any::Any;
use std::future::Future;
use std::time::Duration;

use super::acme::redact;
use super::config::Secret;
use super::status::HttpsStatus;
use super::LOG_TARGET;
use crate::panic_policy::contained;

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
            let why = match tokio::spawn(contained(make())).await {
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
    use crate::panic_policy::child;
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

    /// The release build's real hook, in a child process: a panic in the
    /// certificate task (instant-acme) ends only that task.
    #[test]
    fn a_panic_in_the_certificate_task_leaves_port_80_serving_and_shows_on_healthz() {
        if child::is_child() {
            run_certificate_task_panic();
            return;
        }
        let out = child::run(
            "https::supervise::tests::a_panic_in_the_certificate_task_leaves_port_80_serving_and_shows_on_healthz",
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}\n{stdout}\n{stderr}", out.status);
        assert!(stdout.contains("PORT80 200 port 80 answers"), "{stdout}");
        assert!(stdout.contains("STATE taskFailed"), "{stdout}");
        assert!(
            stdout.contains(
                "PROBLEM taskFailed: the certificate task stopped: a bug: instant-acme bug <hidden>"
            ),
            "{stdout}"
        );
        assert!(
            stdout.contains("a task of the local HTTPS stopped (port 80 is not affected)"),
            "the supervisor's ERROR line: {stdout}"
        );
        assert!(
            stdout.contains("presenter::panic"),
            "the hook's ERROR line: {stdout}"
        );
        let output = format!("{stdout}{stderr}");
        assert!(
            !output.contains("tttt"),
            "the token never reaches a log: {output}"
        );
    }

    /// The child side: a port-80 stand-in, then a supervised certificate task
    /// that panics with the DNS token in its text.
    fn run_certificate_task_panic() {
        child::log_to_stdout();
        crate::panic_policy::install();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let port_80 = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = port_80.local_addr().expect("addr");
            let app =
                axum::Router::new().route("/", axum::routing::get(|| async { "port 80 answers" }));
            tokio::spawn(async move { axum::serve(port_80, app).await });
            let status = HttpsStatus::new("app.example.org", 443);
            let supervisor = Supervisor {
                task: "certificate task",
                status: status.clone(),
                secrets: vec![Secret::new("tttt")],
            };
            let make = || async { panic!("instant-acme bug tttt") };
            tokio::spawn(supervisor.run(make, |_| {}));
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut healthz = status.to_json(chrono::Utc::now().timestamp());
            while healthz["state"] != "taskFailed" && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(10)).await;
                healthz = status.to_json(chrono::Utc::now().timestamp());
            }
            println!("STATE {}", healthz["state"].as_str().unwrap_or("-"));
            println!("PROBLEM {}", healthz["problem"].as_str().unwrap_or("-"));
            let answer = reqwest::get(format!("http://{addr}/"))
                .await
                .expect("port 80");
            let code = answer.status().as_u16();
            println!("PORT80 {code} {}", answer.text().await.expect("body"));
        });
    }
}
