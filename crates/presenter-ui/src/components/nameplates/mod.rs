//! Lower-third nameplates ("menovky"): the plate LIST shared by the stream
//! editor's Menovky tab (#779, #829) and the operator's Menovky view (#871).
//!
//! [`NameplateStore`] holds one output's person-plate list, the plate on air
//! and the live song (the virtual "Pieseň" row), and owns every plate REST call:
//! list / add / edit / delete / reorder / show / hide. [`plate_list`] renders
//! it. Each page adds its own extras around the shared views: the editor its
//! Prehrať preview and „Vytvoriť scénu s menovkou“ (`stream_editor/plates.rs`),
//! the operator the no-layer hint ([`operator_view`]). There is no second copy of
//! the plate logic anywhere else.

mod drag;
mod focus;
pub mod numbering;
pub mod operator_view;
pub mod order;
pub mod plate_list;
mod row_save;
mod save_rules;
mod saving;

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::stream::nameplates::{
    AddNameplate, DeleteNameplate, ListNameplates, OrderNameplates, PlateText, Show, Shown,
};
use presenter_api::stream::Order;
use presenter_core::{
    ActiveNameplate, Nameplate, NameplateSource, StageDisplaySnapshot, StreamElementProps,
    StreamOutputDef,
};
use save_rules::Texts;
pub use saving::PlateSave;

use crate::api::call::call;
use crate::components::talk::Talk;
use crate::state::on_now::OnNow;
use crate::state::saves::Saves;

// ---- Pure helpers (host-tested) ---------------------------------------------

/// The song row's live line: "title · library", "—" while no song is live.
///
/// #871 changed one case on purpose: a song WITHOUT a library shows its title
/// alone. The editor's row before #871 printed "title · " with a dangling
/// separator there.
pub fn song_line(name: &str, library: &str) -> String {
    match (name.is_empty(), library.is_empty()) {
        (true, _) => "—".to_string(),
        (false, true) => name.to_string(),
        (false, false) => format!("{name} · {library}"),
    }
}

/// The song plate's texts from the song on the stage: the title the server
/// puts on the plate (`presenter_core::song_plate_title` — the on-stage
/// presentation's title without its setlist number, never AbleSet's name,
/// #956, #962) + the library.
pub fn song_texts(snapshot: &StageDisplaySnapshot) -> (String, String) {
    (
        presenter_core::song_plate_title(snapshot.presentation_name.as_deref()).unwrap_or_default(),
        snapshot.library_name.clone().unwrap_or_default(),
    )
}

/// True when the output has a `lower_third` element in any scene, i.e. a layer
/// a plate can show on.
pub fn def_has_lower_third(def: &StreamOutputDef) -> bool {
    def.scenes
        .iter()
        .flat_map(|s| &s.elements)
        .any(|e| matches!(e.props, StreamElementProps::LowerThird { .. }))
}

// ---- The store ---------------------------------------------------------------

/// The reorder PUTs of one store, sent one at a time (#871 review): two quick
/// moves must reach the server in order, and only the newest order matters.
#[derive(Default)]
struct OrderSync {
    /// A PUT is on its way.
    busy: bool,
    /// The newest order chosen while it was (output slug, full id set).
    next: Option<(String, Vec<i64>)>,
}

/// One output's plates, the plate on air and the live song, plus every plate
/// REST call. `Copy` (signals and stored values), so it threads into each row.
#[derive(Clone, Copy)]
pub struct NameplateStore {
    /// The output whose plates are listed: the editor's selected output (its
    /// own signal, so an output switch moves the list too), `stream` in the
    /// operator view.
    pub output_slug: RwSignal<String>,
    /// The person plates in list order (`position`, then id).
    pub plates: RwSignal<Vec<Nameplate>>,
    /// The list was read, or it was tried: until then nobody is known to be
    /// missing in it.
    pub is_listed: RwSignal<bool>,
    /// The plate on air (drives the on-air highlight).
    pub active: Memo<Option<ActiveNameplate>>,
    /// The live song title + library (the "Pieseň" row): the song the server
    /// makes the plate of, never the one of an API layout (#956).
    pub song: Memo<(String, String)>,
    /// What the page says and asks.
    talk: Talk,
    /// Bumped by every list request AND every local change of the list: a
    /// list response is applied only while its number is still the newest, so
    /// an older (or slower) response never replaces a newer state.
    list_gen: StoredValue<u64>,
    /// The serialized reorder PUTs ([`OrderSync`]).
    order_sync: StoredValue<OrderSync>,
    /// The plate saves ([`saving`]).
    saves: StoredValue<Saves<i64, Texts>>,
    /// The plate that goes on air once its texts are saved (Zobraziť on a busy
    /// one). Whatever this page shows or hides after it takes its place.
    waiting_show: StoredValue<Option<i64>>,
    /// What each row reads about its plate's saves ([`PlateSave`]).
    save_views: RwSignal<HashMap<i64, PlateSave>>,
}

