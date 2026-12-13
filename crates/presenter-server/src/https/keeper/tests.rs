//! When the CA is asked, with the time given to `step`, against the fakes.

use std::path::Path;

use super::super::config::HttpsConfig;
use super::super::dns01::Cloudflare;
use super::super::doh::{Doh, Propagation};
use super::super::test_support::fake_ca::FakeCa;
use super::super::test_support::fake_cloudflare::{FakeCloudflare, TOKEN};
use super::super::test_support::fake_dns::FakeDns;
use super::super::test_support::{now, TestCa, NAME};
use super::*;
use crate::https::acme::http_client;
use serde_json::{json, Value};

struct World {
    api: FakeCloudflare,
    ca: FakeCa,
    config: HttpsConfig,
    cloudflare_url: String,
    resolvers: (String, String),
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let dns = FakeDns::default();
    let api = FakeCloudflare::new(&dns, &["example.org"]);
    let (ca, directory) = FakeCa::start(&dns).await;
    let dir = tempfile::tempdir().expect("dir");
    let config = HttpsConfig {
        name: NAME.into(),
        port: 0,
        bind: None,
        proxy: crate::https::proxy::ProxyProtocol::Off,
        dir: dir.path().join("ca"),
        token: Some(Secret::new(TOKEN)),
        contact: None,
        directory,
    };
    World {
        cloudflare_url: api.start().await,
        resolvers: dns.start().await,
        api,
        ca,
        config,
        _dir: dir,
    }
}

impl World {
    /// A keeper as after a process start (its stored certificate loaded).
    fn keeper(&self) -> Keeper {
        let mut keeper = self.unloaded();
        keeper.load();
        keeper
    }

    fn unloaded(&self) -> Keeper {
        let http = http_client(&self.config.directory).expect("client");
        let token = Secret::new(TOKEN);
        let cloudflare = Cloudflare::at(http.clone(), &self.cloudflare_url, token.clone(), NAME);
        let doh = Doh::at(http.clone(), &self.resolvers.0, &self.resolvers.1);
        let waits = Propagation {
            first: Duration::ZERO,
            every: Duration::from_millis(10),
            looks: 2,
        };
        let client = AcmeClient::new(&self.config, http, Box::new(cloudflare), doh)
            .with_waits(waits, Duration::from_secs(20));
        unloaded(&self.config.dir, Some(client), vec![token])
    }

    fn store(&self) -> Store {
        Store::new(&self.config.dir)
    }

    fn orders(&self) -> usize {
        self.ca.with(|ca| ca.orders.len())
    }

    fn refuse(&self, status: u16, kind: &'static str, wait: Option<&'static str>) {
        self.ca
            .with(|ca| ca.refuse_orders = Some((status, kind, wait)));
    }
}

fn unloaded(dir: &Path, client: Option<AcmeClient>, secrets: Vec<Secret>) -> Keeper {
    let (slot, status) = (CertSlot::new(NAME), HttpsStatus::new(NAME, 443));
    Keeper::new(NAME, Store::new(dir), slot, status, client, secrets)
}

fn loaded(dir: &Path, client: Option<AcmeClient>, secrets: Vec<Secret>) -> Keeper {
    let mut keeper = unloaded(dir, client, secrets);
    keeper.load();
    keeper
}

impl Keeper {
    fn health(&self, now: i64) -> Value {
        self.status.to_json(now)
    }

    fn end(&self) -> Option<i64> {
        self.served().map(|served| served.info.not_after)
    }
}

/// A whole-second delay may be one more when a slow attempt crossed a second.
fn about(actual: i64, expected: i64) -> bool {
    (expected..=expected + 5).contains(&actual)
}

#[test]
fn the_waits_follow_lets_encrypts_schedule_and_its_retry_after() {
    let waits = |counted| -> Vec<i64> { (1..=6).map(|n| retry_delay(n, counted)).collect() };
    assert_eq!(waits(true), [60, 600, 6000, DAY, DAY, DAY]);
    assert_eq!(waits(false), [60, 600, 3600, 3600, 3600, 3600]);
    let attempts = Attempts {
        failures: 9,
        ca_failures: 1,
        ..Attempts::default()
    };
    let wait = |counted_by_ca, retry_after| {
        let failure = Failure {
            reason: String::new(),
            counted_by_ca,
            retry_after,
        };
        wait_after(&failure, &attempts)
    };
    assert_eq!(wait(true, None), 60, "only what the CA counted");
    assert_eq!(wait(false, None), 3600);
    assert_eq!(wait(true, Some(7200)), 7200);
    assert_eq!(wait(true, Some(30)), 60, "never shorter");
    assert_eq!(wait(true, Some(u64::MAX)), LONGEST_WAIT);
}

#[test]
fn a_certificate_is_due_by_its_lifetime_or_the_cas_window() {
    let info = |days: i64| CertInfo {
        not_before: 1000 * DAY,
        not_after: (1000 + days) * DAY,
        root: String::new(),
    };
    assert_eq!(due_at(&info(90), None), 1060 * DAY);
    assert_eq!(due_at(&info(45), None), 1030 * DAY);
    assert_eq!(due_at(&info(6), None), 1004 * DAY);
    // Earlier (a revocation) or a bit later, but never in the last sixth.
    assert_eq!(due_at(&info(90), Some(1001 * DAY)), 1001 * DAY);
    assert_eq!(due_at(&info(90), Some(1063 * DAY)), 1063 * DAY);
    assert_eq!(due_at(&info(90), Some(2000 * DAY)), 1075 * DAY);
}

