//! The Bible places the GUEST named (#1042, mockup v1 @47aeea92): the list
//! in the side column, newest on top, the last [`PLACES_IN_VIEW`] in full and
//! older ones dimmed below. Each place shows the translation the guest named
//! (or "preklad nepovedal"), how long ago, what was heard, and "Čítať" — which
//! opens HIS reader (`reader.rs`) in the side column. The place he read last
//! is teal and reads "Späť" (back to the verse where he left).
//!
//! Data: `LiveEvent::InterpreterPlaces` (the full list) through the page's
//! passive socket, and `GET /interpreter/places` on load and after every
//! (re)connect (`FetchGuard`: only the newest read lands, a live list
//! overtakes it). Never the wall: what the operator shows is not here.

use crate::api::call::call;
use crate::state::interpreter::FetchGuard;
use crate::state::interpreter_places::{
    heard_ago, named_translation, newest_key, Reading, PLACES_IN_VIEW,
};
use gloo_timers::callback::Interval;
use leptos::prelude::*;
use presenter_api::interpreter::ListPlaces;
use presenter_core::listen::places::PlaceDto;

const TICK_MS: u32 = 10_000;
/// The newest place keeps its yellow edge this long.
const NEW_MS: f64 = 60_000.0;

/// Keep `clock` at the client time (ms), refreshed every 10 s while the
/// calling component lives (the interval is cancelled on its cleanup).
pub(super) fn run_clock(clock: RwSignal<f64>) {
    let tick = Interval::new(TICK_MS, move || {
        let _ = clock.try_set(js_sys::Date::now());
    });
    let tick = StoredValue::new_local(Some(tick));
    on_cleanup(move || {
        if let Some(tick) = tick.try_update_value(Option::take).flatten() {
            tick.cancel();
        }
    });
}

/// Client state of the places and of what he reads. `Copy` (signals only).
#[derive(Clone, Copy)]
pub struct PlacesModel {
    pub(super) items: RwSignal<Vec<PlaceDto>>,
    guard: StoredValue<FetchGuard>,
    /// What he reads (kept after he goes back to the list, for "Späť").
    pub(super) reading: RwSignal<Option<Reading>>,
    /// The reader is open in the side column.
    pub(super) open: RwSignal<bool>,
    /// The newest place when the reader was opened: a newer one is a banner.
    pub(super) seen: RwSignal<Option<(u64, i64)>>,
    pub(super) now_ms: RwSignal<f64>,
}

impl PlacesModel {
    pub fn new() -> Self {
        Self {
            items: RwSignal::new(Vec::new()),
            guard: StoredValue::new(FetchGuard::default()),
            reading: RwSignal::new(None),
            open: RwSignal::new(false),
            seen: RwSignal::new(None),
            now_ms: RwSignal::new(js_sys::Date::now()),
        }
    }

    /// A live `InterpreterPlaces` list: newer than any read in flight.
    pub fn apply_live(self, items: Vec<PlaceDto>) {
        self.guard.update_value(FetchGuard::note_newer);
        self.now_ms.set(js_sys::Date::now());
        self.items.set(items);
    }

    /// On load and after every (re)connect.
    pub fn resync(self) {
        let ticket = self
            .guard
            .try_update_value(FetchGuard::begin)
            .unwrap_or_default();
        leptos::task::spawn_local(async move {
            match call(ListPlaces, (), ()).await {
                Ok(items) => {
                    if self.guard.with_value(|guard| guard.accepts(ticket)) {
                        let _ = self.items.try_set(items);
                    }
                }
                Err(err) => leptos::logging::log!("interpreter: places read failed: {err}"),
            }
        });
    }

    /// The reader is open (the side column shows it).
    pub fn reading_open(self) -> ReadSignal<bool> {
        self.open.read_only()
    }

    /// The places, newest first (the TV).
    pub fn items(self) -> ReadSignal<Vec<PlaceDto>> {
        self.items.read_only()
    }

    /// "Čítať" / "Späť" / the banner's "Otvoriť": the reader opens on it —
    /// the place he read last where he left it, any other at its verse.
    pub(super) fn open_place(self, place: &PlaceDto) {
        let reading = self.reading.with_untracked(|held| match held {
            Some(held) if held.place_id == place.id => held.resume(),
            _ => Reading::open(place),
        });
        self.reading.set(Some(reading));
        self.seen
            .set(self.items.with_untracked(|items| newest_key(items)));
        self.open.set(true);
    }

    /// "‹ Miesta": back to the list; `left_at` = the verse at the top.
    pub(super) fn close(self, left_at: Option<u16>) {
        self.reading.update(|held| {
            if let Some(held) = held {
                held.left_at = left_at;
            }
        });
        self.open.set(false);
    }
}

impl Default for PlacesModel {
    fn default() -> Self {
        Self::new()
    }
}

