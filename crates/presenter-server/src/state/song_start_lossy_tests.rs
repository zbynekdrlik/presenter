//! #1095: AbleSet behind a lossy network. A whole song ran under the previous
//! song's number, because the answer that names the song did not arrive in
//! time, the reads then paused for up to a minute, and a change found later
//! only cleared the stage. On the rig of `song_start_rig.rs`.

use std::time::{Duration, Instant};

use super::song_start_rig::*;

/// Longer than any request waits, so AbleSet answers nothing at all.
const NEVER: Duration = Duration::from_secs(600);

/// What keeps Presenter from learning the song.
#[derive(Debug, Clone, Copy)]
enum Outage {
    /// No answer at all.
    Silent,
    /// The answer begins and its body stops on the way.
    BrokenBodies,
}

impl Outage {
    /// AbleSet moves to `song`, and Presenter cannot learn it.
    fn begin(self, rig: &Rig, song: &str) {
        rig.ableset.with(|fake| {
            fake.active = Some(song.to_string());
            match self {
                Self::Silent => fake.latency = NEVER,
                Self::BrokenBodies => fake.body = BodyPace::Stops,
            }
        });
    }
}

fn end_outage(rig: &Rig) {
    rig.ableset.with(|fake| {
        fake.latency = Duration::ZERO;
        fake.body = BodyPace::AtOnce;
    });
}

/// The first slide and the notes after it, all shown for the last known song.
async fn play_blind(rig: &Rig, song: usize, last: i32) {
    for index in 0..=last {
        rig.note(index).await;
        rig.wait_for_slide(song, index as usize).await;
        // Past the duplicate window.
        tokio::time::sleep(ms(90)).await;
    }
}

async fn status(rig: &Rig) -> serde_json::Value {
    serde_json::to_value(rig.state.ableset_status_snapshot().await).unwrap()
}

// ─── The answer is slow ───

/// 2.7 s for the body, as at SNV (1.6–2.5 s). The old limit of 2 s for the
/// whole answer failed every such read; the wait of the first note lasts
/// until the answer that is on its way is here.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_slower_than_two_seconds_still_decides_the_song() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.active = Some(BETA.to_string());
        fake.body = BodyPace::Slowly(ms(2700) / BODY_PARTS);
    });
    let sent = rig.note(0).await;
    rig.wait_for_slide(1, 0).await;

    let frames = rig.frames_since(sent);
    assert_eq!(frames_of_other_songs(&frames, "beta"), NONE);
    assert_eq!(rig.slides_since(sent), [(1, 0)]);
}

// ─── The song is found late ───

/// The owner's case: the change was missed at the start, and the whole song
/// ran under the previous number. Now it ends with the first answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_played_during_an_outage_is_right_at_the_slide_it_has_reached() {
    for outage in [Outage::Silent, Outage::BrokenBodies] {
        let rig = Rig::playing_alpha().await;
        outage.begin(&rig, BETA);
        play_blind(&rig, 0, 3).await;

        let recovered = Instant::now();
        end_outage(&rig);
        rig.wait_for_slide(1, 3).await;
        tokio::time::sleep(ms(600)).await;

        assert_eq!(rig.slides_since(recovered), [(1, 3)], "{outage:?}");
        let frames = rig.frames_since(recovered);
        assert_eq!(frames_of_other_songs(&frames, "beta"), NONE, "{outage:?}");
        assert_eq!(mixed_frames(&frames), NONE, "{outage:?}");
    }
}

/// The last known song is not in Presenter, so nothing could be shown. The
/// song that really plays still comes at the slide it has reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_that_could_show_nothing_count_once_the_song_is_known() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| {
        fake.songs.push(("foreign".into(), "200 Foreign".into()));
        fake.active = Some("foreign".into());
    });
    rig.wait_for_song("200").await;
    Outage::Silent.begin(&rig, BETA);
    let start = rig.note(0).await;
    // The longest wait is over, with nothing to show.
    tokio::time::sleep(ms(4200)).await;
    for index in [1, 2] {
        rig.note(index).await;
        tokio::time::sleep(ms(90)).await;
    }
    assert_eq!(rig.slides_since(start), []);
    end_outage(&rig);
    rig.wait_for_slide(1, 2).await;
    assert_eq!(rig.slides_since(start), [(1, 2)]);
}

