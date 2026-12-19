//! #1010: what a stage display is told at a song start, on the rig of
//! `song_start_rig.rs`.
//!
//! These tests check WHAT is shown and in which order. The exact times are
//! pinned without a clock in `osc/song_start.rs`. The only times used here are
//! [`SHORTEST_WAIT`], as a lower bound, and [`SOON`], an upper one that is well
//! over a second longer than such a note needs. Whether a note waited is read from
//! the log ("song start decided"), not from a clock.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::song_start_rig::*;

/// How long AbleSet must keep naming the same song (`SETTLE`).
const SHORTEST_WAIT: Duration = Duration::from_millis(400);

/// Shown within this, a note did not wait for an AbleSet that does not answer:
/// that takes 2 s and more.
const SOON: Duration = Duration::from_millis(1900);

// ─── The note comes before AbleSet's song change (29.11, songs 085 and 097) ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_note_before_the_song_change_never_shows_the_previous_song() {
    for delay in [0, 50, 100] {
        let rig = Rig::playing_alpha().await;
        let sent = rig.note(0).await;
        rig.ableset.set_active_after(BETA, ms(delay));
        rig.wait_for_slide(1, 0).await;
        tokio::time::sleep(ms(300)).await;

        let frames = rig.frames_since(sent);
        assert_eq!(
            frames_of_other_songs(&frames, "beta"),
            NONE,
            "AbleSet changed the song {delay} ms after the note"
        );
        assert_eq!(mixed_frames(&frames), NONE, "delay {delay} ms");
        assert_eq!(rig.slides_since(sent), [(1, 0)], "delay {delay} ms");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_during_the_wait_stay_in_order_and_reach_the_new_song() {
    let rig = Rig::playing_alpha().await;
    // The answer that names Beta takes 700 ms: the start waits that long.
    rig.ableset.with(|fake| fake.latency = ms(700));
    rig.ableset.set_active(BETA);
    let sent = rig.note(0).await;
    tokio::time::sleep(ms(200)).await;
    rig.note(1).await;
    tokio::time::sleep(ms(150)).await;
    rig.note(2).await;
    rig.wait_for_slide(1, 2).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert_eq!(rig.slides_since(sent), [(1, 0), (1, 1), (1, 2)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_ableset_answers_never_show_the_previous_song() {
    for delay in [100, 500] {
        let rig = Rig::playing_alpha().await;
        rig.ableset.with(|fake| fake.latency = ms(500));
        // Let a slow read get under way: it was asked before the note.
        tokio::time::sleep(ms(400)).await;
        let sent = rig.note(0).await;
        rig.ableset.set_active_after(BETA, ms(delay));
        rig.wait_for_slide(1, 0).await;
        tokio::time::sleep(ms(700)).await;

        let frames = rig.frames_since(sent);
        assert_eq!(
            frames_of_other_songs(&frames, "beta"),
            NONE,
            "AbleSet changed the song {delay} ms after the note"
        );
        assert_eq!(rig.slides_since(sent), [(1, 0)], "delay {delay} ms");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_reads_at_the_start_never_show_the_previous_song() {
    let rig = Rig::playing_alpha().await;
    // The read of the note fails, and the next one, 0.1 s later, is good.
    rig.ableset.with(|fake| {
        fake.active = Some(BETA.to_string());
        fake.fail_next = 1;
    });
    let sent = rig.note(0).await;
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(300)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert_eq!(rig.slides_since(sent), [(1, 0)]);
}

/// An outage puts the tracker on longer pauses. The note must not wait for the
/// next scheduled read to learn that AbleSet is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_note_reads_ableset_at_once_after_an_outage() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let before = rig.ableset.requests();
    while rig.ableset.requests() < before + 4 {
        assert!(Instant::now() < deadline, "the tracker stopped reading");
        tokio::time::sleep(ms(20)).await;
    }
    tokio::time::sleep(ms(100)).await;
    rig.ableset.set_active(BETA);
    rig.ableset.set_failing(false);

    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(1, 0).await;
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert!(
        shown - sent < SOON,
        "the first read after the note already names Beta, it took {:?}",
        shown - sent
    );
}

/// AbleSet stood on one song and another one is started: 29.11, 10:02:31 —
/// parked on 077 (not played since 9:05), 085 was started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_another_song_than_the_parked_one_never_shows_the_parked_one() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(1800)).await;

    let sent = rig.note(0).await;
    rig.ableset.set_active_after(GAMMA, ms(100));
    rig.wait_for_slide(2, 0).await;
    tokio::time::sleep(ms(300)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(rig.slides_since(sent), [(2, 0)]);
}

/// Two jumps in quick succession, each reported 200 ms late: the first change
/// belongs to the first note, so it must not answer the second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_quick_jumps_end_on_the_second_song_only() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(200));
    tokio::time::sleep(ms(100)).await;
    let second = rig.note(0).await;
    rig.ableset.set_active_after(GAMMA, ms(200));
    rig.wait_for_slide(2, 0).await;

    let frames = rig.frames_since(second);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(rig.slides_since(second), [(2, 0)]);
}

/// AbleSet reports the change only after the wait. Nothing can tell this from
/// a restart of Alpha in time; the late report must correct it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_after_the_wait_is_corrected_without_a_mixed_frame() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    let wrong = rig.wait_for_slide(0, 0).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(300)).await;

    assert!(
        wrong - sent >= SHORTEST_WAIT,
        "waited only {:?}",
        wrong - sent
    );
    let frames = rig.frames_since(sent);
    assert_eq!(mixed_frames(&frames), NONE);
    assert_eq!(rig.slides_since(sent), [(0, 0), (1, 0)]);
}

// ─── AbleSet changes the song before the note ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_change_clears_the_previous_text_and_never_mixes() {
    let rig = Rig::playing_alpha().await;
    let before = Instant::now();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name without any text", |frame| {
        frame.song_name.as_deref() == Some(BETA)
            && frame.current.is_none()
            && frame.next.is_none()
            && frame.next_song_name.as_deref() == Some(GAMMA)
    })
    .await;

    assert_eq!(mixed_frames(&rig.frames_since(before)), NONE);
    for layout in ["worship-snv", "camera-crew"] {
        let read = rig.state.stage_display_snapshot(layout).await;
        let read = read.unwrap().unwrap();
        assert!(!mixed(&read), "GET snapshot: {}", describe(&read));
        assert!(read.current.is_none(), "GET snapshot: {}", describe(&read));
        assert_eq!(read.song_name.as_deref(), Some(BETA));
    }
}

