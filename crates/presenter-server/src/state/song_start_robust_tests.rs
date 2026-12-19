//! #1010 review: a song start under repeated notes, database errors,
//! cancelled requests, a dead listener and outages. On the rig of
//! `song_start_rig.rs`.

use std::time::Instant;

use futures_util::FutureExt;
use presenter_core::SlideId;
use sea_orm::{ConnectionTrait, Statement};

use super::song_start_rig::*;

/// Every write of the stage state that names `slide` fails until
/// [`let_writes_through`].
async fn refuse_writes_of(rig: &Rig, slide: SlideId) {
    let db = rig.state.repository.connection();
    for (name, event) in [("refuse_insert", "INSERT"), ("refuse_update", "UPDATE")] {
        let sql = format!(
            "CREATE TRIGGER {name} BEFORE {event} ON stage_state \
             WHEN NEW.current_slide_id = '{slide}' \
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END"
        );
        db.execute(Statement::from_string(db.get_database_backend(), sql))
            .await
            .unwrap();
    }
}

async fn let_writes_through(rig: &Rig) {
    let db = rig.state.repository.connection();
    for name in ["refuse_insert", "refuse_update"] {
        let sql = format!("DROP TRIGGER {name}");
        db.execute(Statement::from_string(db.get_database_backend(), sql))
            .await
            .unwrap();
    }
}

// ─── Repeated first notes ───

/// First notes that come faster than a song can settle kept the stage empty for
/// as long as they came. The whole wait is bounded from its FIRST note.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_notes_that_keep_coming_cannot_keep_the_stage_empty() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    while rig.slides_since(sent).is_empty() {
        // The cap is 4 s after the first note; the rest is for a slow machine.
        assert!(
            sent.elapsed() < ms(8000),
            "nothing shown for 8 s of first notes"
        );
        tokio::time::sleep(ms(250)).await;
        rig.note(0).await;
    }
    assert_eq!(rig.slides_since(sent), [(0, 0)]);
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

/// Each note dropped the read that was running, so an AbleSet that answers
/// slower than the notes come never answered, and the previous song won.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_first_notes_do_not_keep_restarting_the_read() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| fake.latency = ms(700));
    rig.ableset.set_active(BETA);
    let start = rig.note(0).await;
    while !rig.slides_since(start).iter().any(|(_, slide)| *slide == 0) {
        assert!(start.elapsed() < ms(9000), "no first slide was shown");
        tokio::time::sleep(ms(250)).await;
        rig.note(0).await;
    }
    assert_eq!(rig.slides_since(start)[0], (1, 0));
    let frames = rig.frames_since(start);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
}

// ─── Database errors ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_note_of_the_queue_does_not_cost_the_notes_after_it() {
    let rig = Rig::playing_alpha().await;
    refuse_writes_of(&rig, rig.songs[1].slides[1].id).await;
    // The answer that names Beta takes 700 ms: the start waits that long.
    rig.ableset.with(|fake| fake.latency = ms(700));
    rig.ableset.set_active(BETA);
    let sent = rig.note(0).await;
    tokio::time::sleep(ms(100)).await;
    rig.note(1).await;
    tokio::time::sleep(ms(100)).await;
    rig.note(2).await;
    rig.wait_for_slide(1, 2).await;
    assert_eq!(rig.slides_since(sent), [(1, 0), (1, 2)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_that_fails_is_made_once_the_database_works_again() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    refuse_writes_of(&rig, rig.songs[1].slides[0].id).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(300)).await;
    let_writes_through(&rig).await;
    rig.wait_for_slide(1, 0).await;
}

/// The song the correction was for is not in Presenter, and AbleSet moves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_is_not_used_up_by_a_song_presenter_lacks() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.ableset.with(|fake| {
        fake.songs.push(("foreign".into(), "200 Foreign".into()));
        fake.active = Some("foreign".into());
    });
    rig.wait_for_song("200").await;
    tokio::time::sleep(ms(300)).await;
    rig.ableset.set_active(BETA);
    rig.wait_for_slide(1, 0).await;
}

// ─── The stage never stays empty by accident ───

