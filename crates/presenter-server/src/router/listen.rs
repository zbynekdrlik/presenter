//! The microphones that are listened to (#852): what is heard, the recorder and
//! the transcription. A broken rule is refused with its Slovak text.
//!
//! `POST /listen/providers/check` asks both cloud providers after a deploy; the
//! guests' port does not have it. `GET /listen/ws` is the live transcript.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use presenter_api::listening::{ChooseSession, ReadListening, SetTranscription, SwitchRecorder};
use presenter_api::live::HearTranscript;
use presenter_api::Endpoint;
use presenter_core::listen::recorder::RecorderSetting;
use presenter_core::listen::status::ListenStatus;
use presenter_core::listen::transcription::{CapOutOfRange, TranscriptionStatus};
use tracing::instrument;

use super::client::ClientIp;
use super::contract::{Call, Serve};
use super::AppError;
use crate::listen::providers::ProvidersReport;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadListening, listening)
        .serve(SwitchRecorder, switch_recorder)
        .serve(SetTranscription, set_transcription)
        .serve(ChooseSession, choose_session)
        .route(
            HearTranscript::PATH,
            get(super::listen_ws::listen_websocket),
        )
        .route("/listen/providers/check", post(check_providers))
}

async fn listening(
    State(state): State<AppState>,
    _: Call<ReadListening>,
) -> Result<ListenStatus, AppError> {
    Ok(state.listen_status())
}

#[instrument(skip_all)]
async fn switch_recorder(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<SwitchRecorder>,
) -> Result<RecorderSetting, AppError> {
    Ok(state.set_listen_recorder(ask.enabled, &actor).await?)
}

#[instrument(skip_all)]
async fn set_transcription(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<SetTranscription>,
) -> Result<TranscriptionStatus, AppError> {
    let status = state.set_listen_transcription(ask, &actor).await;
    status.map_err(AppError::by_rule::<CapOutOfRange>)
}

#[instrument(skip_all)]
async fn choose_session(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<ChooseSession>,
) -> Result<TranscriptionStatus, AppError> {
    Ok(state.set_listen_session(ask.mode, &actor).await?)
}

#[instrument(skip_all)]
async fn check_providers(State(state): State<AppState>) -> Result<Json<ProvidersReport>, AppError> {
    let report = state.check_listen_providers().await?;
    report.map(Json).ok_or_else(|| {
        AppError::service_unavailable("v režime validate sa poskytovatelia nekontrolujú")
    })
}

/// The longest sound [`play_for_test`] takes: two hours.
#[cfg(feature = "test-helpers")]
pub(super) const PLAYED_BYTES: usize = 2 * 3_600 * 2 * 16_000;

