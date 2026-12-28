//! The program with a songbook and its database.

use std::future::Future;
use std::task::Poll;
use std::time::Duration;

use presenter_api::library::slides::SlideTexts;
use presenter_core::timer::TimerError;
use presenter_core::{
    BibleBroadcast, BiblePassage, BibleReference, BibleSlideOutput, BibleTranslation, LibraryId,
    LiveEvent, Playlist, Presentation, StageState,
};
use presenter_kit::{capture::Capture, Why};
use presenter_library::Edit;
use presenter_persistence::DatabaseSettings;
use sea_orm::{ConnectionTrait, TransactionTrait};

use super::*;
use crate::fixture::{now_plays, slides};
use crate::start::StageDriver;

struct Site {
    repository: Repository,
    songbook: Songbook,
    library: LibraryId,
    ableset: watch::Sender<NowPlaying>,
    /// The picture of a page that is open all the time.
    page: Mutex<Shown>,
    program: Program,
}

impl Site {
    async fn new() -> Self {
        Self::on(Repository::connect_in_memory().await.unwrap()).await
    }

    async fn on(repository: Repository) -> Self {
        let songbook = Songbook::new(repository.clone(), Arc::new(|_| ()));
        let library = songbook.libraries.add("Hymns").await.unwrap().id;
        let ableset = watch::channel(NowPlaying::default()).0;
        let program = Program::new(repository.clone(), songbook.clone(), ableset.subscribe());
        Self {
            page: Mutex::new(program.shown()),
            program,
            repository,
            songbook,
            library,
            ableset,
        }
    }

    /// The server ends and starts again on the same database.
    async fn restarted(&mut self) {
        self.program = Program::new(
            self.repository.clone(),
            self.songbook.clone(),
            self.ableset.subscribe(),
        );
        self.program.restore().await;
    }

    async fn song(&self, name: &str, words: &[&str]) -> Presentation {
        let songs = &self.songbook.songs;
        let added = songs.add(self.library, name, Some(slides(words))).await;
        added.unwrap().presentation
    }

    async fn write(&self, song: &Presentation, slide: usize, words: &str) {
        let edit = Edit::Write {
            slide: song.slides[slide].id,
            texts: SlideTexts {
                main: words.to_string(),
                ..SlideTexts::default()
            },
        };
        self.songbook.slides.edit(song.id, edit).await.unwrap();
    }

    async fn playlist(&self, songs: &[&Presentation]) -> Playlist {
        let playlists = &self.songbook.playlists;
        let id = playlists.add("Sunday", false).await.unwrap().id;
        let entries = songs.iter().map(|song| presenter_core::PlaylistEntry {
            id: presenter_core::PlaylistEntryId::new(),
            kind: presenter_core::playlist::PlaylistEntryKind::Presentation {
                presentation_id: song.id,
                presentation_name: None,
            },
        });
        let entries: Vec<_> = entries.collect();
        playlists.write(id, &entries).await.unwrap();
        playlists.read(id).await.unwrap().unwrap()
    }

    /// What the page is told since the last time: the picture of the displays
    /// and the other messages.
    fn told(&self) -> Vec<String> {
        let shown = self.program.shown();
        let last = std::mem::replace(&mut *self.page.lock().unwrap(), shown.clone());
        let told = told(Some(&last), &shown);
        let told = told.into_iter().filter_map(|event| match event {
            LiveEvent::Stage { snapshot } if snapshot.layout.code == "camera-crew" => None,
            LiveEvent::Stage { snapshot } => Some(words(&snapshot)),
            LiveEvent::StageLayout { code } => Some(format!("layout {code}")),
            LiveEvent::Timers { .. } => Some("timers".to_string()),
            other => panic!("{other:?}"),
        });
        told.collect()
    }

    /// The number of the choice the wall shows, and its text.
    fn wall(&self) -> (Option<Uuid>, String) {
        let chosen = self.program.shown().chosen;
        let on = chosen.as_ref().and_then(|on| on.song.current.as_ref());
        let words = on.map_or("-", |on| on.texts.main.as_str()).to_string();
        (chosen.map(|on| on.id), words)
    }

    fn shows(&self) -> String {
        words(&self.program.shown().on_the_displays())
    }

