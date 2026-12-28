use presenter_core::{PlaylistEntry, PlaylistEntryId};

use super::*;
use crate::fixture::{on_stage, plays, song};

/// What is over the slide: the number, the name, the next song.
fn names(drawn: &SongOnStage) -> [Option<&str>; 3] {
    [&drawn.number, &drawn.name, &drawn.next_name].map(Option::as_deref)
}

fn words(slide: Option<&DrawnSlide>) -> Option<&str> {
    slide.map(|slide| slide.texts.main.as_str())
}

fn alone(stage: &OnStage) -> SongOnStage {
    draw(stage, &Reading::default())
}

fn groups(drawn: &SongOnStage) -> Vec<&str> {
    let groups = drawn.upcoming_groups.iter();
    groups.map(|group| group.name.as_str()).collect()
}

fn listed(songs: &[&Arc<Song>]) -> Arc<Listed> {
    let entry = |song: &&Arc<Song>| PlaylistEntryKind::Presentation {
        presentation_id: song.id,
        presentation_name: Some(song.name.clone()),
    };
    playlist(songs.iter().map(entry).collect())
}

fn playlist(entries: Vec<PlaylistEntryKind>) -> Arc<Listed> {
    let entries = entries.into_iter().map(|kind| PlaylistEntry {
        id: PlaylistEntryId::new(),
        kind,
    });
    Arc::new(Listed {
        playlist: Playlist {
            id: PlaylistId::new(),
            name: "Sunday".to_string(),
            show_in_dashboard: false,
            entries: entries.collect(),
        },
        version: 1,
    })
}

#[test]
fn a_number_is_three_digits_before_the_name() {
    for (whole, number, name) in [
        ("042 Amazing Grace", Some("042"), "Amazing Grace"),
        ("  042   Amazing Grace", Some("042"), "Amazing Grace"),
        ("Amazing Grace", None, "Amazing Grace"),
        ("12 Baskets", None, "12 Baskets"),
        ("100", None, "100"),
        ("1000 Reasons", None, "1000 Reasons"),
        ("Žalm", None, "Žalm"),
        ("", None, ""),
    ] {
        assert_eq!(number_of(whole).as_deref(), number, "{whole:?}");
        assert_eq!(without_number(whole), name, "{whole:?}");
    }
}

#[test]
fn the_slide_after_the_current_one_is_the_next_one() {
    let grace = song("001 Amazing Grace", &["Verse 1: one", "two", "three"]);
    let drawn = alone(&on_stage(&grace, 1));
    assert_eq!(words(drawn.current.as_ref()), Some("two"));
    assert_eq!(words(drawn.next.as_ref()), Some("three"));
    assert_eq!((drawn.position, drawn.slides), (Some(2), Some(3)));
    assert_eq!(names(&drawn), [Some("001"), Some("Amazing Grace"), None]);
    // A slide without a group of its own belongs to the last one.
    let texts = &drawn.current.unwrap().texts;
    assert_eq!(texts.group.as_deref(), Some("Verse 1"));
    assert_eq!(texts.group_color.as_deref(), Some("#2040E0"));

    let last = alone(&on_stage(&grace, 2));
    assert_eq!(last.next, None);
}

#[test]
fn a_song_without_a_slide_is_its_name_over_empty_boxes() {
    let grace = song("001 Amazing Grace", &["Verse 1: one", "Verse 2: two"]);
    let drawn = alone(&OnStage::without_a_slide(Some(grace)));
    assert_eq!((&drawn.current, &drawn.next), (&None, &None));
    assert_eq!((drawn.position, drawn.slides), (None, Some(2)));
    assert_eq!(drawn.name.as_deref(), Some("Amazing Grace"));
    assert_eq!(groups(&drawn), ["Verse 1", "Verse 2"]);
}

#[test]
fn the_groups_ahead_do_not_repeat_and_are_four_at_most() {
    let song = song(
        "Test",
        &[
            "Verse 1: a",
            "b",
            "Verse 1: c",
            "Chorus: d",
            "e",
            "Verse 1: f",
            "Bridge: g",
            "Chorus: h",
            "End: i",
        ],
    );
    let ahead = ["Chorus", "Verse 1", "Bridge", "Chorus"];
    assert_eq!(groups(&alone(&on_stage(&song, 0))), ahead);
    assert_eq!(groups(&alone(&on_stage(&song, 6))), ["Chorus", "End"]);
    assert!(groups(&alone(&on_stage(&song, 8))).is_empty());
}

