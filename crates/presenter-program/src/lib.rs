//! What is on the screens now (#1142), and the one place that changes it: the
//! song, its slide and playlist, a song start that waits for AbleSet, the
//! layout of the displays, the texts of another program, the timers, the verse
//! on the wall and the order of its changes.
//!
//! A command of [`Program`] reads what it needs; then it decides, changes and
//! publishes under a short lock that waits for nothing. So two commands never
//! mix. What is on is stored for the next start by a task of its own ([`kept`]),
//! so the screens never wait for a write.
//!
//! What is published is [`Shown`], always whole. The open pages are told of
//! every picture in its order ([`screens`]); whoever is slower, like the wall,
//! [follows](Program::follow) the newest one.
//!
//! The songbook and AbleSet are inputs. When one of them changes, the program
//! looks again at what it shows, so nobody has to remember to tell it.

#[cfg(test)]
mod fixture;
mod kept;
mod look;
mod memory;
mod playing;
mod screens;
mod shown;
mod song;
mod start;
#[cfg(test)]
mod tests;
mod today;
mod verse;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::Utc;
use presenter_api::bible::wall::ShownVerse;
use presenter_api::stage::{SlideOnStage, Texts};
use presenter_core::bible::wall_tap::{WallState, WallTap};
use presenter_core::{
    PresentationId, SlideId, StageDisplayLayout, StageLayoutRefusal, StageTextMode, Tell,
    TimerCommand, TimersOverview,
};
use presenter_kit::{local_today, to_the_end, Refusal};
use presenter_library::Songbook;
use presenter_persistence::Repository;
use tokio::sync::watch;
use tokio::time::Instant;
use uuid::Uuid;

pub use playing::{NowPlaying, PlayedSong, STEADY};
pub use shown::{Chosen, Shown, TextsOnStage};
pub use song::{DrawnSlide, PlaylistOnStage, SongOnStage};
pub use start::{NoteOrigin, NoteOutcome, NoteStamp};
pub use verse::{Tapped, Verse};

use kept::Keeper;
use memory::Memory;
use song::OnStage;

#[derive(Clone)]
pub struct Program(Arc<Inner>);

struct Inner {
    songbook: Songbook,
    /// The songbook's number of its last change.
    songs: watch::Receiver<u64>,
    ableset: watch::Receiver<NowPlaying>,
    tell: Tell,
    memory: Mutex<Memory>,
    shown: watch::Sender<Shown>,
    /// Look again: a song changed while a command was reading it.
    again: watch::Sender<()>,
    keeper: Keeper,
}

impl Program {
    /// With nothing on. It follows the songbook and `ableset` as long as anybody
    /// has it. [`restore`](Self::restore) brings back what was on.
    #[must_use]
    pub fn new(
        repository: Repository,
        songbook: Songbook,
        ableset: watch::Receiver<NowPlaying>,
        tell: Tell,
    ) -> Self {
        let now = Utc::now();
        let memory = Memory::new(now);
        let program = Self(Arc::new(Inner {
            songs: songbook.changes(),
            songbook,
            ableset,
            tell,
            shown: watch::channel(memory.shown(now)).0,
            again: watch::channel(()).0,
            keeper: Keeper::new(repository, memory.to_keep()),
            memory: Mutex::new(memory),
        }));
        program.keep_looking();
        program
    }

    /// What is on now.
    #[must_use]
    pub fn shown(&self) -> Shown {
        let shown = self.0.shown.borrow().clone();
        Shown {
            at: Utc::now(),
            ..shown
        }
    }

