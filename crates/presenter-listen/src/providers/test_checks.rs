//! Scripted checks of the two providers: one they accept, one they refuse
//! (HTTP 401) and count.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use tokio_tungstenite::tungstenite::handshake::client::Request;

use super::ProviderChecks;
use crate::soniox::conn::{ConnectError, Connector, WsStream};
use crate::soniox::test_mock::{
    env as soniox_env, DuplexConnector as SonioxConnector, MockSoniox, Step, KEY,
};
use crate::translate::test_fake::{
    env as gemini_env, DuplexConnector as GeminiConnector, FakeGemini,
};

pub(super) const EMPTY: &str = r#"{"tokens":[],"final_audio_proc_ms":0,"total_audio_proc_ms":0}"#;

/// The check of both providers against these connectors.
pub(super) fn checks(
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

/// A check with keys whose providers refuse them, and how often it
/// connected (the endpoint's tests).
pub fn refused_checks() -> (ProviderChecks, Arc<AtomicUsize>) {
    let connects = Arc::new(AtomicUsize::new(0));
    let count = || Count(Arc::clone(&connects));
    (checks(count(), count(), Some(KEY)), connects)
}

/// A check both scripted providers accept, and the start message Soniox got
/// (the endpoint's context test).
pub fn accepted_checks() -> (ProviderChecks, impl Fn() -> String) {
    let mock = MockSoniox::new(vec![accepted()]);
    let checks = checks(
        SonioxConnector(Arc::clone(&mock)),
        GeminiConnector(FakeGemini::new(vec![])),
        Some(KEY),
    );
    (checks, move || mock.texts(0)[0].1.clone())
}

/// Counts the connects and refuses each with HTTP 401.
pub(super) struct Count(pub(super) Arc<AtomicUsize>);

#[async_trait]
impl Connector for Count {
    async fn connect(&self, _req: Request) -> Result<WsStream, ConnectError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(ConnectError::Refused(401))
    }
}

/// A start Soniox accepted.
pub(super) fn accepted() -> Vec<Step> {
    answers(&[EMPTY.to_string(), no_audio()])
}

/// Config and end read, then these answers, then a normal close.
pub(super) fn answers(replies: &[String]) -> Vec<Step> {
    let mut steps = vec![Step::ExpectConfig, Step::ExpectEnd];
    steps.extend(replies.iter().cloned().map(Step::Reply));
    steps.push(Step::Close(1000, ""));
    steps
}

/// What Soniox answers to a start it accepted, ended with no audio.
pub(super) fn no_audio() -> String {
    soniox_error(400, "invalid_request", "No audio received.")
}

pub(super) fn soniox_error(code: u16, kind: &str, message: &str) -> String {
    serde_json::json!({"tokens": [], "error_code": code, "error_type": kind,
        "error_message": message})
    .to_string()
}
