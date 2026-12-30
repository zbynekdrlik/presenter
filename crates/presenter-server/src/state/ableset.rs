//! AbleSet's songs in Presenter: the settings, the song of a number, and what
//! the settings page shows about both.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::Utc;
use presenter_api::devices::ableton::OscStatusSnapshot;
use presenter_core::{
    AbleSetResolutionAttempt, AbleSetSettings, AbleSetSettingsDraft, PresentationId,
};
use presenter_library::Numbered;
use presenter_persistence::{SettingsAuditSource, StoredSetting};
use tokio::sync::{broadcast::error::RecvError, watch};
use tracing::warn;

use super::ableset_mismatch::{compute_ableset_mismatches, Mismatches};
use super::companion::Switch;
use super::AppState;
use crate::ableset::{AbleSetStatusSnapshot, ReadPace, SongObservation};
use presenter_program::NoteStamp;

/// More than the songs of one service (#600).
const ATTEMPTS_KEPT: usize = 20;

/// AbleSet's setlist is edited in many small steps; the report on it is one line
/// after the last of them (#655).
const SETLIST_SETTLES: Duration = Duration::from_secs(2);

/// Whether the operators' pages open the song that is on the stage. One switch for
/// all of them, so it is stored: a restart in a service must not turn it. Who
/// switches Ableton off switches it off as well.
const PAGES_FOLLOW: StoredSetting<Switch> = StoredSetting::text("feature.ableset.follow");

/// Which songs AbleSet's notes asked for, so that "it did not work half an hour
/// ago" is answered from data (#600).
#[derive(Default)]
pub(super) struct AskedSongs {
    attempts: Mutex<VecDeque<AbleSetResolutionAttempt>>,
}

impl AskedSongs {
    /// The oldest one goes when there are too many.
    fn record(&self, number: &str, found: bool) {
        let attempts = self.attempts.lock();
        let mut attempts = attempts.unwrap_or_else(PoisonError::into_inner);
        if attempts.len() >= ATTEMPTS_KEPT {
            attempts.pop_front();
        }
        attempts.push_back(AbleSetResolutionAttempt {
            timestamp: Utc::now(),
            input: number.to_string(),
            found,
        });
    }

    fn all(&self) -> Vec<AbleSetResolutionAttempt> {
        let attempts = self.attempts.lock();
        let attempts = attempts.unwrap_or_else(PoisonError::into_inner);
        attempts.iter().cloned().collect()
    }
}

impl AppState {
    pub async fn ableset_settings(&self) -> anyhow::Result<AbleSetSettings> {
        self.repository.get_ableset_settings().await
    }

