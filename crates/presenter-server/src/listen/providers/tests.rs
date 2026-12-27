//! The provider check (#852 C7a) against the scripted Soniox and Gemini
//! servers. The accepted, bad key and bad model answers are the raw probe's
//! (FINDING C7a); the other cases say where theirs come from. The paused clock
//! makes the 10 s limit and the 60 s reuse exact.

use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use chrono::NaiveDate;
use presenter_core::listen::context::ContextInputs;
use presenter_core::listen::transcription::{TranscriptionSetting, TranscriptionState, UsageRow};
use tokio_tungstenite::tungstenite::handshake::client::Request;

use super::*;
use crate::listen::soniox::conn::{TlsConnector, WsStream};
use crate::listen::soniox::session::SonioxAsr;
use crate::listen::soniox::tests::mock::{
    DuplexConnector as SonioxConnector, Frame, MockSoniox, Step,
};
use crate::listen::soniox::tests::{env as soniox_env, KEY};
use crate::listen::transcription::demand::ScreenGuard;
use crate::listen::transcription::{TranscriptionDeps, TranscriptionStore};
use crate::listen::translate::stats::DayMeter;
use crate::listen::translate::test_fake::{
    env as gemini_env, guest, today, DuplexConnector as GeminiConnector, FakeGemini, Script,
};
use crate::listen::translate::SessionState;
use crate::listen::{ListenService, MicChunk, MicFrame};
use presenter_kit::capture::Capture;

const EMPTY: &str = r#"{"tokens":[],"final_audio_proc_ms":0,"total_audio_proc_ms":0}"#;

fn soniox_error(code: u16, kind: &str, message: &str) -> String {
    serde_json::json!({"tokens": [], "error_code": code, "error_type": kind,
        "error_message": message})
    .to_string()
}

/// What Soniox answers to a start it accepted, ended with no audio.
fn no_audio() -> String {
    soniox_error(400, "invalid_request", "No audio received.")
}

/// Config and end read, then these answers, then a normal close.
fn answers(replies: &[String]) -> Vec<Step> {
    let mut steps = vec![Step::ExpectConfig, Step::ExpectEnd];
    steps.extend(replies.iter().cloned().map(Step::Reply));
    steps.push(Step::Close(1000, ""));
    steps
}

/// A start Soniox accepted.
fn accepted() -> Vec<Step> {
    answers(&[EMPTY.to_string(), no_audio()])
}

fn context() -> ContextTerms {
    ContextTerms {
        general: vec![("domain".to_string(), "church sermon".to_string())],
        terms: vec!["Romans".to_string()],
    }
}

/// Never connects.
struct Hang;

#[async_trait]
impl Connector for Hang {
    async fn connect(&self, _req: Request) -> Result<WsStream, ConnectError> {
        std::future::pending().await
    }
}

/// Fails the connect with the HTTP status of a refused upgrade.
struct Refuse(u16);

#[async_trait]
impl Connector for Refuse {
    async fn connect(&self, _req: Request) -> Result<WsStream, ConnectError> {
        Err(ConnectError::Refused(self.0))
    }
}

/// Counts the connects and refuses each with HTTP 401.
struct Count(Arc<AtomicUsize>);

#[async_trait]
impl Connector for Count {
    async fn connect(&self, _req: Request) -> Result<WsStream, ConnectError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(ConnectError::Refused(401))
    }
}

/// A check with keys whose providers refuse them, and how often it
/// connected (the endpoint's tests).
pub(crate) fn refused_checks() -> (ProviderChecks, Arc<AtomicUsize>) {
    let connects = Arc::new(AtomicUsize::new(0));
    let count = || Count(Arc::clone(&connects));
    (checks(count(), count(), Some(KEY)), connects)
}