/// The list of places; renders only once there is a place (spec §8.1).
/// Keyed by the place's content: a row is rebuilt only when what it shows
/// changed, never on the 10 s clock (a tap across a rebuild would be lost).
#[component]
pub fn PlacesList(model: PlacesModel) -> impl IntoView {
    run_clock(model.now_ms);
    view! {
        <Show when=move || model.items.with(|items| !items.is_empty())>
            <section class="interpreter-places" data-role="interpreter-places">
                <header class="interpreter-places__head">
                    <h2 class="interpreter-places__title">"Miesta od hosťa"</h2>
                    <small class="interpreter-places__hint">"najnovšie hore"</small>
                </header>
                <ol class="interpreter-places__list" data-role="interpreter-places-list">
                    <For each=move || model.items.get() key=row_key let:place>
                        <PlaceRow model=model place=place />
                    </For>
                </ol>
            </section>
        </Show>
    }
}

/// What a row shows (its position, the clock and the reading are reactive
/// inside it).
type RowKey = (u64, String, Option<String>, String, bool, bool, i64);

fn row_key(place: &PlaceDto) -> RowKey {
    (
        place.id,
        place.label.clone(),
        place.translation.clone(),
        place.heard.clone(),
        place.numbering_may_differ,
        place.open,
        place.heard_at.timestamp_millis(),
    )
}

fn row_state(index: usize, place: &PlaceDto, now: f64, reading: Option<&Reading>) -> &'static str {
    if reading.is_some_and(|r| r.place_id == place.id) {
        "reading"
    } else if index == 0 && now - (place.heard_at.timestamp_millis() as f64) < NEW_MS {
        "new"
    } else if index >= PLACES_IN_VIEW {
        "dim"
    } else {
        ""
    }
}

fn heard_line(place: &PlaceDto, reading: Option<&Reading>) -> String {
    let mut line = format!("„{}“", place.heard.trim_matches('…').trim());
    if place.numbering_may_differ {
        line.push_str(" · číslovanie sa môže líšiť");
    }
    if let Some(verse) = reading
        .filter(|r| r.place_id == place.id)
        .and_then(|r| r.left_at)
    {
        line.push_str(&format!(" · čítal si pri verši {verse}"));
    }
    line
}

#[component]
fn PlaceRow(model: PlacesModel, place: PlaceDto) -> impl IntoView {
    let id = place.id;
    let heard_at = place.heard_at.timestamp_millis() as f64;
    let index = Memo::new(move |_| {
        model
            .items
            .with(|items| items.iter().position(|p| p.id == id))
            .unwrap_or(0)
    });
    let place = StoredValue::new(place);
    let state = Memo::new(move |_| {
        let reading = model.reading.get();
        let now = model.now_ms.get();
        place.with_value(|p| row_state(index.get(), p, now, reading.as_ref()))
    });
    let translation = place.with_value(named_translation);
    let label = place.with_value(|p| p.label.clone());
    let is_open = place.with_value(|p| p.open.to_string());
    view! {
        <li class="interpreter-place" data-role="interpreter-place" data-place-id=id.to_string()
            data-state=move || state.get() data-open=is_open>
            <p class="interpreter-place__ref">
                <span data-role="interpreter-place-label">{label}</span>
                {match translation {
                    Some(name) => view! {
                        <span class="interpreter-place__tr" data-role="interpreter-place-translation">{name}</span>
                    }.into_any(),
                    None => view! {
                        <span class="interpreter-place__tr-none" data-role="interpreter-place-no-translation">"preklad nepovedal"</span>
                    }.into_any(),
                }}
            </p>
            <span class="interpreter-place__when" data-role="interpreter-place-when">
                {move || heard_ago(heard_at, model.now_ms.get())}
            </span>
            <button type="button" class="interpreter-place__read" data-role="interpreter-place-read"
                on:click=move |_| place.with_value(|p| model.open_place(p))>
                {move || if state.get() == "reading" { "Späť" } else { "Čítať" }}
            </button>
            <p class="interpreter-place__heard" data-role="interpreter-place-heard">
                {move || {
                    let reading = model.reading.get();
                    place.with_value(|p| heard_line(p, reading.as_ref()))
                }}
            </p>
        </li>
    }
}

/// The TV (spec §8.3, no controls): the newest places, read from afar.
#[component]
pub fn TvPlaces(model: PlacesModel) -> impl IntoView {
    view! {
        <Show when=move || model.items.with(|items| !items.is_empty())>
            <section class="interpreter-places interpreter-places--tv" data-role="interpreter-places">
                <h2 class="interpreter-places__title">"Miesta od hosťa"</h2>
                <ol class="interpreter-places__list">
                    {move || model.items.get().into_iter().take(PLACES_IN_VIEW).map(|place| {
                        let translation = named_translation(&place).map(|name| view! {
                            <span class="interpreter-place__tr">{name}</span>
                        });
                        view! {
                            <li class="interpreter-place" data-role="interpreter-place">
                                <p class="interpreter-place__ref">
                                    <span data-role="interpreter-place-label">{place.label.clone()}</span>
                                    {translation}
                                </p>
                            </li>
                        }
                    }).collect_view()}
                </ol>
            </section>
        </Show>
    }
}