#[tokio::test]
async fn a_start_note_right_after_the_song_change_is_shown_at_once() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    let before = Instant::now();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name", |frame| {
        frame.song_name.as_deref() == Some(BETA) && frame.current.is_none()
    })
    .await;
    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(100)).await;

    assert!(shown - sent < SOON, "took {:?}", shown - sent);
    let decided = logged(&capture, "song start decided");
    let reason = decided.last().and_then(|line| line.field("reason"));
    assert_eq!(reason, Some("SongChanged"), "the note waited");
    assert_eq!(mixed_frames(&rig.frames_since(before)), NONE);
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert!(
        frames
            .iter()
            .all(|frame| frame.song_name.as_deref() == Some(BETA)),
        "the new song's name must not blink"
    );
}

/// A song without a number in AbleSet's setlist has no song in Presenter. The
/// tracker used to keep the previous song, so its notes showed that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_without_a_number_never_shows_the_previous_song() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.songs.push(("intro".into(), "Intro".into()));
        fake.active = Some("intro".into());
    });
    rig.wait_for("an empty stage", |frame| songs_in(frame).is_empty())
        .await;
    let sent = rig.note(0).await;
    rig.note(1).await;
    tokio::time::sleep(ms(2200)).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "no song at all"), NONE);
    assert_eq!(rig.slides_since(sent), []);
}

