//! #1010 review: whose slide is on the stage decides what a song change, a
//! first note or AbleSet naming a song for a moment may do to it. On the rig
//! of `song_start_rig.rs`.

use std::time::Instant;

use axum::http::Method;
use presenter_api::library::slides::SlideTexts;
use presenter_core::{playlist::PlaylistEntry, playlist::PlaylistEntryKind, StageState};
use presenter_library::Edit;
use serde_json::json;

use super::song_start_rig::*;
use crate::router::asked::raw;

/// A numbered song Presenter does not have becomes AbleSet's active song.
fn play_foreign_song(rig: &Rig) {
    rig.ableset.with(|fake| {
        fake.songs.push(("foreign".into(), "200 Foreign".into()));
        fake.active = Some("foreign".into());
    });
}

fn database(file: &tempfile::NamedTempFile) -> String {
    format!("sqlite://{}?mode=rwc", file.path().display())
}

// ─── A first note that cannot show anything ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_note_of_a_song_presenter_lacks_never_blanks_the_operators_slide() {
    let rig = Rig::playing_alpha().await;
    rig.click(2, 1).await;
    play_foreign_song(&rig);
    rig.wait_for_song("200").await;
    for _ in 0..2 {
        let sent = rig.note(0).await;
        tokio::time::sleep(ms(2000)).await;
        // Something is published in the meantime, so a blank stage would show.
        rig.state.broadcast_stage_snapshots().await.unwrap();
        while rig.frames_since(sent).is_empty() {
            assert!(sent.elapsed() < ms(8000), "nothing was published");
            tokio::time::sleep(ms(20)).await;
        }
        tokio::time::sleep(ms(100)).await;
        let frames = rig.frames_since(sent);
        assert!(
            frames.iter().all(|f| current_text(f) == "gamma verse one"),
            "{:?}",
            frames.iter().map(describe).collect::<Vec<_>>()
        );
    }
}

// ─── The operator's layout ───

/// Every song's first slide switches to worship-snv, as in the worship library.
async fn rig_with_layout_markers() -> Rig {
    let rig = Rig::playing_alpha().await;
    for song in &rig.songs {
        let slides = &rig.state.songbook().slides;
        let first = song.slides[0].id;
        let set = slides.set_layout(song.id, first, Some("worship-snv"));
        set.await.unwrap();
    }
    rig
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_layout_chosen_during_the_wait_stays_and_the_slide_still_shows() {
    let rig = rig_with_layout_markers().await;
    rig.note(0).await;
    tokio::time::sleep(ms(300)).await;
    rig.state.set_stage_layout_code("preach").await.unwrap();
    rig.wait_for_slide(0, 0).await;
    tokio::time::sleep(ms(200)).await;
    assert_eq!(rig.state.stage_layout_code().await, "preach");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_layout_chosen_before_a_correction_stays_and_the_correction_still_shows() {
    let rig = rig_with_layout_markers().await;
    rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.state.set_stage_layout_code("preach").await.unwrap();
    rig.ableset.set_active(BETA);
    rig.wait_for_slide(1, 0).await;
    tokio::time::sleep(ms(200)).await;
    assert_eq!(rig.state.stage_layout_code().await, "preach");
}

/// Pressing the layout that is already on is a choice too. Over HTTP, like
/// the operator and the API.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn confirming_the_current_layout_over_http_is_a_choice_too() {
    let rig = rig_with_layout_markers().await;
    rig.state.set_stage_layout_code("preach").await.unwrap();
    rig.note(0).await;
    tokio::time::sleep(ms(300)).await;
    let preach = Some(json!({ "code": "preach" }));
    let (status, _) = raw(&rig.state, Method::POST, "/stage/layout", preach).await;
    assert!(status.is_success());
    rig.wait_for_slide(0, 0).await;
    tokio::time::sleep(ms(200)).await;
    assert_eq!(rig.state.stage_layout_code().await, "preach");
}

/// Control: without a newer choice the marker still switches the layout,
/// also when the note waited, and for every later note.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_layout_choice_gives_way_to_the_first_slides_marker() {
    let rig = rig_with_layout_markers().await;
    for _ in 0..2 {
        rig.state.set_stage_layout_code("preach").await.unwrap();
        rig.note(0).await;
        rig.wait_for_slide(0, 0).await;
        tokio::time::sleep(ms(200)).await;
        assert_eq!(rig.state.stage_layout_code().await, "worship-snv");
        rig.note(1).await;
        rig.wait_for_slide(0, 1).await;
    }
}