#[test]
fn the_moment_is_inside_the_window_whatever_the_random_number() {
    let at = |unix| time::OffsetDateTime::from_unix_timestamp(unix).expect("time");
    let window = |start, end| SuggestedWindow {
        start: at(start),
        end: at(end),
    };
    assert_eq!(pick(&window(100, 110), 0), 100);
    assert_eq!(pick(&window(100, 110), 10), 110);
    assert_eq!(pick(&window(100, 110), 11), 100);
    assert!((100..=110).contains(&pick(&window(100, 110), u64::MAX)));
    assert_eq!(pick(&window(100, 100), 7), 100);
    assert_eq!(pick(&window(110, 100), 7), 110, "a window the wrong way");
}

#[test]
fn a_wait_from_a_wrong_clock_is_ignored() {
    let attempts = |not_before| Attempts {
        not_before,
        ..Attempts::default()
    };
    assert_eq!(not_before(&attempts(5000), 1000), 5000);
    assert_eq!(
        not_before(&attempts(1000 + CLOCK_ERROR), 1000),
        1000 + CLOCK_ERROR
    );
    assert_eq!(not_before(&attempts(1001 + CLOCK_ERROR), 1000), 1000);
    assert!(CLOCK_ERROR > LONGEST_WAIT.max(WHILE_HELD).max(AFTER_SUCCESS));
}

#[tokio::test]
async fn the_first_certificate_is_got_served_stored_and_kept_after_a_restart() {
    let world = world().await;
    let mut keeper = world.keeper();
    assert_eq!(keeper.health(now())["state"], "noCertificate");
    let start = now();
    assert_eq!(keeper.step(start).await, CHECK_EVERY);
    assert_eq!(world.orders(), 1);
    let end = keeper.end().expect("served");
    let health = keeper.health(start);
    assert_eq!(health["renewal"]["failures"], 0);
    assert_eq!(health["renewal"]["nextAttemptAt"], Value::Null);
    assert_eq!(health["storeError"], Value::Null);
    let attempts = world.store().attempts().expect("attempts");
    assert!(attempts.last_success.is_some_and(|at| about(at, start)));

    let mut restarted = world.keeper();
    assert_eq!(restarted.end(), Some(end), "from the disk");
    restarted.step(start + 60).await;
    assert_eq!(world.orders(), 1, "nothing is due");
}

#[tokio::test]
async fn a_due_certificate_is_renewed_and_names_the_old_one() {
    let world = world().await;
    let mut keeper = world.keeper();
    let start = now();
    keeper.step(start).await;
    let first = keeper.end().expect("first");
    let due = keeper.current.as_ref().expect("first").info.backstop();
    assert_eq!(keeper.step(due - 100).await, 100, "back when it is due");
    assert_eq!(world.orders(), 1);
    world.ca.with(|ca| ca.days = 100);
    keeper.step(due).await;
    assert_eq!(world.orders(), 2);
    assert!(keeper.end().expect("second") > first);
    let replaces = world.ca.with(|ca| ca.orders[1]["replaces"].clone());
    assert!(replaces.is_string(), "{replaces}");
    let stored = world.store().certificate(NAME).expect("ok").expect("file");
    assert_eq!(Some(stored.info.not_after), keeper.end());
}

#[tokio::test]
async fn a_failed_renewal_keeps_what_is_served_and_leaves_out_replaces_next_time() {
    let world = world().await;
    let mut keeper = world.keeper();
    keeper.step(now()).await;
    let served = keeper.end();
    let due = keeper.current.as_ref().expect("first").info.backstop();
    world.refuse(409, "alreadyReplaced", None);
    assert!(about(keeper.step(due).await, 60));
    assert_eq!(keeper.end(), served);
    let health = keeper.health(due);
    assert_eq!(health["renewal"]["failures"], 1);
    let error = health["renewal"]["lastError"].as_str().unwrap_or("");
    assert!(error.contains("alreadyReplaced"), "{error}");
    assert!(health["renewal"]["nextAttemptAt"].is_string());
    world.ca.with(|ca| ca.refuse_orders = None);
    keeper.step(due + 70).await;
    let replaces = |order: usize| {
        world
            .ca
            .with(|ca| ca.orders[order].get("replaces").is_some())
    };
    assert!(replaces(1) && !replaces(2));
    assert_eq!(keeper.health(due)["renewal"]["failures"], 0);
    assert_eq!(keeper.health(due)["renewal"]["lastError"], Value::Null);
}

/// The levels of the "no new certificate" lines, in order.
fn failure_lines(capture: &crate::tracing_capture::Capture) -> Vec<tracing::Level> {
    capture
        .events(LOG_TARGET)
        .iter()
        .filter(|event| {
            event
                .field("message")
                .is_some_and(|message| message.contains("no new certificate"))
        })
        .map(|event| event.level)
        .collect()
}