/// A check both scripted providers accept, and the start message Soniox got
/// (the endpoint's context test).
pub(crate) fn accepted_checks() -> (ProviderChecks, impl Fn() -> String) {
    let mock = MockSoniox::new(vec![accepted()]);
    let checks = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(FakeGemini::new(vec![])),
        Some(KEY),
    );
    (checks, move || mock.texts(0)[0].1.clone())
}

/// The check of both providers against these connectors.
fn checks(
    soniox: impl Connector + 'static,
    gemini: impl Connector + 'static,
    key: Option<&str>,
) -> ProviderChecks {
    ProviderChecks::new(
        soniox_env(key),
        Arc::new(soniox),
        gemini_env(key),
        Arc::new(gemini),
    )
}

async fn run(checks: &ProviderChecks) -> ProvidersReport {
    checks.check(async { context() }).await.unwrap()
}

async fn soniox(connector: impl Connector + 'static) -> ProviderResult {
    run(&checks(connector, Hang, Some(KEY))).await.soniox
}

async fn gemini(connector: impl Connector + 'static) -> ProviderResult {
    run(&checks(Hang, connector, Some(KEY))).await.gemini
}

fn text(result: &ProviderResult) -> &str {
    result.error.as_deref().unwrap_or_default()
}

#[tokio::test(start_paused = true)]
async fn an_accepted_start_is_ok_on_both_and_no_audio_is_sent() {
    let capture = Capture::install();
    let mock = MockSoniox::new(vec![accepted()]);
    let fake = FakeGemini::new(vec![]);
    let checks = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(Arc::clone(&fake)),
        Some(KEY),
    );
    let report = run(&checks).await;
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        serde_json::json!({
            "soniox": {"result": "ok", "model": "stt-rt-v6", "error": null},
            "gemini": {"result": "ok", "model": "gemini-test-translate", "error": null},
        })
    );
    let frames: Vec<Frame> = mock.log().into_iter().map(|l| l.frame).collect();
    assert_eq!(
        frames[..2],
        [
            Frame::Text(soniox_env(Some(KEY)).start_message(context())),
            Frame::Text(String::new())
        ],
        "the sessions' start message, then the end"
    );
    assert!(mock.audio(0).is_empty());
    assert_eq!(fake.audio_samples(), [0]);
    let setup: serde_json::Value = serde_json::from_str(&gemini_wire::setup_message(
        "gemini-test-translate",
        GEMINI_LANGUAGE,
        &gemini_env(Some(KEY)).context,
        None,
    ))
    .unwrap();
    assert_eq!(fake.setups(), [setup]);
    assert!(presenter_core::listen::guest::guest_language(GEMINI_LANGUAGE).is_some());
    assert_eq!(
        mock.headers()[0]["authorization"],
        format!("Bearer {KEY}").as_str()
    );
    assert_eq!(fake.headers.lock().unwrap()[0]["x-goog-api-key"], KEY);
    let lines = capture.events(TARGET);
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.level == tracing::Level::INFO));
}

