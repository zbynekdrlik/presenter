use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant as StdInstant},
};

use anyhow::anyhow;
use chrono::Utc;
use presenter_core::{OscSettings, PresentationId, Slide, VelocityMode};
use rosc::{decoder, OscPacket};
use tokio::{
    net::UdpSocket,
    sync::{oneshot, Mutex},
    time::Instant,
};
use tracing::{debug, info, warn};

use crate::ableset::{ReadPace, SongObservation};
use crate::log_budget::LogBudget;
use crate::state::ableset::AbleSetResolution;
use crate::state::song_start::{NoteOrigin, NoteOutcome, NoteStamp};
use crate::state::AppState;

use super::parser::{extract_note_velocity, Extracted};
use super::song_start::{Correction, Decision, Note, Reason, SongStart};
use super::OscBridgeInner;

pub(super) const DEDUPE_WINDOW: Duration = Duration::from_millis(75);
const NOTE_OFF_WINDOW: Duration = Duration::from_millis(300);
const ACCUMULATOR_WINDOW: Duration = Duration::from_millis(500);

/// The log of song starts (#1010): note, song change, decision, correction.
const SONG_START_LOG: &str = "presenter::song_start";

/// How often one note is resolved again because AbleSet moved to another song
/// between the read and the trigger.
const MAX_SONG_MOVES: usize = 3;

pub(super) struct ListenerConfig {
    pub(super) address_pattern: String,
    pub(super) velocity_mode: VelocityMode,
}

impl ListenerConfig {
    pub(super) fn from_settings(settings: &OscSettings) -> Self {
        Self {
            address_pattern: settings.address_pattern.clone(),
            velocity_mode: settings.velocity_mode,
        }
    }
}

/// The last note that reached the stage, for the duplicate check.
struct ShownNote {
    prefix: String,
    velocity: u8,
    index: usize,
    slides: usize,
    received: Instant,
}

/// What the listener remembers between packets.
#[derive(Default)]
struct Session {
    song_start: SongStart,
    last: Option<ShownNote>,
    note_log: LogBudget,
}

impl Session {
    /// A repeat or note-off of the note before: not a trigger of its own.
    fn is_duplicate(&self, note: &Note, observation: &SongObservation) -> bool {
        let (velocity, same_slide, received) = if let Some(waiting) = self.song_start.last_waiting()
        {
            (waiting.velocity, false, waiting.received)
        } else {
            match &self.last {
                Some(last) if last.prefix == observation.prefix() => {
                    let index = note.index.min(last.slides.saturating_sub(1));
                    (last.velocity, index == last.index, last.received)
                }
                // The first note, or the first one of another song.
                _ => return false,
            }
        };
        let age = note.received.duration_since(received);
        if note.velocity == 0 && age < NOTE_OFF_WINDOW {
            return true;
        }
        age < DEDUPE_WINDOW && (same_slide || velocity == note.velocity)
    }

    fn log_note(&mut self, note: &Note, observation: &SongObservation) {
        let since_song_change_ms = observation
            .song_since
            .map(|since| note.received.duration_since(since).as_millis() as u64);
        let prefix = observation.prefix();
        match self.note_log.allow(note.received) {
            Some(suppressed) => info!(
                target: SONG_START_LOG,
                index = note.index,
                velocity = note.velocity,
                prefix = %prefix,
                ?since_song_change_ms,
                suppressed,
                "AbleSet note received"
            ),
            None => debug!(
                target: SONG_START_LOG,
                index = note.index, velocity = note.velocity, prefix = %prefix,
                "AbleSet note received"
            ),
        }
    }