    /// Wait until the displays show it.
    async fn comes(&self, expected: &str) {
        let mut shown = self.program.follow();
        let comes = shown.wait_for(|shown| words(&shown.on_the_displays()) == expected);
        let came = tokio::time::timeout(Duration::from_secs(5), comes).await;
        assert!(
            came.is_ok(),
            "{expected:?} never came, {:?} is on",
            self.shows()
        );
    }

    /// Wait until the database has `slide` as the one that is on.
    async fn is_stored(&self, slide: SlideId) {
        let stored = async {
            loop {
                let stored = self.repository.get_stage_state().await.unwrap();
                if stored.and_then(|stored| stored.current_slide_id) == Some(slide) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let stored = tokio::time::timeout(Duration::from_secs(5), stored).await;
        assert!(stored.is_ok(), "{slide} is not stored");
    }

    async fn sql(&self, command: &str) {
        let database = self.repository.connection();
        database.execute_unprepared(command).await.unwrap();
    }
}

/// "Grace: one > two" is a slide of the song Grace and the next one.
fn words(snapshot: &presenter_core::StageDisplaySnapshot) -> String {
    let slide = |slide: &Option<presenter_core::StageDisplaySlide>| {
        slide.as_ref().map_or("-".to_string(), |on| on.main.clone())
    };
    let name = snapshot.song_name.as_deref().unwrap_or("-");
    format!(
        "{name}: {} > {}",
        slide(&snapshot.current),
        slide(&snapshot.next)
    )
}

fn slide_of(song: &Presentation, at: usize) -> SlideOnStage {
    SlideOnStage {
        presentation_id: song.id,
        current_slide_id: song.slides[at].id,
        playlist_id: None,
        entry_index: None,
    }
}

#[tokio::test]
async fn a_chosen_slide_is_shown_and_survives_a_restart() {
    let mut site = Site::new().await;
    let grace = site.song("001 Grace", &["one", "two", "three"]).await;
    let sunday = site.playlist(&[&grace, &grace]).await;
    let choice = SlideOnStage {
        playlist_id: Some(sunday.id),
        entry_index: Some(1),
        ..slide_of(&grace, 1)
    };
    site.program.choose(choice).await.unwrap();
    assert_eq!(site.told(), ["Grace: two > three"]);
    let layout = site.program.choose_layout("worship-pp").await.unwrap();
    site.program.choose_text_mode(StageTextMode::Original).await;
    let command = TimerCommand::SetPreachLimit { seconds: 600 };
    let timers = site.program.command_timers(&command).await.unwrap();

    site.restarted().await;
    let shown = site.program.shown();
    let picture = shown.on_the_displays();
    assert_eq!(words(&picture), "Grace: two > three");
    assert_eq!(
        (&picture.layout, shown.text_mode),
        (&layout, StageTextMode::Original)
    );
    assert_eq!(picture.playlist_id, Some(sunday.id));
    assert_eq!(picture.active_entry_index, Some(1));
    assert_eq!(shown.timers().preach_timer, timers.preach_timer);
    // The wall has it already, and gets what is corrected in it from now on.
    let (chosen, words) = site.wall();
    assert_eq!(words, "two");
    site.write(&grace, 1, "two!").await;
    site.comes("Grace: two! > three").await;
    assert_eq!(site.wall(), (chosen, "two!".to_string()));
}

#[tokio::test]
async fn what_is_not_there_is_not_shown() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one"]).await;
    let joy = site.song("Joy", &["one"]).await;
    let foreign = SlideOnStage {
        current_slide_id: joy.slides[0].id,
        ..slide_of(&grace, 0)
    };
    let gone = slide_of(&joy, 0);
    site.songbook.songs.delete(joy.id).await.unwrap();
    for (choice, why, words) in [
        (gone, Why::NotThere, "presentation not found"),
        (
            foreign,
            Why::Unfit,
            "current slide not found in presentation",
        ),
    ] {
        let refused = site.program.choose(choice).await.unwrap_err();
        let refused = refused.downcast::<Refusal>().unwrap();
        assert_eq!(refused, Refusal::new(why, words));
    }
    let refused = site.program.choose_layout("camera-crew").await;
    assert!(refused.is_err());
    assert!(site.told().is_empty());
    assert_eq!(site.shows(), "-: - > -");
}

#[tokio::test]
async fn the_screens_follow_every_change_of_the_song_that_is_on() {
    let site = Site::new().await;
    let (songs, slides) = (&site.songbook.songs, &site.songbook.slides);
    let grace = site.song("001 Grace", &["one", "two", "three"]).await;
    let joy = site.song("Joy", &["one"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    let (chosen, _) = site.wall();

    // The wall too, and it is no new choice: its clip is not started again.
    site.write(&grace, 0, "edited").await;
    site.comes("Grace: edited > two").await;
    assert_eq!(site.wall(), (chosen, "edited".to_string()));
    site.write(&grace, 1, "after it").await;
    site.comes("Grace: edited > after it").await;
    let order = [2, 0, 1].map(|at: usize| grace.slides[at].id).to_vec();
    slides.edit(grace.id, Edit::Order(order)).await.unwrap();
    songs.rename(grace.id, "001 Grace again").await.unwrap();
    site.comes("Grace again: edited > after it").await;
    assert_eq!(site.wall(), (chosen, "edited".to_string()));

    // What is not on is not told.
    site.told();
    site.write(&joy, 0, "edited").await;
    site.write(&grace, 0, "edited too").await;
    site.comes("Grace again: edited too > after it").await;
    assert_eq!(site.told(), ["Grace again: edited too > after it"]);

    // A deletion takes nothing off the wall.
    let delete = Edit::Delete(grace.slides[0].id);
    slides.edit(grace.id, delete).await.unwrap();
    site.comes("Grace again: - > -").await;
    songs.delete(grace.id).await.unwrap();
    site.comes("-: - > -").await;
    assert_eq!(site.wall(), (chosen, "edited too".to_string()));
    let kept = site.repository.get_stage_state();
    assert_eq!(kept.await.unwrap(), Some(StageState::cleared()));
}

#[tokio::test]
async fn a_playlist_is_drawn_as_it_is_now() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one"]).await;
    let joy = site.song("Joy", &["one"]).await;
    let sunday = site.playlist(&[&grace, &joy]).await;
    let choice = SlideOnStage {
        playlist_id: Some(sunday.id),
        entry_index: Some(0),
        ..slide_of(&grace, 0)
    };
    site.program.choose(choice).await.unwrap();
    let mut shown = site.program.follow();
    let mut next_name = async |expected: Option<&str>| {
        let comes = shown.wait_for(|shown| shown.song.next_name.as_deref() == expected);
        let came = tokio::time::timeout(Duration::from_secs(5), comes).await;
        assert!(came.is_ok(), "{expected:?}");
    };
    next_name(Some("Joy")).await;
    site.songbook
        .songs
        .rename(joy.id, "Great joy")
        .await
        .unwrap();
    next_name(Some("Great joy")).await;
    site.songbook.playlists.delete(sunday.id).await.unwrap();
    next_name(None).await;
    assert_eq!(site.shows(), "Grace: one > -");
    assert_eq!(site.program.shown().song.playlist, None);
}

#[tokio::test]
async fn ablesets_song_takes_the_stage_over_from_its_notes_only() {
    let site = Site::new().await;
    let a = site.song("001 A", &["a", "b"]).await;
    let b = site.song("002 B", &["c"]).await;
    site.ableset.send_replace(now_plays("001 A"));
    site.comes("001 A: - > -").await;

    let origin = |song: &str| NoteOrigin {
        stamp: site.program.note_arrived(),
        song_id: Some(song.to_string()),
    };
    let of_a = origin("001 A");
    let outcome = site.program.note(a.id, a.slides[0].id, &of_a).await;
    assert_eq!(outcome.unwrap(), NoteOutcome::Shown);
    assert_eq!(site.shows(), "001 A: a > b");
    // The change is read before the note is shown, whoever comes first.
    site.ableset.send_replace(now_plays("002 B"));
    let outcome = site.program.note(a.id, a.slides[1].id, &of_a).await;
    assert_eq!(outcome.unwrap(), NoteOutcome::SongMoved);
    site.comes("002 B: - > -").await;
    let driver = site.repository.setting(&kept::DRIVER);
    assert_eq!(driver.await.unwrap(), Some(StageDriver::AbleSet));

    site.program.choose(slide_of(&b, 0)).await.unwrap();
    site.ableset.send_replace(now_plays("001 A"));
    // Its own name, without the number: AbleSet plays another song.
    site.comes("B: c > -").await;
    let driver = site.repository.setting(&kept::DRIVER);
    assert_eq!(driver.await.unwrap(), Some(StageDriver::Manual));
}

#[tokio::test]
async fn a_song_start_waits_and_ends_with_the_song_that_plays() {
    let site = Site::new().await;
    let a = site.song("001 A", &["a"]).await;
    site.song("002 B", &["b"]).await;
    site.ableset.send_replace(now_plays("001 A"));
    let origin = NoteOrigin {
        stamp: site.program.note_arrived(),
        song_id: Some("001 A".to_string()),
    };
    let note = site.program.note(a.id, a.slides[0].id, &origin);
    assert_eq!(note.await.unwrap(), NoteOutcome::Shown);

    site.program
        .hold(site.program.note_arrived())
        .await
        .unwrap();
    assert!(site.program.shown().on_the_displays().song_start_pending);
    assert_eq!(site.shows(), "-: - > -");
    site.ableset.send_replace(now_plays("002 B"));
    site.program.end_wait().await;
    assert_eq!(site.shows(), "002 B: - > -");
    // There is no wait to end any more.
    site.told();
    site.program.end_wait().await;
    assert!(site.told().is_empty());
}

#[tokio::test]
async fn the_broom_takes_the_slide_and_leaves_the_name() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    let chosen = site.program.shown().chosen;
    site.program.sweep().await.unwrap();
    assert_eq!(site.shows(), "Grace: - > -");
    assert_ne!(site.program.shown().chosen, chosen);
    let kept = site.repository.get_stage_state().await.unwrap().unwrap();
    assert_eq!(
        (kept.presentation_id, kept.current_slide_id),
        (Some(grace.id), None)
    );
}

#[tokio::test]
async fn a_slide_switches_the_layout_it_was_given() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one", "two", "three"]).await;
    let slides = &site.songbook.slides;
    let timer = slides.set_layout(grace.id, grace.slides[1].id, Some("timer"));
    timer.await.unwrap();
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    assert_eq!(site.told(), ["Grace: one > two"]);
    site.program.choose(slide_of(&grace, 1)).await.unwrap();
    assert_eq!(site.told(), ["layout timer", "Grace: two > three"]);
    // The next one has none, so the layout stays.
    site.program.choose(slide_of(&grace, 2)).await.unwrap();
    assert_eq!(site.program.shown().layout.code, "timer");

