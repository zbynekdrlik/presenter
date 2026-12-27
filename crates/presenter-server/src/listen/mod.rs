//! Listening to the microphones. Their sound arrives through Presenter's own
//! Dante device ([`dante`]: four fixed channels, core `fixed_mics`) and leaves as
//! 20 ms chunks and 100 ms frames ([`frames`]) on one channel per microphone that
//! never makes the device wait. [`ListenService`] (in `AppState`) holds what
//! every reader shares: those channels, the health behind `GET /listen/status`
//! ([`health`], a std mutex never held across an `.await`), the switches' current
//! values and the transcript.
//!
//! The readers, each a task of its own started by [`ListenService::start`] (never
//! in validate mode):
//! - [`pulpit`]: a virtual microphone that forwards ONE voiced microphone at a
//!   time on channels of its own (#852 28.11); a source
//!   ([`ListenService::has_source`]) that is not in the list;
//! - [`recorder`]: while the per-day switch names today, a WAV per microphone;
//! - [`minute_summary`]: a line per microphone and minute for the journal;
//! - [`transcription`]: the Soniox sessions, one per microphone. The transcript
//!   lives in [`transcript_hub`] (served by `GET /listen/ws`) and 7 days in
//!   [`transcript_store`].
//!
//! The guests' live translation is [`translate`]; [`providers`] checks both cloud
//! services on short connections of its own when a deploy asks for it.

mod asr;
pub(crate) mod dante;
pub(crate) mod frames;
pub(crate) mod health;
mod minute_summary;
pub(crate) mod providers;
mod pulpit;
pub(crate) mod recorder;
mod recording_file;
mod soniox;
#[cfg(test)]
mod tests;
pub(crate) mod transcript_hub;
pub(crate) mod transcript_store;
pub(crate) mod transcription;
pub(crate) mod translate;

use presenter_kit::retry_pause;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::NaiveDate;
use presenter_core::listen::language::SpokenLanguage;
use presenter_core::listen::mics::{fixed_mics, Mic, PULPIT_MIC_ID};
use presenter_core::listen::recorder::RecorderSetting;
use presenter_core::listen::status::ListenStatus;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;

use self::dante::DanteEnv;
use self::frames::{Cut, MicChunk, MicFrame};
use self::health::ListenHealth;
use self::providers::ProviderChecks;
use self::recorder::RecorderEnv;
use self::soniox::config::SonioxEnv;
use self::soniox::session::SonioxAsr;
use self::transcript_hub::TranscriptHub;
use self::transcription::{Transcription, TranscriptionDeps, TranscriptionStore};
use self::translate::config::GeminiEnv;
use self::translate::GuestTranslate;
use crate::config::Shared;
use presenter_kit::Env;

/// The target of every line about the microphones (spec §14).
pub(crate) const MIC_TARGET: &str = "presenter::listen::mic";
/// A microphone not heard for this long has no audio ("žiadny zvuk" within 3 s, C-S1).
pub(crate) const NO_AUDIO_AFTER: Duration = Duration::from_secs(3);
const RETRY_CAP: Duration = Duration::from_secs(60);
/// A reader that falls this many frames (12.8 s) behind loses the oldest ones
/// and is told how many (`RecvError::Lagged`): no reader can slow the device.
/// tokio rounds a broadcast capacity up to a power of two, so this is one.
pub(crate) const FRAME_CHANNEL_CAPACITY: usize = 128;
/// The chunk channel's capacity: 512 chunks (10.24 s, a power of two).
pub(crate) const CHUNK_CHANNEL_CAPACITY: usize = 512;

/// The listen state every `AppState` clone shares.
#[derive(Clone)]
pub(crate) struct ListenService {
    inner: Arc<Inner>,
}