// ─── AbleSet names another song for a moment (A → B → A) ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_named_for_a_moment_does_not_cost_the_text() {
    for moment in [vec![BETA], vec![BETA, GAMMA], vec!["foreign"]] {
        let rig = Rig::playing_alpha().await;
        rig.ableset
            .with(|fake| fake.songs.push(("foreign".into(), "200 Foreign".into())));
        let start = Instant::now();
        rig.ableset.script(&moment);
        rig.ableset.script_done().await;
        rig.wait_for("Alpha's verse two again", |frame| {
            current_text(frame) == "alpha verse two" && frame.song_name.as_deref() == Some(ALPHA)
        })
        .await;
        let now = stage_now(&rig).await;
        assert_eq!(current_text(&now), "alpha verse two", "{moment:?}");
        assert_eq!(mixed_frames(&rig.frames_since(start)), NONE, "{moment:?}");
    }
}

/// A song named that long is a real change, and coming back is a new start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_old_text_never_returns_after_a_real_change_and_return() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(1700)).await;
    rig.ableset.set_active(ALPHA);
    rig.wait_for_song("077").await;
    tokio::time::sleep(ms(700)).await;
    let now = stage_now(&rig).await;
    assert_eq!(current_text(&now), "", "{}", describe(&now));
    assert_eq!(now.song_name.as_deref(), Some(ALPHA));
}

/// What happens between the clear and the return decides: nothing old may
/// come back over a note, a click, the broom, an edit or a deleted slide.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_text_never_returns_once_something_happened_to_the_stage_or_the_slide() {
    for event in ["note", "click", "broom", "edit", "delete", "next edited"] {
        let rig = Rig::playing_alpha().await;
        let alpha = &rig.songs[0];
        rig.ableset.set_active(BETA);
        rig.wait_for("the cleared stage", |frame| frame.current.is_none())
            .await;
        let edited = |slide: usize| {
            let texts = SlideTexts {
                main: "alpha edited".to_string(),
                ..SlideTexts::default()
            };
            let slide = alpha.slides[slide].id;
            rig.state.edit_song(alpha.id, Edit::Write { slide, texts })
        };
        match event {
            "note" => {
                rig.note(1).await;
                rig.wait_for_slide(1, 1).await;
            }
            "click" => rig.click(2, 1).await,
            "broom" => rig.state.clear_stage().await.unwrap(),
            "edit" => drop(edited(2).await.unwrap()),
            "next edited" => drop(edited(3).await.unwrap()),
            _ => {
                let delete = Edit::Delete(alpha.slides[2].id);
                let deleted = rig.state.edit_song(alpha.id, delete).await;
                deleted.unwrap();
            }
        }
        rig.ableset.set_active(ALPHA);
        rig.wait_for_song("077").await;
        tokio::time::sleep(ms(500)).await;
        let now = stage_now(&rig).await;
        let expected = if event == "click" {
            "gamma verse one"
        } else {
            ""
        };
        assert_eq!(current_text(&now), expected, "{event}: {}", describe(&now));
        assert!(!mixed(&now), "{event}: {}", describe(&now));
    }
}

/// A moment's wrong song is no song change, so a first note right after it
/// still waits: here it starts Gamma, which AbleSet reports late.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_note_after_a_song_named_for_a_moment_still_waits() {
    let rig = Rig::playing_alpha().await;
    rig.ableset.script(&[BETA]);
    rig.ableset.script_done().await;
    rig.wait_for_slide(0, 2).await;
    let sent = rig.note(0).await;
    rig.ableset.set_active_after(GAMMA, ms(100));
    rig.wait_for_slide(2, 0).await;
    assert_eq!(rig.slides_since(sent), [(2, 0)]);
    assert_eq!(
        frames_of_other_songs(&rig.frames_since(sent), "gamma"),
        NONE
    );
}