    // One that nobody can choose any more is only told in the journal.
    let log = Capture::install();
    site.sql("UPDATE slide_stage_layouts SET layout_code = 'gone'")
        .await;
    site.program.choose(slide_of(&grace, 1)).await.unwrap();
    assert_eq!(site.shows(), "Grace: two > three");
    assert_eq!(site.program.shown().layout.code, "timer");
    assert_eq!(log.events("presenter::stage::slide_layout").len(), 1);
}

#[tokio::test]
async fn the_texts_of_another_program_have_their_colours_and_no_restart() {
    let mut site = Site::new().await;
    site.program.choose_layout("api").await.unwrap();
    let texts = Texts {
        current_text: "Haleluja".to_string(),
        next_text: "Amen".to_string(),
        current_group: "Chorus".to_string(),
        current_song: "Sláva".to_string(),
        ..Texts::default()
    };
    site.program.show_texts(texts).await.unwrap();
    assert_eq!(site.shows(), "Sláva: Haleluja > Amen");
    let picture = site.program.shown().on_the_displays();
    assert_eq!(picture.text_mode, Some(StageTextMode::Both));
    let color = site.songbook.colors.of("Chorus").await;
    assert!(color.is_some());
    assert_eq!(picture.current.unwrap().group_color, color);
    assert_eq!(picture.next.unwrap().group_color, None);
    site.restarted().await;
    assert_eq!(site.shows(), "-: - > -");
}