/// A whole song was played in the outage and AbleSet is parked on the next one
/// when it answers again. More slides came than that one has, so they were not
/// its own: it must not appear on the walls.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_slide_of_a_longer_song_is_not_shown_for_the_next_one() {
    let rig = Rig::playing_alpha().await;
    Outage::Silent.begin(&rig, GAMMA);
    for (index, shown) in [(0, 0), (1, 1), (5, 3), (2, 2)] {
        rig.note(index).await;
        rig.wait_for_slide(0, shown).await;
        tokio::time::sleep(ms(90)).await;
    }
    let recovered = Instant::now();
    rig.ableset.set_active(BETA);
    end_outage(&rig);
    rig.wait_for("Beta's name without a slide", |frame| {
        frame.song_name.as_deref() == Some(BETA) && frame.current.is_none()
    })
    .await;
    tokio::time::sleep(ms(600)).await;
    assert_eq!(rig.slides_since(recovered), []);

    // Beta starts as usual.
    rig.note(0).await;
    rig.wait_for_slide(1, 0).await;
}

/// A change without a first note since the last confirmation: AbleSet jumped
/// or was parked, and which slide of the new song it is nobody knows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_first_note_a_late_change_only_clears_the_stage() {
    let rig = Rig::playing_alpha().await;
    Outage::Silent.begin(&rig, BETA);
    let start = rig.note(3).await;
    rig.wait_for_slide(0, 3).await;
    end_outage(&rig);
    rig.wait_for("Beta's name without a slide", |frame| {
        frame.song_name.as_deref() == Some(BETA) && frame.current.is_none()
    })
    .await;
    tokio::time::sleep(ms(600)).await;
    assert_eq!(rig.slides_since(start), [(0, 3)]);

    // The next note shows.
    rig.note(1).await;
    rig.wait_for_slide(1, 1).await;
}

/// The first answer after the outage names a song for a moment only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moments_wrong_song_after_an_outage_does_not_cost_the_text() {
    let rig = Rig::playing_alpha().await;
    Outage::Silent.begin(&rig, ALPHA);
    play_blind(&rig, 0, 2).await;
    rig.ableset.script(&[BETA]);
    end_outage(&rig);
    rig.ableset.script_done().await;
    rig.wait_for_slide(0, 2).await;
    tokio::time::sleep(ms(600)).await;
    let now = stage_now(&rig).await;
    assert_eq!(current_text(&now), "alpha verse two", "{}", describe(&now));
}

/// The operator chose a slide after the notes: the correction comes too late.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_never_overwrites_the_operators_newer_click() {
    let rig = Rig::playing_alpha().await;
    Outage::Silent.begin(&rig, BETA);
    play_blind(&rig, 0, 2).await;
    let clicked = Instant::now();
    rig.click(2, 1).await;
    rig.wait_for_slide(2, 1).await;
    end_outage(&rig);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(800)).await;

    assert_eq!(rig.slides_since(clicked), [(2, 1)]);
    let frames = rig.frames_since(clicked);
    assert_eq!(frames_of_other_songs(&frames, "gamma"), NONE);

    // AbleSet's next note goes on, in its own song.
    rig.note(3).await;
    rig.wait_for_slide(1, 3).await;
}

/// While notes come, an AbleSet that was away is asked again within a second,
/// however long it has been away. Four failures used to mean a pause of 4 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_notes_come_the_song_is_known_soon_after_an_outage() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_failing(true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let before = rig.ableset.requests();
    while rig.ableset.requests() < before + 4 {
        assert!(Instant::now() < deadline, "the tracker stopped reading");
        tokio::time::sleep(ms(20)).await;
    }
    rig.ableset.set_active(BETA);
    rig.ableset.set_failing(false);
    let sent = rig.note(3).await;
    rig.wait_for_song("085").await;
    assert!(
        sent.elapsed() < ms(2500),
        "AbleSet was read only {:?} after the note",
        sent.elapsed()
    );
}

// ─── Nothing changed ───