#[test]
fn ablesets_names_are_only_over_its_own_song() {
    let grace = song("001 Amazing Grace", &["one"]);
    let joy = song("Joy", &["one"]);
    let mut reading = plays("001 Amazing Grace (Live)", Some(&grace));
    let played = Arc::get_mut(&mut reading).unwrap().now.song.as_mut();
    played.unwrap().next_name = Some("002 Silent Night".to_string());

    // As AbleSet has them, with the number.
    let ableset = [
        Some("001"),
        Some("001 Amazing Grace (Live)"),
        Some("002 Silent Night"),
    ];
    assert_eq!(names(&draw(&on_stage(&grace, 0), &reading)), ableset);
    assert_eq!(names(&draw(&OnStage::default(), &reading)), ableset);
    // The operator shows another song.
    let by_hand = draw(&on_stage(&joy, 0), &reading);
    assert_eq!(names(&by_hand), [None, Some("Joy"), None]);
    // Presenter does not have AbleSet's song.
    let unknown = plays("009 Nobody Knows", None);
    let old = draw(&on_stage(&grace, 0), &unknown);
    assert_eq!(names(&old), [Some("001"), Some("Amazing Grace"), None]);
}

#[test]
fn without_ablesets_the_next_song_is_that_of_the_playlist() {
    let (grace, joy, night) = (
        song("001 Amazing Grace", &["one"]),
        song("Joy", &["one"]),
        song("002 Silent Night", &["one"]),
    );
    let sunday = listed(&[&grace, &joy, &grace, &night]);
    let next = |song: &Arc<Song>, entry| {
        let stage = OnStage {
            playlist: Some(Arc::clone(&sunday)),
            entry,
            ..on_stage(song, 0)
        };
        alone(&stage).next_name
    };
    assert_eq!(next(&grace, Some(0)).as_deref(), Some("Joy"));
    assert_eq!(next(&grace, Some(2)).as_deref(), Some("Silent Night"));
    // Without the entry, or with a wrong one, the first occurrence counts.
    assert_eq!(next(&grace, None).as_deref(), Some("Joy"));
    assert_eq!(next(&joy, Some(0)).as_deref(), Some("Amazing Grace"));
    assert_eq!(next(&night, Some(3)), None);
}

#[test]
fn a_separator_after_the_song_hides_the_next_one() {
    let (grace, joy) = (song("Grace", &["one"]), song("Joy", &["one"]));
    let entry = |song: &Arc<Song>| PlaylistEntryKind::Presentation {
        presentation_id: song.id,
        presentation_name: Some(song.name.clone()),
    };
    let sermon = PlaylistEntryKind::Separator {
        name: "Sermon".to_string(),
    };
    let stage = OnStage {
        playlist: Some(playlist(vec![entry(&grace), sermon, entry(&joy)])),
        ..on_stage(&grace, 0)
    };
    let drawn = alone(&stage);
    assert_eq!(drawn.next_name, None);
    let entries = drawn.playlist.unwrap().entries;
    let entries = entries.iter().map(|one| (&*one.entry_type, &*one.name));
    let expected = [
        ("presentation", "Grace"),
        ("separator", "Sermon"),
        ("presentation", "Joy"),
    ];
    assert_eq!(entries.collect::<Vec<_>>(), expected);
}

/// A song that is twice in the playlist lights only where it was chosen (#496),
/// or next to it when the playlist has moved under the one who chose it.
#[test]
fn only_the_chosen_occurrence_of_a_song_is_active() {
    let (grace, joy) = (song("Grace", &["one"]), song("Joy", &["one"]));
    let sunday = listed(&[&grace, &joy, &grace]);
    let active = |entry| {
        let stage = OnStage {
            playlist: Some(Arc::clone(&sunday)),
            entry,
            ..on_stage(&grace, 0)
        };
        let playlist = alone(&stage).playlist.unwrap();
        let entries = playlist.entries.into_iter();
        let lit = entries.map(|one| one.is_active).collect::<Vec<_>>();
        (playlist.active_entry, lit)
    };
    assert_eq!(active(Some(2)), (Some(2), vec![false, false, true]));
    // AbleSet, Companion and the AI do not know the entry.
    assert_eq!(active(None), (None, vec![true, false, true]));
    assert_eq!(active(Some(1)), (Some(0), vec![true, false, false]));
    assert_eq!(active(Some(7)), (Some(2), vec![false, false, true]));
}