    /// One switch and one form for both halves of Ableton: its notes are listened
    /// to and the song AbleSet plays is followed, or neither.
    pub async fn update_ableset_settings(
        &self,
        draft: AbleSetSettingsDraft,
        source: SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AbleSetSettings> {
        draft.validate()?;
        // Held to the end: two changes at once would leave one half of each.
        let mut notes = self
            .osc_bridge
            .change(draft.enabled, draft.osc_port)
            .await?;
        if !draft.enabled {
            self.let_pages_follow(false, source, actor).await?;
        }
        let settings = self
            .repository
            .upsert_ableset_settings(&draft, source, actor)
            .await?;
        notes.finish(self.clone()).await;
        self.ableset_bridge.apply_settings(settings.clone()).await?;
        Ok(settings)
    }

    /// At a start. The songs are read by their numbers at once, so the first note
    /// of a service does not wait for them. `port` is what
    /// `PRESENTER_OSC_LISTEN_PORT` asks for; it is stored.
    pub(super) async fn start_ableton(&self, port: Option<u16>) -> anyhow::Result<()> {
        let follow = self.repository.setting_if_readable(&PAGES_FOLLOW).await?;
        let follow = follow.is_some_and(|Switch(is_on)| is_on);
        self.ableset_bridge.let_pages_follow(follow);
        let mut settings = self.repository.get_ableset_settings().await?;
        if let Some(port) = port.filter(|port| *port != settings.osc_port) {
            let draft = AbleSetSettingsDraft {
                osc_port: port,
                ..settings.draft()
            };
            let source = SettingsAuditSource::StartupDefault;
            settings = self
                .repository
                .upsert_ableset_settings(&draft, source, "system")
                .await?;
        }
        let (enabled, port) = (settings.enabled, settings.osc_port);
        self.osc_bridge.start(enabled, port, self.clone()).await;
        match self.ableset_bridge.apply_settings(settings).await {
            Ok(()) => self.report_mismatches().await,
            Err(err) => warn!(?err, "failed to initialise AbleSet tracker"),
        }
        Ok(())
    }

    pub async fn osc_status_snapshot(&self) -> OscStatusSnapshot {
        self.osc_bridge.status().await
    }

    /// The bridge knows AbleSet, the songbook our songs, and both together what
    /// they name differently (#601). Whether the notes come belongs here too.
    pub async fn ableset_status_snapshot(&self) -> AbleSetStatusSnapshot {
        let mut status = self.ableset_bridge.status_snapshot().await;
        status.notes_unheard = self.osc_bridge.unheard().await;
        status.recent_attempts = self.asked_songs.all();
        match self.songs_of_ableset(&status).await {
            Ok(songs) => {
                let mismatches = self.mismatches(&status, &songs).await;
                status.mismatch_count = mismatches.count();
                status.mismatches = mismatches.for_the_status();
                status.cache_size = Some(songs.count());
                status.cache_last_updated = Some(songs.read_at);
                status.cache_last_error = songs.problem.clone();
            }
            Err(err) => {
                status.cache_size = Some(0);
                status.cache_last_error = Some(format!("{err:#}"));
            }
        }
        status
    }

    pub async fn set_ableset_follow(
        &self,
        follow: bool,
        actor: &str,
    ) -> anyhow::Result<AbleSetStatusSnapshot> {
        let by = SettingsAuditSource::HttpSetter;
        self.let_pages_follow(follow, by, actor).await?;
        Ok(self.ableset_status_snapshot().await)
    }

    async fn let_pages_follow(
        &self,
        follow: bool,
        source: SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<()> {
        let settings = &self.repository;
        let in_force = || self.ableset_bridge.let_pages_follow(follow);
        settings
            .change_setting(&PAGES_FOLLOW, &Switch(follow), source, actor, in_force)
            .await
    }

    async fn songs_of_ableset(
        &self,
        status: &AbleSetStatusSnapshot,
    ) -> anyhow::Result<std::sync::Arc<Numbered>> {
        let (library, digits) = (&status.library_name, status.song_prefix_length);
        self.songbook.numbers.of(library, digits).await
    }

    /// The song of a note, by the number AbleSet's song begins with. `None` =
    /// there is none, and the journal says so.
    pub async fn resolve_ableset_presentation(
        &self,
        number: &str,
    ) -> anyhow::Result<Option<PresentationId>> {
        let number = number.trim();
        if number.is_empty() {
            return Ok(None);
        }
        let status = self.ableset_bridge.status_snapshot().await;
        let songs = self.songs_of_ableset(&status).await?;
        let song = songs.song(number);
        self.asked_songs.record(number, song.is_some());
        if song.is_none() {
            warn!(
                prefix = number,
                library = %status.library_name,
                songs = songs.count(),
                problem = songs.problem,
                "AbleSet prefix resolution miss — no song has this number"
            );
        }
        Ok(song)
    }

    /// Without AbleSet or its setlist nothing says which numbers should be there
    /// (#655).
    async fn mismatches(&self, status: &AbleSetStatusSnapshot, ours: &Numbered) -> Mismatches {
        let theirs = self.ableset_bridge.setlist_song_titles().await;
        if !status.enabled || !status.tracking || theirs.is_empty() {
            return Mismatches::default();
        }
        compute_ableset_mismatches(&ours.names, &theirs, status.song_prefix_length)
    }

    async fn report_mismatches(&self) {
        let status = self.ableset_bridge.status_snapshot().await;
        match self.songs_of_ableset(&status).await {
            Ok(songs) => self.mismatches(&status, &songs).await.log(),
            Err(err) => warn!(?err, "AbleSet's songs could not be read by their numbers"),
        }
    }

    /// A setlist can be loaded or edited long after the start, before anybody
    /// plays (#655).
    pub(super) fn follow_the_setlist(&self) {
        let mut changes = self.ableset_bridge.subscribe_setlist_changes();
        let state = self.clone();
        tokio::spawn(async move {
            while !matches!(changes.recv().await, Err(RecvError::Closed)) {
                tokio::time::sleep(SETLIST_SETTLES).await;
                while changes.try_recv().is_ok() {}
                state.report_mismatches().await;
            }
        });
    }

    pub(crate) fn song_observation(&self) -> SongObservation {
        self.ableset_bridge.song_observation()
    }

    pub(crate) fn subscribe_song_observations(&self) -> watch::Receiver<SongObservation> {
        self.ableset_bridge.subscribe_song_observations()
    }

    /// Read AbleSet's song now; a read that is already running is restarted.
    pub(crate) fn read_ableset_now(&self) {
        self.ableset_bridge.read_now();
    }

    pub(crate) fn set_ableset_read_pace(&self, pace: ReadPace) {
        self.ableset_bridge.set_read_pace(pace);
    }

    /// A slide note arrived: AbleSet is read more often, and the note remembers
    /// what the operator did before it.
    pub(crate) fn ableset_note_arrived(&self) -> NoteStamp {
        self.ableset_bridge.note_arrived();
        self.program.note_arrived()
    }
}
