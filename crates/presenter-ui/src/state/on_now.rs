//! What is on now: the one place a page takes it from. Only the page's line to
//! the server writes here. A new line is told everything that is on before
//! anything that changes, so there is nothing to ask for and no question which
//! of two answers is the newer one.

use std::collections::HashMap;
use std::ops::Deref;

use leptos::prelude::*;
use presenter_core::listen::ai_tips::TranscriptionDemand;
use presenter_core::listen::detect::suggestions::SuggestionDto;
use presenter_core::{
    ActiveNameplate, BibleBroadcast, BibleSlideOutput, LiveEvent, StageClientSnapshot,
    StageDisplaySnapshot, StageTextMode, TimersOverview,
};

/// The layout of the camera crew's page. It always shows the song on the stage,
/// whatever layout the displays have, and no display can be switched to it.
pub const CAMERA_CREW: &str = "camera-crew";

/// A value everybody may read and only [`OnNow::take`] writes.
pub struct Told<T: 'static> {
    value: ReadSignal<T>,
    tell: WriteSignal<T>,
}

impl<T: Send + Sync + Default> Told<T> {
    fn new() -> Self {
        let (value, tell) = signal(T::default());
        Self { value, tell }
    }
}

impl<T> Clone for Told<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Told<T> {}

impl<T> Deref for Told<T> {
    type Target = ReadSignal<T>;

    fn deref(&self) -> &ReadSignal<T> {
        &self.value
    }
}

/// The timers and when they were told, so that a page can count on between two
/// messages without knowing the server's clock.
#[derive(Debug, Clone, PartialEq)]
pub struct TimersReceipt {
    pub overview: TimersOverview,
    pub received_at_ms: f64,
}

/// What one output of the stream shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamShown {
    pub active_scene_id: Option<i64>,
    pub active_overlay_ids: Vec<i64>,
    /// Goes up with every change of how the output looks.
    pub config_revision: u64,
}

#[derive(Clone, Copy)]
pub struct OnNow {
    /// The layout of the displays.
    pub layout: Told<String>,
    /// What the displays show in that layout.
    pub stage: Told<Option<StageDisplaySnapshot>>,
    /// The song on the stage, whatever layout the displays have: `api` shows
    /// another program's texts.
    pub song: Told<Option<StageDisplaySnapshot>>,
    /// The text that was sent last, the song's or another program's.
    pub lyrics: Told<Option<StageDisplaySnapshot>>,
    pub text_mode: Told<StageTextMode>,
    pub timers: Told<Option<TimersReceipt>>,
    /// The verse on the wall, as the wall shows it.
    pub verse: Told<Option<BibleSlideOutput>>,
    /// The same verse as a passage of the Bible.
    pub passage: Told<Option<BibleBroadcast>>,
    /// The service is being broadcast.
    pub broadcast_live: Told<bool>,
    /// Every display the server knows.
    pub displays: Told<Vec<StageClientSnapshot>>,
    /// Verses heard from the microphones, the newest first.
    pub suggestions: Told<Vec<SuggestionDto>>,
    /// Who needs the transcript.
    pub transcript_for: Told<TranscriptionDemand>,
    /// By the name of the output.
    pub outputs: Told<HashMap<String, StreamShown>>,
    /// The nameplate on air, by the name of the output.
    pub nameplates: Told<HashMap<String, ActiveNameplate>>,
}

impl Default for OnNow {
    fn default() -> Self {
        Self::new()
    }
}

impl OnNow {
    pub fn new() -> Self {
        Self {
            layout: Told::new(),
            stage: Told::new(),
            song: Told::new(),
            lyrics: Told::new(),
            text_mode: Told::new(),
            timers: Told::new(),
            verse: Told::new(),
            passage: Told::new(),
            broadcast_live: Told::new(),
            displays: Told::new(),
            suggestions: Told::new(),
            transcript_for: Told::new(),
            outputs: Told::new(),
            nameplates: Told::new(),
        }
    }