/// The 1.6 MB are read once; after that an unchanged setlist confirms the
/// song without a body, and that is enough for a first note too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_setlist_confirms_the_song_without_its_body() {
    let rig = Rig::playing_alpha().await;
    let confirmed = |rig: &Rig| {
        rig.ableset
            .with(|fake| (fake.full_answers, fake.not_modified))
    };
    let (full, unchanged) = confirmed(&rig);
    let deadline = Instant::now() + Duration::from_secs(5);
    while confirmed(&rig).1 < unchanged + 4 {
        assert!(
            Instant::now() < deadline,
            "full answers and answers without a body: {:?}",
            confirmed(&rig)
        );
        tokio::time::sleep(ms(20)).await;
    }
    let sent = rig.note(0).await;
    let shown = rig.wait_for_slide(0, 0).await;
    assert_eq!(confirmed(&rig).0, full, "the setlist was read again");
    // About 0.4 s, where it was 1.5 s; the exact time is in the pure tests.
    assert!(shown - sent < ms(1400), "took {:?}", shown - sent);

    // A change is still read, once.
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(600)).await;
    assert_eq!(confirmed(&rig).0, full + 1);
}

/// A server that knows no `ETag` is read in full every time, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ableset_without_etags_keeps_working() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.with(|fake| fake.etag = false);
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    // Beta came without an ETag, so from here on none is known.
    let (full, unchanged) = rig
        .ableset
        .with(|fake| (fake.full_answers, fake.not_modified));
    rig.note(0).await;
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(600)).await;
    assert!(rig.ableset.with(|fake| fake.full_answers) > full + 1);
    assert_eq!(rig.ableset.with(|fake| fake.not_modified), unchanged);
}

// ─── What the operator and the journal are told ───

/// The age of the last confirmation: small while AbleSet answers, growing
/// while it does not, absent when the integration is off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_status_says_how_long_ago_the_song_was_confirmed() {
    let rig = Rig::playing_alpha().await;
    let age = |status: &serde_json::Value| status["confirmationAgeMs"].as_u64();
    let fresh = age(&status(&rig).await).expect("an age while AbleSet is followed");
    assert!(fresh < 1500, "{fresh} ms");

    Outage::Silent.begin(&rig, ALPHA);
    tokio::time::sleep(ms(2600)).await;
    let old = age(&status(&rig).await).expect("an age during an outage");
    assert!((2000..6000).contains(&old), "{old} ms");

    let mut settings = rig.state.ableset_settings().await.unwrap();
    settings.enabled = false;
    rig.state
        .ableset_bridge
        .apply_settings(settings)
        .await
        .unwrap();
    assert_eq!(age(&status(&rig).await), None);
}

/// The header warns only about slides that run under a song nobody confirms.
/// An Ableton PC that is switched off plays nothing, and is no warning.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_status_warns_only_while_slides_run_under_an_unconfirmed_song() {
    let rig = Rig::playing_alpha().await;
    let warns = |status: serde_json::Value| status["songUnconfirmed"].as_bool();
    assert_eq!(warns(status(&rig).await), Some(false));

    // No note since the last confirmation: the one of the rig has been
    // confirmed by the second answer from now on.
    let answers = rig.ableset.answers();
    let deadline = Instant::now() + Duration::from_secs(5);
    while rig.ableset.answers() < answers + 2 {
        assert!(Instant::now() < deadline, "AbleSet is not read");
        tokio::time::sleep(ms(20)).await;
    }
    Outage::Silent.begin(&rig, ALPHA);
    tokio::time::sleep(ms(5600)).await;
    assert_eq!(warns(status(&rig).await), Some(false));

    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    assert_eq!(warns(status(&rig).await), Some(true));

    end_outage(&rig);
    let deadline = Instant::now() + Duration::from_secs(8);
    while warns(status(&rig).await) != Some(false) {
        assert!(Instant::now() < deadline, "the warning never ended");
        tokio::time::sleep(ms(50)).await;
    }
}

/// One INFO line says what was corrected, and when its note came.
#[tokio::test]
async fn the_log_names_a_correction_in_the_middle_of_a_song() {
    let capture = crate::tracing_capture::Capture::install();
    let rig = Rig::playing_alpha().await;
    Outage::Silent.begin(&rig, BETA);
    play_blind(&rig, 0, 2).await;
    end_outage(&rig);
    rig.wait_for_slide(1, 2).await;
    tokio::time::sleep(ms(400)).await;

    let corrections = capture.events_with_message("correction applied");
    assert_eq!(corrections.len(), 1, "{corrections:?}");
    let line = &corrections[0];
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(
        (line.field("from"), line.field("to")),
        (Some("077"), Some("085"))
    );
    assert_eq!(line.field("index"), Some("2"));
    let since_note: u64 = line
        .field("since_note_ms")
        .unwrap_or_default()
        .parse()
        .unwrap();
    assert!(since_note < 8000, "{since_note} ms");
}
