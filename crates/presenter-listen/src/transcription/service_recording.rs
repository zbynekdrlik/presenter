//! Whether the service is being recorded (#1163, owner 27.12.2026: "aby ked sa
//! nahrava tak aby robil vzdy prepis"). The program that records the picture is
//! asked every few seconds: vswitcher on the strih, `GET /api/v1/state`, whose
//! `recording.active` is true from the button to the button, also while its
//! server restarts. A camera recorded alone does not count.

use std::time::Duration;

use presenter_kit::{ticker, worth_a_line, Peer};
use serde::Deserialize;
use tokio::time::Instant;

use super::ASR_TARGET;
use crate::ListenService;

const STATE: &str = "/api/v1/state";
const ASK_EVERY: Duration = Duration::from_secs(5);
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
/// A recording goes on this long without an answer: vswitcher itself continues
/// one after a restart of its computer within 15 minutes.
const HELD_FOR: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Deserialize)]
struct State {
    recording: Recording,
}

#[derive(Debug, Deserialize)]
struct Recording {
    active: bool,
}

/// What was last heard of the recording.
#[derive(Debug, Default)]
struct Heard {
    /// The last answer that said "yes", while none said "no".
    active_at: Option<Instant>,
    /// Questions without a usable answer in a row.
    silent: u64,
}

impl Heard {
    /// Whether the service is recorded, after this answer to a question.
    fn after(&mut self, answer: Result<bool, String>, now: Instant) -> bool {
        match answer {
            Ok(active) => {
                if self.silent > 0 {
                    tracing::info!(target: ASR_TARGET, unanswered = self.silent, "the recorder answers again");
                }
                self.silent = 0;
                self.active_at = active.then_some(now);
            }
            Err(error) => {
                self.silent = self.silent.saturating_add(1);
                let held = self.held(now);
                // Between the events the strih is switched off: nothing is wrong.
                if worth_a_line(self.silent) && held {
                    tracing::warn!(target: ASR_TARGET, %error, unanswered = self.silent, "the recorder does not answer while it records — the transcription goes on for 15 minutes");
                } else if worth_a_line(self.silent) {
                    tracing::info!(target: ASR_TARGET, %error, unanswered = self.silent, "the recorder does not answer");
                }
            }
        }
        self.held(now)
    }

    fn held(&self, now: Instant) -> bool {
        self.active_at
            .is_some_and(|at| now.saturating_duration_since(at) < HELD_FOR)
    }
}

async fn records(recorder: &Peer) -> Result<bool, String> {
    let state = recorder.read::<State>(STATE, ANSWER_WITHIN).await?;
    let state = state.ok_or_else(|| format!("it has no {STATE}"))?;
    Ok(state.recording.active)
}

/// Ask `recorder` for the life of the process and tell the supervisor.
pub(crate) async fn follow(recorder: Peer, listen: ListenService) {
    tracing::info!(target: ASR_TARGET, recorder = recorder.base(), "a recorded service is transcribed");
    let mut heard = Heard::default();
    let mut tick = ticker(ASK_EVERY);
    loop {
        tick.tick().await;
        let answer = records(&recorder).await;
        let recorded = heard.after(answer, Instant::now());
        listen.transcription().set_recorded(recorded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_kit::capture::Capture;
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn silence() -> Result<bool, String> {
        Err("HTTP 503".to_string())
    }

    #[test]
    fn a_recording_is_held_for_a_quarter_of_an_hour_without_an_answer() {
        let capture = Capture::install();
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut heard = Heard::default();
        assert!(!heard.after(silence(), at(0)), "never heard of one");
        assert!(!heard.after(Ok(false), at(1)));
        assert!(heard.after(Ok(true), at(2)));
        assert!(heard.after(silence(), at(3)));
        assert!(heard.after(silence(), at(16)));
        assert!(
            !heard.after(silence(), at(17)),
            "15 minutes after the last yes"
        );
        assert!(heard.after(Ok(true), at(18)));
        assert!(!heard.after(Ok(false), at(18)), "stopped: at once");
        assert!(!heard.after(silence(), at(18)), "a stopped one is not held");
        let warned = capture.events_with_message("the recorder does not answer while it records");
        assert_eq!(warned.len(), 2, "the 1st and 2nd question: {warned:?}");
    }

    /// vswitcher's answer (its docs/API.md), shortened.
    async fn vswitcher(program: bool, camera: bool) -> MockServer {
        let server = MockServer::start().await;
        let file = |active: bool| json!({"active": active, "since": "2026-12-22T10:00:00+01:00", "file": "2026-12-22 10-00-00.mkv"});
        let state = json!({
            "rev": 15, "atMs": 1_798_398_000_123_u64,
            "recording": file(program),
            "cameraRecordings": {"cam2": file(camera)},
        });
        Mock::given(path(STATE))
            .respond_with(ResponseTemplate::new(200).set_body_json(state))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn only_a_recording_of_the_program_counts() {
        for (program, camera) in [(true, false), (true, true), (false, true), (false, false)] {
            let server = vswitcher(program, camera).await;
            let recorder = Peer::at(&server.uri()).unwrap();
            assert_eq!(records(&recorder).await, Ok(program), "camera: {camera}");
        }
        // Another program at that address: no answer, and not "nothing records".
        let other = MockServer::start().await;
        let answer = records(&Peer::at(&other.uri()).unwrap()).await;
        assert_eq!(answer, Err(format!("it has no {STATE}")));
    }

    #[tokio::test]
    async fn the_supervisor_is_told_of_a_recording() {
        let server = vswitcher(true, false).await;
        let listen = ListenService::for_tests();
        let mut recorded = listen.transcription().demand.recorded.subscribe();
        let recorder = Peer::at(&server.uri()).unwrap();
        let asking = tokio::spawn(follow(recorder, listen.clone()));
        let heard = recorded.wait_for(|recorded| *recorded);
        let heard = tokio::time::timeout(Duration::from_secs(5), heard).await;
        assert!(heard.is_ok_and(|heard| heard.is_ok()), "it says so at once");
        asking.abort();
    }
}
