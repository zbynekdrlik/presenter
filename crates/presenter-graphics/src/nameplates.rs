//! The names of guests at the bottom of the picture (#779): the list of an
//! output, and the one on air.
//!
//! What is on air is only in memory: a start of the server must not bring a name
//! back in front of the people. Whoever puts a name on need not take it off: the
//! server does it after the longest time that a `LowerThird` of the output has
//! (0 = it stays). A name that hides itself takes away only itself, never the one
//! that came after it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use presenter_api::stream::nameplates::PlateText;
use presenter_core::{
    song_plate_title, ActiveNameplate, LiveEvent, Nameplate, NameplateSource, StreamElementProps,
};
use presenter_kit::{Refusal, Why};
use presenter_persistence::Repository;
use presenter_program::Program;

use crate::changes::Changes;

/// Which name is to go on air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plate {
    Person(i64),
    /// Of the song that is on the stage.
    Song,
}

impl Plate {
    fn is(self, shown: &ActiveNameplate) -> bool {
        match self {
            Self::Person(id) => shown.nameplate_id == Some(id),
            Self::Song => shown.source == NameplateSource::Song,
        }
    }
}

#[derive(Clone)]
pub struct Nameplates {
    repository: Repository,
    program: Program,
    changes: Changes,
    slots: Arc<Mutex<HashMap<String, Slot>>>,
}

/// Of one output.
#[derive(Default)]
struct Slot {
    active: Option<ActiveNameplate>,
    /// It stays after the name is hidden (#970).
    last: Option<ActiveNameplate>,
    /// Another number for every name that goes on.
    next_seq: u64,
}

/// The pages of this output show this name, or none.
pub(crate) fn told(slug: &str, active: Option<ActiveNameplate>) -> LiveEvent {
    LiveEvent::StreamNameplate {
        output: slug.to_string(),
        active,
    }
}

fn person(plate: Nameplate) -> ActiveNameplate {
    ActiveNameplate {
        source: NameplateSource::Person,
        nameplate_id: Some(plate.id),
        primary: plate.primary_text,
        secondary: plate.secondary_text,
        seq: 0,
    }
}

impl Nameplates {
    pub(crate) fn new(repository: Repository, program: Program, changes: Changes) -> Self {
        Self {
            repository,
            program,
            changes,
            slots: Arc::default(),
        }
    }

    pub async fn list(&self, slug: &str) -> anyhow::Result<Vec<Nameplate>> {
        self.repository.list_stream_nameplates(slug).await
    }

