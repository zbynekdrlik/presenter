//! The guests' live translation (#999, DESIGN D1): the preacher's Slovak,
//! spoken into each guest's own language by Gemini Live Translate and played
//! on the guest's phone (the root of the guest hostname, `GET /listen/guest/ws`).
//!
//! [`GuestTranslate`] keeps ONE [`session`] per ACTIVE language, shared by
//! every listener of it: the first listener starts it, it stops [`LINGER`]
//! after the last one left (a page reload does not restart it). At most
//! [`MAX_LANGUAGES`] run at once and the day's audio minutes are capped
//! ([`stats::DAILY_CAP_MINUTES`]): the cost scales with languages, never with
//! listeners. `config` = the env settings, `wire` = the Gemini JSON, `conn` =
//! one WebSocket connection; the languages and the guest wire are core's
//! `listen::guest`.

pub(crate) mod config;
pub(crate) mod conn;
pub(crate) mod session;
pub(crate) mod stats;
#[cfg(test)]
pub(crate) mod test_fake;
#[cfg(test)]
mod tests;
pub(crate) mod wire;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{broadcast, watch};

use self::config::GeminiEnv;
use self::session::{SessionDeps, SessionIo};
use self::stats::{CostMeter, DayMeter, SegmentTimes};
use super::soniox::conn::TlsConnector;
use super::ListenService;

/// The target of every guest translation line.
pub(crate) const TARGET: &str = "presenter::listen::guest";
/// Languages translated at the same time (D1 cap).
pub(crate) const MAX_LANGUAGES: usize = 4;
/// A language's session runs on this long after its last listener left.
#[cfg(not(test))]
pub(crate) const LINGER: Duration = Duration::from_secs(60);
#[cfg(test)]
pub(crate) const LINGER: Duration = Duration::from_secs(2);
/// Listeners over every language at once: a public page must not let anyone
/// hold thousands of sockets on the live presentation server. Per client IP
/// is no cap — every guest on the church Wi-Fi shares one public address.
pub(crate) const MAX_LISTENERS: usize = 300;
/// Packets a listener may fall behind before it skips (≈ 30 s of audio).
const PACKET_CAPACITY: usize = 256;

pub(crate) use presenter_core::listen::guest::{
    GuestRefusal as Refusal, GuestSessionState as SessionState, GuestStopReason as StopReason,
};

/// What a session sends its listeners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GuestPacket {
    /// Translated speech, s16le mono at 24 kHz, and when its Gemini frame
    /// was read off the socket (#999 L6a, timed to the guest's send).
    Audio(Arc<[u8]>, tokio::time::Instant),
    /// The translated text as it is spoken (a fragment to append).
    Text(String),
    /// The Slovak original (a fragment to append).
    Original(String),
    TurnComplete,
}

/// An offered language (core's `GUEST_LANGUAGES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Language {
    pub(crate) code: &'static str,
    /// The name in the language itself.
    pub(crate) name: &'static str,
}

impl Language {
    pub(crate) fn find(code: &str) -> Option<Self> {
        presenter_core::listen::guest::guest_language(code).map(|(code, name)| Self { code, name })
    }
}

/// One guest's subscription; dropping it counts the guest out.
pub(crate) struct Listener {
    pub(crate) language: Language,
    pub(crate) packets: broadcast::Receiver<GuestPacket>,
    pub(crate) state: watch::Receiver<SessionState>,
    /// The session's segment timings (a guest's send is recorded here).
    pub(crate) times: SegmentTimes,
    cost: CostMeter,
    /// The session's running share when this guest joined.
    cost_start: u64,
    _guard: ListenerGuard,
}

impl Listener {
    /// This guest's part of the language's cost so far (#999 C1).
    pub(crate) fn cost_nano_usd(&self) -> u64 {
        self.cost.part_since(self.cost_start)
    }

    /// The same in whole millionths of a dollar (the wire's unit).
    pub(crate) fn cost_micro_usd(&self) -> u32 {
        u32::try_from(self.cost_nano_usd() / 1_000).unwrap_or(u32::MAX)
    }
}

struct ListenerGuard {
    service: GuestTranslate,
    code: &'static str,
    generation: u64,
}

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        self.service.leave(self.code, self.generation);
    }
}

struct Entry {
    generation: u64,
    out: broadcast::Sender<GuestPacket>,
    state: watch::Receiver<SessionState>,
    stop: watch::Sender<bool>,
    /// The listeners' count and their parts of the cost.
    cost: CostMeter,
    /// Bumped by every join, so a linger timer armed before a rejoin never
    /// ends the session the rejoined guest keeps alive.
    epoch: Arc<AtomicU64>,
    times: SegmentTimes,
}

/// The registry of language sessions (a cheap clone of one `Arc`).
#[derive(Clone)]
pub(crate) struct GuestTranslate {
    inner: Arc<Inner>,
}

struct Inner {
    deps: SessionDeps,
    sessions: Mutex<HashMap<&'static str, Entry>>,
    generations: AtomicUsize,
}

/// The status `GET /listen/guest/languages` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuestStatus {
    pub(crate) available: bool,
    pub(crate) refusal: Option<Refusal>,
    pub(crate) active: Vec<&'static str>,
    pub(crate) max_languages: usize,
}

impl GuestTranslate {
    pub(crate) fn production() -> Self {
        Self::with_deps(SessionDeps {
            env: GeminiEnv::from_env(),
            connector: Arc::new(TlsConnector),
            meter: DayMeter::default(),
            today: local_today,
        })
    }

    /// The settings the sessions run with (the provider check, #852 C7a).
    pub(crate) fn env(&self) -> &GeminiEnv {
        &self.inner.deps.env
    }