impl NameplateStore {
    /// The store of `output_slug`; [`Self::reload_list`] reads its plates.
    pub fn new(output_slug: RwSignal<String>, on_now: OnNow, talk: Talk) -> Self {
        let active = Memo::new(move |_| {
            let slug = output_slug.get();
            on_now.nameplates.with(|plates| plates.get(&slug).cloned())
        });
        let song = Memo::new(move |_| {
            on_now
                .song
                .with(|stage| stage.as_ref().map(song_texts))
                .unwrap_or_default()
        });
        Self {
            output_slug,
            plates: RwSignal::new(Vec::new()),
            is_listed: RwSignal::new(false),
            active,
            song,
            talk,
            list_gen: StoredValue::new(0),
            order_sync: StoredValue::new(OrderSync::default()),
            saves: StoredValue::new(Saves::default()),
            waiting_show: StoredValue::new(None),
            save_views: RwSignal::new(HashMap::new()),
        }
    }

    /// The next list generation (see `list_gen`).
    fn next_gen(self) -> u64 {
        self.list_gen
            .try_update_value(|generation| {
                *generation += 1;
                *generation
            })
            .unwrap_or(0)
    }

    /// Whether `slug` is still the listed output: a response for an output the
    /// page has left since (an editor output switch) is dropped.
    fn is_current(self, slug: &str) -> bool {
        let current = self.output_slug.get_untracked();
        if current == slug {
            return true;
        }
        leptos::logging::log!("nameplates: dropping a response for {slug:?} (now {current:?})");
        false
    }

    /// Forget the listed output's plates at once (the editor's output switch), so the previous output's rows never show while the new
    /// output's list loads. An in-flight list response is dropped too, and so
    /// is a Zobraziť still waiting for its plate's save: shown later, it would
    /// go on air on the NEW output (#871 review).
    pub fn clear(self) {
        self.next_gen();
        self.drop_waiting_show();
        self.is_listed.set(false);
        self.plates.set(Vec::new());
    }

    /// Whether the list has this person, tracked.
    pub fn has_plate(self, id: Option<i64>) -> bool {
        self.plates
            .with(|list| list.iter().any(|plate| Some(plate.id) == id))
    }

    fn drop_waiting_show(self) {
        self.waiting_show.try_set_value(None);
    }

    /// Read the plate list (mount, after an own write, when the server says it
    /// changed). Applied only while it is the newest list
    /// request, the output is unchanged and no reorder is still being sent
    /// (that one reloads once it is done). A new order from elsewhere moves
    /// rows, so the list keeps its focus ([`focus::keep_focus`]).
    pub fn reload_list(self) {
        let slug = self.output_slug.get_untracked();
        let generation = self.next_gen();
        leptos::task::spawn_local(async move {
            let result = call(ListNameplates, slug.clone(), ()).await;
            if !self.is_current(&slug) {
                return;
            }
            if self.list_gen.try_get_value() != Some(generation) {
                leptos::logging::log!("nameplates: dropping an older plate list ({generation})");
                return;
            }
            if self
                .order_sync
                .try_with_value(|sync| sync.busy)
                .unwrap_or(false)
            {
                leptos::logging::log!(
                    "nameplates: a reorder is on its way; keeping the local order"
                );
                return;
            }
            match result {
                Ok(list) => focus::keep_focus(|| self.plates.set(list)),
                Err(e) => self.talk.bad(format!("Načítanie menoviek zlyhalo: {e}")),
            }
            self.is_listed.set(true);
        });
    }

    /// Add a person plate, then refetch the list. False when it has no name and
    /// is not added. `refused` gets the texts back when the server did not take
    /// them and the same output is still listed.
    pub fn add(
        self,
        primary: String,
        secondary: String,
        refused: impl Fn(PlateText) + 'static,
    ) -> bool {
        let Some(text) = self.text_of(primary, secondary) else {
            return false;
        };
        let slug = self.output_slug.get_untracked();
        leptos::task::spawn_local(async move {
            match call(AddNameplate, slug.clone(), text.clone()).await {
                Ok(_) => {
                    self.reload_list();
                    self.talk.good("Menovka pridaná.");
                }
                Err(e) => {
                    if self.output_slug.get_untracked() == slug {
                        refused(text);
                    }
                    self.talk.bad(format!("Pridanie zlyhalo: {e}"));
                }
            }
        });
        true
    }