    pub async fn add(&self, slug: &str, text: PlateText) -> anyhow::Result<Nameplate> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let store = async move {
            let (primary, secondary) = (&text.primary_text, &text.secondary_text);
            let made = repository.create_stream_nameplate(&slug, primary, secondary);
            Ok((made.await?, slug))
        };
        self.list_is_another(store).await
    }

    pub async fn edit(&self, plate: i64, text: PlateText) -> anyhow::Result<Nameplate> {
        let repository = self.repository.clone();
        let store = async move {
            let (primary, secondary) = (&text.primary_text, &text.secondary_text);
            let edited = repository.update_stream_nameplate(plate, primary, secondary);
            edited.await
        };
        self.list_is_another(store).await
    }

    pub async fn delete(&self, plate: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        let store = async move { Ok(((), repository.delete_stream_nameplate(plate).await?)) };
        self.list_is_another(store).await
    }

    pub async fn order(&self, slug: &str, ids: Vec<i64>) -> anyhow::Result<()> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let store = async move {
            repository.set_nameplate_order(&slug, ids).await?;
            Ok(((), slug))
        };
        self.list_is_another(store).await
    }

    /// `store` says also of which output the list is.
    async fn list_is_another<T: Send + 'static>(
        &self,
        store: impl std::future::Future<Output = anyhow::Result<(T, String)>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let change = async move {
            let (answer, output) = store.await?;
            let changed = LiveEvent::StreamNameplatesChanged { output };
            Ok((answer, vec![changed]))
        };
        self.changes.make(change).await
    }

    /// The name on air, `None` = none.
    #[must_use]
    pub fn on_air(&self, slug: &str) -> Option<ActiveNameplate> {
        self.slots().get(slug)?.active.clone()
    }

    pub async fn show(&self, slug: &str, plate: Plate) -> anyhow::Result<ActiveNameplate> {
        let (plates, slug) = (self.clone(), slug.to_string());
        let change = async move {
            let shown = plates.put_on(&slug, plate).await?;
            Ok((shown.clone(), vec![told(&slug, Some(shown))]))
        };
        self.changes.make(change).await
    }

    pub async fn hide(&self, slug: &str) -> anyhow::Result<()> {
        let (plates, slug) = (self.clone(), slug.to_string());
        let change = async move {
            plates.take_off(&slug);
            Ok(((), vec![told(&slug, None)]))
        };
        self.changes.make(change).await
    }

    /// Hide this name when it is the one on air, show it otherwise. The answer is
    /// what is on now.
    pub async fn toggle(
        &self,
        slug: &str,
        plate: Plate,
    ) -> anyhow::Result<Option<ActiveNameplate>> {
        let (plates, slug) = (self.clone(), slug.to_string());
        let change = async move {
            let shown = if plates.on_air(&slug).is_some_and(|shown| plate.is(&shown)) {
                plates.take_off(&slug);
                None
            } else {
                Some(plates.put_on(&slug, plate).await?)
            };
            Ok((shown.clone(), vec![told(&slug, shown)]))
        };
        self.changes.make(change).await
    }

    /// What the editor draws while no name is on air (#970): the last one that was
    /// on, else that of the song on the stage, else the first of the list.
    pub async fn sample(&self, slug: &str) -> anyhow::Result<Option<ActiveNameplate>> {
        let last = self.slots().get(slug).and_then(|slot| slot.last.clone());
        if let Some(sample) = last.or_else(|| self.song()) {
            return Ok(Some(sample));
        }
        let plates = self.list(slug).await?;
        Ok(plates.into_iter().next().map(person))
    }

    /// The output is gone. The number of its next name stays: a name that hides
    /// itself later must not take one off an output made again under this name.
    pub(crate) fn forget(&self, slug: &str) -> Option<LiveEvent> {
        let mut slots = self.slots();
        let slot = slots.get_mut(slug)?;
        slot.last = None;
        slot.active.take().map(|_| told(slug, None))
    }

    /// Only within a change: the pages are to be told of it.
    async fn put_on(&self, slug: &str, plate: Plate) -> anyhow::Result<ActiveNameplate> {
        let mut shown = match plate {
            Plate::Person(id) => person(self.repository.get_stream_nameplate(id).await?),
            Plate::Song => self.song().ok_or_else(|| {
                let words = "žiadna pieseň nie je práve aktívna — najprv spusti pieseň";
                Refusal::new(Why::Off, words)
            })?,
        };
        {
            let mut slots = self.slots();
            let slot = slots.entry(slug.to_string()).or_default();
            shown.seq = slot.next_seq;
            slot.next_seq += 1;
            slot.last = Some(shown.clone());
            slot.active = Some(shown.clone());
        }
        // Begun here, so that nobody who leaves can take it along.
        tokio::spawn(self.clone().hide_later(slug.to_string(), shown.seq));
        Ok(shown)
    }

    fn take_off(&self, slug: &str) {
        if let Some(slot) = self.slots().get_mut(slug) {
            slot.active = None;
        }
    }

    /// The song on the stage by its title without the number of the setlist
    /// (#956), and its library.
    fn song(&self) -> Option<ActiveNameplate> {
        let song = self.program.shown().song;
        Some(ActiveNameplate {
            source: NameplateSource::Song,
            nameplate_id: None,
            primary: song_plate_title(song.presentation_name.as_deref())?,
            secondary: song.library_name.clone().unwrap_or_default(),
            seq: 0,
        })
    }

    async fn hide_later(self, slug: String, seq: u64) {
        let seconds = self.seconds_on_air(&slug).await;
        if seconds == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_secs(seconds.into())).await;
        if let Err(err) = self.hide_if_still(slug, seq).await {
            tracing::error!(%err, "a name did not hide itself");
        }
    }

    pub(crate) async fn hide_if_still(&self, slug: String, seq: u64) -> anyhow::Result<()> {
        let plates = self.clone();
        let change = async move {
            if plates.on_air(&slug).is_none_or(|shown| shown.seq != seq) {
                return Ok(((), Vec::new()));
            }
            plates.take_off(&slug);
            Ok(((), vec![told(&slug, None)]))
        };
        self.changes.make(change).await
    }

    /// The longest time that an element of the output has for it. When it cannot
    /// be read, the name stays until somebody hides it.
    async fn seconds_on_air(&self, slug: &str) -> u32 {
        let output = match self.repository.load_output_def(slug).await {
            Ok(output) => output,
            Err(err) => {
                tracing::warn!(%err, slug, "how long a name stays on air could not be read");
                return 0;
            }
        };
        let elements = output.scenes.iter().flat_map(|scene| &scene.elements);
        let times = elements.filter_map(|element| match element.props {
            StreamElementProps::LowerThird { auto_hide_s, .. } => Some(auto_hide_s),
            _ => None,
        });
        times.max().unwrap_or(0)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