    /// The guests' public hostname (`PRESENTER_GUEST_HOST`, the QR page only).
    pub(crate) fn guest_host(&self) -> Option<&str> {
        self.inner.deps.env.guest_host.as_deref()
    }

    /// The guest-only listener's port (`PRESENTER_GUEST_PORT`).
    pub(crate) fn guest_port(&self) -> Option<u16> {
        self.inner.deps.env.guest_port
    }

    pub(crate) fn with_deps(deps: SessionDeps) -> Self {
        Self {
            inner: Arc::new(Inner {
                deps,
                sessions: Mutex::new(HashMap::new()),
                generations: AtomicUsize::new(0),
            }),
        }
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<&'static str, Entry>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Why nobody can listen on this box right now (`None` = they can).
    fn box_refusal(&self, listen: &ListenService) -> Option<Refusal> {
        let deps = &self.inner.deps;
        if deps.env.key.is_none() {
            return Some(Refusal::NoKey);
        }
        if !listen.has_source(&deps.env.source_mic) {
            return Some(Refusal::NoSource);
        }
        if deps.meter.exhausted((deps.today)()) {
            return Some(Refusal::DailyCap);
        }
        None
    }

    pub(crate) fn status(&self, listen: &ListenService) -> GuestStatus {
        let refusal = self.box_refusal(listen);
        let mut active: Vec<&'static str> = self.sessions().keys().copied().collect();
        active.sort_unstable();
        GuestStatus {
            available: refusal.is_none(),
            refusal,
            active,
            max_languages: MAX_LANGUAGES,
        }
    }

    /// Count a guest in for `code`, starting its session when it is the
    /// first one.
    pub(crate) fn join(&self, listen: &ListenService, code: &str) -> Result<Listener, Refusal> {
        let language = Language::find(code).ok_or(Refusal::UnknownLanguage)?;
        let mut sessions = self.sessions();
        let total: usize = sessions.values().map(|entry| entry.cost.listeners()).sum();
        if total >= MAX_LISTENERS {
            tracing::warn!(target: TARGET, language = language.code, listeners = total, "guest refused — the listener cap is reached");
            return Err(Refusal::Busy);
        }
        if let Some(entry) = sessions.get(language.code) {
            entry.epoch.fetch_add(1, Ordering::SeqCst);
            let listener = self.listener(language, entry);
            tracing::info!(target: TARGET, language = language.code, listeners = entry.cost.listeners(), "guest joined a running translation");
            return Ok(listener);
        }
        if let Some(refusal) = self.box_refusal(listen) {
            tracing::info!(target: TARGET, language = language.code, refusal = ?refusal, "guest refused");
            return Err(refusal);
        }
        if sessions.len() >= MAX_LANGUAGES {
            tracing::info!(target: TARGET, language = language.code, active = sessions.len(), "guest refused — the language cap is reached");
            return Err(Refusal::Full);
        }
        let generation = self.inner.generations.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        let (out, _) = broadcast::channel(PACKET_CAPACITY);
        let (state_tx, state) = watch::channel(SessionState::Connecting);
        let (stop, stop_rx) = watch::channel(false);
        let cost = CostMeter::default();
        let times = SegmentTimes::default();
        let io = SessionIo {
            chunks: listen.subscribe_chunks(&self.inner.deps.env.source_mic),
            out: out.clone(),
            state: state_tx,
            stop: stop_rx,
            cost: cost.clone(),
            times: times.clone(),
        };
        let entry = Entry {
            generation,
            out,
            state,
            stop,
            cost,
            epoch: Arc::new(AtomicU64::new(0)),
            times,
        };
        let listener = self.listener(language, &entry);
        tokio::spawn(session::run(language, self.inner.deps.clone(), io));
        sessions.insert(language.code, entry);
        tracing::info!(target: TARGET, language = language.code, active = sessions.len(), "first guest — translation session starting");
        Ok(listener)
    }

    /// Counts a guest in.
    fn listener(&self, language: Language, entry: &Entry) -> Listener {
        let cost_start = entry.cost.join();
        Listener {
            language,
            packets: entry.out.subscribe(),
            state: entry.state.clone(),
            times: entry.times.clone(),
            cost: entry.cost.clone(),
            cost_start,
            _guard: ListenerGuard {
                service: self.clone(),
                code: language.code,
                generation: entry.generation,
            },
        }
    }

    /// Count a guest out; the last one leaves the session [`LINGER`] to live.
    fn leave(&self, code: &'static str, generation: u64) {
        let sessions = self.sessions();
        let Some(entry) = sessions.get(code).filter(|e| e.generation == generation) else {
            return;
        };
        let left = entry.cost.leave();
        tracing::info!(target: TARGET, language = code, listeners = left, "guest left");
        if left == 0 {
            let service = self.clone();
            let epoch = entry.epoch.load(Ordering::SeqCst);
            tokio::spawn(async move {
                tokio::time::sleep(LINGER).await;
                service.end_if_empty(code, generation, epoch);
            });
        }
    }

    fn end_if_empty(&self, code: &'static str, generation: u64, epoch: u64) {
        let mut sessions = self.sessions();
        let empty = sessions.get(code).is_some_and(|e| {
            e.generation == generation
                && e.epoch.load(Ordering::SeqCst) == epoch
                && e.cost.listeners() == 0
        });
        if empty {
            if let Some(entry) = sessions.remove(code) {
                let _ = entry.stop.send(true);
                tracing::info!(target: TARGET, language = code, active = sessions.len(), linger_s = LINGER.as_secs(), "no guest left — translation session stopping");
            }
        }
    }
}

fn local_today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}