struct Inner {
    /// The microphones of this box: the fixed four, or none without a Dante
    /// interface.
    mics: Vec<Mic>,
    health: Mutex<ListenHealth>,
    started: AtomicBool,
    save_lock: tokio::sync::Mutex<()>,
    /// One frame channel per mic id, kept for the life of the process.
    frames: Mutex<HashMap<String, broadcast::Sender<MicFrame>>>,
    /// The same per mic for the 20 ms chunks (#999 L6e), kept the same way.
    chunks: Mutex<HashMap<String, broadcast::Sender<MicChunk>>>,
    /// Where the recorder writes and what time it is (#852 C1b).
    recorder_env: Mutex<RecorderEnv>,
    dante: DanteEnv,
    /// What the test device plays instead of a Dante network.
    #[cfg(any(test, feature = "test-helpers"))]
    player: dante::played::Player,
    /// The day the recorder records (`listen.recorder`); `None` = off.
    recorder: watch::Sender<Option<NaiveDate>>,
    /// The day the supervisor switched the recorder off because it lay after
    /// today: the state layer clears the stored row (#852 C1b-5).
    recorder_cleared: watch::Sender<Option<NaiveDate>>,
    /// The guest's transcript `GET /listen/ws` serves (#852 C3-6).
    transcripts: TranscriptHub,
    /// The Soniox env settings, read once (#852 C3-3).
    soniox: SonioxEnv,
    /// The guest's transcription rows, meter and state (#852 C3-7).
    transcription: Transcription,
    transcription_started: AtomicBool,
    /// The guests' live translation sessions (#999).
    guest: Mutex<GuestTranslate>,
    /// The live check of both providers (#852 C7a); it never touches a
    /// running session.
    providers: Mutex<ProviderChecks>,
    /// Each transcribed mic's spoken language from its own transcript
    /// (#852 T2): the transcription writes it, `pulpit` ranks by it.
    spoken: watch::Sender<BTreeMap<String, SpokenLanguage>>,
    /// The guest preacher's mic the transcription chose (#1031 round 2):
    /// `pulpit` forwards only it while it is set (#999, owner 6.12.2026).
    guest_mic: watch::Sender<Option<String>>,
}

/// The settings of the listening.
pub(crate) struct ListenConfig {
    pub(crate) soniox: SonioxEnv,
    pub(crate) guest: GeminiEnv,
    pub(crate) recorder: RecorderEnv,
    pub(crate) dante: DanteEnv,
}

impl ListenConfig {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        Self {
            soniox: SonioxEnv::read(env, shared),
            guest: GeminiEnv::read(env, shared),
            recorder: RecorderEnv::read(env, shared),
            dante: DanteEnv::read(env, shared),
        }
    }
}