/// Test builds only, on a server whose Dante interface is called `test`: play the
/// body (16 kHz mono s16le) into a microphone's channel, round and round in place
/// of what it played; an empty body stops it.
#[cfg(feature = "test-helpers")]
#[instrument(skip_all, fields(mic = %mic_id))]
pub(super) async fn play_for_test(
    State(state): State<AppState>,
    axum::extract::Path(mic_id): axum::extract::Path<String>,
    body: bytes::Bytes,
) -> Result<axum::http::StatusCode, AppError> {
    let samples = body.chunks_exact(2);
    let sound = samples.map(|pair| i16::from_le_bytes([pair[0], pair[1]]));
    if state.play(&mic_id, sound.collect()) {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(AppError::not_found(
            "the test device has no such microphone",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::asked::{request, sent, with};
    use axum::http::{Method, StatusCode};
    use presenter_core::listen::recorder::LISTEN_RECORDER_KEY;
    use presenter_persistence::StoredSetting;
    use serde_json::{json, Value};
    use std::time::Duration;

    async fn send(
        state: &AppState,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = request(method, uri, body.map(|body| body.to_string()));
        let sender = [("x-forwarded-for", "203.0.113.9")];
        sent(state, with(request, &sender)).await
    }

    #[tokio::test]
    async fn a_server_without_a_dante_interface_has_no_mics_and_an_unstarted_device() {
        let state = AppState::in_memory().await.unwrap();
        let (status, body) = send(&state, Method::GET, "/listen/status", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["dante"]["state"], "not_started");
        assert_eq!(body["mics"], json!([]));
    }

    /// From the device to the page: a 1 kHz tone at half scale into channel 1.
    #[tokio::test]
    async fn sound_on_a_dante_channel_shows_in_the_status_of_its_mic() {
        let state = AppState::in_memory_with_mics().await.unwrap();
        assert!(state.start_listen().await);
        let tone: Vec<i16> = (0..16_000)
            .map(|n| 16_383.5 * (f64::from(n) * std::f64::consts::TAU / 16.0).sin())
            .map(|sample| sample.round() as i16)
            .collect();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut playing = false;
        let status = loop {
            // the device has its channels once it runs
            playing = playing || state.play("dante-mic-1", tone.clone());
            let (_, status) = send(&state, Method::GET, "/listen/status", None).await;
            if status["mics"][0]["framesOut"].as_u64() >= Some(5) {
                break status;
            }
            assert!(tokio::time::Instant::now() < deadline, "{status:#}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(status["dante"]["state"], "running");
        let mic = &status["mics"][0];
        assert_eq!(
            (&mic["id"], &mic["state"], &mic["voiced"]),
            (&json!("dante-mic-1"), &json!("receiving"), &json!(true))
        );
        let level = mic["levelDbfs"].as_f64().unwrap();
        assert!(
            (-9.6..=-8.5).contains(&level),
            "1 kHz at half scale ≈ −9.03 dBFS: {level}"
        );
        let silent = &status["mics"][1];
        assert_eq!(
            (&silent["state"], &silent["packets"]),
            (&json!("waiting"), &json!(0))
        );
    }

    #[tokio::test]
    async fn put_listen_recorder_switches_it_on_for_today_audits_and_shows_in_the_status() {
        let state = AppState::in_memory_with_mics().await.unwrap();
        let (status, reply) = send(
            &state,
            Method::PUT,
            "/listen/recorder",
            Some(json!({"enabled": true})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let day = reply["enabledFor"].as_str().unwrap().to_string();
        assert!(
            chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").is_ok(),
            "{reply}"
        );
        let (_, live) = send(&state, Method::GET, "/listen/status", None).await;
        assert_eq!(
            (
                live["recorder"]["enabled"].clone(),
                live["recorder"]["enabledFor"].clone()
            ),
            (json!(true), json!(day))
        );
        let off = |n| {
            json!({"id": format!("dante-mic-{n}"), "state": "off", "file": null,
            "bytes": 0, "droppedFrames": 0, "error": null})
        };
        assert_eq!(
            live["recorder"]["mics"],
            json!([off(1), off(2), off(3), off(4)]),
            "every mic, off until the writers arrive (C1b-4)"
        );
        let stored = state
            .repository()
            .setting(&StoredSetting::<Value>::json(LISTEN_RECORDER_KEY))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored, json!({"enabledFor": day}));
        assert_eq!(
            send(
                &state,
                Method::PUT,
                "/listen/recorder",
                Some(json!({"enabled": false}))
            )
            .await,
            (StatusCode::OK, json!({"enabledFor": null}))
        );
        let (_, live) = send(&state, Method::GET, "/listen/status", None).await;
        assert_eq!(live["recorder"]["enabled"], json!(false));
        let audit = state
            .repository()
            .list_settings_audit(Some("app_settings"), Some(LISTEN_RECORDER_KEY), None, 10)
            .await
            .unwrap();
        assert_eq!(audit.len(), 2, "one audit row per toggle");
        assert!(audit.iter().all(|row| row.actor == "203.0.113.9"));
        let changes: Vec<(Option<Value>, Value)> = audit
            .iter()
            .map(|row| (row.before_json.clone(), row.after_json.clone()))
            .collect();
        let on = json!({"enabledFor": day});
        for expected in [(None, on.clone()), (Some(on), json!({"enabledFor": null}))] {
            assert!(changes.contains(&expected), "{expected:?} in {changes:?}");
        }
    }
}