// ─── What must keep working ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_of_the_same_song_shows_its_first_slide() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    // And once more.
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;

    assert_eq!(rig.slides_since(sent), [(0, 0), (0, 1), (0, 0)]);
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_inside_a_song_are_shown_at_once_repeats_included() {
    let rig = Rig::playing_alpha().await;
    // AbleSet answers nothing any more, so no note can have waited for it.
    rig.ableset.with(|fake| fake.latency = ms(600_000));
    tokio::time::sleep(ms(300)).await;
    let (answers, start) = (rig.ableset.answers(), Instant::now());
    for index in [3, 1, 2, 1, 3, 2] {
        let sent = rig.note(index).await;
        let shown = rig.wait_for_slide(0, index as usize).await;
        assert!(shown - sent < SOON, "slide {index}: {:?}", shown - sent);
        tokio::time::sleep(ms(90)).await;
    }
    assert_eq!(rig.ableset.answers(), answers, "AbleSet answered meanwhile");
    let frames = rig.frames_since(start);
    assert!(
        frames.iter().all(|frame| frame.current.is_some()),
        "the stage was empty between two notes"
    );
    assert_eq!(
        rig.slides_since(start),
        [(0, 3), (0, 1), (0, 2), (0, 1), (0, 3), (0, 2)]
    );
}

/// The setlist lists the same song twice in a row, under two ids.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_song_twice_in_a_row_starts_again() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.songs.insert(1, ("alpha-again".into(), ALPHA.into()));
    });
    let sent = rig.note(0).await;
    rig.ableset.set_active_after("alpha-again", ms(100));
    let shown = rig.wait_for_slide(0, 0).await;

    assert!(shown - sent < SOON, "took {:?}", shown - sent);
    assert_eq!(rig.slides_since(sent), [(0, 0)]);
    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "alpha"), NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_ableset_down_the_last_known_song_still_follows_the_notes() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    tokio::time::sleep(ms(900)).await;

    let sent = rig.note(3).await;
    let shown = rig.wait_for_slide(0, 3).await;
    assert!(shown - sent < SOON, "took {:?}", shown - sent);
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

/// AbleSet answers slower than the longest wait: the note must still land.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_is_shown_even_when_ableset_never_answers_in_time() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| fake.latency = ms(5000));
    // A read from before that has been answered by then.
    tokio::time::sleep(ms(300)).await;
    let answers = rig.ableset.answers();
    let sent = rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    assert_eq!(rig.ableset.answers(), answers, "AbleSet did answer");
    assert_eq!(rig.slides_since(sent), [(0, 0)]);
}

// ─── The operator ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_operator_click_during_the_wait_is_never_overwritten() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(600));
    tokio::time::sleep(ms(200)).await;
    let clicked = Instant::now();
    rig.click(2, 1).await;
    rig.wait_for_slide(2, 1).await;
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(2500)).await;

    assert_eq!(rig.slides_since(clicked), [(2, 1)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);
    assert_eq!(mixed_frames(&frames), NONE);
}

/// The click is on the song AbleSet still reports, and the change comes just
/// after it: the correction is late, the click stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_correction_never_overwrites_an_operator_click() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    let clicked = Instant::now();
    rig.click(0, 3).await;
    rig.wait_for_slide(0, 3).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(700)).await;

    assert_eq!(rig.slides_since(clicked), [(0, 3)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "alpha"), NONE);
    assert!(frames.iter().all(|frame| frame.current.is_some()));
}

/// The click settles what is SHOWN, not which song AbleSet plays: the next
/// note still has to wait for the change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_note_after_a_click_during_the_wait_still_waits_for_the_new_song() {
    let rig = Rig::playing_alpha().await;
    // The answer that names Beta takes 800 ms: the start waits that long.
    rig.ableset.with(|fake| fake.latency = ms(800));
    rig.ableset.set_active(BETA);
    rig.note(0).await;
    tokio::time::sleep(ms(200)).await;
    let clicked = Instant::now();
    rig.click(1, 0).await;
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(100)).await;
    rig.note(1).await;
    rig.wait_for_slide(1, 1).await;

    assert_eq!(rig.slides_since(clicked), [(1, 0), (1, 1)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
}

/// A song the operator picked is shown under its own name, and AbleSet moving
/// on does not touch it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picked_song_keeps_its_own_name_and_survives_a_song_change() {
    let rig = Rig::playing_alpha().await;
    let clicked = Instant::now();
    rig.click(2, 1).await;
    rig.wait_for_slide(2, 1).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(500)).await;

    let frames = rig.frames_since(clicked);
    assert_eq!(mixed_frames(&frames), NONE);
    assert_eq!(rig.slides_since(clicked), [(2, 1)]);
    assert!(frames
        .iter()
        .all(|frame| frame.song_name.as_deref() == Some("Gamma")));
}