    /// The trimmed texts of an add; without a name it says so.
    fn text_of(self, primary: String, secondary: String) -> Option<PlateText> {
        let primary_text = primary.trim().to_string();
        if primary_text.is_empty() {
            self.talk.bad("Meno nesmie byť prázdne.");
            return None;
        }
        Some(PlateText {
            primary_text,
            secondary_text: secondary.trim().to_string(),
        })
    }

    /// Ask, delete the plate and read the list again.
    pub fn delete(self, id: i64) {
        let name = self.plates.with_untracked(|list| {
            let plate = list.iter().find(|plate| plate.id == id);
            plate.map(|plate| plate.primary_text.clone())
        });
        let question = format!("Zmazať menovku „{}“?", name.unwrap_or_default());
        let is_on = self.active.with_untracked(|active| {
            let on = active.as_ref();
            on.is_some_and(|on| on.nameplate_id == Some(id) && on.source == NameplateSource::Person)
        });
        let effect = match is_on {
            true => "Je na streame a zostane tam, kým ju nezložíš.",
            false => "",
        };
        self.talk.ask_with(question, effect, "Zmazať", move || {
            leptos::task::spawn_local(async move {
                match call(DeleteNameplate, id, ()).await {
                    Ok(()) => {
                        self.reload_list();
                        self.talk.good("Menovka zmazaná.");
                    }
                    Err(e) => self.talk.bad(format!("Zmazanie zlyhalo: {e}")),
                }
            });
        });
    }

    /// The plate ids in the order the page shows now (local moves included).
    fn ids_now(self) -> Vec<i64> {
        self.plates
            .with_untracked(|list| list.iter().map(|p| p.id).collect())
    }

    /// Move a plate one step up or down (a new Stream Deck button, #870).
    pub fn move_plate(self, id: i64, up: bool) {
        if let Some(ids) = order::reorder_one_step(&self.ids_now(), &id, up) {
            self.reorder(ids);
        }
    }

    /// Drop a dragged plate into `slot` (an [`order::drop_slot`] value).
    pub fn drop_at(self, id: i64, slot: usize) {
        if let Some(ids) = order::reorder_to_slot(&self.ids_now(), &id, slot) {
            self.reorder(ids);
        }
    }

    /// Apply a new order: shown at once (the numbers move, and the next move
    /// builds on it), then sent as the full id set. The moved rows keep the
    /// focus (the drag handle under ↑ / ↓, a half-typed field).
    fn reorder(self, ids: Vec<i64>) {
        self.next_gen();
        focus::keep_focus(|| {
            self.plates
                .update(|list| order::apply_order(list, &ids, |plate| plate.id))
        });
        self.send_order(self.output_slug.get_untracked(), ids);
    }

    /// PUT an order. While a PUT is on its way the newest order waits and goes
    /// next (older waiting ones are replaced), so the server ends on the order
    /// the operator chose last; the list is reloaded once nothing is pending.
    fn send_order(self, slug: String, ids: Vec<i64>) {
        let queued = self
            .order_sync
            .try_update_value(|sync| {
                if sync.busy {
                    sync.next = Some((slug.clone(), ids.clone()));
                    true
                } else {
                    sync.busy = true;
                    false
                }
            })
            .unwrap_or(true);
        if queued {
            return;
        }
        leptos::task::spawn_local(async move {
            let mut job = Some((slug, ids));
            while let Some((slug, ids)) = job {
                if let Err(e) = call(OrderNameplates, slug, Order { ids }).await {
                    self.talk.bad(format!("Zmena poradia zlyhala: {e}"));
                }
                job = self
                    .order_sync
                    .try_update_value(|sync| {
                        let next = sync.next.take();
                        sync.busy = next.is_some();
                        next
                    })
                    .flatten();
            }
            self.reload_list();
        });
    }

    /// Show a person plate on the REAL output.
    pub fn show_person(self, id: i64) {
        self.set_active(Shown::person(id));
    }

    /// Show the virtual song plate on the REAL output.
    pub fn show_song(self) {
        self.set_active(Shown::SONG);
    }

    /// Hide whatever plate is on air.
    pub fn hide(self) {
        self.set_active(Shown::NOTHING);
    }