    /// The timers now; the server tells them every second.
    pub fn timers_overview(&self) -> Option<TimersOverview> {
        let told = self.timers.get();
        told.map(|told| told.overview)
    }

    /// Take over what the server says. What is not a state of the service (a
    /// list that changed, the pulse) is the page's own thing.
    pub fn take(&self, event: &LiveEvent) {
        match event {
            LiveEvent::StageLayout { code } => self.layout.tell.set(code.clone()),
            LiveEvent::Stage { snapshot } => {
                let whose = match snapshot.layout.code.as_str() {
                    CAMERA_CREW => self.song,
                    _ => self.stage,
                };
                whose.tell.set(Some(snapshot.clone()));
                self.lyrics.tell.set(Some(snapshot.clone()));
            }
            LiveEvent::StageTextMode { mode } => self.text_mode.tell.set(*mode),
            LiveEvent::Timers { overview } => self.timers.tell.set(Some(TimersReceipt {
                overview: overview.clone(),
                received_at_ms: js_sys::Date::now(),
            })),
            LiveEvent::Bible { broadcast } => self.passage.tell.set(Some(broadcast.clone())),
            LiveEvent::BibleSlide { output } => self.verse.tell.set(Some(output.clone())),
            LiveEvent::BibleCleared => {
                self.passage.tell.set(None);
                self.verse.tell.set(None);
            }
            LiveEvent::BroadcastLive { enabled } => self.broadcast_live.tell.set(*enabled),
            LiveEvent::StageConnections { items } => self.displays.tell.set(items.clone()),
            LiveEvent::StageConnection { snapshot } => self
                .displays
                .tell
                .update(|displays| put_display(displays, snapshot)),
            LiveEvent::BibleSuggestions { items } => self.suggestions.tell.set(items.clone()),
            LiveEvent::TranscriptionDemand { demand } => {
                self.transcript_for.tell.set(demand.clone());
            }
            LiveEvent::StreamState {
                output,
                active_scene_id,
                active_overlay_ids,
                config_revision,
            } => {
                let shown = StreamShown {
                    active_scene_id: *active_scene_id,
                    active_overlay_ids: active_overlay_ids.clone(),
                    config_revision: *config_revision,
                };
                self.outputs.tell.update(|outputs| {
                    outputs.insert(output.clone(), shown);
                });
            }
            LiveEvent::StreamConfigChanged {
                output,
                config_revision,
            } => self.outputs.tell.update(|outputs| {
                if let Some(shown) = outputs.get_mut(output) {
                    shown.config_revision = *config_revision;
                }
            }),
            LiveEvent::StreamNameplate { output, active } => {
                self.nameplates
                    .tell
                    .update(|plates| put_plate(plates, output, active.as_ref()));
            }
            _ => {}
        }
    }
}

/// A display told alone: a new one, or a change of one that is known.
fn put_display(displays: &mut Vec<StageClientSnapshot>, told: &StageClientSnapshot) {
    match displays.iter_mut().find(|display| display.id == told.id) {
        Some(known) => *known = told.clone(),
        None => displays.push(told.clone()),
    }
}

