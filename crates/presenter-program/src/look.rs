//! What the program reads: the songs, AbleSet's song, and at a start what was
//! on before.

use std::collections::HashMap;
use std::sync::Arc;

use presenter_api::stage::SlideOnStage;
use presenter_core::{
    PlaylistId, PresentationId, SlideGroup, SlideId, StageDisplayLayout, StageState,
};
use presenter_kit::{local_today, retry_pause, worth_a_line};
use presenter_persistence::StoredSetting;
use tokio::time::Instant;
use uuid::Uuid;

use crate::kept::{self, LONGEST_RETRY, RETRY};
use crate::memory::{self, Memory};
use crate::playing::Reading;
use crate::song::{Listed, OnStage, Song};
use crate::start::Marker;
use crate::{no_slide, no_song, Program};

impl Program {
    /// The songbook's number now. What is read after it has at least the changes
    /// up to it.
    fn songbook_version(&self) -> u64 {
        *self.0.songs.borrow()
    }

    /// `None` = it is not there. The song that is on, and AbleSet's, are not read
    /// again while the songbook stays as it was.
    async fn read_song(&self, id: PresentationId) -> anyhow::Result<Option<Arc<Song>>> {
        let version = self.songbook_version();
        let known = {
            let memory = self.memory();
            [memory.stage.song.clone(), memory.reading.ours.clone()]
        };
        let mut known = known.into_iter().flatten();
        match known.find(|song| song.id == id && song.version == version) {
            Some(song) => Ok(Some(song)),
            None => self.read_song_anew(id).await,
        }
    }

    async fn read_song_anew(&self, id: PresentationId) -> anyhow::Result<Option<Arc<Song>>> {
        let version = self.songbook_version();
        let Some(read) = self.0.songbook.songs.read(id).await? else {
            return Ok(None);
        };
        let song = read.presentation;
        let mut colors = HashMap::new();
        for slide in &song.slides {
            let group = slide.content.group.as_ref();
            let group = group.map(SlideGroup::name).unwrap_or_default();
            if group.is_empty() || colors.contains_key(group) {
                continue;
            }
            if let Some(color) = self.0.songbook.colors.of(group).await {
                colors.insert(group.to_string(), color);
            }
        }
        Ok(Some(Arc::new(Song {
            id,
            slides: song.resolved_slides(),
            name: song.name,
            library: read.library_name,
            colors,
            version,
        })))
    }

    async fn read_playlist(&self, id: PlaylistId) -> anyhow::Result<Option<Arc<Listed>>> {
        let version = self.songbook_version();
        let read = self.0.songbook.playlists.read(id).await?;
        Ok(read.map(|playlist| Arc::new(Listed { playlist, version })))
    }

    /// The chosen slide with its song and playlist, and the layout it switches to.
    pub(crate) async fn read_choice(
        &self,
        choice: SlideOnStage,
    ) -> anyhow::Result<(OnStage, Option<Marker>)> {
        let (id, slide) = (choice.presentation_id, choice.current_slide_id);
        let mut song = self.read_song(id).await?.ok_or_else(no_song)?;
        if song.position(slide).is_none() {
            // An edit is in the database a moment before the songbook tells.
            song = self.read_song_anew(id).await?.ok_or_else(no_song)?;
        }
        if song.position(slide).is_none() {
            return Err(no_slide().into());
        }
        let playlist = match choice.playlist_id {
            Some(id) => self.read_playlist(id).await?,
            None => None,
        };
        let stage = OnStage {
            song: Some(song),
            slide: Some(slide),
            playlist,
            entry: choice.entry_index,
        };
        Ok((stage, self.marker_of(slide).await))
    }

    /// The slide is shown also when its layout cannot be read or does not exist
    /// any more.
    async fn marker_of(&self, slide: SlideId) -> Option<Marker> {
        const LOG: &str = "presenter::stage::slide_layout";
        let code = match self.0.songbook.slides.layout_of(slide).await {
            Ok(code) => code?,
            Err(err) => {
                tracing::warn!(target: LOG, ?err, %slide, "the stage layout of a slide is unknown");
                return None;
            }
        };
        match StageDisplayLayout::chosen(&code) {
            Ok(layout) => Some(Marker(layout)),
            Err(err) => {
                tracing::warn!(target: LOG, %err, %slide, "a slide has a stage layout nobody can choose");
                None
            }
        }
    }