/// Another song goes in or out above the one that is on: the same entry stays
/// lit, wherever it is now.
#[test]
fn the_entry_that_is_on_moves_with_its_playlist() {
    let (grace, joy) = (song("Grace", &["one"]), song("Joy", &["one"]));
    let sunday = listed(&[&joy, &grace, &grace]);
    let mut stage = OnStage {
        playlist: Some(Arc::clone(&sunday)),
        entry: Some(2),
        ..on_stage(&grace, 0)
    };
    let mut change = |change: fn(&mut Vec<PlaylistEntry>)| {
        let mut now = Listed::clone(stage.playlist.as_ref().unwrap());
        change(&mut now.playlist.entries);
        stage.playlist_read(Some(Arc::new(now)));
        alone(&stage).playlist.unwrap().active_entry
    };
    assert_eq!(change(|entries| drop(entries.remove(0))), Some(1));
    let twice = |entries: &mut Vec<PlaylistEntry>| {
        let above = entries[0].clone();
        entries.insert(
            0,
            PlaylistEntry {
                id: PlaylistEntryId::new(),
                ..above
            },
        );
    };
    assert_eq!(change(twice), Some(2));
    // The entry itself is gone: the one next to it with the same song.
    assert_eq!(change(|entries| drop(entries.remove(2))), Some(1));
    assert_eq!(change(Vec::clear), None);
}

#[test]
fn a_deleted_slide_goes_off_and_the_name_stays() {
    let grace = song("Grace", &["one", "two"]);
    let edited = |keep: usize| {
        let mut edited = Song::clone(&grace);
        edited.slides.retain(|slide| slide.id == grace.slide(keep));
        Some(Arc::new(edited))
    };
    let mut stage = on_stage(&grace, 1);
    stage.song_read(edited(1));
    assert_eq!(words(alone(&stage).current.as_ref()), Some("two"));
    stage.song_read(edited(0));
    let drawn = alone(&stage);
    assert_eq!(drawn.current, None);
    assert_eq!(drawn.name.as_deref(), Some("Grace"));
}

/// The other hall imported or pasted the whole song again: other ids, and
/// maybe other words.
#[test]
fn a_song_that_was_replaced_keeps_the_words_that_are_on() {
    let grace = song("Grace", &["one", "refrain", "two", "refrain", "three"]);
    let replaced = |words: &[&str]| {
        let id = grace.id;
        let again = Song::clone(&song("Grace", words));
        Some(Arc::new(Song { id, ..again }))
    };
    let on = |at: usize, again: Option<Arc<Song>>| {
        let mut stage = on_stage(&grace, at);
        stage.song_read(again);
        let drawn = alone(&stage);
        (
            drawn.position,
            words(drawn.current.as_ref()).map(str::to_string),
        )
    };
    let same = ["one", "refrain", "two", "refrain", "three"];
    assert_eq!(on(3, replaced(&same)), (Some(4), Some("refrain".into())));
    let longer = ["zero", "one", "refrain", "two", "refrain", "three"];
    assert_eq!(on(1, replaced(&longer)), (Some(3), Some("refrain".into())));
    assert_eq!(on(4, replaced(&["one", "two"])), (None, None));
}

#[test]
fn a_deleted_song_goes_off_with_its_name_and_a_deleted_playlist_alone() {
    let grace = song("Grace", &["one"]);
    let mut stage = OnStage {
        playlist: Some(listed(&[&grace])),
        entry: Some(0),
        ..on_stage(&grace, 0)
    };
    stage.playlist_read(None);
    assert_eq!(stage.place(), on_stage(&grace, 0).place());
    stage.song_read(None);
    assert_eq!(stage.place(), StageState::cleared());
    assert_eq!(alone(&stage), SongOnStage::default());
}

#[test]
fn an_edited_slide_or_the_one_after_it_is_not_the_same() {
    let grace = song("Grace", &["one", "two", "three"]);
    let with = |at: usize, words: &str| {
        let mut edited = Song::clone(&grace);
        edited.slides[at].main = presenter_core::SlideText::new(words).unwrap();
        edited
    };
    let stage = on_stage(&grace, 0);
    assert!(stage.same_slides_in(&grace));
    assert!(stage.same_slides_in(&with(2, "edited")));
    assert!(!stage.same_slides_in(&with(0, "edited")));
    assert!(!stage.same_slides_in(&with(1, "edited")));
    assert!(!stage.same_slides_in(&song("Joy", &["one"])));
    let empty = OnStage::without_a_slide(Some(Arc::clone(&grace)));
    assert!(!empty.same_slides_in(&grace));
}