fn put_plate(
    plates: &mut HashMap<String, ActiveNameplate>,
    output: &str,
    active: Option<&ActiveNameplate>,
) {
    match active {
        Some(plate) => plates.insert(output.to_string(), plate.clone()),
        None => plates.remove(output),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A picture in the layout `code`, of the song `name`.
    fn picture(code: &str, name: &str) -> StageDisplaySnapshot {
        let now = chrono::Utc::now();
        let layout = presenter_core::StageDisplayLayout {
            code: code.to_string(),
            name: code.to_string(),
            description: String::new(),
        };
        let timers = TimersOverview::demo(now);
        StageDisplaySnapshot {
            presentation_name: Some(name.to_string()),
            ..StageDisplaySnapshot::empty(layout, now, timers)
        }
    }

    fn name_in(told: Told<Option<StageDisplaySnapshot>>) -> Option<String> {
        told.with_untracked(|picture| picture.as_ref()?.presentation_name.clone())
    }

    /// An event as the server sends it.
    fn event(json: serde_json::Value) -> LiveEvent {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn the_song_is_never_the_text_of_another_program() {
        let on_now = OnNow::new();
        for (code, name) in [(CAMERA_CREW, "Pieseň"), ("api", "Iný program")] {
            on_now.take(&LiveEvent::Stage {
                snapshot: picture(code, name),
            });
        }
        assert_eq!(name_in(on_now.song).as_deref(), Some("Pieseň"));
        assert_eq!(name_in(on_now.stage).as_deref(), Some("Iný program"));
        assert_eq!(name_in(on_now.lyrics).as_deref(), Some("Iný program"));
    }

    #[test]
    fn a_cleared_verse_is_gone_in_both_its_forms() {
        let on_now = OnNow::new();
        let output = BibleSlideOutput::new("Text", "Miesto 1:1", "", "", chrono::Utc::now());
        on_now.take(&LiveEvent::BibleSlide { output });
        assert!(on_now.verse.with_untracked(Option::is_some));
        on_now.take(&LiveEvent::BibleCleared);
        assert!(on_now.verse.with_untracked(Option::is_none));
        assert!(on_now.passage.with_untracked(Option::is_none));
    }

    #[test]
    fn a_new_look_of_an_output_keeps_what_the_output_shows() {
        let on_now = OnNow::new();
        let look = |revision| LiveEvent::StreamConfigChanged {
            output: "stream".to_string(),
            config_revision: revision,
        };
        on_now.take(&look(4));
        assert!(
            on_now.outputs.with_untracked(HashMap::is_empty),
            "nothing is known of the output yet"
        );
        on_now.take(&LiveEvent::StreamState {
            output: "stream".to_string(),
            active_scene_id: Some(1),
            active_overlay_ids: vec![2],
            config_revision: 4,
        });
        on_now.take(&look(5));
        let shown = on_now
            .outputs
            .with_untracked(|outputs| outputs.get("stream").cloned());
        assert_eq!(
            shown,
            Some(StreamShown {
                active_scene_id: Some(1),
                active_overlay_ids: vec![2],
                config_revision: 5,
            })
        );
    }

    #[test]
    fn a_nameplate_belongs_to_its_output() {
        let on_now = OnNow::new();
        let plate = |output: &str, active: serde_json::Value| {
            event(json!({ "type": "stream_nameplate", "output": output, "active": active }))
        };
        let peter = json!({ "source": "person", "nameplateId": 1, "primary": "Peter",
                            "secondary": "", "seq": 1 });
        on_now.take(&plate("stream", peter.clone()));
        on_now.take(&plate("wall", peter));
        on_now.take(&plate("stream", json!(null)));
        let outputs: Vec<String> = on_now
            .nameplates
            .with_untracked(|plates| plates.keys().cloned().collect());
        assert_eq!(outputs, ["wall"]);
    }

    #[test]
    fn a_display_told_alone_joins_the_others_or_replaces_itself() {
        let display = |id: u128, layout: &str| StageClientSnapshot {
            id: uuid::Uuid::from_u128(id),
            layout_code: layout.to_string(),
            last_heartbeat: chrono::Utc::now(),
            latency_ms: None,
            status: presenter_core::StageClientStatus::Connected,
            user_agent: None,
            ndi_video: None,
            last_diag_at: None,
        };
        let mut displays = vec![display(1, "worship-snv")];
        put_display(&mut displays, &display(2, "timer"));
        put_display(&mut displays, &display(1, "timer"));
        let seen: Vec<(u128, &str)> = displays
            .iter()
            .map(|display| (display.id.as_u128(), display.layout_code.as_str()))
            .collect();
        assert_eq!(seen, [(1, "timer"), (2, "timer")]);
    }
}