    /// AbleSet's song now, with the one Presenter has for it.
    pub(crate) async fn read_playing(&self) -> anyhow::Result<Arc<Reading>> {
        let version = self.songbook_version();
        let now = self.0.ableset.borrow().clone();
        let known = Arc::clone(&self.memory().reading);
        if known.version == version && known.now == now {
            return Ok(known);
        }
        let ours = match &now.song {
            Some(song) => {
                let numbers = &self.0.songbook.numbers;
                let numbered = numbers.of(&now.library, now.digits).await?;
                match numbered.song(&song.number) {
                    Some(id) => self.read_song(id).await?,
                    None => None,
                }
            }
            None => None,
        };
        Ok(Arc::new(Reading { now, ours, version }))
    }

    /// Keep `reading` when AbleSet still plays what it was read for; otherwise
    /// the program is about to look again. Gives AbleSet's active song.
    pub(crate) fn take_reading(
        &self,
        memory: &mut Memory,
        reading: Arc<Reading>,
    ) -> Option<String> {
        let now = self.0.ableset.borrow();
        if reading.now == *now && reading.version >= memory.reading.version {
            memory.reading = reading;
        }
        now.song_id.clone()
    }

    /// Without it the stage is settled for the song that was known last.
    pub(crate) fn take_if_read(&self, memory: &mut Memory, read: anyhow::Result<Arc<Reading>>) {
        if let Some(reading) = or_as_it_was("AbleSet's song", read) {
            self.take_reading(memory, reading);
        }
    }

    /// A song was read at `version` and is on now. When the songbook has changed
    /// since, that change was told before the song was on: look once more.
    pub(crate) fn look_again_after(&self, version: Option<u64>) {
        if version.is_some_and(|version| version != self.songbook_version()) {
            self.0.again.send_replace(());
        }
    }

    /// Follow the inputs until nobody has the program any more. What could not
    /// be read is read again.
    pub(crate) fn keep_looking(&self) {
        let program = Arc::downgrade(&self.0);
        let (mut songs, mut ableset) = (self.0.songs.clone(), self.0.ableset.clone());
        let mut again = self.0.again.subscribe();
        tokio::spawn(async move {
            let mut failures = 0;
            loop {
                let pause = retry_pause(RETRY, failures, LONGEST_RETRY);
                let changed = tokio::select! {
                    changed = songs.changed() => changed,
                    changed = ableset.changed() => changed,
                    changed = again.changed() => changed,
                    () = tokio::time::sleep(pause), if failures > 0 => Ok(()),
                };
                let program = program.upgrade().filter(|_| changed.is_ok());
                let Some(program) = program else { return };
                if let Err(err) = Program(program).look_again().await {
                    failures += 1;
                    if worth_a_line(failures) {
                        tracing::warn!(
                            ?err,
                            failures,
                            "what is on the stage could not be read again"
                        );
                    }
                } else {
                    failures = 0;
                }
            }
        });
    }

    /// An input changed: read again what is on, and show it as it is now.
    ///
    /// # Errors
    /// The first thing that could not be read. It stays as it was.
    async fn look_again(&self) -> anyhow::Result<()> {
        let (song, playlist) = {
            let memory = self.memory();
            (memory.stage.song.clone(), memory.stage.playlist.clone())
        };
        let version = self.songbook_version();
        let mut all = Ok(());
        let reading = first_failure(&mut all, "AbleSet's song", self.read_playing().await);
        let song_now = match &song {
            Some(song) => first_failure(&mut all, "the song", self.read_song(song.id).await),
            None => None,
        };
        let playlist_now = match &playlist {
            Some(listed) if listed.version != version => {
                let read = self.read_playlist(listed.playlist.id).await;
                first_failure(&mut all, "the playlist", read)
            }
            _ => None,
        };
        self.change(|memory| {
            if let Some(reading) = reading {
                self.take_reading(memory, reading);
            }
            let stage = &mut memory.stage;
            // Unless another one is on by now.
            let is = |on: &Arc<Song>| song.as_ref().is_some_and(|song| Arc::ptr_eq(song, on));
            if let Some(song_now) = song_now.filter(|_| stage.song.as_ref().is_some_and(is)) {
                stage.song_read(song_now);
            }
            let is = |on: &Arc<Listed>| playlist.as_ref().is_some_and(|one| Arc::ptr_eq(one, on));
            if let Some(now) = playlist_now.filter(|_| stage.playlist.as_ref().is_some_and(is)) {
                stage.playlist_read(now);
            }
            memory.settle(Instant::now());
            memory.correct_chosen();
        });
        all
    }