/// Step from `at` until one more attempt has failed; the time after it.
async fn fail_once(keeper: &mut Keeper, mut at: i64) -> i64 {
    let failures = |keeper: &Keeper, at| keeper.health(at)["renewal"]["failures"].as_u64();
    let before = failures(keeper, at).unwrap_or(0);
    for _ in 0..100 {
        at += keeper.step(at).await;
        if failures(keeper, at).unwrap_or(0) > before {
            return at;
        }
    }
    panic!("no attempt within 100 steps");
}

/// `GET /healthz` of the main router (port 80) carrying the keeper's status.
async fn port_80_health(keeper: &Keeper) -> Value {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;
    let state = crate::state::AppState::in_memory().await.expect("state");
    let https = super::super::Https {
        status: keeper.status.clone(),
        config: None,
    };
    let app = super::super::with_status(crate::router::build_router(state), Some(&https));
    let request = Request::builder().uri("/healthz").body(Body::empty());
    let answer = app
        .oneshot(request.expect("request"))
        .await
        .expect("answer");
    assert_eq!(answer.status(), 200);
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
    serde_json::from_slice(&body.expect("body")).expect("JSON")
}

#[tokio::test]
async fn a_failing_renewal_is_a_gated_warn_on_healthz_and_port_80_stays_ok() {
    let world = world().await;
    let (mut keeper, due) = due_for_renewal(&world).await;
    let served = keeper.end();
    let capture = crate::tracing_capture::Capture::install();
    world.refuse(409, "alreadyReplaced", None);
    let mut at = due;
    for _ in 0..5 {
        at = fail_once(&mut keeper, at).await;
    }
    // Failures 1, 2 and 4 of the same reason are WARNs (#484), 3 and 5 DEBUG.
    use tracing::Level;
    const WARN: Level = Level::WARN;
    const DEBUG: Level = Level::DEBUG;
    let expected = [WARN, WARN, DEBUG, WARN, DEBUG];
    assert_eq!(failure_lines(&capture), expected);
    // Another reason is news: a WARN at once, whatever the count.
    world.refuse(400, "badCSR", None);
    fail_once(&mut keeper, at).await;
    assert_eq!(failure_lines(&capture).len(), 6);
    assert_eq!(failure_lines(&capture).last(), Some(&WARN));

    // What is served stays, and the failure is on /healthz of port 80, whose
    // own status never changes.
    assert_eq!(keeper.end(), served);
    // The listener is a task of its own; here it is open as on SNV.
    keeper.status.set_listening(Ok(()));
    let health = port_80_health(&keeper).await;
    assert_eq!(health["status"], "ok");
    let https = &health["https"];
    assert_eq!(
        (&https["state"], &https["ok"]),
        (&json!("serving"), &json!(true))
    );
    assert_eq!(https["states"], json!([]), "a renewal failure is no state");
    assert_eq!(https["renewal"]["failures"], 6);
    let error = https["renewal"]["lastError"].as_str().unwrap_or("");
    assert!(error.contains("badCSR"), "{error}");
    assert!(https["renewal"]["nextAttemptAt"].is_string(), "{https}");
    assert!(!health.to_string().contains(TOKEN));
}

#[tokio::test]
async fn the_cas_window_decides_and_an_urgent_one_renews_at_once() {
    let world = world().await;
    let mut keeper = world.keeper();
    let start = now();
    keeper.step(start).await;
    let rfc3339 = |unix| {
        chrono::DateTime::from_timestamp(unix, 0)
            .expect("time")
            .to_rfc3339()
    };
    let window = |from, to| {
        world
            .ca
            .with(|ca| ca.window = Some((rfc3339(from), rfc3339(to))));
    };
    let (from, to) = (start + 10 * DAY, start + 12 * DAY);
    window(from, to);
    keeper.step(start + 60).await;
    let chosen = keeper.ari.chosen.expect("a moment");
    assert!((from..=to).contains(&chosen));
    let asked = || {
        world
            .ca
            .with(|ca| ca.requests.iter().filter(|r| *r == "GET ari").count())
    };
    assert_eq!(asked(), 1);
    keeper.step(start + 120).await;
    assert_eq!(asked(), 1, "not asked again so soon");
    keeper.step(start + 60 + CHECK_EVERY).await;
    assert_eq!(asked(), 2);
    assert_eq!(keeper.ari.chosen, Some(chosen), "same window, same moment");
    assert_eq!(world.orders(), 1);
    // The CA has to revoke it: the window moves into the past.
    let later = start + 3 * DAY;
    window(start - DAY, start);
    keeper.step(later).await;
    assert_eq!(world.orders(), 2, "renewed at once");
}