impl ListenService {
    /// A box without microphones.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self::new(&crate::config::ServerConfig::for_tests("sqlite::memory:").listen)
    }

    /// A box with the four microphones on the test device.
    #[cfg(test)]
    pub(crate) fn with_mics() -> Self {
        let config = crate::config::ServerConfig::for_tests("sqlite::memory:").with_mics();
        Self::new(&config.listen)
    }

    pub(crate) fn new(settings: &ListenConfig) -> Self {
        let mics = if settings.dante.interface.is_some() {
            fixed_mics()
        } else {
            Vec::new()
        };
        let (recorder, _) = watch::channel(None);
        let (recorder_cleared, _) = watch::channel(None);
        let (spoken, _) = watch::channel(BTreeMap::new());
        let (guest_mic, _) = watch::channel(None);
        let soniox = settings.soniox.clone();
        let transcription = Transcription::new(&soniox);
        let guest = GuestTranslate::production(settings.guest.clone());
        let providers = ProviderChecks::production(soniox.clone(), guest.env().clone());
        Self {
            inner: Arc::new(Inner {
                health: Mutex::new(ListenHealth::new(&mics)),
                mics,
                started: AtomicBool::new(false),
                save_lock: tokio::sync::Mutex::new(()),
                frames: Mutex::new(HashMap::new()),
                chunks: Mutex::new(HashMap::new()),
                recorder_env: Mutex::new(settings.recorder.clone()),
                dante: settings.dante.clone(),
                #[cfg(any(test, feature = "test-helpers"))]
                player: dante::played::Player::default(),
                recorder,
                recorder_cleared,
                transcripts: TranscriptHub::new(),
                soniox,
                transcription,
                transcription_started: AtomicBool::new(false),
                guest: Mutex::new(guest),
                providers: Mutex::new(providers),
                spoken,
                guest_mic,
            }),
        }
    }

    /// The microphones of this box, in channel order.
    pub(crate) fn mics(&self) -> &[Mic] {
        &self.inner.mics
    }

    /// Whether `mic_id`'s sound can be read here: one of the microphones, or
    /// `pulpit` on a box that has them (#852 28.11).
    pub(crate) fn has_source(&self, mic_id: &str) -> bool {
        let mics = self.mics();
        (mic_id == PULPIT_MIC_ID && !mics.is_empty()) || mics.iter().any(|mic| mic.id == mic_id)
    }

    /// The transcript hub (#852 C3-6): the same hub on every call.
    pub(crate) fn transcripts(&self) -> TranscriptHub {
        self.inner.transcripts.clone()
    }

    /// The guests' live translation (#999): the same registry on every call.
    pub(crate) fn guest(&self) -> GuestTranslate {
        self.inner
            .guest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Point the guest translation at a test fake.
    #[cfg(test)]
    pub(crate) fn set_guest(&self, guest: GuestTranslate) {
        *self
            .inner
            .guest
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = guest;
    }

    /// The live check of both providers (#852 C7a): the same one on every call.
    pub(crate) fn providers(&self) -> ProviderChecks {
        self.inner
            .providers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Point the provider check at test fakes.
    #[cfg(test)]
    pub(crate) fn set_providers(&self, providers: ProviderChecks) {
        *self
            .inner
            .providers
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = providers;
    }

    /// A mic's spoken language as its transcript shows it (#852 T2; the
    /// supervisor forgets it, [`Self::forget_spoken_languages`]). `true` when
    /// it changed.
    pub(crate) fn set_spoken_language(&self, mic_id: &str, language: SpokenLanguage) -> bool {
        self.inner.spoken.send_if_modified(|spoken| {
            spoken.insert(mic_id.to_string(), language) != Some(language)
        })
    }

    /// Forget every mic's language (nothing is transcribed now).
    pub(crate) fn forget_spoken_languages(&self) {
        self.inner.spoken.send_if_modified(|spoken| {
            let known = !spoken.is_empty();
            spoken.clear();
            known
        });
    }

    /// Every mic's spoken language, told on each change (`pulpit`).
    pub(crate) fn spoken_languages(&self) -> watch::Receiver<BTreeMap<String, SpokenLanguage>> {
        self.inner.spoken.subscribe()
    }

    /// The guest preacher's mic as the transcription chose it (`None` = no
    /// guest). `true` when it changed.
    pub(crate) fn set_guest_mic(&self, mic_id: Option<&str>) -> bool {
        self.inner.guest_mic.send_if_modified(|guest| {
            if guest.as_deref() == mic_id {
                return false;
            }
            *guest = mic_id.map(str::to_string);
            true
        })
    }

    /// The chosen guest mic, told on each change (`pulpit`).
    pub(crate) fn guest_mic(&self) -> watch::Receiver<Option<String>> {
        self.inner.guest_mic.subscribe()
    }

    /// The transcription rows, meter and per-mic state (#852 C3-7, T1).
    pub(crate) fn transcription(&self) -> &Transcription {
        &self.inner.transcription
    }

    /// Start the transcription supervisor once with the real Soniox provider
    /// (never in validate mode); `false` when it was already started.
    pub(crate) fn start_transcription(&self, store: Arc<dyn TranscriptionStore>) -> bool {
        let env = self.inner.soniox.clone();
        self.start_transcription_with(TranscriptionDeps {
            key: env.key.is_some(),
            model: env.model.clone(),
            asr: Arc::new(SonioxAsr::production(env)),
            store,
        })
    }

    /// After a rows write: wait until the supervisor decided on it (no wait
    /// when no supervisor runs — validate mode, a test that never started it).
    pub(crate) async fn transcription_decided_on(&self, generation: u64) {
        if self.inner.transcription_started.load(Ordering::SeqCst) {
            self.inner.transcription.decided_on(generation).await;
        }
    }

    /// Start the supervisor once with `deps` (tests: a fake provider).
    pub(crate) fn start_transcription_with(&self, deps: TranscriptionDeps) -> bool {
        if self
            .inner
            .transcription_started
            .swap(true, Ordering::SeqCst)
        {
            return false;
        }
        tokio::spawn(transcription::supervise(self.clone(), deps));
        true
    }

    /// Hand the stored recorder toggle to the recorder (`None` = off).
    pub(crate) fn apply_recorder(&self, enabled_for: Option<NaiveDate>) {
        let _previous = self.inner.recorder.send_replace(enabled_for);
    }

    /// Told each time the recorder was switched off for a day after today.
    pub(crate) fn recorder_cleared(&self) -> watch::Receiver<Option<NaiveDate>> {
        self.inner.recorder_cleared.subscribe()
    }

    /// Today's local date, as the recorder counts days.
    pub(crate) fn today(&self) -> NaiveDate {
        self.recorder_env().now().date()
    }

    /// `GET /listen/status`, ages measured now; the recorder records while its
    /// day is today.
    pub(crate) fn status(&self) -> ListenStatus {
        let mut status = self.with_health(|health| health.snapshot(self.mics(), Instant::now()));
        let env = self.recorder_env();
        let enabled_for = *self.inner.recorder.borrow();
        status.recorder.enabled = RecorderSetting { enabled_for }.records_on(env.now().date());
        status.recorder.enabled_for = enabled_for;
        status.recorder.root = env.root.display().to_string();
        status.transcription = self.inner.transcription.status(env.now().date());
        status
    }

    /// Start the device and its readers once (see the module); `false` when they
    /// were already started.
    pub(crate) fn start(&self) -> bool {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return false;
        }
        tokio::spawn(dante::supervise(
            self.clone(),
            self.dante_backend(),
            self.inner.dante.clone(),
        ));
        tokio::spawn(pulpit::supervise(self.clone()));
        tokio::spawn(recorder::supervise(self.clone()));
        tokio::spawn(minute_summary::supervise(self.clone()));
        true
    }

    /// dstack's `dlink`; in a test build also the device that plays what a test
    /// hands it, on an interface of that name.
    fn dante_backend(&self) -> Arc<dyn dante::DanteBackend> {
        #[cfg(any(test, feature = "test-helpers"))]
        if self.inner.dante.interface.as_deref() == Some(dante::played::INTERFACE) {
            return Arc::new(self.inner.player.clone());
        }
        Arc::new(dante::DlinkBackend)
    }

    /// Play `sound` (16 kHz) into `mic_id`'s channel of the test device, round and
    /// round in place of what it played; an empty one stops it. `false` = no such
    /// mic, or the test device does not run.
    #[cfg(any(test, feature = "test-helpers"))]
    pub(crate) fn play(&self, mic_id: &str, sound: Vec<f64>) -> bool {
        let channel = self.mics().iter().position(|mic| mic.id == mic_id);
        channel.is_some_and(|channel| self.inner.player.play(channel, sound))
    }

    /// `cut` of `mic_id` to its readers: the chunks before the frame they
    /// complete, a fixed order for every piece. Never waits.
    fn send_on(&self, mic_id: &str, cut: Cut) {
        send_all(&self.chunk_sender(mic_id), cut.chunks);
        send_all(&self.frame_sender(mic_id), cut.frames);
    }

    /// Serializes the writers of the stored switches AND the startup read, so a
    /// stored and an applied value always agree.
    pub(crate) async fn save_guard(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.save_lock.lock().await
    }

    pub(crate) fn with_health<R>(&self, f: impl FnOnce(&mut ListenHealth) -> R) -> R {
        let mut health = self
            .inner
            .health
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        f(&mut health)
    }

    /// The mic's frame channel, created on first use.
    pub(crate) fn frame_sender(&self, mic_id: &str) -> broadcast::Sender<MicFrame> {
        let mut frames = self
            .inner
            .frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        frames
            .entry(mic_id.to_string())
            .or_insert_with(|| broadcast::Sender::new(FRAME_CHANNEL_CAPACITY))
            .clone()
    }

    /// A reader's receiver of the mic's frames.
    fn subscribe_frames(&self, mic_id: &str) -> broadcast::Receiver<MicFrame> {
        self.frame_sender(mic_id).subscribe()
    }

    /// The mic's 20 ms chunk channel, created on first use (#999 L6e).
    pub(crate) fn chunk_sender(&self, mic_id: &str) -> broadcast::Sender<MicChunk> {
        let mut chunks = self
            .inner
            .chunks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        chunks
            .entry(mic_id.to_string())
            .or_insert_with(|| broadcast::Sender::new(CHUNK_CHANNEL_CAPACITY))
            .clone()
    }

    /// A reader's receiver of the mic's chunks.
    fn subscribe_chunks(&self, mic_id: &str) -> broadcast::Receiver<MicChunk> {
        self.chunk_sender(mic_id).subscribe()
    }

    fn recorder_receiver(&self) -> watch::Receiver<Option<NaiveDate>> {
        self.inner.recorder.subscribe()
    }

    /// The toggle names `day`, after today: switch it off in memory — unless a
    /// switch made since replaced it — and tell the state layer to clear the
    /// stored row. `true` when this call switched it off.
    fn switch_off_future_day(&self, day: NaiveDate) -> bool {
        let off = self.inner.recorder.send_if_modified(|stored| {
            let named = *stored == Some(day);
            if named {
                *stored = None;
            }
            named
        });
        if off {
            let _previous = self.inner.recorder_cleared.send_replace(Some(day));
        }
        off
    }

    /// The recorder's folder and clock.
    fn recorder_env(&self) -> RecorderEnv {
        self.inner
            .recorder_env
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Point the recorder at a test folder and a test clock.
    #[cfg(test)]
    pub(crate) fn set_recorder_env(&self, env: RecorderEnv) {
        *self
            .inner
            .recorder_env
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = env;
    }
}

/// To every reader of one channel; `broadcast` overwrites the oldest piece a slow
/// one has not read yet.
fn send_all(out: &broadcast::Sender<Arc<[i16]>>, pieces: Vec<Arc<[i16]>>) {
    if out.receiver_count() == 0 {
        return;
    }
    for piece in pieces {
        let _readers = out.send(piece);
    }
}

/// The pause after the `failures`-th failure in a row: 1, 2, 4 … s, at most 60 s.
pub(crate) fn retry_delay(failures: u32) -> Duration {
    retry_pause(Duration::from_secs(1), failures, RETRY_CAP)
}