/// A request can be dropped at any await (the client went away). Dropped
/// after its write but before its broadcast, the displays kept the empty stage
/// of the wait while the stage was the click's or the broom's.
///
/// The drop point is made exact: the test holds the stage layout lock, which
/// the broadcast needs right after the write and nothing before it does,
/// waits until the write is in the database, drops the request, then lets go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_or_broom_dropped_between_its_write_and_its_broadcast_still_reaches_the_displays() {
    let rig = Rig::playing_alpha().await;
    for click in [true, false] {
        // Past the duplicate window of the round before.
        tokio::time::sleep(ms(90)).await;
        rig.note(0).await;
        rig.wait_for("the empty stage of the wait", |frame| {
            frame.song_name.is_none() && frame.current.is_none()
        })
        .await;
        let gamma = &rig.songs[2];
        let slide = gamma.slides[1].id;
        let written = |state: Option<presenter_core::StageState>| {
            let state = state.unwrap_or_else(presenter_core::StageState::cleared);
            if click {
                state.current_slide_id == Some(slide)
            } else {
                state.current_slide_id.is_none()
            }
        };

        let held = rig.state.stage_layout.write().await;
        let mut request = if click {
            rig.state
                .update_stage_state(gamma.id, slide, None, None, None)
                .boxed()
        } else {
            rig.state.clear_stage().boxed()
        };
        let in_database = async {
            while !written(rig.state.repository.get_stage_state().await.unwrap()) {
                tokio::time::sleep(ms(2)).await;
            }
        };
        tokio::select! {
            done = &mut request => panic!("click {click}: ended before its broadcast: {done:?}"),
            () = in_database => {}
            () = tokio::time::sleep(ms(3000)) => panic!("click {click}: never written"),
        }
        drop(request);
        drop(held);

        // What a new display reads and what the old ones were told agree.
        let deadline = Instant::now() + ms(1000);
        loop {
            let read = stage_now(&rig).await;
            let told = rig.frames.lock().unwrap().last().cloned();
            let told = told.map(|(_, frame)| (frame.current_slide_id, frame.song_name));
            let read = (read.current_slide_id, read.song_name);
            if told.as_ref() == Some(&read) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "click {click}: displays show {told:?}, the stage is {read:?}"
            );
            tokio::time::sleep(ms(20)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dead_listener_never_leaves_the_stage_empty() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.wait_for("the empty stage of the wait", |frame| {
        frame.song_name.is_none() && frame.current.is_none()
    })
    .await;
    rig.state.osc_bridge.abort_listener_for_tests().await;
    rig.wait_for("Alpha again", |frame| {
        current_text(frame) == "alpha verse two"
    })
    .await;
}

/// A read for a (re)connecting display must not overtake a stage change in
/// progress: it could put a slide read before the change under a wait flag
/// read after it. Held here the way a trigger holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_snapshot_read_never_overtakes_a_stage_change_in_progress() {
    let rig = Rig::playing_alpha().await;
    let change = rig.state.stage_trigger_lock.clone().lock_owned().await;
    let state = rig.state.clone();
    let read = tokio::spawn(async move { state.stage_display_snapshot("worship-snv").await });
    tokio::time::sleep(ms(300)).await;
    let beta = &rig.songs[1];
    let next = presenter_core::StageState::new(Some(beta.id), Some(beta.slides[1].id), None, None);
    rig.state
        .repository
        .upsert_stage_state(&next)
        .await
        .unwrap();
    drop(change);
    let frame = read.await.unwrap().unwrap().unwrap();
    assert_eq!(current_text(&frame), "beta verse one");
}

// ─── The reads ───

/// 1.6 MB every 100 ms is for a wait only. Counted, so a slow machine can
/// only make the number smaller.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_fast_reads_stop_once_a_start_is_decided() {
    for late in [false, true] {
        let rig = Rig::playing_alpha().await;
        rig.note(0).await;
        if !late {
            rig.ableset.set_active(BETA);
        }
        rig.wait_for_slide(usize::from(!late), 0).await;
        tokio::time::sleep(ms(150)).await;
        let before = rig.ableset.requests();
        let from = Instant::now();
        tokio::time::sleep(ms(800)).await;
        let reads = rig.ableset.requests() - before;
        // 250 ms apart, one more at each edge.
        let normal = from.elapsed().as_millis() as u32 / 250 + 2;
        assert!(
            reads <= normal,
            "{reads} reads, {normal} expected at most (a restart: {late})"
        );
    }
}

/// The outage put the normal reads seconds apart. The late change is still
/// seen while it can be corrected.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_change_after_an_outage_is_still_corrected() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    let before = rig.ableset.requests();
    let deadline = Instant::now() + ms(10_000);
    while rig.ableset.requests() < before + 4 {
        assert!(Instant::now() < deadline, "the tracker stopped reading");
        tokio::time::sleep(ms(20)).await;
    }
    let sent = rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    let wait = ms(2700).saturating_sub(sent.elapsed());
    tokio::time::sleep(wait).await;
    rig.ableset.set_active(BETA);
    rig.ableset.set_failing(false);
    rig.wait_for_slide(1, 0).await;
}

// ─── Diagnostics ───

/// #655 F16: a note while AbleSet is switched off leaves a trace.
#[tokio::test]
async fn a_note_while_ableset_is_off_is_warned_about_and_recorded() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    let settings = rig.state.ableset_settings().await.unwrap();
    let draft = presenter_core::AbleSetSettingsDraft {
        enabled: false,
        host: settings.host,
        osc_port: settings.osc_port,
        http_port: settings.http_port,
        library_name: settings.library_name,
        song_prefix_length: settings.song_prefix_length,
    };
    let source = presenter_persistence::SettingsAuditSource::HttpSetter;
    rig.state
        .update_ableset_settings(draft, source, "test")
        .await
        .unwrap();
    let attempts = || async {
        let status = rig.state.ableset_status_snapshot().await;
        status.recent_attempts
    };
    let before = attempts().await.len();
    let sent = rig.note(3).await;
    let deadline = Instant::now() + ms(3000);
    while attempts().await.len() == before {
        assert!(Instant::now() < deadline, "the note left no trace");
        tokio::time::sleep(ms(20)).await;
    }
    let last = attempts().await.pop().unwrap();
    assert_eq!((last.input.as_str(), last.found), ("077", false));
    let warned = capture.events_with_message("AbleSet integration is disabled");
    assert!(warned
        .iter()
        .any(|event| event.level == tracing::Level::WARN));
    assert_eq!(rig.slides_since(sent), []);
}