#[tokio::test]
async fn a_restart_never_shortens_a_wait_not_even_one_that_interrupts_an_attempt() {
    let world = world().await;
    world.refuse(403, "unauthorized", None);
    let start = now();
    assert!(about(world.keeper().step(start).await, 60));
    let wait = world.keeper().step(start + 10).await;
    assert!(about(wait, 50), "{wait}");
    assert_eq!(world.orders(), 1);
    assert!(about(world.keeper().step(start + 70).await, 600));
    assert!(about(world.keeper().step(start + 700).await, 6000));
    let last = start + 7000;
    assert_eq!(world.keeper().step(last).await, CHECK_EVERY);
    assert_eq!(world.orders(), 4);
    world.keeper().step(last + DAY - 10).await;
    assert_eq!(world.orders(), 4, "a whole day");
    let health = {
        let mut keeper = world.keeper();
        keeper.step(last + 60).await;
        keeper.health(last + 60)
    };
    assert_eq!(health["renewal"]["failures"], 4, "shown after a restart");

    // The process dies in the middle of the next attempt.
    world.ca.with(|ca| ca.hang_orders = true);
    let next = last + DAY + 10;
    let mut keeper = world.keeper();
    let killed = tokio::time::timeout(Duration::from_millis(500), keeper.step(next)).await;
    assert!(killed.is_err(), "still waiting for the CA");
    let attempts = world.store().attempts().expect("attempts");
    assert_eq!((attempts.failures, attempts.not_before), (5, next + DAY));
    assert_eq!(attempts.ca_failures, 5, "counted as the worst case");
    world.ca.with(|ca| ca.hang_orders = false);
    world.keeper().step(next + 60).await;
    assert_eq!(world.orders(), 4);
}

#[tokio::test]
async fn a_rate_limit_is_waited_out() {
    let world = world().await;
    world.refuse(429, "rateLimited", Some("122400"));
    let start = now();
    assert_eq!(world.keeper().step(start).await, CHECK_EVERY);
    let attempts = world.store().attempts().expect("attempts");
    assert!(about(attempts.not_before, start + 122_400));
    world.keeper().step(start + 122_000).await;
    assert_eq!(world.orders(), 1);
}

#[tokio::test]
async fn cloudflare_errors_are_retried_within_the_hour_and_never_show_the_token() {
    let world = world().await;
    world
        .api
        .fail("GET", 500, &format!("bad token {TOKEN}\nnext line"));
    let mut keeper = world.keeper();
    let mut at = now();
    for expected in [60, 600, 3600, 3600] {
        let wait = keeper.step(at).await;
        assert!(about(wait, expected), "{wait} for {expected}");
        at += wait;
    }
    let health = keeper.health(at);
    let error = health["renewal"]["lastError"].as_str().unwrap_or("");
    assert!(
        error.ends_with("bad token <hidden> next line (code 1000)"),
        "{error}"
    );
    assert!(!health.to_string().contains(TOKEN));
    let file = std::fs::read_to_string(world.config.dir.join("attempts.json")).expect("file");
    assert!(!file.contains(TOKEN), "{file}");
    assert_eq!(world.orders(), 0);
    world.api.heal();
    // The CA's first refusal after that long problem costs a minute, not a day.
    world.refuse(403, "unauthorized", None);
    let wait = keeper.step(at).await;
    assert!(about(wait, 60), "{wait}");
    world.ca.with(|ca| ca.refuse_orders = None);
    keeper.step(at + wait).await;
    assert!(keeper.end().is_some(), "recovered by itself");
}

#[tokio::test]
async fn after_a_success_there_is_no_order_for_a_day_even_if_the_file_is_lost() {
    let world = world().await;
    let start = now();
    world.keeper().step(start).await;
    std::fs::remove_file(world.config.dir.join("certificate.pem")).expect("remove");
    world.keeper().step(start + 3600).await;
    assert_eq!(world.orders(), 1);
    world.keeper().step(start + DAY + 60).await;
    assert_eq!(world.orders(), 2);
}

#[tokio::test]
async fn a_certificate_that_cannot_be_stored_is_served_and_stored_later() {
    let world = world().await;
    let mut keeper = world.keeper();
    let start = now();
    let blocker = world.config.dir.join(".certificate.pem.new");
    std::fs::create_dir_all(&blocker).expect("block the write");
    keeper.step(start).await;
    let end = keeper.end();
    assert!(end.is_some(), "served");
    let error = keeper.health(start)["storeError"].clone();
    let shown = error.as_str().unwrap_or("").to_string();
    assert!(
        shown.starts_with("the certificate could not be stored"),
        "{shown}"
    );
    keeper.step(start + CHECK_EVERY).await;
    assert_eq!(world.orders(), 1, "never ordered again");
    std::fs::remove_dir(&blocker).expect("unblock");
    keeper.step(start + 2 * CHECK_EVERY).await;
    assert_eq!(keeper.health(start)["storeError"], Value::Null);
    let stored = world.store().certificate(NAME).expect("ok").expect("file");
    assert_eq!(Some(stored.info.not_after), end);
    assert_eq!(world.orders(), 1);
}

#[tokio::test]
async fn without_a_place_for_the_waits_the_ca_is_not_asked() {
    let world = world().await;
    // A file where the folder should be.
    std::fs::write(&world.config.dir, "in the way").expect("block");
    let mut keeper = world.keeper();
    assert_eq!(keeper.step(now()).await, 3600);
    assert_eq!(world.orders(), 0);
    assert!(world.api.calls().is_empty());
    assert!(keeper.health(now())["storeError"].is_string());
    std::fs::remove_file(&world.config.dir).expect("unblock");
    keeper.step(now()).await;
    assert!(keeper.end().is_some());
    assert_eq!(keeper.health(now())["storeError"], Value::Null);
}