    /// Bring back what was on when the server stopped. What cannot be read
    /// starts anew, and nothing of it is written: the server must start in any
    /// case.
    pub async fn restore(&self) {
        let repository = self.0.keeper.repository();
        let place = or_as_it_was("the slide", repository.get_stage_state().await);
        let place = place.flatten().unwrap_or_else(StageState::cleared);
        let stage = self.read_place(&place).await;
        let timers = or_as_it_was("the timers", repository.get_timers_state().await);
        let layout = self.setting(&kept::LAYOUT).await;
        let layout = layout.and_then(|code| {
            let layout = memory::layout(&code);
            if layout.is_none() {
                tracing::warn!(stored = %code, "the stored stage layout does not exist any more");
            }
            layout
        });
        let text_mode = self.setting(&kept::TEXT_MODE).await;
        let driver = self.setting(&kept::DRIVER).await;
        let verse = self.setting(&kept::VERSE).await.flatten();
        let kept = {
            let mut memory = self.memory();
            memory.stage = or_as_it_was("the song", stage).unwrap_or_default();
            memory.timers = timers.flatten().unwrap_or_else(|| memory.timers.clone());
            memory.layout = layout.unwrap_or_else(|| memory.layout.clone());
            memory.text_mode = text_mode.unwrap_or_default();
            memory.start.driver = driver.unwrap_or_default();
            if let Some(kept) = verse.filter(|kept| kept.day == local_today()) {
                memory.wall.bring_back(kept);
            }
            if memory.stage.slide.is_some() {
                memory.chosen_now(Uuid::new_v4());
            }
            // Nobody is told: no page is connected yet, and the wall, which has kept
            // what was on it, follows only from here on.
            self.0.shown.send_replace(memory.shown(chrono::Utc::now()));
            memory.to_keep()
        };
        self.0.keeper.read(kept).await;
    }

    async fn setting<T>(&self, setting: &StoredSetting<T>) -> Option<T> {
        let read = self.0.keeper.repository().setting_if_readable(setting);
        or_as_it_was(setting.key(), read.await).flatten()
    }

    async fn read_place(&self, place: &StageState) -> anyhow::Result<OnStage> {
        let Some(song) = place.presentation_id else {
            return Ok(OnStage::default());
        };
        let mut stage = OnStage {
            slide: place.current_slide_id,
            entry: place.active_entry_index,
            ..OnStage::default()
        };
        if let Some(playlist) = place.playlist_id {
            stage.playlist_read(self.read_playlist(playlist).await?);
        }
        stage.song_read(self.read_song(song).await?);
        Ok(stage)
    }
}

/// What was read. `all` keeps the first failure.
fn first_failure<T>(
    all: &mut anyhow::Result<()>,
    what: &'static str,
    read: anyhow::Result<T>,
) -> Option<T> {
    match read {
        Ok(read) => Some(read),
        Err(err) => {
            if all.is_ok() {
                *all = Err(err.context(what));
            }
            None
        }
    }
}

/// `None` with a WARN when it could not be read.
fn or_as_it_was<T>(what: &str, read: anyhow::Result<T>) -> Option<T> {
    read.inspect_err(|err| tracing::warn!(?err, what, "what is on the stage could not be read"))
        .ok()
}