    fn set_active(self, shown: Shown) {
        self.drop_waiting_show();
        let slug = self.output_slug.get_untracked();
        leptos::task::spawn_local(async move {
            if let Err(e) = call(Show, slug, shown).await {
                self.talk.bad(format!("Menovku sa nepodarilo prepnúť: {e}"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{SceneKind, StreamElementDef, StreamSceneDef};

    #[test]
    fn the_song_line_shows_title_and_library() {
        assert_eq!(
            song_line("Ako Ťa mám rád", "Kapela XY"),
            "Ako Ťa mám rád · Kapela XY"
        );
        assert_eq!(song_line("", "Kapela XY"), "—");
        assert_eq!(song_line("", ""), "—");
    }

    #[test]
    fn a_song_without_a_library_shows_its_title_alone_with_no_dangling_separator() {
        assert_eq!(song_line("Ako Ťa mám rád", ""), "Ako Ťa mám rád");
        assert!(!song_line("Ako Ťa mám rád", "").contains('·'));
    }

    /// A camera-crew snapshot with Presenter's title and AbleSet's name.
    fn song_snapshot(presentation: Option<&str>, song: Option<&str>) -> StageDisplaySnapshot {
        let now = chrono::Utc::now();
        let layout = presenter_core::StageDisplayLayout {
            code: "camera-crew".to_string(),
            name: "Camera crew".to_string(),
            description: String::new(),
        };
        let timers = presenter_core::timer::TimersOverview::demo(now);
        StageDisplaySnapshot {
            presentation_name: presentation.map(str::to_string),
            library_name: Some("NEW LEVEL".to_string()),
            song_name: song.map(str::to_string),
            ..StageDisplaySnapshot::empty(layout, now, timers)
        }
    }

    /// #956: the "Pieseň" row and its Prehrať preview show what the song plate
    /// shows — Presenter's title with diacritics, no setlist number; never
    /// AbleSet's name (#962).
    #[test]
    fn the_song_row_shows_the_presenter_title_without_the_setlist_number() {
        assert_eq!(
            song_texts(&song_snapshot(Some("040 Žalm 8"), Some("040 Zalm 8"))),
            ("Žalm 8".to_string(), "NEW LEVEL".to_string())
        );
        // #962: AbleSet's name is never the plate text.
        assert_eq!(
            song_texts(&song_snapshot(None, Some("038 Dom zazrakov"))).0,
            ""
        );
        assert_eq!(song_texts(&song_snapshot(None, None)).0, "");
    }

    /// Element props from their wire JSON (the shape the REST API takes).
    fn props(json: serde_json::Value) -> StreamElementProps {
        serde_json::from_value(json).unwrap_or_else(|e| panic!("element props: {e}"))
    }

    fn text_style() -> serde_json::Value {
        serde_json::json!({
            "fontFamily": "Arial", "sizePct": 5.0, "color": "#ffffff",
            "weight": 700, "align": "left", "lineHeight": 1.2
        })
    }

    fn frame() -> serde_json::Value {
        serde_json::json!({ "xPct": 6.0, "yPct": 74.0, "wPct": 46.0, "hPct": 14.0 })
    }

    fn color() -> StreamElementProps {
        props(serde_json::json!({
            "kind": "color", "color": "#000000", "opacity": 1.0, "frame": frame()
        }))
    }

    fn lower_third() -> StreamElementProps {
        props(serde_json::json!({
            "kind": "lower_third", "frame": frame(), "bar_color": "#0f172a",
            "bar_opacity": 0.85, "accent_color": "#38bdf8", "accent_width_pct": 2.5,
            "primary_style": text_style(), "secondary_style": text_style(),
            "padding_pct": 3.0, "animation": "slide_left", "in_ms": 200, "out_ms": 150,
            "auto_hide_s": 0
        }))
    }

    fn def_with(elements: Vec<StreamElementProps>) -> StreamOutputDef {
        let elements = elements
            .into_iter()
            .enumerate()
            .map(|(i, props)| StreamElementDef {
                id: i as i64 + 1,
                z_order: i as i32,
                props,
            })
            .collect();
        StreamOutputDef {
            id: 1,
            slug: "stream".to_string(),
            name: "Stream".to_string(),
            default_transition_ms: 300,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: None,
            config_revision: 1,
            scenes: vec![StreamSceneDef {
                id: 1,
                name: "Menovky".to_string(),
                kind: SceneKind::Overlay,
                position: 0,
                is_active: true,
                transition_ms: None,
                elements,
                shared_from: None,
                forked_from_scene_id: None,
                shared_with: Vec::new(),
            }],
            preset_id: None,
        }
    }

    #[test]
    fn a_lower_third_in_any_scene_is_a_nameplate_layer() {
        assert!(def_has_lower_third(&def_with(vec![color(), lower_third()])));
        assert!(!def_has_lower_third(&def_with(vec![color()])));
        assert!(!def_has_lower_third(&def_with(Vec::new())));
    }
}