#[tokio::test]
async fn a_broken_stored_certificate_is_shown_not_served_and_replaced() {
    let world = world().await;
    world
        .store()
        .save_attempts(&Attempts::default())
        .expect("dir");
    std::fs::write(world.config.dir.join("certificate.pem"), "garbage").expect("write");
    let mut keeper = world.keeper();
    assert_eq!(keeper.end(), None);
    let error = keeper.health(now())["storeError"].clone();
    assert_eq!(
        error,
        json!("the stored certificate is not usable: there is no certificate")
    );
    keeper.step(now()).await;
    assert!(keeper.end().is_some());
    assert_eq!(keeper.health(now())["storeError"], Value::Null);
}

#[tokio::test]
async fn without_a_token_the_stored_certificate_is_served_and_nobody_is_asked() {
    let dir = tempfile::tempdir().expect("dir");
    let pem = TestCa::new().leaf(&[NAME], now() - DAY, now() + 60 * DAY);
    let certificate = Certificate::parse(pem, NAME).expect("good");
    let store = Store::new(dir.path());
    store.save_certificate(&certificate).expect("save");
    let capture = crate::tracing_capture::Capture::install();
    let mut keeper = loaded(dir.path(), None, Vec::new());
    assert_eq!(keeper.end(), Some(certificate.info.not_after));
    assert_eq!(keeper.step(now()).await, CHECK_EVERY);
    let warnings = || {
        capture
            .events_with_message("there is no DNS token")
            .iter()
            .filter(|event| event.target == LOG_TARGET)
            .count()
    };
    assert_eq!(warnings(), 0, "nothing is due");
    let due = certificate.info.backstop();
    for look in 0..3 {
        assert_eq!(keeper.step(due + look).await, CHECK_EVERY);
    }
    assert_eq!(warnings(), 1, "said once");
    let renewal = keeper.health(due)["renewal"].clone();
    assert_eq!(renewal["hasToken"], false);
    assert_eq!(renewal["nextAttemptAt"], Value::Null);
    assert_eq!(store.attempts().expect("none"), Attempts::default());
}

#[tokio::test]
async fn a_restart_never_repeats_a_renewal_question_to_the_ca() {
    let world = world().await;
    let asked = || {
        world
            .ca
            .with(|ca| ca.requests.iter().filter(|r| *r == "GET ari").count())
    };
    let start = now();
    let mut keeper = world.keeper();
    keeper.step(start).await;
    // The process dies while the CA is asked (a panic there ends the process).
    world.ca.with(|ca| ca.hang_ari = true);
    let killed = tokio::time::timeout(Duration::from_millis(500), keeper.step(start + 60)).await;
    assert!(killed.is_err(), "still waiting for the CA");
    assert_eq!(asked(), 1);
    world.ca.with(|ca| {
        ca.hang_ari = false;
        ca.window = Some(("2027-01-15T08:00:00Z".into(), "2027-01-17T08:00:00Z".into()));
    });
    world.keeper().step(start + 120).await;
    assert_eq!(asked(), 1, "the wait was stored before the question");
    let mut later = world.keeper();
    later.step(start + 60 + CHECK_EVERY).await;
    assert_eq!(asked(), 2);
    assert!(later.ari.chosen.is_some());
    let mut again = world.keeper();
    again.step(start + 120 + CHECK_EVERY).await;
    assert_eq!(asked(), 2);
    assert_eq!(again.ari.chosen, later.ari.chosen, "the moment is kept too");
}

#[tokio::test]
async fn an_unrenewed_certificate_is_an_error_once_a_day() {
    let dir = tempfile::tempdir().expect("dir");
    let pem = TestCa::new().leaf(&[NAME], now(), now() + 90 * DAY);
    let certificate = Certificate::parse(pem, NAME).expect("good");
    let store = Store::new(dir.path());
    store.save_certificate(&certificate).expect("save");
    let capture = crate::tracing_capture::Capture::install();
    let mut keeper = loaded(dir.path(), None, Vec::new());
    let errors = || {
        let events = capture.events_with_message("expires soon");
        let is_error = |event: &&crate::tracing_capture::Captured| {
            event.level == tracing::Level::ERROR && event.target == LOG_TARGET
        };
        events.iter().filter(is_error).count()
    };
    let due = certificate.info.backstop();
    keeper.step(due + DAY).await;
    assert_eq!(errors(), 0, "a renewal still has time");
    let warn = due + 6 * DAY;
    for look in 0..12 {
        keeper.step(warn + look * CHECK_EVERY).await;
    }
    assert_eq!(errors(), 3, "three days, three lines");
    // Also when the attempts' file cannot be used.
    std::fs::create_dir(dir.path().join("attempts.json")).expect("block");
    keeper.step(warn + 4 * DAY).await;
    assert_eq!(errors(), 4);
}