    /// How a waiting song start ended. It shares the budget of the note lines.
    fn log_decision(
        &mut self,
        reason: Reason,
        outcome: NoteOutcome,
        target: Option<&Target>,
        first: &Note,
    ) {
        if self.note_log.allow(Instant::now()).is_none() {
            return;
        }
        let prefix = target.map_or("-", |target| target.prefix.as_str());
        let since_note_ms = elapsed_ms(first.received);
        if reason == Reason::Unconfirmed {
            warn!(
                target: SONG_START_LOG,
                prefix = %prefix, ?outcome, since_note_ms,
                "AbleSet did not answer at a song start — using the last known song"
            );
        } else {
            info!(
                target: SONG_START_LOG,
                prefix = %prefix, ?reason, ?outcome, since_note_ms,
                "AbleSet song start decided"
            );
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct PendingPair {
    note: Option<(u8, StdInstant)>,
    velocity: Option<(u8, StdInstant)>,
}

pub(super) fn compute_index(velocity: u8, mode: VelocityMode) -> Option<usize> {
    match mode {
        VelocityMode::ZeroBased => Some(velocity as usize),
        VelocityMode::OneBased => {
            if velocity == 0 {
                None
            } else {
                Some((velocity.saturating_sub(1)) as usize)
            }
        }
    }
}

pub(super) async fn store_partial_event(
    accumulator: &Arc<Mutex<HashMap<String, PendingPair>>>,
    channel: String,
    note: Option<u8>,
    velocity: Option<u8>,
) -> Option<(u8, u8)> {
    let mut guard = accumulator.lock().await;
    let entry = guard.entry(channel.clone()).or_default();
    let now = StdInstant::now();

    if let Some(note) = note {
        entry.note = Some((note, now));
    }
    if let Some(velocity) = velocity {
        entry.velocity = Some((velocity, now));
    }

    if let Some((_, timestamp)) = entry.note {
        if now.duration_since(timestamp) > ACCUMULATOR_WINDOW {
            entry.note = None;
        }
    }
    if let Some((_, timestamp)) = entry.velocity {
        if now.duration_since(timestamp) > ACCUMULATOR_WINDOW {
            entry.velocity = None;
        }
    }

    if let (Some((note, _)), Some((velocity, _))) = (entry.note, entry.velocity) {
        guard.remove(&channel);
        Some((note, velocity))
    } else {
        None
    }
}

/// Ends the wait of a song start if the listener does not get to: it
/// panicked, or its task was stopped. Nobody else would, and the stage would
/// stay empty.
struct WaitGuard(Option<AppState>);

impl Drop for WaitGuard {
    fn drop(&mut self) {
        let Some(app_state) = self.0.take() else {
            return;
        };
        if std::thread::panicking() {
            warn!("the osc listener panicked; ending its wait");
        } else {
            debug!("the osc listener was stopped; ending its wait");
        }
        app_state.set_ableset_read_pace(ReadPace::Normal);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { end_wait(&app_state).await });
        }
    }
}

/// The notes that still wait are dropped with the listener; the empty stage of
/// their wait must not stay.
async fn end_wait(app_state: &AppState) {
    if let Err(err) = app_state.end_song_start_wait().await {
        warn!(
            ?err,
            "failed to restore the stage when the osc listener stopped"
        );
    }
}

pub(super) async fn run_listener(
    socket: UdpSocket,
    mut shutdown: oneshot::Receiver<()>,
    app_state: AppState,
    inner: Arc<OscBridgeInner>,
    config: ListenerConfig,
) {
    let mut guard = WaitGuard(Some(app_state.clone()));
    let mut session = Session::default();
    let accumulator = Arc::new(Mutex::new(HashMap::<String, PendingPair>::new()));
    let mut ableset = app_state.subscribe_song_observations();
    let mut buf = vec![0u8; 4096];
    loop {
        app_state.set_ableset_read_pace(session.song_start.read_pace());
        // A waiting song start is looked at after every AbleSet read and at
        // the latest at this time; the loop itself never waits for it (#1010).
        let wake = session
            .song_start
            .decide(&app_state.song_observation(), Instant::now())
            .map(|decision| match decision {
                Decision::WaitUntil(at) => at,
                Decision::Decide(_) => Instant::now(),
            });
        let look_at = wake.unwrap_or_else(Instant::now);
        tokio::select! {
            _ = &mut shutdown => {
                debug!("osc listener received shutdown signal");
                break;
            }
            result = socket.recv_from(&mut buf) => {
                match result {
                    Ok((len, _remote)) => {
                        if let Err(err) = handle_packet(&buf[..len], &app_state, &inner, &config, &mut session, &accumulator).await {
                            warn!(?err, "failed to handle osc packet");
                            let mut status = inner.status.write().await;
                            status.last_error = Some(err.to_string());
                        }
                    }
                    Err(err) => {
                        let mut status = inner.status.write().await;
                        status.last_error = Some(err.to_string());
                        warn!(?err, "osc listener socket error");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
            Ok(()) = ableset.changed(), if session.song_start.watches_ableset() => {
                follow_ableset(&app_state, &inner, &mut session).await;
            }
            () = tokio::time::sleep_until(look_at), if wake.is_some() => {
                follow_ableset(&app_state, &inner, &mut session).await;
            }
        }
    }

    app_state.set_ableset_read_pace(ReadPace::Normal);
    end_wait(&app_state).await;
    guard.0 = None;
    let mut status = inner.status.write().await;
    status.listening = false;
}

async fn handle_packet(
    data: &[u8],
    app_state: &AppState,
    inner: &Arc<OscBridgeInner>,
    config: &ListenerConfig,
    session: &mut Session,
    accumulator: &Arc<Mutex<HashMap<String, PendingPair>>>,
) -> anyhow::Result<()> {
    match decoder::decode_udp(data) {
        Ok((_, packet)) => {
            process_packet(packet, app_state, inner, config, session, accumulator).await
        }
        Err(err) => Err(anyhow!(err)),
    }
}

async fn process_packet(
    packet: OscPacket,
    app_state: &AppState,
    inner: &Arc<OscBridgeInner>,
    config: &ListenerConfig,
    session: &mut Session,
    accumulator: &Arc<Mutex<HashMap<String, PendingPair>>>,
) -> anyhow::Result<()> {
    let mut queue = vec![packet];
    while let Some(packet) = queue.pop() {
        match packet {
            OscPacket::Message(message) => match extract_note_velocity(&message, config) {
                Extracted::Complete(note, velocity) => {
                    handle_note(note, velocity, app_state, inner, config, session).await?;
                }
                Extracted::Pending {
                    channel,
                    note,
                    velocity,
                } => {
                    if let Some((note, velocity)) =
                        store_partial_event(accumulator, channel, note, velocity).await
                    {
                        handle_note(note, velocity, app_state, inner, config, session).await?;
                    }
                }
                Extracted::Ignore => {}
            },
            OscPacket::Bundle(bundle) => {
                for sub in bundle.content.into_iter().rev() {
                    queue.push(sub);
                }
            }
        }
    }
    Ok(())
}

async fn handle_note(
    note: u8,
    velocity: u8,
    app_state: &AppState,
    inner: &Arc<OscBridgeInner>,
    config: &ListenerConfig,
    session: &mut Session,
) -> anyhow::Result<()> {
    update_status_for_message(inner, note, velocity).await;

    match note {
        19 | 20 => trigger_slide(velocity, app_state, config, session).await,
        _ => Ok(()),
    }
}

async fn update_status_for_message(inner: &Arc<OscBridgeInner>, note: u8, velocity: u8) {
    let mut status = inner.status.write().await;
    // Always track when we last received any OSC message.
    status.last_message_at = Some(Utc::now());
    // Product decision: expose only the last note-on pair to the UI so
    // rapid note-off (velocity 0) events do not overwrite the slide index.
    if velocity > 0 {
        status.last_note = Some(note);
        status.last_velocity = Some(velocity);
    }
    status.last_error = None;
}

/// A slide note arrived. A first-slide note (index 0) may start another song
/// than the one AbleSet still names, so it waits for AbleSet (#1010); notes
/// that come during the wait queue up behind it. Every other note is shown at
/// once.
async fn trigger_slide(
    velocity: u8,
    app_state: &AppState,
    config: &ListenerConfig,
    session: &mut Session,
) -> anyhow::Result<()> {
    let observation = app_state.song_observation();
    if !observation.enabled {
        debug!("AbleSet integration is off; skipping OSC trigger");
        // #655 F16: warned about once and recorded, with the last known song.
        if let Some(song) = &observation.song {
            app_state
                .resolve_ableset_presentation_detailed(&song.prefix)
                .await?;
        }
        return Ok(());
    }
    let Some(index) = compute_index(velocity, config.velocity_mode) else {
        return Ok(());
    };
    let note = Note {
        velocity,
        index,
        received: Instant::now(),
        stamp: NoteStamp::default(),
    };
    if session.is_duplicate(&note, &observation) {
        return Ok(());
    }
    let note = Note {
        stamp: app_state.ableset_note_arrived(),
        ..note
    };
    session.log_note(&note, &observation);

    if index == 0 {
        // Only the first note of a wait restarts a running read: notes that
        // came faster than AbleSet answers would never let one finish. The
        // quick reads after it are asked after a later note anyway. The pace
        // comes first: a read that fails at once would else be followed by the
        // back-off of an outage.
        let starts_a_wait = !session.song_start.is_waiting();
        session.song_start.push(note);
        app_state.set_ableset_read_pace(session.song_start.read_pace());
        if starts_a_wait {
            app_state.read_ableset_now();
        }
        if session.song_start.follows_a_change(&observation) {
            return Ok(());
        }
        let prefix = observation.song.as_ref().map(|song| song.prefix.as_str());
        return app_state
            .hold_stage_for_song_start(note.stamp, prefix)
            .await;
    }
    if session.song_start.is_waiting() {
        session.song_start.push(note);
        return Ok(());
    }

    session.song_start.went_on(&note);
    for _ in 0..MAX_SONG_MOVES {
        let Some(target) = resolve_song(app_state, app_state.song_observation()).await? else {
            return Ok(());
        };
        if show_note(&note, &target, app_state, session).await? != NoteOutcome::SongMoved {
            return Ok(());
        }
    }
    warn!("AbleSet changed the song again and again; OSC note dropped");
    Ok(())
}

/// Look at AbleSet's latest answer: decide a waiting song start, or correct
/// the slide of a song that turned out to be another one.
async fn follow_ableset(app_state: &AppState, inner: &Arc<OscBridgeInner>, session: &mut Session) {
    let observation = app_state.song_observation();
    let now = Instant::now();
    let result = match session.song_start.decide(&observation, now) {
        Some(Decision::WaitUntil(_)) => Ok(()),
        Some(Decision::Decide(reason)) => {
            decide_start(reason, observation, app_state, session).await
        }
        None => match session.song_start.take_correction(&observation, now) {
            Some(correction) => correct_start(correction, observation, app_state, session).await,
            None => Ok(()),
        },
    };
    if let Err(err) = result {
        warn!(?err, "failed to show a song start");
        inner.status.write().await.last_error = Some(err.to_string());
    }
}

/// Show the notes of a decided start, in order. If AbleSet moved to another
/// song meanwhile, the start waits again (the listener looks at it at once).
async fn decide_start(
    reason: Reason,
    observation: SongObservation,
    app_state: &AppState,
    session: &mut Session,
) -> anyhow::Result<()> {
    let notes = session.song_start.take_waiting();
    let shown = show_start(&notes, observation.clone(), app_state, session).await;
    if matches!(&shown, Ok(shown) if shown.outcome == NoteOutcome::SongMoved) {
        session.song_start.restore(notes);
        return Ok(());
    }
    // Whatever happened: the stage must not stay empty for a wait that is over.
    let ended = app_state.end_song_start_wait().await;
    // Also when nothing could be shown: the notes may be another song's.
    session.song_start.decided(reason, &notes, &observation);
    let shown = shown?;
    if let Some(first) = notes.first() {
        session.log_decision(reason, shown.outcome, shown.target.as_ref(), first);
    }
    shown.failed.map_or(ended, Err)
}

/// What became of the notes of a decided start.
struct ShownStart {
    outcome: NoteOutcome,
    target: Option<Target>,
    /// The last note that failed; the others were shown all the same.
    failed: Option<anyhow::Error>,
}

async fn show_start(
    notes: &[Note],
    observation: SongObservation,
    app_state: &AppState,
    session: &mut Session,
) -> anyhow::Result<ShownStart> {
    let mut start = ShownStart {
        outcome: NoteOutcome::NoSong,
        target: None,
        failed: None,
    };
    let Some(target) = resolve_song(app_state, observation).await? else {
        return Ok(start);
    };
    let mut shown_any = false;
    for note in notes {
        match show_note(note, &target, app_state, session).await {
            Ok(NoteOutcome::SongMoved) => {
                start.outcome = NoteOutcome::SongMoved;
                return Ok(start);
            }
            Ok(outcome) => {
                shown_any |= outcome == NoteOutcome::Shown;
                start.outcome = outcome;
            }
            Err(err) => {
                warn!(?err, index = note.index, "a waiting OSC note failed");
                start.failed = Some(err);
                start.outcome = NoteOutcome::Failed;
            }
        }
    }
    if shown_any {
        start.outcome = NoteOutcome::Shown;
    }
    start.target = Some(target);
    Ok(start)
}

/// AbleSet names another song than the one the last notes were shown for
/// (#1095): show the last of them for the new song. Only a newer choice of the
/// operator drops it; whatever else goes wrong, the next read tries again.
async fn correct_start(
    correction: Correction,
    observation: SongObservation,
    app_state: &AppState,
    session: &mut Session,
) -> anyhow::Result<()> {
    let target = match resolve_song(app_state, observation.clone()).await {
        Ok(Some(target)) => target,
        Ok(None) => {
            let song_start = &mut session.song_start;
            song_start.correction_without_song(correction, &observation);
            return Ok(());
        }
        Err(err) => {
            session
                .song_start
                .correction_again(correction, Instant::now());
            return Err(err);
        }
    };
    if !correction.fits(target.slides.len()) {
        info!(
            target: SONG_START_LOG,
            from = %correction.from(), to = %target.prefix,
            index = correction.note().index, slides = target.slides.len(),
            "AbleSet song correction dropped: its notes are another song's"
        );
        let song_start = &mut session.song_start;
        song_start.correction_without_song(correction, &observation);
        return Ok(());
    }
    let outcome = match show_note(correction.note(), &target, app_state, session).await {
        Ok(outcome) => outcome,
        Err(err) => {
            session
                .song_start
                .correction_again(correction, Instant::now());
            return Err(err);
        }
    };
    let since_note_ms = elapsed_ms(correction.note().received);
    let index = correction.note().index;
    let (from, to) = (correction.from().to_string(), &target.prefix);
    match outcome {
        NoteOutcome::Shown => {
            info!(
                target: SONG_START_LOG,
                from = %from, to = %to, index, since_note_ms,
                "AbleSet song correction applied"
            );
            let song_start = &mut session.song_start;
            song_start.correction_shown(correction, &target.observation);
        }
        NoteOutcome::SongMoved => session
            .song_start
            .correction_again(correction, Instant::now()),
        NoteOutcome::ManualNewer | NoteOutcome::NoSong | NoteOutcome::Failed => info!(
            target: SONG_START_LOG,
            from = %from, to = %to, index, since_note_ms, ?outcome,
            "AbleSet song correction dropped"
        ),
    }
    Ok(())
}

/// AbleSet's song in Presenter.
struct Target {
    observation: SongObservation,
    prefix: String,
    presentation_id: PresentationId,
    slides: Vec<Slide>,
}

/// Find AbleSet's song in Presenter; `None` (logged) when it has no slide to
/// show.
async fn resolve_song(
    app_state: &AppState,
    observation: SongObservation,
) -> anyhow::Result<Option<Target>> {
    let Some(song) = observation.song.clone() else {
        debug!("AbleSet names no song with a number; skipping OSC trigger");
        return Ok(None);
    };

    // #655 F16: the tri-state resolution lets this log the ACCURATE reason
    // instead of always claiming "prefix missing in library" even when the
    // integration is simply disabled.
    let presentation_id = match app_state
        .resolve_ableset_presentation_detailed(&song.prefix)
        .await?
    {
        AbleSetResolution::Resolved(id) => id,
        AbleSetResolution::Disabled => {
            debug!(
                prefix = %song.prefix,
                song = %song.name,
                "AbleSet OSC trigger skipped — AbleSet integration is disabled"
            );
            return Ok(None);
        }
        AbleSetResolution::NoMatch => {
            warn!(
                prefix = %song.prefix,
                song = %song.name,
                "AbleSet prefix missing in library — resolution miss"
            );
            return Ok(None);
        }
    };

    let found = app_state.songbook().songs.read(presentation_id).await?;
    let found = found.ok_or_else(|| anyhow!("presentation not found for AbleSet trigger"))?;
    let slides = found.presentation.slides;
    Ok((!slides.is_empty()).then_some(Target {
        observation,
        prefix: song.prefix,
        presentation_id,
        slides,
    }))
}

/// Show the slide of `note` in the song it was resolved to.
async fn show_note(
    note: &Note,
    target: &Target,
    app_state: &AppState,
    session: &mut Session,
) -> anyhow::Result<NoteOutcome> {
    let index = note.index.min(target.slides.len().saturating_sub(1));
    let Some(current) = target.slides.get(index) else {
        return Ok(NoteOutcome::NoSong);
    };
    let next_id = target.slides.get(index + 1).map(|slide| slide.id);
    let origin = NoteOrigin {
        stamp: note.stamp,
        song_id: target.observation.song_id.clone(),
    };
    let outcome = app_state
        .show_ableset_slide(target.presentation_id, current.id, next_id, origin)
        .await?;
    if outcome != NoteOutcome::Shown {
        debug!(?outcome, prefix = %target.prefix, slide_index = index, "OSC note not shown");
        return Ok(outcome);
    }
    session.song_start.shown(&target.observation);
    session.last = Some(ShownNote {
        prefix: target.prefix.clone(),
        velocity: note.velocity,
        index,
        slides: target.slides.len(),
        received: note.received,
    });
    info!(
        slide_index = index,
        slide = %current.id,
        prefix = %target.prefix,
        presentation = ?target.presentation_id,
        velocity = note.velocity,
        since_note_ms = elapsed_ms(note.received),
        "OSC triggered slide"
    );
    Ok(outcome)
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}
