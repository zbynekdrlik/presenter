use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;

use super::*;
use crate::fixture::{on_stage, plays, song};
use crate::song::Song;

/// The stage and the songs AbleSet plays; the clock is told.
struct Hall {
    memory: Memory,
    now: Instant,
    a: Arc<Song>,
    b: Arc<Song>,
    c: Arc<Song>,
}

impl Hall {
    /// AbleSet has played song A for a while, and nothing is on.
    fn new() -> Self {
        let mut hall = Self {
            memory: Memory::new(Utc::now()),
            now: Instant::now(),
            a: song("001 A", &["A 1", "A 2", "A 3"]),
            b: song("002 B", &["B 1", "B 2"]),
            c: song("003 C", &["C 1"]),
        };
        hall.plays("001 A");
        hall
    }

    fn ours(&self, name: &str) -> Option<&Arc<Song>> {
        let mut songs = [&self.a, &self.b, &self.c].into_iter();
        songs.find(|song| song.name == name)
    }

    fn plays(&mut self, name: &str) {
        self.memory.reading = plays(name, self.ours(name));
        self.memory.settle(self.now);
    }

    fn after(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self
    }

    /// Slide `at` of the song AbleSet plays, for a note that arrived at `stamp`.
    fn shows(&mut self, at: usize, stamp: NoteStamp) -> NoteOutcome {
        let song = self.memory.reading.ours.clone().unwrap();
        let song_id = self.memory.reading.now.song_id.clone();
        let origin = NoteOrigin { stamp, song_id };
        let active = self.memory.reading.now.song_id.clone();
        self.memory.note(
            on_stage(&song, at),
            None,
            &origin,
            active.as_deref(),
            Uuid::new_v4(),
        )
    }

    fn note(&mut self, at: usize) -> NoteOutcome {
        let stamp = self.memory.note_arrived();
        self.shows(at, stamp)
    }

    fn by_hand(&mut self, name: &str, at: usize) {
        let stage = on_stage(self.ours(name).unwrap(), at);
        self.memory.choose(stage, None, Uuid::new_v4());
    }

    /// "A 1", "A without a slide", "nothing" or "waits".
    fn on(&self) -> String {
        let shown = self.memory.shown(Utc::now()).song;
        if shown.waits {
            return "waits".to_string();
        }
        match (&shown.current, &shown.presentation_name) {
            (Some(slide), _) => slide.texts.main.clone(),
            (None, Some(name)) => format!("{} without a slide", &name[4..]),
            (None, None) => "nothing".to_string(),
        }
    }
}

fn layout(code: &str) -> StageDisplayLayout {
    StageDisplayLayout::chosen(code).unwrap()
}

#[test]
fn the_stored_owner_reads_back_and_unknown_is_never_stored() {
    for driver in [StageDriver::AbleSet, StageDriver::Manual] {
        assert_eq!(driver.to_string().parse(), Ok(driver));
    }
    assert!("something else".parse::<StageDriver>().is_err());
    let unknown = StageDriver::Unknown.to_string();
    assert!(unknown.parse::<StageDriver>().is_err());
}

#[test]
fn another_song_clears_what_the_notes_showed() {
    let mut hall = Hall::new();
    assert_eq!(hall.note(1), NoteOutcome::Shown);
    assert_eq!(hall.on(), "A 2");
    hall.after(60_000).plays("002 B");
    assert_eq!(hall.on(), "B without a slide");
    // Presenter does not have this one.
    hall.after(60_000).plays("009 X");
    assert_eq!(hall.on(), "nothing");
    // And back to a song it has: nothing is on, so nothing is to be cleared.
    hall.after(60_000).plays("001 A");
    assert_eq!(hall.on(), "nothing");
}

#[test]
fn another_song_never_clears_the_operators_slide() {
    let mut hall = Hall::new();
    hall.note(1);
    hall.by_hand("003 C", 0);
    hall.after(60_000).plays("002 B");
    assert_eq!(hall.on(), "C 1");
    // Also a slide of the very song AbleSet leaves.
    hall.by_hand("002 B", 1);
    hall.after(60_000).plays("001 A");
    assert_eq!(hall.on(), "B 2");
}

#[test]
fn a_song_named_for_a_moment_gives_the_slide_back() {
    for (away, on) in [(1499, "A 2"), (1500, "A without a slide")] {
        let mut hall = Hall::new();
        hall.note(1);
        hall.after(60_000).plays("002 B");
        hall.after(away).plays("001 A");
        assert_eq!(hall.on(), on, "after {away} ms");
    }
}

