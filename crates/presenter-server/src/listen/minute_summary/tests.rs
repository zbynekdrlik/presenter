use super::*;
use crate::listen::health::{Heard, ListenHealth};
use presenter_core::listen::mics::fixed_mics;
use presenter_kit::capture::Capture;

const MIC: &str = "dante-mic-1";

/// A piece of sound; with a level it completed a frame.
fn hear(health: &mut ListenHealth, level_dbfs: Option<f32>) {
    let heard = Heard {
        frames: u64::from(level_dbfs.is_some()),
        level_dbfs,
        source: None,
        at: Instant::now(),
    };
    health.heard(MIC, heard);
}

fn packets_per_line(health: &mut ListenHealth) -> Vec<(String, u64)> {
    health
        .take_minute_summaries(Instant::now())
        .into_iter()
        .map(|(id, _, s)| (id, s.packets))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_minute_reports_max_power_mean_voiced_share_and_deltas_then_resets() {
    let mut health = ListenHealth::new(&fixed_mics());
    for _ in 0..4 {
        hear(&mut health, None);
    }
    health.lost(true);
    // -30 and -60 dBFS: max -30, power mean 10*log10((1e-3 + 1e-6)/2) = -33.0,
    // one of the two frames voiced (> -50).
    hear(&mut health, Some(-30.0));
    hear(&mut health, Some(-60.0));
    let lines = health.take_minute_summaries(Instant::now());
    assert_eq!(lines.len(), 1, "only the mic that was heard");
    let (id, _state, s) = &lines[0];
    assert_eq!(id, MIC);
    assert_eq!((s.packets, s.lost), (6, 1));
    assert_eq!(s.level_dbfs_max, -30.0);
    assert!(
        (s.level_dbfs_avg + 33.0).abs() < 0.05,
        "{}",
        s.level_dbfs_avg
    );
    assert_eq!(s.voiced_pct, 50);
    // the next minute starts from zero: one packet, no frame
    hear(&mut health, None);
    let lines = health.take_minute_summaries(Instant::now());
    let s = lines[0].2;
    assert_eq!((s.packets, s.lost, s.voiced_pct), (1, 0, 0));
    assert_eq!(s.level_dbfs_max, SILENCE_DBFS);
}

#[tokio::test(start_paused = true)]
async fn a_silent_mic_gets_one_zero_line_then_nothing_until_packets_return() {
    let mut health = ListenHealth::new(&fixed_mics());
    let line = |packets| vec![(MIC.to_string(), packets)];
    hear(&mut health, None);
    assert_eq!(packets_per_line(&mut health), line(1));
    assert_eq!(packets_per_line(&mut health), line(0));
    assert!(packets_per_line(&mut health).is_empty());
    hear(&mut health, None);
    assert_eq!(packets_per_line(&mut health), line(1));
}

#[tokio::test(start_paused = true)]
async fn the_supervisor_logs_one_info_line_per_mic_per_minute() {
    let capture = Capture::install();
    let service = ListenService::with_mics();
    service.with_health(|health| hear(health, Some(-40.0)));
    let task = tokio::spawn(supervise(service.clone()));
    // let the task arm its interval before the clock moves
    tokio::task::yield_now().await;
    tokio::time::advance(SUMMARY_EVERY + Duration::from_millis(1)).await;
    tokio::task::yield_now().await;
    let lines = capture.events_with_message("mic minute summary");
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(line.target, MIC_TARGET);
    assert_eq!(line.field("mic"), Some(MIC));
    assert_eq!(line.field("packets"), Some("1"));
    assert_eq!(line.field("level_dbfs_max"), Some("-40.0"));
    assert_eq!(line.field("voiced_pct"), Some("100"));
    assert!(line.field("state").is_some());
    // a silent minute: one zero line, then none
    for _ in 0..2 {
        tokio::time::advance(SUMMARY_EVERY).await;
        tokio::task::yield_now().await;
    }
    let lines = capture.events_with_message("mic minute summary");
    let packets: Vec<_> = lines.iter().filter_map(|l| l.field("packets")).collect();
    assert_eq!(packets, vec!["1", "0"]);
    task.abort();
}