#[tokio::test]
async fn a_usable_certificate_whose_mode_cannot_change_is_served_and_shown() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let pem = TestCa::new().leaf(&[NAME], now() - DAY, now() + 80 * DAY);
    let certificate = Certificate::parse(pem, NAME).expect("good");
    Store::new(dir.path())
        .save_certificate(&certificate)
        .expect("save");
    let path = dir.path().join("certificate.pem");
    let open = || {
        let mode = std::fs::Permissions::from_mode(0o644);
        std::fs::set_permissions(&path, mode).expect("as after `sudo cp`");
    };
    open();
    let capture = crate::tracing_capture::Capture::install();
    let start = || {
        let mut keeper = Keeper::new(
            NAME,
            Store::new(dir.path()).of_another_owner(),
            CertSlot::new(NAME),
            HttpsStatus::new(NAME, 443),
            None,
            Vec::new(),
        );
        keeper.load();
        keeper
    };
    let mut keeper = start();
    assert_eq!(keeper.end(), Some(certificate.info.not_after), "served");
    keeper.step(now()).await;
    let health = keeper.health(now());
    let error = health["storeError"].as_str().unwrap_or("").to_string();
    assert!(
        error.contains("certificate.pem") && error.contains("0644"),
        "{error}"
    );
    let logged = capture.events_with_message("cannot be closed");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].level, tracing::Level::ERROR);
    // Readable is not enough: it must also be a certificate with its key.
    std::fs::write(&path, "garbage").expect("write");
    open();
    assert_eq!(start().end(), None);
}

/// Put a new value into the stored account.
fn change_account(world: &World, field: &str, value: &str) {
    let path = world.config.dir.join("account.json");
    let text = std::fs::read_to_string(&path).expect("account");
    let mut account: Value = serde_json::from_str(&text).expect("JSON");
    account[field] = value.into();
    std::fs::write(&path, account.to_string()).expect("write");
}

/// A keeper whose first certificate is due, and when.
async fn due_for_renewal(world: &World) -> (Keeper, i64) {
    let mut keeper = world.keeper();
    keeper.step(now()).await;
    let due = keeper.current.as_ref().expect("first").info.backstop();
    (keeper, due)
}

#[tokio::test]
async fn an_unusable_or_deactivated_account_is_replaced_once_a_day_at_most() {
    let world = world().await;
    let (mut keeper, due) = due_for_renewal(&world).await;
    let accounts = || world.ca.with(|ca| ca.new_accounts.len());
    change_account(&world, "key_pkcs8", "AAAA");
    keeper.step(due).await;
    assert_eq!(
        (accounts(), world.orders()),
        (1, 1),
        "set aside, not yet new"
    );
    keeper.step(due + 70).await;
    assert_eq!((accounts(), world.orders()), (2, 2), "a new account works");
    let aside = world.config.dir.join("account.json.refused");
    assert!(aside.exists(), "kept for a person");

    // Again on the same day: no third account, and the way out is named.
    world.ca.deactivate_accounts();
    // Past the day without orders after the second certificate.
    let again = due + 2 * DAY;
    for look in 0..4 {
        keeper.step(again + look * 2 * 3600).await;
    }
    assert_eq!(accounts(), 2);
    let error = keeper.health(again)["renewal"]["lastError"].clone();
    let error = error.as_str().unwrap_or("").to_string();
    assert!(error.contains("deactivated"), "{error}");
    assert!(error.contains("account.json"), "what to do: {error}");
}

#[tokio::test]
async fn a_deactivated_account_is_replaced_but_not_for_any_unauthorized() {
    let world = world().await;
    let (mut keeper, due) = due_for_renewal(&world).await;
    let accounts = || world.ca.with(|ca| ca.new_accounts.len());
    world.refuse(403, "unauthorized", None);
    keeper.step(due).await;
    keeper.step(due + 70).await;
    assert_eq!((accounts(), world.orders()), (1, 3), "the account is fine");
    world.ca.with(|ca| ca.refuse_orders = None);
    world.ca.deactivate_accounts();
    keeper.step(due + 1000).await;
    keeper.step(due + 1000 + 2 * DAY).await;
    assert_eq!(accounts(), 2);
    assert_eq!(keeper.health(due)["renewal"]["failures"], 0);
}

/// `keeper`, which trusts only the root in `pem`, as after a process start.
fn trusting(world: &World, pem: &str) -> Keeper {
    let mut keeper = world.unloaded().with_trust(Some(Trust::root(pem)));
    keeper.load();
    keeper
}

fn ca_pem(world: &World) -> String {
    world.ca.with(|ca| ca.test_ca.pem.clone())
}

fn served_state(keeper: &Keeper, now: i64) -> String {
    keeper.status.set_listening(Ok(()));
    let state = keeper.health(now)["state"].clone();
    state.as_str().unwrap_or("").to_string()
}