#[test]
fn several_songs_in_a_moment_give_the_first_slide_back() {
    let mut hall = Hall::new();
    hall.note(1);
    hall.after(60_000).plays("002 B");
    hall.after(700).plays("003 C");
    assert_eq!(hall.on(), "C without a slide");
    hall.after(700).plays("001 A");
    assert_eq!(hall.on(), "A 2");
    // Counted from the moment the slide went off.
    hall.after(60_000).plays("002 B");
    hall.after(800).plays("003 C");
    hall.after(800).plays("001 A");
    assert_eq!(hall.on(), "A without a slide");
}

#[test]
fn a_slide_edited_meanwhile_does_not_come_back() {
    let mut hall = Hall::new();
    hall.note(1);
    hall.after(60_000).plays("002 B");
    let mut edited = Song::clone(&hall.a);
    edited.slides.remove(1);
    hall.a = Arc::new(edited);
    hall.after(300).plays("001 A");
    assert_eq!(hall.on(), "A without a slide");
}

#[test]
fn a_note_a_choice_or_the_broom_keep_the_old_slide_away() {
    for what in ["note", "choice", "broom"] {
        let mut hall = Hall::new();
        hall.note(1);
        hall.after(60_000).plays("002 B");
        match what {
            "note" => drop(hall.memory.note_arrived()),
            "choice" => hall.by_hand("002 B", 0),
            _ => hall.memory.sweep(Uuid::new_v4(), hall.now),
        }
        hall.after(300).plays("001 A");
        assert_ne!(hall.on(), "A 2", "{what}");
    }
}

/// Without a stored owner the slide is AbleSet's only when it is of exactly the
/// song that AbleSet leaves.
#[test]
fn an_unknown_owner_keeps_a_slide_that_need_not_be_ablesets() {
    for (on_before, after) in [("001 A", "B without a slide"), ("003 C", "C 1")] {
        let mut hall = Hall::new();
        hall.memory.stage = on_stage(hall.ours(on_before).unwrap(), 0);
        assert_eq!(hall.memory.start.driver, StageDriver::Unknown);
        hall.after(60_000).plays("002 B");
        assert_eq!(hall.on(), after);
    }
}

/// After a restart the first song AbleSet names decides: the notes' slide of
/// another song goes off, that of the same one stays.
#[test]
fn the_first_song_after_a_restart_keeps_its_own_slide() {
    for (name, on) in [("001 A", "A 3"), ("002 B", "B without a slide")] {
        let mut hall = Hall::new();
        hall.memory.start = Start {
            driver: StageDriver::AbleSet,
            ..Start::default()
        };
        hall.memory.stage = on_stage(&hall.a, 2);
        hall.plays(name);
        assert_eq!(hall.on(), on);
    }
}

#[test]
fn a_note_older_than_the_operators_choice_shows_nothing() {
    let mut hall = Hall::new();
    let stamp = hall.memory.note_arrived();
    hall.by_hand("003 C", 0);
    assert_eq!(hall.shows(1, stamp), NoteOutcome::ManualNewer);
    assert_eq!(hall.on(), "C 1");
    let stamp = hall.memory.note_arrived();
    hall.memory.sweep(Uuid::new_v4(), hall.now);
    assert_eq!(hall.shows(1, stamp), NoteOutcome::ManualNewer);
    assert_eq!(hall.on(), "C without a slide");
    // The next one does.
    assert_eq!(hall.note(1), NoteOutcome::Shown);
    assert_eq!(hall.on(), "A 2");
}

#[test]
fn a_note_of_a_song_ableset_has_left_shows_nothing() {
    let mut hall = Hall::new();
    let origin = NoteOrigin {
        stamp: hall.memory.note_arrived(),
        song_id: Some("001 A".to_string()),
    };
    for active in [Some("002 B"), None] {
        let stage = on_stage(&hall.a, 0);
        let chosen = Uuid::new_v4();
        let outcome = hall.memory.note(stage, None, &origin, active, chosen);
        assert_eq!(outcome, NoteOutcome::SongMoved);
        assert_eq!(hall.on(), "nothing");
        assert!(hall.memory.chosen.is_none());
    }
}