/// The same after a start that waited: its song changes are settled then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_named_for_a_moment_does_not_cost_the_text_after_a_waited_start() {
    let rig = Rig::playing_alpha().await;
    rig.note(0).await;
    rig.ableset.set_active_after(BETA, ms(100));
    rig.wait_for_slide(1, 0).await;
    rig.note(2).await;
    rig.wait_for_slide(1, 2).await;
    rig.ableset.script(&[GAMMA]);
    rig.ableset.script_done().await;
    rig.wait_for_slide(1, 2).await;
    assert_eq!(current_text(&stage_now(&rig).await), "beta verse two");
}

/// A restart decided without a change, then a moment's wrong song corrects
/// it. Back on the right song, so is the stage.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_to_a_song_named_for_a_moment_is_itself_corrected() {
    let rig = Rig::playing_alpha().await;
    let sent = rig.note(0).await;
    rig.wait_for_slide(0, 0).await;
    rig.ableset.script(&[BETA]);
    rig.ableset.script_done().await;
    rig.wait_for_slide(0, 0).await;
    tokio::time::sleep(ms(300)).await;
    assert_eq!(rig.slides_since(sent), [(0, 0), (1, 0), (0, 0)]);
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

// ─── The operator's slide and a song change ───

/// Whatever its age, with its own name and its place in the playlist. No
/// note is ever sent here, as at a site that does not use OSC.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_change_never_clears_the_operators_slide_or_playlist_place() {
    let rig = Rig::start().await;
    let alpha = &rig.songs[0];
    let playlist = rig
        .state
        .songbook()
        .playlists
        .add("Service", false)
        .await
        .unwrap();
    let entry = |song: usize| PlaylistEntry {
        id: presenter_core::PlaylistEntryId::new(),
        kind: PlaylistEntryKind::Presentation {
            presentation_id: rig.songs[song].id,
            presentation_name: None,
        },
    };
    let entries = vec![entry(0), entry(1), entry(0), entry(2)];
    let playlists = &rig.state.songbook().playlists;
    playlists.write(playlist.id, &entries).await.unwrap();
    rig.state
        .update_stage_state(
            alpha.id,
            alpha.slides[2].id,
            Some(alpha.slides[3].id),
            Some(playlist.id),
            Some(2),
        )
        .await
        .unwrap();
    tokio::time::sleep(ms(4300)).await;

    let before = Instant::now();
    for (id, prefix) in [(BETA, "085"), (GAMMA, "097"), (ALPHA, "077"), (BETA, "085")] {
        rig.ableset.set_active(id);
        rig.wait_for_song(prefix).await;
        tokio::time::sleep(ms(300)).await;
        let now = stage_now(&rig).await;
        assert_eq!(current_text(&now), "alpha verse two", "{}", describe(&now));
        assert_eq!(now.playlist_id, Some(playlist.id));
        assert_eq!(now.active_entry_index, Some(2));
    }
    let now = stage_now(&rig).await;
    assert_eq!(now.song_name.as_deref(), Some("Alpha"));
    assert_eq!(now.next_song_name.as_deref(), Some("Gamma"));
    let frames = rig.frames_since(before);
    assert!(frames.iter().all(|f| current_text(f) == "alpha verse two"));
}

/// The broom keeps the owner: what the operator showed and swept stays the
/// operator's (name and playlist), what a note showed follows AbleSet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_swept_stage_stays_with_whoever_showed_the_slide() {
    for operator in [true, false] {
        let rig = Rig::playing_alpha().await;
        if operator {
            rig.click(0, 1).await;
        }
        rig.state.clear_stage().await.unwrap();
        rig.ableset.set_active(BETA);
        rig.wait_for_song("085").await;
        tokio::time::sleep(ms(500)).await;
        let now = stage_now(&rig).await;
        let name = if operator { "Alpha" } else { BETA };
        assert_eq!(now.song_name.as_deref(), Some(name), "{}", describe(&now));
        assert!(now.current.is_none() && now.next.is_none());
        assert!(!mixed(&now), "{}", describe(&now));
    }
}