#[tokio::test]
async fn a_new_chain_old_devices_would_refuse_is_held_back_and_kept() {
    let world = world().await;
    let good = ca_pem(&world);
    let mut keeper = trusting(&world, &good);
    keeper.step(now()).await;
    let first = keeper.end().expect("first");
    let due = keeper.current.as_ref().expect("first").info.backstop();
    assert_eq!(served_state(&keeper, due), "serving");

    let capture = crate::tracing_capture::Capture::install();
    world.ca.with(|ca| {
        ca.test_ca = TestCa::new();
        ca.days = 100;
    });
    keeper.step(due).await;
    assert_eq!(world.orders(), 2);
    assert_eq!(keeper.end(), Some(first), "the old chain is still served");
    assert_eq!(served_state(&keeper, due), "renewalHeld");
    let health = keeper.health(due);
    assert_eq!(health["ok"], false);
    assert!(health["held"]["notAfter"].is_string(), "{health}");
    assert!(health["held"]["reason"].is_string(), "{health}");
    assert_eq!(capture.events_with_message("held back").len(), 1);

    // It is stored by itself, so a restart neither serves nor loses it, and it
    // is not ordered again and again.
    let stored = world.store().certificate(NAME).expect("ok").expect("file");
    assert_eq!(stored.info.not_after, first);
    let mut restarted = trusting(&world, &good);
    assert_eq!(restarted.end(), Some(first));
    assert_eq!(served_state(&restarted, due), "renewalHeld");
    for day in 1..7 {
        restarted.step(due + day * DAY).await;
    }
    assert_eq!(world.orders(), 2, "one a week at most");
    restarted.step(due + 7 * DAY + 60).await;
    assert_eq!(
        world.orders(),
        3,
        "asked again: the CA may have changed back"
    );
    assert_eq!(restarted.end(), Some(first));
}

#[tokio::test]
async fn a_good_chain_after_a_held_one_is_served_and_ends_it() {
    let world = world().await;
    let good = ca_pem(&world);
    let mut keeper = trusting(&world, &good);
    keeper.step(now()).await;
    let first = keeper.end().expect("first");
    let due = keeper.current.as_ref().expect("first").info.backstop();
    let other = world.ca.with(|ca| {
        ca.days = 100;
        std::mem::replace(&mut ca.test_ca, TestCa::new())
    });
    keeper.step(due).await;
    assert_eq!(keeper.end(), Some(first));
    world.ca.with(|ca| ca.test_ca = other);
    let later = due + 7 * DAY + 60;
    keeper.step(later).await;
    assert!(keeper.end() > Some(first));
    assert_eq!(served_state(&keeper, now()), "serving");
    assert_eq!(keeper.health(now())["held"], Value::Null);
    let restarted = trusting(&world, &good);
    assert_eq!(restarted.end(), keeper.end());
    assert_eq!(restarted.health(now())["held"], Value::Null);
}

#[tokio::test]
async fn a_held_chain_takes_over_in_the_last_hour() {
    let world = world().await;
    let good = ca_pem(&world);
    let mut keeper = trusting(&world, &good);
    keeper.step(now()).await;
    let first = keeper.end().expect("first");
    let due = keeper.current.as_ref().expect("first").info.backstop();
    world.ca.with(|ca| {
        ca.test_ca = TestCa::new();
        ca.days = 100;
    });
    keeper.step(due).await;
    world.ca.with(|ca| ca.hang_orders = true);
    // The next look is never later than the moment of the change.
    world
        .store()
        .save_attempts(&Attempts {
            not_before: first,
            ..Attempts::default()
        })
        .expect("wait");
    assert_eq!(keeper.step(first - 2 * 3600).await, 3600);
    assert_eq!(keeper.end(), Some(first));
    keeper.step(first - 3600).await;
    assert!(
        keeper.end() > Some(first),
        "untrusted by few beats expired for all"
    );
    assert_eq!(served_state(&keeper, now()), "chainNotTrusted");
    assert_eq!(keeper.health(now())["held"], Value::Null);
    // Served from memory: a restart at the right time serves the trusted one.
    let stored = world.store().certificate(NAME).expect("ok").expect("file");
    assert_eq!(stored.info.not_after, first, "the trusted file stays");
    assert_eq!(trusting(&world, &good).end(), Some(first));
}

#[tokio::test]
async fn without_a_trusted_one_to_keep_the_new_chain_is_served_and_shown() {
    let world = world().await;
    let nobody = TestCa::new().pem;
    let mut keeper = trusting(&world, &nobody);
    keeper.step(now()).await;
    let first = keeper.end().expect("the first one is served");
    assert_eq!(served_state(&keeper, now()), "chainNotTrusted");
    assert_eq!(keeper.health(now())["ok"], false);
    let due = keeper.current.as_ref().expect("first").info.backstop();
    world.ca.with(|ca| ca.days = 100);
    keeper.step(due).await;
    assert!(keeper.end() > Some(first), "nothing trusted is lost");
    assert_eq!(keeper.health(now())["held"], Value::Null);
    let restarted = trusting(&world, &nobody);
    assert_eq!(served_state(&restarted, now()), "chainNotTrusted");
}

#[tokio::test]
async fn a_held_one_replaces_a_stored_one_that_cannot_be_used() {
    let world = world().await;
    let good = ca_pem(&world);
    let mut keeper = trusting(&world, &good);
    keeper.step(now()).await;
    let due = keeper.current.as_ref().expect("first").info.backstop();
    world.ca.with(|ca| {
        ca.test_ca = TestCa::new();
        ca.days = 100;
    });
    keeper.step(due).await;
    std::fs::write(world.config.dir.join("certificate.pem"), "broken").expect("break");
    let restarted = trusting(&world, &good);
    assert!(restarted.end().is_some(), "HTTPS goes on");
    assert_eq!(served_state(&restarted, now()), "chainNotTrusted");
}