#[tokio::test]
async fn a_command_the_timers_cannot_do_leaves_them() {
    let site = Site::new().await;
    let before = site.program.shown();
    let target = Utc::now() - chrono::Duration::minutes(1);
    let command = TimerCommand::SetCountdownTarget { target };
    let refused = site.program.command_timers(&command).await.unwrap_err();
    assert!(refused.downcast_ref::<TimerError>().is_some());
    assert_eq!(site.program.shown().timers, before.timers);
    assert!(site.told().is_empty());
}

#[tokio::test]
async fn a_database_that_fails_stops_nothing_and_is_tried_again() {
    let mut site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    let log = Capture::install();
    site.sql("ALTER TABLE stage_state RENAME TO stage_state_off")
        .await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    assert_eq!(site.told(), ["Grace: one > two"]);
    let said = async |lines: usize| {
        let said = async {
            while log.events("presenter_program::kept").len() < lines {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let said = tokio::time::timeout(Duration::from_secs(5), said).await;
        assert!(said.is_ok(), "{lines} lines");
    };
    // It is tried again without another change.
    said(2).await;
    site.sql("ALTER TABLE stage_state_off RENAME TO stage_state")
        .await;
    said(3).await;
    site.restarted().await;
    assert_eq!(site.shows(), "Grace: one > two");
}

/// Drop `work` at its place after so many polls.
async fn give_up_after<T>(polls: usize, work: impl Future<Output = T>) {
    let mut work = std::pin::pin!(work);
    let mut left = polls;
    std::future::poll_fn(|context| {
        if left == 0 {
            return Poll::Ready(());
        }
        left -= 1;
        work.as_mut().poll(context).map(drop)
    })
    .await;
}

/// The page that tapped a slide left, at whatever moment: the slide is on, and
/// it is stored.
#[tokio::test]
async fn a_tap_is_done_also_when_its_page_has_left() {
    // In a file: a question that is given up closes its connection, and with
    // that a database in memory is gone.
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("church.db");
    let url = format!("sqlite://{}?mode=rwc", file.display());
    let repository = Repository::connect(&DatabaseSettings::new(url)).await;
    let mut site = Site::on(repository.unwrap()).await;
    let grace = site.song("Grace", &["one", "two"]).await;
    for polls in 1..20 {
        let choose = site.program.choose(slide_of(&grace, polls % 2));
        give_up_after(polls, choose).await;
        let on = ["Grace: one > two", "Grace: two > -"][polls % 2];
        site.comes(on).await;
        site.is_stored(slide_of(&grace, polls % 2).current_slide_id)
            .await;
    }
    let on = site.shows();
    site.restarted().await;
    assert_eq!(site.shows(), on);
}

/// While the database takes nothing, the clock of the service goes on.
#[tokio::test]
async fn a_database_that_hangs_does_not_stop_the_timers() {
    let site = Site::new().await;
    let hangs = site.repository.connection().begin().await.unwrap();
    let started = Program::clone(&site.program);
    let started = tokio::spawn(async move {
        let command = TimerCommand::StartPreach;
        started.command_timers(&command).await.unwrap();
    });
    for _ in 0..3 {
        site.program.tick();
        assert_eq!(site.told(), ["timers"]);
        tokio::task::yield_now().await;
    }
    let preach = site.program.shown().timers().preach_timer.state;
    assert_eq!(preach, presenter_core::TimerState::Running);
    hangs.rollback().await.unwrap();
    started.await.unwrap();
}

/// A slide is in the database a moment before the songbook tells of it.
#[tokio::test]
async fn a_slide_nobody_was_told_of_yet_can_be_shown() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    let silent = Songbook::new(site.repository.clone(), Arc::new(|_| ()));
    let texts = SlideTexts {
        main: "three".to_string(),
        ..SlideTexts::default()
    };
    let add = Edit::Add { at: None, texts };
    let slides = silent.slides.edit(grace.id, add).await.unwrap();
    let origin = NoteOrigin {
        stamp: site.program.note_arrived(),
        song_id: None,
    };
    let note = site.program.note(grace.id, slides[2].id, &origin).await;
    assert_eq!(note.unwrap(), NoteOutcome::Shown);
    assert_eq!(site.shows(), "Grace: three > -");
}

/// The database failed at the moment AbleSet moved on: the screens follow when
/// it is back, without another change.
#[tokio::test]
async fn what_could_not_be_read_is_read_again() {
    let site = Site::new().await;
    let a = site.song("001 A", &["a"]).await;
    site.song("002 B", &["b"]).await;
    site.ableset.send_replace(now_plays("001 A"));
    let origin = NoteOrigin {
        stamp: site.program.note_arrived(),
        song_id: Some("001 A".to_string()),
    };
    let note = site.program.note(a.id, a.slides[0].id, &origin).await;
    assert_eq!(note.unwrap(), NoteOutcome::Shown);
    let log = Capture::install();
    site.sql("ALTER TABLE slides RENAME TO slides_off").await;
    site.ableset.send_replace(now_plays("002 B"));
    let failed = async {
        while log.events("presenter_program::look").is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let failed = tokio::time::timeout(Duration::from_secs(5), failed).await;
    assert!(failed.is_ok(), "nothing was read");
    site.sql("ALTER TABLE slides_off RENAME TO slides").await;
    site.comes("002 B: - > -").await;
}

#[tokio::test]
async fn the_countdown_ends_and_that_is_stored() {
    let mut site = Site::new().await;
    let target = Utc::now() + chrono::Duration::milliseconds(300);
    for command in [
        TimerCommand::SetCountdownTarget { target },
        TimerCommand::StartCountdown,
    ] {
        site.program.command_timers(&command).await.unwrap();
    }
    let countdown = |site: &Site| site.program.shown().timers().countdown_to_start.state;
    assert_eq!(countdown(&site), presenter_core::TimerState::Running);
    tokio::time::sleep(Duration::from_millis(400)).await;
    site.program.tick();
    assert_eq!(countdown(&site), presenter_core::TimerState::Completed);
    site.program.stored().await;
    site.restarted().await;
    assert_eq!(countdown(&site), presenter_core::TimerState::Completed);
}

#[tokio::test]
async fn the_broom_on_an_empty_stage_is_a_choice() {
    let site = Site::new().await;
    site.program.sweep().await.unwrap();
    assert!(site.program.shown().chosen.is_some());
    assert_eq!(site.told(), ["-: - > -"]);
}

/// The operator took the slide off: a word corrected in it since does not bring
/// it back.
#[tokio::test]
async fn a_word_corrected_after_the_broom_is_not_for_the_wall() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    site.program.sweep().await.unwrap();
    let swept = site.wall();
    assert_eq!(swept.1, "-");
    site.write(&grace, 0, "edited").await;
    site.songbook.songs.rename(grace.id, "Joy").await.unwrap();
    site.comes("Joy: - > -").await;
    assert_eq!(site.wall(), swept);
}

/// The song on the wall is the last one until a slide of the next is shown.
#[tokio::test]
async fn a_word_corrected_while_the_next_song_waits_is_on_the_wall() {
    let site = Site::new().await;
    let grace = site.song("001 Grace", &["one", "two"]).await;
    site.song("002 Joy", &["one"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    site.ableset.send_replace(now_plays("002 Joy"));
    let stamp = site.program.note_arrived();
    site.program.hold(stamp).await.unwrap();
    assert_eq!(site.shows(), "-: - > -");
    let (chosen, _) = site.wall();
    site.write(&grace, 0, "edited").await;
    let mut shown = site.program.follow();
    let edited = shown.wait_for(|_| site.wall().1 == "edited");
    let edited = tokio::time::timeout(Duration::from_secs(5), edited).await;
    assert!(edited.is_ok(), "{:?} is on the wall", site.wall());
    assert_eq!(site.wall().0, chosen);
}

/// Whatever comes at the same time, the screens end with the song as it is
/// stored, and the wall with the same words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edit_during_a_choice_is_never_lost() {
    let site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    for turn in 0..50 {
        let text = format!("edit {turn}");
        let (chosen, ()) = tokio::join!(
            site.program.choose(slide_of(&grace, 0)),
            site.write(&grace, 0, &text)
        );
        chosen.unwrap();
        site.comes(&format!("Grace: {text} > two")).await;
        assert_eq!(site.wall().1, text);
    }
}

fn verse(text: &str) -> Verse {
    let reference = BibleReference::new("Žalm", 23, 1, 1).unwrap();
    let translation = BibleTranslation::new("slk-seb", "", "");
    let passage = BiblePassage::new(reference, translation, text.to_string());
    let now = Utc::now();
    Verse {
        slide: BibleSlideOutput::new(text, "Žalm 23:1 (SEB)", "", "", now),
        broadcast: BibleBroadcast::new(passage, now),
        cut: false,
    }
}

#[tokio::test]
async fn the_verse_that_is_on_survives_a_restart() {
    let mut site = Site::new().await;
    let on = verse("Verš");
    site.program.show_verse(Some(on.clone()));
    let before = site.program.wall();
    site.program.stored().await;
    site.restarted().await;
    let shown = site.program.shown();
    assert_eq!(shown.verse.as_deref(), Some(&on));
    // Another server, and nothing was changed on the wall since its start: a
    // tap from before it is refused, one made after it is the newest.
    assert_ne!(shown.wall.server_id, before.server_id);
    assert_eq!(shown.wall.changed_at, 0);
    let verses = site.program.verses_today().into_iter();
    let verses: Vec<_> = verses.map(|verse| verse.label).collect();
    assert_eq!(verses, ["Žalm 23:1"]);
    let tap = |wall: &WallState| WallTap {
        page_id: "11111111-2222-4333-8444-555555555555".to_string(),
        seq: 1,
        server_id: wall.server_id.clone(),
        tapped_after: i64::try_from(wall.now).unwrap(),
    };
    let next = verse("Ďalší");
    let old = site.program.tap_verse(Some(next.clone()), &tap(&before));
    assert!(matches!(old, Tapped::Not(_)));
    let new = site
        .program
        .tap_verse(Some(next), &tap(&site.program.wall()));
    assert!(matches!(new, Tapped::Now(_)));

    site.program.show_verse(None);
    site.program.stored().await;
    site.restarted().await;
    assert_eq!(site.program.shown().verse, None);
}

/// Resolume shows another file on another day, or nothing.
#[tokio::test]
async fn a_verse_of_another_day_is_forgotten() {
    let mut site = Site::new().await;
    site.program.show_verse(Some(verse("Verš")));
    site.program.stored().await;
    let today = presenter_kit::local_today();
    let yesterday = today.pred_opt().unwrap();
    let older = format!(
        "UPDATE app_settings SET value = REPLACE(value, '{today}', '{yesterday}') \
         WHERE key = 'feature.stage.verse' AND value LIKE '%\"day\":\"{today}\"%'"
    );
    let changed = site.repository.connection();
    let changed = changed.execute_unprepared(&older).await.unwrap();
    assert_eq!(changed.rows_affected(), 1);
    site.restarted().await;
    assert_eq!(site.program.shown().verse, None);
    assert!(site.program.verses_today().is_empty());
}

#[tokio::test]
async fn what_cannot_be_read_at_the_start_starts_anew() {
    let mut site = Site::new().await;
    let grace = site.song("Grace", &["one"]).await;
    site.program.choose(slide_of(&grace, 0)).await.unwrap();
    site.program.choose_layout("timer").await.unwrap();
    site.program.choose_text_mode(StageTextMode::Original).await;
    let stored = "UPDATE app_settings SET value = 'gone' WHERE key LIKE 'feature.stage.%'";
    site.sql(stored).await;
    site.sql("UPDATE stage_state SET presentation_id = 'gone'")
        .await;
    site.restarted().await;
    let shown = site.program.shown();
    assert_eq!(site.shows(), "-: - > -");
    assert_eq!(shown.layout.code, presenter_core::DEFAULT_STAGE_LAYOUT_CODE);
    assert_eq!(shown.text_mode, StageTextMode::Both);
}

/// The slide was deleted while the server was off (an older backup, a sync).
#[tokio::test]
async fn a_stored_slide_that_is_gone_is_not_shown() {
    let mut site = Site::new().await;
    let grace = site.song("Grace", &["one", "two"]).await;
    site.program.choose(slide_of(&grace, 1)).await.unwrap();
    let id = grace.slides[1].id;
    site.sql(&format!("DELETE FROM slides WHERE id = '{id}'"))
        .await;
    site.restarted().await;
    assert_eq!(site.shows(), "Grace: - > -");
}

#[tokio::test]
async fn nobody_follows_the_songs_for_a_program_that_is_gone() {
    let Site {
        ableset, program, ..
    } = Site::new().await;
    drop(program);
    ableset.send_replace(now_plays("001 A"));
    let ended = tokio::time::timeout(Duration::from_secs(5), ableset.closed()).await;
    assert!(ended.is_ok());
}