#[tokio::test(start_paused = true)]
async fn soniox_refusals_are_rejected_with_its_own_words() {
    // the raw probe's answers in full; the 402 has the recorded fields (27.11.2026,
    // from the text-to-speech socket), so it only proves how such an answer is read
    for (code, kind, message) in [
        (
            401,
            "unauthenticated",
            "Incorrect API key provided. You can get an API key at https://console.soniox.com",
        ),
        (
            400,
            "model_not_available",
            "The requested model is not available. See https://soniox.com/docs/stt/models for the list of supported models.",
        ),
        (
            402,
            "organization_balance_exhausted",
            "Organization balance exhausted. Please either add funds manually or enable autopay.",
        ),
        (
            400,
            "invalid_request",
            "Audio sample rate -1 is out of the allowed range [4000, 192000].",
        ),
        // only the probed answer is a pass: a reworded one is shown to a person
        (400, "invalid_request", "No audio was received"),
        (400, "model_not_available", "No audio received."),
    ] {
        // the empty first response is never a pass on its own
        let script = answers(&[EMPTY.to_string(), soniox_error(code, kind, message)]);
        let result = soniox(SonioxConnector(MockSoniox::new(vec![script]))).await;
        assert_eq!(result.result, Outcome::Rejected, "{message}");
        assert_eq!(text(&result), format!("{code} {kind} \"{message}\""));
    }
    let refused = soniox(Refuse(403)).await;
    assert_eq!(refused.result, Outcome::Rejected);
    let finished = answers(&[r#"{"tokens":[],"finished":true}"#.to_string()]);
    let normal_end = soniox(SonioxConnector(MockSoniox::new(vec![finished]))).await;
    assert_eq!(normal_end.result, Outcome::Ok);
}

#[tokio::test(start_paused = true)]
async fn soniox_faults_limits_and_silence_are_unreachable() {
    for (code, kind) in [
        (429, "limit_exceeded"),
        (429, "max_concurrent_connections_reached"),
        (408, "request_timeout"),
        (503, "service_unavailable"),
    ] {
        let script = answers(&[soniox_error(code, kind, "later")]);
        let result = soniox(SonioxConnector(MockSoniox::new(vec![script]))).await;
        assert_eq!(result.result, Outcome::Unreachable, "{kind}");
        assert!(text(&result).contains(kind), "{result:?}");
    }
    // a bare connection, or an empty response and a normal close, is no pass
    let closed = answers(&[EMPTY.to_string()]);
    let closed = soniox(SonioxConnector(MockSoniox::new(vec![closed]))).await;
    assert_eq!(closed.result, Outcome::Unreachable);
    assert_eq!(text(&closed), "closed 1000 \"\"");
    let silent = vec![Step::ExpectConfig, Step::GoSilent];
    for (connector, what) in [
        (
            Arc::new(SonioxConnector(MockSoniox::new(vec![silent]))) as Arc<dyn Connector>,
            "connected, never answered",
        ),
        (Arc::new(Hang), "never connected"),
    ] {
        let started = Instant::now();
        let checks = ProviderChecks::new(
            soniox_env(Some(KEY)),
            connector,
            gemini_env(None),
            Arc::new(Hang),
        );
        let result = run(&checks).await.soniox;
        assert_eq!(result.result, Outcome::Unreachable, "{what}");
        assert!(text(&result).ends_with("within 10 s"), "{result:?}");
        let took = started.elapsed();
        assert!(
            took >= CHECK_TIMEOUT && took < CHECK_TIMEOUT + Duration::from_millis(50),
            "{what}: {took:?}"
        );
    }
    assert_eq!(soniox(Refuse(503)).await.result, Outcome::Unreachable);
}

#[tokio::test(start_paused = true)]
async fn gemini_closes_are_read_by_what_they_say() {
    for (code, reason, outcome) in [
        (
            1007,
            "API key not valid. Please pass a valid API key.",
            Outcome::Rejected,
        ),
        (
            1008,
            "models/gemini-dummy-not-real is not found for API version v1beta, or is not supported for bidiGenerateContent. Call ModelSe",
            Outcome::Rejected,
        ),
        // the recorded limit of parallel sessions: it names no balance
        (
            1011,
            "You exceeded your current quota",
            Outcome::Unreachable,
        ),
        // Google's documented wording for an empty prepaid credit
        (
            1011,
            "Your prepayment credits are depleted. Please go to AI Studio",
            Outcome::Rejected,
        ),
        (1011, "Internal error", Outcome::Unreachable),
    ] {
        let script = Script {
            close_on_setup: Some((code, reason)),
            ..Script::default()
        };
        let result = gemini(GeminiConnector(FakeGemini::new(vec![script]))).await;
        assert_eq!(result.result, outcome, "{reason}");
        assert_eq!(text(&result), format!("closed {code} \"{reason}\""));
    }
    for (status, outcome) in [
        (400, Outcome::Rejected),
        (401, Outcome::Rejected),
        (402, Outcome::Rejected),
        (403, Outcome::Rejected),
        (404, Outcome::Rejected),
        (429, Outcome::Unreachable),
        (503, Outcome::Unreachable),
    ] {
        assert_eq!(gemini(Refuse(status)).await.result, outcome, "{status}");
    }
    // connected, the setup read, never answered: the upgrade alone is no pass
    let silent = MockSoniox::new(vec![vec![Step::ExpectConfig, Step::GoSilent]]);
    let result = gemini(SonioxConnector(silent)).await;
    assert_eq!(result.result, Outcome::Unreachable);
    assert_eq!(text(&result), "no answer within 10 s");
}

#[tokio::test]
async fn a_refused_connection_is_unreachable_on_both() {
    // a real socket: the port of a listener that is gone again
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/ws", listener.local_addr().unwrap());
    drop(listener);
    let mut soniox = soniox_env(Some(KEY));
    soniox.url.clone_from(&url);
    let mut gemini = gemini_env(Some(KEY));
    gemini.url = url;
    let connector: Arc<dyn Connector> = Arc::new(TlsConnector);
    let report = run(&ProviderChecks::new(
        soniox,
        Arc::clone(&connector),
        gemini,
        connector,
    ))
    .await;
    for result in [&report.soniox, &report.gemini] {
        assert_eq!(result.result, Outcome::Unreachable, "{result:?}");
        assert!(text(result).contains("refused"), "{result:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_key_nothing_is_opened_and_a_bad_setting_is_rejected() {
    let mock = MockSoniox::new(vec![]);
    let fake = FakeGemini::new(vec![]);
    let none = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(Arc::clone(&fake)),
        None,
    );
    let report = run(&none).await;
    assert_eq!(report.soniox.result, Outcome::NotConfigured);
    assert_eq!(report.gemini.result, Outcome::NotConfigured);
    assert_eq!(
        serde_json::to_value(report.gemini.result).unwrap(),
        "notConfigured"
    );
    // a key that is no header value never leaves the box either
    let broken = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(Arc::clone(&fake)),
        Some("test\nkey"),
    );
    let report = run(&broken).await;
    assert_eq!(report.soniox.result, Outcome::Rejected);
    assert_eq!(report.gemini.result, Outcome::Rejected);
    assert_eq!((mock.connects(), fake.connects()), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn the_key_is_never_in_a_result_or_a_log_and_the_text_is_one_short_line() {
    let capture = Capture::install();
    // the key crosses the cut: it must be removed before the text is cut
    let message = format!("{}{KEY}\n::error::forged {KEY}", "x".repeat(170));
    let script = answers(&[soniox_error(401, "unauthenticated", &message)]);
    let close = Script {
        close_on_setup: Some((1007, "key test-key-not-real\r\n::error::forged")),
        ..Script::default()
    };
    let checks = checks(
        SonioxConnector(MockSoniox::new(vec![script])),
        GeminiConnector(FakeGemini::new(vec![close])),
        Some(KEY),
    );
    let report = run(&checks).await;
    assert_eq!(
        text(&report.gemini),
        "closed 1007 \"key <redacted> ::error::forged\""
    );
    assert_eq!(text(&report.soniox).chars().count(), ERROR_CHARS);
    for result in [&report.soniox, &report.gemini] {
        assert_eq!(result.result, Outcome::Rejected);
        assert!(!text(result).contains("test-"), "{result:?}");
        assert!(!text(result).contains(['\n', '\r']), "{result:?}");
    }
    let lines = capture.events(TARGET);
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.level == tracing::Level::WARN));
    for line in capture.events_with_message("") {
        assert!(!format!("{line:?}").contains(KEY), "{line:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn one_check_at_a_time_and_its_result_is_reused_for_60_seconds() {
    let slow = vec![
        Step::ExpectConfig,
        Step::Wait(Duration::from_secs(3)),
        Step::Reply(soniox_error(401, "unauthenticated", "bad")),
    ];
    let mock = MockSoniox::new(vec![slow, accepted()]);
    let fake = FakeGemini::new(vec![]);
    let checks = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(Arc::clone(&fake)),
        Some(KEY),
    );
    let reads = Arc::new(AtomicUsize::new(0));
    let read = || {
        let reads = Arc::clone(&reads);
        async move {
            reads.fetch_add(1, Ordering::SeqCst);
            context()
        }
    };
    // a caller that goes away after 1 s leaves its check running
    let gone = tokio::time::timeout(Duration::from_secs(1), checks.check(read())).await;
    assert!(gone.is_err());
    let (a, b, c) = tokio::join!(
        checks.check(read()),
        checks.check(read()),
        checks.check(read())
    );
    let (a, b, c) = (a.unwrap(), b.unwrap(), c.unwrap());
    assert_eq!(a.soniox.result, Outcome::Rejected);
    assert_eq!((&b, &c), (&a, &a));
    assert_eq!((mock.connects(), fake.connects()), (1, 1));

    // the clock of a paused runtime moves in whole milliseconds
    tokio::time::sleep(REUSE - Duration::from_millis(10)).await;
    assert_eq!(run(&checks).await, a, "a bad result is reused too");
    assert_eq!((mock.connects(), fake.connects()), (1, 1));
    assert_eq!(reads.load(Ordering::SeqCst), 1);

    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(run(&checks).await.soniox.result, Outcome::Ok);
    assert_eq!((mock.connects(), fake.connects()), (2, 2));
}

fn context_read_without_a_key() -> ContextTerms {
    panic!("the context was read without a key")
}

/// A busy database must neither hold the check (and every caller waiting for
/// it) nor be reported as a provider that does not answer.
#[tokio::test(start_paused = true)]
async fn a_context_that_is_never_read_leaves_the_fixed_terms() {
    let capture = Capture::install();
    let mock = MockSoniox::new(vec![accepted()]);
    let stuck = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(FakeGemini::new(vec![])),
        Some(KEY),
    );
    let never = std::future::pending::<ContextTerms>();
    let report = tokio::time::timeout(CHECK_TIMEOUT, stuck.check(never))
        .await
        .expect("answered within the limit of one provider")
        .unwrap();
    assert_eq!(report.soniox.result, Outcome::Ok);
    assert_eq!(report.gemini.result, Outcome::Ok);
    let fixed = presenter_core::listen::context::context_terms(&ContextInputs::default());
    assert_eq!(
        mock.texts(0)[0].1,
        soniox_env(Some(KEY)).start_message(fixed)
    );
    assert_eq!(capture.events_with_message("fixed terms only").len(), 1);
    // without a Soniox key the context is not even read
    let no_key = checks(Hang, Hang, None);
    let report = no_key
        .check(async { context_read_without_a_key() })
        .await
        .expect("the check did not panic");
    assert_eq!(report.soniox.result, Outcome::NotConfigured);
}

struct NoStore;

#[async_trait]
impl TranscriptionStore for NoStore {
    async fn context_inputs(&self, _today: NaiveDate) -> anyhow::Result<ContextInputs> {
        Ok(ContextInputs::default())
    }
    async fn save_usage(&self, _row: UsageRow) -> anyhow::Result<()> {
        Ok(())
    }
}

/// `count` × 100 ms of voiced audio into the first handheld, as the chain
/// hands it on: 20 ms chunks, then the frame they make.
async fn speak(listen: &ListenService, count: usize) {
    let loud = |samples: usize| -> Arc<[i16]> {
        (0..samples)
            .map(|i| if i % 20 < 10 { 8_000 } else { -8_000 })
            .collect()
    };
    let (chunk, frame): (MicChunk, MicFrame) = (loud(320), loud(1_600));
    for _ in 0..count {
        for _ in 0..5 {
            let _ = listen.chunk_sender("dante-mic-1").send(Arc::clone(&chunk));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = listen.frame_sender("dante-mic-1").send(Arc::clone(&frame));
    }
}

/// Both sessions run and the check talks to the SAME providers.
#[tokio::test(start_paused = true)]
async fn a_check_during_running_sessions_changes_neither_their_state_nor_their_meters() {
    let listening = vec![Step::ExpectConfig, Step::GoSilent];
    let mock = MockSoniox::new(vec![listening, accepted()]);
    let fake = FakeGemini::new(vec![]);
    let listen = ListenService::for_tests();
    listen.set_dante_mics(true);
    listen.transcription().load(
        TranscriptionSetting {
            enabled: true,
            guest_mic: None,
            daily_cap_minutes: 240,
        },
        None,
    );
    // #1043: transcription runs only while someone needs it
    let _screen = ScreenGuard::open(listen.clone());
    assert!(listen.start_transcription_with(TranscriptionDeps {
        asr: Arc::new(SonioxAsr::new(
            soniox_env(Some(KEY)),
            Arc::new(SonioxConnector(Arc::clone(&mock))),
        )),
        key: true,
        model: "stt-rt-v6".to_string(),
        store: Arc::new(NoStore),
    }));
    let meter = DayMeter::default();
    let translate = guest(&fake, Some(KEY), meter.clone());
    let listener = translate.join(&listen, "en").expect("joined");
    listen.set_guest(translate);
    listen.set_providers(checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(Arc::clone(&fake)),
        Some(KEY),
    ));
    tokio::time::sleep(Duration::from_secs(2)).await;
    speak(&listen, 12).await;
    tokio::time::sleep(Duration::from_millis(50)).await;

    // `DayMeter` shows whole minutes: one more chunk (20 ms) now shows
    let sent_ms = 20 * fake.messages().len() as u64;
    assert_eq!(sent_ms, 1_200);
    assert!(meter.spend(today(), 60_000 - sent_ms - 1));

    let snapshot = || {
        let listened: usize = mock.audio(0).iter().map(|(_, bytes)| bytes.len()).sum();
        (
            listen.transcription().status(listen.today()),
            listen.guest().status(&listen),
            listener.state.borrow().clone(),
            listener.cost_nano_usd(),
            listener.times.peek().to_gemini.count(),
            fake.messages().len(),
            (meter.minutes(today()), listened),
        )
    };
    let before = snapshot();
    assert_eq!(before.0.mics[0].state, TranscriptionState::Streaming);
    assert_eq!(before.2, SessionState::Live);
    assert!(before.3 > 0, "the session has a cost: {}", before.3);
    assert!(before.4 > 0, "the session timed its chunks");
    assert_eq!(before.6 .0, 0, "1 ms below the first minute");
    assert_eq!((mock.connects(), fake.connects()), (1, 1));

    let report = listen.providers().check(async { context() }).await.unwrap();
    assert_eq!(report.soniox.result, Outcome::Ok);
    assert_eq!(report.gemini.result, Outcome::Ok);
    assert_eq!((mock.connects(), fake.connects()), (2, 2));
    assert_eq!(snapshot(), before);

    // the sessions go on over their own connections
    speak(&listen, 5).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let after = snapshot();
    assert_eq!(after.0.mics[0].state, TranscriptionState::Streaming);
    assert_eq!(after.2, SessionState::Live);
    assert_eq!(after.6 .1 - before.6 .1, 5 * 3_200, "Soniox heard 500 ms");
    assert_eq!(after.5 - before.5, 25, "Gemini heard 25 chunks");
    assert_eq!(after.6 .0, 1, "the cap counts the session's own chunks");
    assert!(mock.audio(1).is_empty());
    assert_eq!(fake.audio_samples()[1], 0);
    assert_eq!((mock.connects(), fake.connects()), (2, 2));
}