#[test]
fn a_layout_chosen_by_hand_is_newer_than_that_of_an_older_note() {
    for (chosen_meanwhile, expected) in [(false, "timer"), (true, "preach")] {
        let mut hall = Hall::new();
        hall.memory.choose_layout(layout("preach"));
        let origin = NoteOrigin {
            stamp: hall.memory.note_arrived(),
            song_id: Some("001 A".to_string()),
        };
        if chosen_meanwhile {
            // The one that is on is a choice too.
            hall.memory.choose_layout(layout("preach"));
        }
        let stage = on_stage(&hall.a, 0);
        let marker = Some(Marker(layout("timer")));
        let active = origin.song_id.clone();
        let outcome = hall
            .memory
            .note(stage, marker, &origin, active.as_deref(), Uuid::new_v4());
        assert_eq!(outcome, NoteOutcome::Shown);
        assert_eq!(hall.on(), "A 1");
        assert_eq!(hall.memory.layout.code, expected);
    }
}

#[test]
fn a_wait_shows_no_song_and_its_end_settles_the_stage() {
    let mut hall = Hall::new();
    hall.note(1);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    assert_eq!(hall.on(), "waits");
    // The song changes during the wait: the end of it decides.
    hall.after(300).plays("002 B");
    assert_eq!(hall.on(), "waits");
    hall.memory.end_wait(hall.now);
    assert_eq!(hall.on(), "B without a slide");
    // Without another song the slide is on again.
    hall.note(0);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    hall.memory.end_wait(hall.now);
    assert_eq!(hall.on(), "B 1");
}

#[test]
fn the_slide_of_the_note_ends_its_wait() {
    let mut hall = Hall::new();
    hall.note(2);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    hall.after(300).plays("002 B");
    assert_eq!(hall.shows(0, stamp), NoteOutcome::Shown);
    assert_eq!(hall.on(), "B 1");
    hall.memory.end_wait(hall.now);
    assert_eq!(hall.on(), "B 1");
}

#[test]
fn nothing_waits_over_a_newer_choice_or_for_a_song_nobody_has() {
    let mut hall = Hall::new();
    let stamp = hall.memory.note_arrived();
    hall.by_hand("003 C", 0);
    hall.memory.hold(stamp);
    assert_eq!(hall.on(), "C 1");
    // Presenter does not have AbleSet's song and the slide is the operator's.
    hall.after(60_000).plays("009 X");
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    assert_eq!(hall.on(), "C 1");
    // Over the notes' own slide it does wait.
    hall.after(60_000).plays("001 A");
    hall.note(0);
    hall.memory.reading = plays("009 X", None);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    assert_eq!(hall.on(), "waits");
}

/// The broom during a wait: one picture, settled for the song that plays.
#[test]
fn the_broom_ends_a_wait() {
    let mut hall = Hall::new();
    hall.note(1);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    hall.after(300).plays("002 B");
    hall.memory.sweep(Uuid::new_v4(), hall.now);
    assert_eq!(hall.on(), "B without a slide");
    assert_eq!(hall.shows(0, stamp), NoteOutcome::ManualNewer);
}

/// The wall may look only when the next song already waits.
#[test]
fn a_choice_keeps_its_texts_while_the_next_song_starts() {
    let mut hall = Hall::new();
    hall.note(1);
    let stamp = hall.memory.note_arrived();
    hall.memory.hold(stamp);
    assert_eq!(hall.on(), "waits");
    let chosen = hall.memory.shown(Utc::now()).chosen.unwrap();
    let on = chosen.song.current.as_ref().unwrap();
    assert_eq!((on.texts.main.as_str(), chosen.song.waits), ("A 2", false));
}

#[test]
fn the_broom_leaves_the_name_and_the_owner() {
    let mut hall = Hall::new();
    hall.note(1);
    let before = hall.memory.chosen.clone();
    hall.memory.sweep(Uuid::new_v4(), hall.now);
    assert_eq!(hall.on(), "A without a slide");
    assert_ne!(hall.memory.chosen, before);
    // Still AbleSet's, so the next song takes it over.
    hall.after(60_000).plays("002 B");
    assert_eq!(hall.on(), "B without a slide");
}

#[test]
fn no_active_song_and_the_same_one_again_change_nothing() {
    let mut hall = Hall::new();
    hall.note(1);
    hall.memory.reading = Arc::default();
    hall.memory.settle(hall.now);
    assert_eq!(hall.on(), "A 2");
    hall.after(60_000).plays("001 A");
    assert_eq!(hall.on(), "A 2");
}