/// The broom during the wait is a manual action like a click.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_broom_during_the_wait_is_never_overwritten() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(500));
    tokio::time::sleep(ms(200)).await;
    let swept = Instant::now();
    rig.state.clear_stage().await.unwrap();
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(2500)).await;

    assert_eq!(rig.slides_since(swept), []);
    assert_eq!(mixed_frames(&rig.frames_since(swept)), NONE);
}

/// A swept stage holds no slide to protect: the next song's name comes at
/// once, as it always did, however soon after the broom AbleSet moves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_swept_stage_takes_the_next_songs_name_at_once() {
    let rig = Rig::playing_alpha().await;
    let swept = Instant::now();
    rig.state.clear_stage().await.unwrap();
    rig.ableset.set_active(BETA);
    rig.wait_for("Beta's name on the swept stage", |frame| {
        frame.song_name.as_deref() == Some(BETA)
    })
    .await;

    let frames = rig.frames_since(swept);
    assert_eq!(mixed_frames(&frames), NONE);
    assert!(frames.iter().all(|frame| frame.current.is_none()));
}

/// Broadcasts that re-read the stage (timers, edits) run next to the clicks
/// and notes. None may publish what it read before a newer slide was shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_background_broadcast_never_brings_back_an_older_slide() {
    let rig = Rig::playing_alpha().await;
    let start = Instant::now();
    let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let broadcasts: Vec<_> = (0..4)
        .map(|_| {
            let (state, running) = (rig.state.clone(), running.clone());
            tokio::spawn(async move {
                while running.load(std::sync::atomic::Ordering::SeqCst) {
                    state.broadcast_stage_snapshots().await.unwrap();
                    tokio::time::sleep(ms(1)).await;
                }
            })
        })
        .collect();
    let mut clicked = vec![(0, 2)];
    for round in 0..60 {
        let place = (round % 3, 1 + round % 2);
        rig.click(place.0, place.1).await;
        clicked.push(place);
    }
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    for task in broadcasts {
        task.await.unwrap();
    }
    rig.wait_for_slide(2, 2).await;

    let mut shown = rig.slides_since(start);
    if shown.first() != clicked.first() {
        shown.insert(0, clicked[0]);
    }
    assert_eq!(shown, clicked, "an older slide came back");
    assert_eq!(mixed_frames(&rig.frames_since(start)), NONE);
}

// ─── The log ───

/// The INFO lines of the song-start log whose message contains `needle`.
fn logged(
    capture: &crate::tracing_capture::Capture,
    needle: &str,
) -> Vec<crate::tracing_capture::Captured> {
    let contains = |message: &str| message.contains(needle);
    capture
        .events("presenter::song_start")
        .into_iter()
        .filter(|event| event.level == tracing::Level::INFO)
        .filter(|event| event.field("message").is_some_and(contains))
        .collect()
}

#[tokio::test]
async fn the_log_times_the_note_the_change_and_the_correction() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_slide(1, 0).await;

    let notes = logged(&capture, "note received");
    let note = notes.last().expect("the note is logged");
    assert_eq!(note.field("index"), Some("0"));
    assert_eq!(note.field("prefix"), Some("077"));
    let changes = logged(&capture, "song change seen");
    let change = changes.last().expect("the song change is logged");
    assert_eq!(change.field("from"), Some("077"));
    assert_eq!(change.field("to"), Some("085"));
    let corrections = logged(&capture, "correction applied");
    assert_eq!(corrections.len(), 1);
    assert_eq!(corrections[0].field("from"), Some("077"));
    assert_eq!(corrections[0].field("to"), Some("085"));
    let elapsed = corrections[0].field("since_note_ms").unwrap_or_default();
    let elapsed: u64 = elapsed.parse().unwrap();
    assert!((400..4000).contains(&elapsed), "{elapsed} ms");
}

#[tokio::test]
async fn a_burst_of_notes_cannot_flood_the_log() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    for round in 0..60 {
        rig.note(1 + round % 3).await;
        tokio::time::sleep(ms(2)).await;
    }
    rig.wait_for_slide(0, 3).await;
    tokio::time::sleep(ms(200)).await;

    let lines = logged(&capture, "").len();
    assert!((1..=30).contains(&lines), "{lines} INFO lines for 60 notes");
}
