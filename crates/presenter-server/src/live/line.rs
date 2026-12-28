//! What one open page is told. First everything that is on now, then every
//! change, so a page never asks for the state and never compares an answer with
//! a message.
//!
//! The picture of the screens comes from the program itself: the page is told
//! the difference between the picture it has and the newest one. A display that
//! was slow gets the newest picture and none of those in between. What does not
//! belong to the program comes over the [hub](LiveHub); its owners say it once at
//! the opening ([`AppState::open_line`]).
//!
//! The messages of the hub are changes. A page that missed one cannot know what
//! it missed, so its line ends ([`WsEndReason::Behind`]) and the page opens
//! another one, which starts with everything again.

use std::collections::VecDeque;

use presenter_core::LiveEvent;
use presenter_program::{told, Shown};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;

use super::{LiveHub, WsEndReason};
use crate::state::AppState;

#[cfg(test)]
mod tests;

pub struct Line {
    program: watch::Receiver<Shown>,
    /// The picture the page has.
    shown: Option<Shown>,
    others: broadcast::Receiver<LiveEvent>,
    /// Told and not sent yet.
    waiting: VecDeque<LiveEvent>,
    hears: fn(&LiveEvent) -> bool,
}

impl Line {
    /// Of a page that hears everything.
    fn new(mut program: watch::Receiver<Shown>, hub: &LiveHub) -> Self {
        // The picture that is on when the line opens is the first one.
        program.mark_changed();
        Self {
            program,
            shown: None,
            others: hub.subscribe(),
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
                    self.waiting.extend(told(self.shown.as_ref(), &shown));
                    self.shown = Some(shown);
                }
                event = self.others.recv() => match event {
                    Ok(event) => self.waiting.push_back(event),
                    Err(RecvError::Lagged(missed)) => return Err(WsEndReason::Behind(missed)),
                    Err(RecvError::Closed) => return Err(WsEndReason::HubClosed),
                },
            }
        }
    }
}

#[cfg(test)]
impl Line {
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
        let mut line = Line::new(self.program().follow(), &self.live_hub());
        line.waiting.extend(self.told_at_the_opening().await);
        line
    }

    /// The line of the study's own address (#1114): it tells nothing of the
    /// service.
    pub(crate) fn open_study_line(&self) -> Line {
        Line {
            hears: is_of_the_study,
            ..Line::new(self.program().follow(), &self.live_hub())
        }
    }

    /// What the pages show and the program does not have.
    async fn told_at_the_opening(&self) -> Vec<LiveEvent> {
        let mut told = vec![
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
        ];
        told.extend(self.told_tips().await);
        told.extend(self.told_of_the_video().await);
        told.extend(self.told_of_the_stream().await);
        told
    }
}