// ─── A first note that ends without a slide ───

/// AbleSet moves to a song Presenter lacks while a first note waits. The text
/// the NOTES had shown must not come back; before, it did when the stage was
/// not known to be AbleSet's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_previous_songs_text_never_returns_after_a_wait_without_a_slide() {
    for known_owner in [true, false] {
        let rig = if known_owner {
            Rig::playing_alpha().await
        } else {
            // A server start that cannot know who showed the slide. The
            // broadcast of its first AbleSet song is no part of the scenario.
            let rig = Rig::start().await;
            rig.wait_for("AbleSet's first song", |frame| {
                frame.song_name.as_deref() == Some(ALPHA)
            })
            .await;
            let alpha = &rig.songs[0];
            let state = StageState::new(Some(alpha.id), Some(alpha.slides[2].id), None, None);
            rig.state
                .repository
                .upsert_stage_state(&state)
                .await
                .unwrap();
            rig
        };
        // The answer that names the foreign song takes 700 ms: the start
        // waits that long.
        rig.ableset.with(|fake| fake.latency = ms(700));
        play_foreign_song(&rig);
        let sent = rig.note(0).await;
        tokio::time::sleep(ms(2800)).await;

        let now = stage_now(&rig).await;
        assert_eq!(current_text(&now), "", "{known_owner}: {}", describe(&now));
        assert_eq!(
            frames_of_other_songs(&rig.frames_since(sent), "no song"),
            NONE,
            "owner known: {known_owner}"
        );
    }
}

/// The same with the OPERATOR's slide: nothing replaced it, so it is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_operators_slide_is_back_after_a_wait_without_a_slide() {
    let rig = Rig::playing_alpha().await;
    rig.click(0, 2).await;
    tokio::time::sleep(ms(100)).await;
    rig.ableset.with(|fake| fake.latency = ms(700));
    play_foreign_song(&rig);
    let sent = rig.note(0).await;
    tokio::time::sleep(ms(2800)).await;

    let now = stage_now(&rig).await;
    assert_eq!(current_text(&now), "alpha verse two", "{}", describe(&now));
    assert_eq!(now.song_name.as_deref(), Some("Alpha"));
    assert_eq!(mixed_frames(&rig.frames_since(sent)), NONE);
}

// ─── After a restart ───

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_restart_the_operators_slide_is_still_the_operators() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let url = database(&file);
    let rig = Rig::on_database(&url, None).await;
    rig.note(1).await;
    rig.wait_for_slide(0, 1).await;
    rig.click(0, 2).await;

    let rig = Rig::on_database(&url, Some(rig)).await;
    rig.wait_for_song("077").await;
    rig.ableset.set_active(BETA);
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(500)).await;
    let now = stage_now(&rig).await;
    assert_eq!(current_text(&now), "alpha verse two", "{}", describe(&now));
    assert_eq!(now.song_name.as_deref(), Some("Alpha"));
}

/// AbleSet moved on while the server was down: its old slide must go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_restart_a_slide_of_the_notes_still_follows_ableset() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let url = database(&file);
    let rig = Rig::on_database(&url, None).await;
    rig.click(0, 1).await;
    rig.note(2).await;
    rig.wait_for_slide(0, 2).await;
    rig.ableset.with(|fake| fake.failing = true);

    let ableset = rig.ableset.clone();
    let rig = Rig::on_database(&url, Some(rig)).await;
    assert_eq!(current_text(&stage_now(&rig).await), "alpha verse two");
    ableset.with(|fake| {
        fake.active = Some(BETA.to_string());
        fake.failing = false;
    });
    rig.wait_for_song("085").await;
    tokio::time::sleep(ms(500)).await;
    let now = stage_now(&rig).await;
    assert_eq!(current_text(&now), "", "{}", describe(&now));
    assert_eq!(now.song_name.as_deref(), Some(BETA));
}