    /// The newest picture whenever it is another one, for an output that may be
    /// slower than the changes.
    #[must_use]
    pub fn follow(&self) -> watch::Receiver<Shown> {
        self.0.shown.subscribe()
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        let memory = self.0.memory.lock();
        memory.unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the memory and publish the picture. The pages are told with the
    /// memory in hand, so they get the pictures in the order of the changes.
    fn change<T>(&self, change: impl FnOnce(&mut Memory) -> T) -> T {
        let mut memory = self.memory();
        let done = change(&mut memory);
        let next = memory.shown(Utc::now());
        let told = screens::told(&self.0.shown.borrow(), &next);
        for event in told {
            (self.0.tell)(event);
        }
        self.0.shown.send_replace(next);
        self.0.keeper.keep(memory.to_keep());
        done
    }

    /// Wait until the next start would bring back what is on now, or the
    /// database could not take it.
    pub async fn stored(&self) {
        self.0.keeper.tried().await;
    }

    /// A slide chosen by hand: by the operator, on the tablet, by a button, by
    /// the AI. It ends the wait of a song start, and every older note from
    /// AbleSet shows nothing any more (#1010). It is shown also when the page
    /// that asked has left.
    ///
    /// # Errors
    /// The song or its slide is not there.
    pub async fn choose(&self, choice: SlideOnStage) -> anyhow::Result<()> {
        let program = self.clone();
        to_the_end(async move { program.show_choice(choice).await }).await
    }

    async fn show_choice(&self, choice: SlideOnStage) -> anyhow::Result<()> {
        let began = std::time::Instant::now();
        let (stage, marker) = self.read_choice(choice).await?;
        let read_ms = elapsed_ms(began);
        let (chosen, version) = (Uuid::new_v4(), version_of(&stage));
        self.change(|memory| memory.choose(stage, marker, chosen));
        self.look_again_after(version);
        let shown_ms = elapsed_ms(began);
        self.stored().await;
        log_choice(chosen, "by hand", [read_ms, shown_ms, elapsed_ms(began)]);
        Ok(())
    }

    /// The slide of an AbleSet note, unless the operator acted after the note or
    /// AbleSet has moved to another song than the note's.
    ///
    /// # Errors
    /// The song or its slide is not there.
    pub async fn note(
        &self,
        song: PresentationId,
        slide: SlideId,
        origin: &NoteOrigin,
    ) -> anyhow::Result<NoteOutcome> {
        let began = std::time::Instant::now();
        let choice = SlideOnStage {
            presentation_id: song,
            current_slide_id: slide,
            playlist_id: None,
            entry_index: None,
        };
        let (stage, marker) = self.read_choice(choice).await?;
        let reading = self.read_playing().await?;
        let read_ms = elapsed_ms(began);
        let (chosen, version) = (Uuid::new_v4(), version_of(&stage));
        let outcome = self.change(|memory| {
            let active = self.take_reading(memory, reading);
            memory.note(stage, marker, origin, active.as_deref(), chosen)
        });
        if outcome == NoteOutcome::Shown {
            self.look_again_after(version);
            let shown_ms = elapsed_ms(began);
            log_choice(chosen, "AbleSet", [read_ms, shown_ms, shown_ms]);
        }
        Ok(outcome)
    }

    /// The broom: the slide goes off, its song's name stays. A choice by hand
    /// like a slide.
    ///
    /// # Errors
    /// None that is expected.
    pub async fn sweep(&self) -> anyhow::Result<()> {
        let program = self.clone();
        let sweep = async move {
            let reading = program.read_playing().await;
            program.change(|memory| {
                program.take_if_read(memory, reading);
                memory.sweep(Uuid::new_v4(), Instant::now());
            });
            program.stored().await;
            Ok(())
        };
        to_the_end(sweep).await
    }

    /// A slide note arrived: what it remembers of the operator.
    #[must_use]
    pub fn note_arrived(&self) -> NoteStamp {
        self.memory().note_arrived()
    }

    /// A song start waits for AbleSet: show no song until it is decided.
    ///
    /// # Errors
    /// The database.
    pub async fn hold(&self, stamp: NoteStamp) -> anyhow::Result<()> {
        let reading = self.read_playing().await?;
        self.change(|memory| {
            self.take_reading(memory, reading);
            memory.hold(stamp);
        });
        Ok(())
    }

    /// The wait is over. When no slide was shown for it, the stage is what it
    /// was, settled for the song AbleSet plays now.
    pub async fn end_wait(&self) {
        if !self.memory().start.undecided {
            return;
        }
        let reading = self.read_playing().await;
        self.change(|memory| {
            self.take_if_read(memory, reading);
            memory.end_wait(Instant::now());
        });
    }

    /// The layout of the displays, chosen by hand. Also the one that is on is a
    /// choice: an older note must not undo it (#1010).
    ///
    /// # Errors
    /// Nobody can choose it.
    pub async fn choose_layout(
        &self,
        code: &str,
    ) -> Result<StageDisplayLayout, StageLayoutRefusal> {
        let layout = StageDisplayLayout::chosen(code)?;
        self.change(|memory| memory.choose_layout(layout.clone()));
        self.stored().await;
        Ok(layout)
    }

    /// Which text the layouts of another program show (#799).
    pub async fn choose_text_mode(&self, mode: StageTextMode) {
        self.change(|memory| memory.set_text_mode(mode));
        self.stored().await;
    }

    /// The texts of another program. They do not survive a restart.
    ///
    /// # Errors
    /// None that is expected.
    pub async fn show_texts(&self, texts: Texts) -> anyhow::Result<()> {
        let program = self.clone();
        let show = async move {
            let mut colors = std::collections::HashMap::new();
            for group in [&texts.current_group, &texts.next_group] {
                if !group.is_empty() {
                    let color = program.0.songbook.colors.of(group).await;
                    colors.insert(group.clone(), color);
                }
            }
            let texts = TextsOnStage::of(texts, |group| colors.get(group).cloned().flatten());
            program.change(|memory| memory.texts = Arc::new(texts));
            Ok(())
        };
        to_the_end(show).await
    }

    /// # Errors
    /// The command cannot be done.
    pub async fn command_timers(&self, command: &TimerCommand) -> anyhow::Result<TimersOverview> {
        let overview = self.change(|memory| memory.command_timers(command, Utc::now()))?;
        self.stored().await;
        Ok(overview)
    }

    /// A verse on the wall instead of what is there; `None` = it goes off.
    pub fn show_verse(&self, verse: Option<Verse>) {
        self.change(|memory| memory.show_verse(verse, local_today()));
    }

    /// The same for a tap on the tablet, only when it is the newest (#1009).
    #[must_use]
    pub fn tap_verse(&self, verse: Option<Verse>, tap: &WallTap) -> Tapped {
        self.change(|memory| memory.tap_verse(verse, tap, local_today()))
    }

    /// The newest change of the verse and the time now.
    #[must_use]
    pub fn wall(&self) -> WallState {
        self.memory().wall.state()
    }

    /// The verses that were on the wall today, the newest first.
    #[must_use]
    pub fn verses_today(&self) -> Vec<ShownVerse> {
        self.memory().wall.verses_of(local_today())
    }

    /// The service is broadcast, or not.
    pub fn set_live(&self, live: bool) {
        self.change(|memory| memory.set_live(live));
    }

    /// Every second the timers go on.
    pub fn tick(&self) {
        self.change(|memory| memory.tick(Utc::now()));
    }
}

fn version_of(stage: &OnStage) -> Option<u64> {
    stage.song.as_ref().map(|song| song.version)
}

fn no_song() -> Refusal {
    Refusal::not_there("presentation not found")
}

fn no_slide() -> Refusal {
    Refusal::unfit("current slide not found in presentation")
}

fn elapsed_ms(since: std::time::Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// How long it took until the pages were told, and with the storing.
fn log_choice(chosen: Uuid, by: &str, [t_read_ms, t_shown_ms, t_total_ms]: [f64; 3]) {
    tracing::info!(
        target: "presenter::stage::timing",
        correlation_id = %chosen,
        by,
        t_read_ms,
        t_shown_ms,
        t_total_ms,
        "stage click timing"
    );
}
