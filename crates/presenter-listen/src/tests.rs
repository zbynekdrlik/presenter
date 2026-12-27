//! The parts of [`ListenService`] every reader shares: the retry pause, the
//! channels and what a service that never started reports.

use super::*;
use presenter_core::listen::status::{DanteState, MicState};

#[test]
fn retries_back_off_to_a_minute() {
    let waits: Vec<u64> = (1..=8).map(|n| retry_delay(n).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
}

#[tokio::test]
async fn a_service_that_was_never_started_reports_its_mics_waiting() {
    let status = ListenService::with_mics().status();
    assert_eq!(status.dante.state, DanteState::NotStarted);
    let mics: Vec<_> = status
        .mics
        .iter()
        .map(|mic| (mic.mic.id.as_str(), mic.state))
        .collect();
    let waiting = |id| (id, MicState::Waiting);
    assert_eq!(
        mics,
        [
            waiting("dante-mic-1"),
            waiting("dante-mic-2"),
            waiting("dante-mic-3"),
            waiting("dante-mic-4"),
        ]
    );
}

#[tokio::test]
async fn a_slow_reader_loses_the_oldest_frames_and_never_holds_the_sender() {
    let service = ListenService::with_mics();
    let mut slow = service.subscribe_frames("dante-mic-1");
    let extra = 5;
    for n in 0..FRAME_CHANNEL_CAPACITY + extra {
        let frame: MicFrame = vec![n as i16; frames::FRAME_SAMPLES].into();
        let cut = Cut {
            chunks: Vec::new(),
            frames: vec![frame],
        };
        service.send_on("dante-mic-1", cut);
    }
    let lagged = slow.try_recv();
    assert!(
        matches!(lagged, Err(broadcast::error::TryRecvError::Lagged(n)) if n == extra as u64),
        "{lagged:?}"
    );
    assert_eq!(slow.try_recv().unwrap()[0], extra as i16);
}
