//! The notes Ableton sends (OSC over UDP): each asks for a slide of the song
//! that plays.

mod handler;
mod parser;
pub(crate) mod song_start;

use std::io;
use std::num::NonZeroU16;
use std::sync::Arc;

use crate::ports;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use presenter_api::devices::ableton::OscStatusSnapshot;
use presenter_kit::{Env, Refusal};
use tokio::sync::oneshot;
use tokio::{
    net::UdpSocket,
    sync::{Mutex, MutexGuard, RwLock},
    task::JoinHandle,
};
use tracing::debug;

use handler::run_listener;

/// The port of `PRESENTER_OSC_LISTEN_PORT`; it goes into the stored setting at
/// the start.
pub(crate) fn port_of(env: &Env) -> Option<u16> {
    let port = env.parsed::<NonZeroU16>("PRESENTER_OSC_LISTEN_PORT");
    port.map(NonZeroU16::get)
}

#[derive(Clone, Default)]
pub struct OscBridge {
    inner: Arc<OscBridgeInner>,
}

#[derive(Default)]
struct OscBridgeInner {
    status: RwLock<OscStatusInner>,
    listener: Mutex<Option<Listener>>,
}

struct Listener {
    port: u16,
    shutdown: oneshot::Sender<()>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
struct OscStatusInner {
    enabled: bool,
    listening: bool,
    listen_port: u16,
    last_message_at: Option<DateTime<Utc>>,
    last_note: Option<u8>,
    last_velocity: Option<u8>,
    last_error: Option<String>,
}

/// A change of what is listened to. The port is taken already and nothing has
/// changed yet: a change that is dropped leaves everything as it was. The next
/// one waits until this one is dropped.
pub(crate) struct Change<'a> {
    bridge: &'a OscBridge,
    listener: MutexGuard<'a, Option<Listener>>,
    to: Ear,
}

enum Ear {
    Off {
        port: u16,
    },
    /// It listens at that port, and a song that is just starting goes on.
    Same,
    New {
        port: u16,
        socket: UdpSocket,
    },
}

impl OscBridge {
    /// The port is taken before anybody stores the setting, so one that cannot
    /// be used changes nothing (#1142).
    pub(crate) async fn change(&self, enabled: bool, port: u16) -> Result<Change<'_>, Refusal> {
        let listener = self.inner.listener.lock().await;
        let lives = |listener: &Listener| !listener.handle.is_finished();
        let to = if !enabled {
            Ear::Off { port }
        } else if listener
            .as_ref()
            .is_some_and(|listener| listener.port == port && lives(listener))
        {
            Ear::Same
        } else {
            let taken = take(port).await;
            let (port, socket) = taken.map_err(|err| ports::refused(port, &err))?;
            Ear::New { port, socket }
        };
        Ok(Change {
            bridge: self,
            listener,
            to,
        })
    }

    /// At a start the setting is stored already: a port that cannot be used is
    /// shown with it.
    pub(crate) async fn start(&self, enabled: bool, port: u16, app_state: AppState) {
        match self.change(enabled, port).await {
            Ok(mut change) => change.finish(app_state).await,
            Err(refusal) => {
                let mut status = self.inner.status.write().await;
                status.enabled = enabled;
                status.listen_port = port;
                status.last_error = Some(refusal.words);
            }
        }
    }

    pub async fn status(&self) -> OscStatusSnapshot {
        let status = self.inner.status.read().await;
        OscStatusSnapshot {
            enabled: status.enabled,
            listening: status.listening,
            listen_port: status.listen_port,
            last_message_at: status.last_message_at,
            last_note: status.last_note,
            last_velocity: status.last_velocity,
            last_error: status.last_error.clone(),
        }
    }

    /// Why no note can be heard although it is on.
    pub(crate) async fn unheard(&self) -> Option<String> {
        let status = self.inner.status.read().await;
        if status.listening || !status.enabled {
            return None;
        }
        status.last_error.clone()
    }

    /// End the listener task where it stands, as a panic would: its locals are
    /// dropped, nothing after its loop runs (#1010).
    #[cfg(test)]
    pub(crate) async fn abort_listener_for_tests(&self) {
        if let Some(listener) = self.inner.listener.lock().await.as_ref() {
            listener.handle.abort();
        }
    }
}