#[test]
fn a_clock_step_back_never_skips_a_stored_wait() {
    let attempts = |not_before| Attempts {
        not_before,
        ..Attempts::default()
    };
    // The longest wait the code stores, seen from a clock an hour behind.
    let stored = 1000 + WHILE_HELD + 3600;
    assert_eq!(not_before(&attempts(stored), 1000), stored);
}

#[tokio::test]
async fn the_last_check_is_on_healthz() {
    let world = world().await;
    let mut keeper = world.keeper();
    assert_eq!(keeper.health(now())["checkedAt"], Value::Null);
    let at = now();
    keeper.step(at).await;
    let shown = keeper.health(at)["checkedAt"].clone();
    let expected = chrono::DateTime::from_timestamp(at, 0).expect("time");
    let expected = expected.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(shown, json!(expected));
}

/// A keeper that serves a trusted certificate and holds back an untrusted one;
/// the CA that signed the trusted one.
async fn holding(world: &World, good: &str) -> (Keeper, i64, i64, TestCa) {
    let mut keeper = trusting(world, good);
    keeper.step(now()).await;
    let first = keeper.end().expect("first");
    let due = keeper.current.as_ref().expect("first").info.backstop();
    let original = world.ca.with(|ca| {
        ca.days = 100;
        std::mem::replace(&mut ca.test_ca, TestCa::new())
    });
    keeper.step(due).await;
    assert_eq!(keeper.end(), Some(first));
    assert!(keeper.health(due)["held"].is_object());
    (keeper, first, due, original)
}

#[tokio::test]
async fn a_wrong_clock_never_overwrites_the_trusted_certificate() {
    let world = world().await;
    let good = ca_pem(&world);
    let (mut keeper, first, _, _) = holding(&world, &good).await;
    let stored = || {
        let stored = world.store().certificate(NAME).expect("ok").expect("file");
        stored.info.not_after
    };
    // No order during this test.
    world
        .store()
        .save_attempts(&Attempts {
            not_before: first + DAY,
            ..Attempts::default()
        })
        .expect("wait");
    world.ca.with(|ca| ca.hang_orders = true);
    // A clock ahead, into the last hour (a clock behind: the next test).
    for wrong in [first - 1800] {
        keeper.step(wrong).await;
        assert!(keeper.end() > Some(first), "the held one is served");
        assert_eq!(stored(), first, "the trusted file stays");
        let states = keeper.health(wrong)["states"].clone();
        assert!(
            states
                .as_array()
                .is_some_and(|states| states.contains(&json!("chainNotTrusted"))),
            "{states}"
        );
        keeper.step(now()).await;
        assert_eq!(keeper.end(), Some(first), "back once the clock is right");
        assert_eq!(served_state(&keeper, now()), "renewalHeld");
    }
    assert_eq!(trusting(&world, &good).end(), Some(first));
}

#[tokio::test]
async fn an_untrusted_certificate_in_use_is_ordered_again_each_week() {
    let world = world().await;
    let nobody = TestCa::new().pem;
    let mut keeper = trusting(&world, &nobody);
    let start = now();
    keeper.step(start).await;
    assert_eq!(world.orders(), 1);
    keeper.step(start + 6 * DAY).await;
    assert_eq!(world.orders(), 1, "a week between orders");
    keeper.step(start + WHILE_HELD + 60).await;
    assert_eq!(world.orders(), 2, "not only at the normal renewal");
}

#[tokio::test]
async fn a_good_certificate_saved_late_removes_the_held_one_for_good() {
    let world = world().await;
    let good = ca_pem(&world);
    let (mut keeper, first, due, original) = holding(&world, &good).await;
    // The CA signs with the trusted CA again, but the first save fails.
    world.ca.with(|ca| ca.test_ca = original);
    let blocker = world.config.dir.join(".certificate.pem.new");
    std::fs::create_dir_all(&blocker).expect("block the write");
    let later = due + WHILE_HELD + 60;
    keeper.step(later).await;
    assert!(keeper.end() > Some(first), "the good one is served");
    std::fs::remove_dir(&blocker).expect("unblock");
    keeper.step(later + 60).await;
    assert!(!world.config.dir.join("held.pem").exists());
    let restarted = trusting(&world, &good);
    assert_eq!(restarted.health(now())["held"], Value::Null);
    assert_eq!(served_state(&restarted, now()), "serving");
}

#[tokio::test]
async fn a_clock_before_the_trusted_certificates_start_keeps_it_served() {
    // Only a wrong clock is before its start (it was valid when it came), so
    // the held, untrusted one must never be served for it.
    let world = world().await;
    let good = ca_pem(&world);
    let (mut keeper, first, _, _) = holding(&world, &good).await;
    world
        .store()
        .save_attempts(&Attempts {
            not_before: first + DAY,
            ..Attempts::default()
        })
        .expect("wait");
    world.ca.with(|ca| ca.hang_orders = true);
    let behind = now() - 400 * DAY;
    keeper.step(behind).await;
    assert_eq!(keeper.end(), Some(first), "the trusted one is served");
    let states = keeper.health(behind)["states"].clone();
    assert!(
        states
            .as_array()
            .is_some_and(|states| !states.contains(&json!("chainNotTrusted"))),
        "{states}"
    );
    let stored = world.store().certificate(NAME).expect("ok").expect("file");
    assert_eq!(stored.info.not_after, first);
}
