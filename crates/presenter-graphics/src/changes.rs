//! One change of the graphics after another.

use std::future::Future;
use std::sync::Arc;

use presenter_core::{LiveEvent, StreamShowState, Tell};
use presenter_kit::to_the_end;
use presenter_persistence::StreamOutputNow;
use tokio::sync::{watch, Mutex};

/// A change is stored and the open pages are told of it before the next one
/// begins. So what they were told last is what the database has.
#[derive(Clone)]
pub(crate) struct Changes {
    turn: Arc<Mutex<()>>,
    tell: Tell,
    /// Rises when scenes or elements are others.
    scenes: Arc<watch::Sender<u64>>,
}

impl Changes {
    pub(crate) fn new(tell: Tell) -> Self {
        Self {
            turn: Arc::default(),
            tell,
            scenes: Arc::new(watch::channel(0).0),
        }
    }

    /// Another number after every change of scenes or elements.
    pub(crate) fn follow(&self) -> watch::Receiver<u64> {
        self.scenes.subscribe()
    }

    /// `change` gives its answer and what the pages are to be told. It is done to
    /// its end and told also when the page that asked for it has left meanwhile.
    pub(crate) async fn make<T: Send + 'static>(
        &self,
        change: impl Future<Output = anyhow::Result<(T, Vec<LiveEvent>)>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let changes = self.clone();
        to_the_end(async move {
            let _turn = changes.turn.lock().await;
            let (answer, events) = change.await?;
            for event in events {
                changes.tell(event);
            }
            Ok(answer)
        })
        .await
    }

    fn tell(&self, event: LiveEvent) {
        if matches!(event, LiveEvent::StreamConfigChanged { .. }) {
            self.scenes.send_modify(|number| *number += 1);
        }
        (self.tell)(event);
    }

    /// Of an output, its scenes or their elements: its pages read them again.
    pub(crate) async fn of_scenes<T: Send + 'static>(
        &self,
        store: impl Future<Output = anyhow::Result<(T, StreamOutputNow)>> + Send + 'static,
    ) -> anyhow::Result<T> {
        self.make(async move {
            let (answer, now) = store.await?;
            Ok((answer, vec![scenes_changed(&now)]))
        })
        .await
    }

    #[cfg(test)]
    pub(crate) async fn hold(&self) -> tokio::sync::OwnedMutexGuard<()> {
        Arc::clone(&self.turn).lock_owned().await
    }
}

/// The pages of this output read its scenes again.
pub(crate) fn scenes_changed(now: &StreamOutputNow) -> LiveEvent {
    LiveEvent::StreamConfigChanged {
        output: now.slug.clone(),
        config_revision: now.shown.config_revision,
    }
}

/// The pages of this output show these of its scenes.
pub(crate) fn on_air(slug: &str, shown: &StreamShowState) -> LiveEvent {
    LiveEvent::StreamState {
        output: slug.to_string(),
        active_scene_id: shown.active_scene_id,
        active_overlay_ids: shown.active_overlay_ids.clone(),
        config_revision: shown.config_revision,
    }
}