impl Change<'_> {
    pub(crate) async fn finish(&mut self, app_state: AppState) {
        let inner = &self.bridge.inner;
        let (enabled, port, socket) = match std::mem::replace(&mut self.to, Ear::Same) {
            Ear::Same => {
                inner.status.write().await.last_error = None;
                return;
            }
            Ear::Off { port } => (false, port, None),
            Ear::New { port, socket } => (true, port, Some(socket)),
        };
        if let Some(before) = self.listener.take() {
            before.stop().await;
        }
        *self.listener = socket.map(|socket| {
            let (shutdown, ends) = oneshot::channel();
            let listening = run_listener(socket, ends, app_state, inner.clone());
            let handle = tokio::spawn(listening);
            Listener {
                port,
                shutdown,
                handle,
            }
        });
        let mut status = inner.status.write().await;
        status.enabled = enabled;
        status.listening = enabled;
        status.listen_port = port;
        status.last_error = None;
    }
}

impl Listener {
    async fn stop(self) {
        if self.shutdown.send(()).is_err() {
            debug!("osc listener already stopped");
        }
        if let Err(err) = self.handle.await {
            debug!(?err, "osc listener join failed");
        }
    }
}

/// The port and what comes to it; 0 is any free one.
async fn take(port: u16) -> io::Result<(u16, UdpSocket)> {
    let socket = UdpSocket::bind(("0.0.0.0", port)).await?;
    Ok((socket.local_addr()?.port(), socket))
}

#[cfg(test)]
mod tests {
    use super::handler::{slide_of, store_partial_event};
    use super::parser::{extract_note_velocity, Extracted};
    use super::OscBridge;
    use crate::state::AppState;
    use rosc::{OscMessage, OscType};
    use std::{collections::HashMap, sync::Arc};
    use tokio::sync::Mutex;

    /// The same port again leaves the listener alone: a song that is just starting
    /// would lose its first note. What was wrong before the save is over: "uložené"
    /// stood beside an old failure.
    #[tokio::test]
    async fn a_setting_saved_again_keeps_the_listener_and_ends_an_old_error() {
        let state = AppState::in_memory().await.unwrap();
        let bridge = OscBridge::default();
        let port = crate::ports::free();
        let listener = async || {
            let listener = bridge.inner.listener.lock().await;
            listener.as_ref().map(|listener| listener.handle.id())
        };
        bridge.start(true, port, state.clone()).await;
        let before = listener().await;
        bridge.inner.status.write().await.last_error = Some("Stará chyba".to_string());

        bridge.start(true, port, state).await;

        assert!(before.is_some());
        assert_eq!(listener().await, before);
        assert_eq!(bridge.status().await.last_error, None);
    }

    #[test]
    fn extract_two_arguments_returns_note_and_velocity() {
        let message = OscMessage {
            addr: "/note".to_string(),
            args: vec![OscType::Int(60), OscType::Int(90)],
        };
        match extract_note_velocity(&message) {
            Extracted::Complete(60, 90) => {}
            other => panic!("unexpected extraction result: {:?}", other),
        }
    }

    #[test]
    fn extract_three_arguments_uses_last_two_values() {
        let message = OscMessage {
            addr: "/note".to_string(),
            args: vec![OscType::Int(1), OscType::Int(62), OscType::Int(45)],
        };
        match extract_note_velocity(&message) {
            Extracted::Complete(62, 45) => {}
            other => panic!("unexpected extraction result: {:?}", other),
        }
    }

    #[test]
    fn the_first_slide_is_velocity_one() {
        assert_eq!(slide_of(0), None);
        assert_eq!(slide_of(1), Some(0));
        assert_eq!(slide_of(7), Some(6));
    }

    #[tokio::test]
    async fn split_messages_merge_into_single_event() {
        let accumulator = Arc::new(Mutex::new(HashMap::new()));

        let note_message = OscMessage {
            addr: "/Note1".to_string(),
            args: vec![OscType::Int(19)],
        };
        if let Extracted::Pending {
            channel,
            note,
            velocity,
        } = extract_note_velocity(&note_message)
        {
            assert_eq!(note, Some(19));
            assert!(velocity.is_none());
            assert!(store_partial_event(&accumulator, channel, note, velocity)
                .await
                .is_none());
        } else {
            panic!("expected pending note extraction");
        }

        let velocity_message = OscMessage {
            addr: "/Velocity1".to_string(),
            args: vec![OscType::Int(7)],
        };
        if let Extracted::Pending {
            channel,
            note,
            velocity,
        } = extract_note_velocity(&velocity_message)
        {
            assert!(note.is_none());
            assert_eq!(velocity, Some(7));
            let combined = store_partial_event(&accumulator, channel, note, velocity).await;
            assert_eq!(combined, Some((19, 7)));
        } else {
            panic!("expected pending velocity extraction");
        }
    }
}
