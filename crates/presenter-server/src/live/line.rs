//! What one open page is told. First everything that is on now, then every
//! change, so a page never asks for the state and never compares an answer with
//! a message.
//!
//! The picture of the screens comes from the program itself: the page is told
//! the difference between the picture it has and the newest one. A display that
//! was slow gets the newest picture and none of those in between. The video of the
//! displays comes from its owner in the same way. What belongs to neither comes
//! over the [hub](super::LiveHub); its owners say it once at the opening
//! ([`AppState::open_line`]). Some of that is read from the database, which can be
//! busy for seconds, and nothing else waits for it.
//!
//! The messages of the hub are changes. A page that missed one cannot know what
//! it missed, so its line ends ([`WsEndReason::Behind`]) and the page opens
//! another one, which starts with everything again.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;

use presenter_cameras::Video;
use presenter_core::LiveEvent;
use presenter_program::Shown;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;

use super::WsEndReason;
use crate::state::AppState;

#[cfg(test)]
mod tests;

/// What the owners say at the opening, still being read.
type Opening = Pin<Box<dyn Future<Output = Vec<LiveEvent>> + Send>>;

pub struct Line {
    program: watch::Receiver<Shown>,
    /// The picture the page has.
    shown: Option<Shown>,
    video: watch::Receiver<Video>,
    /// The source the page knows as the one that is on.
    seen: Option<Video>,
    others: broadcast::Receiver<LiveEvent>,
    /// The changes of the others wait for it: what was read is older than they.
    opening: Option<Opening>,
    /// Told and not sent yet.
    waiting: VecDeque<LiveEvent>,
    hears: fn(&LiveEvent) -> bool,
}

impl Line {
    /// Of a page that hears everything.
    fn new(state: &AppState) -> Self {
        let (mut program, mut video) = (state.program().follow(), state.cameras().follow());
        // What is on when the line opens is the first change.
        program.mark_changed();
        video.mark_changed();
        Self {
            program,
            shown: None,
            video,
            seen: None,
            others: state.live_hub().subscribe(),
            opening: None,
            waiting: VecDeque::new(),
            hears: |_| true,
        }
    }

    /// The next message for the page.
    ///
    /// # Errors
    /// The line is over: the page fell behind, or the server ends.
    pub(crate) async fn next(&mut self) -> Result<LiveEvent, WsEndReason> {
        loop {
            while let Some(event) = self.waiting.pop_front() {
                if (self.hears)(&event) {
                    return Ok(event);
                }
            }
            tokio::select! {
                changed = self.program.changed() => {
                    changed.map_err(|_| WsEndReason::HubClosed)?;
                    let shown = self.program.borrow_and_update().clone();
                    let told = presenter_program::told(self.shown.as_ref(), &shown);
                    self.waiting.extend(told);
                    self.shown = Some(shown);
                }
                changed = self.video.changed() => {
                    changed.map_err(|_| WsEndReason::HubClosed)?;
                    let video = self.video.borrow_and_update().clone();
                    let told = presenter_cameras::told(self.seen.as_ref(), &video);
                    self.waiting.extend(told);
                    self.seen = Some(video);
                }
                told = read(&mut self.opening) => {
                    self.waiting.extend(told);
                    self.opening = None;
                }
                event = self.others.recv(), if self.opening.is_none() => match event {
                    Ok(event) => self.waiting.push_back(event),
                    Err(RecvError::Lagged(missed)) => return Err(WsEndReason::Behind(missed)),
                    Err(RecvError::Closed) => return Err(WsEndReason::HubClosed),
                },
            }
        }
    }
}

async fn read(opening: &mut Option<Opening>) -> Vec<LiveEvent> {
    match opening {
        Some(opening) => opening.await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
impl Line {
    /// The line once everything of the opening was read.
    pub(crate) async fn opened(mut self) -> Self {
        if let Some(opening) = self.opening.take() {
            self.waiting.extend(opening.await);
        }
        self
    }

    /// What the page was told since it looked last, without the pulse.
    pub(crate) fn told_since(&mut self) -> Vec<LiveEvent> {
        use futures_util::FutureExt;
        let mut told = Vec::new();
        // Unconstrained, or the runtime would end a long reading in its middle.
        while let Some(next) = tokio::task::unconstrained(self.next()).now_or_never() {
            told.push(next.expect("the line is open"));
        }
        told.retain(|event| !matches!(event, LiveEvent::Heartbeat { .. }));
        told
    }
}

/// What an open sermon follows (#1114): a change of its slides, and the
/// heartbeat that keeps the socket alive.
fn is_of_the_study(event: &LiveEvent) -> bool {
    matches!(
        event,
        LiveEvent::Heartbeat { .. } | LiveEvent::BibleSlidesChanged { .. }
    )
}

impl AppState {
    /// The line of a page that is opened now.
    pub async fn open_line(&self) -> Line {
        // It listens before the others are asked: a change in between is told
        // again, never missed.
        let mut line = Line::new(self);
        line.waiting.extend(self.told_at_once().await);
        let state = self.clone();
        line.opening = Some(Box::pin(async move { state.told_when_read().await }));
        line
    }

    /// The line of the study's own address (#1114): it tells nothing of the
    /// service.
    pub(crate) fn open_study_line(&self) -> Line {
        Line {
            hears: is_of_the_study,
            ..Line::new(self)
        }
    }

    /// What the pages show, the program does not have, and the memory does.
    async fn told_at_once(&self) -> Vec<LiveEvent> {
        vec![
            LiveEvent::StageConnections {
                items: self.stage_connections_snapshot().await,
            },
            LiveEvent::BibleSuggestions {
                items: self.bible_suggestions(),
            },
            LiveEvent::TranscriptionDemand {
                demand: self.transcription_demand(),
            },
            LiveEvent::InterpreterPlaces {
                items: self.interpreter_places(),
            },
        ]
    }

    /// The same from the database.
    async fn told_when_read(&self) -> Vec<LiveEvent> {
        let mut told = Vec::new();
        told.extend(self.told_tips().await);
        told.extend(self.told_of_the_stream().await);
        told
    }
}
