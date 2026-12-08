//! Interpreter display `/ui/interpreter` (#852 spec §8). Its own page, NOT a
//! stage layout: it never follows the global layout, so the preacher's
//! `preach` timer keeps working. `?layout=tablet` (default) and `?layout=tv`
//! (spec §8.3, no controls) share the models and the sockets.
//!
//! The tablet layout is a grid with a slot per area (§8.2): transcript
//! (left), side column (the tapped word's sentence in Slovak, tips, Bible,
//! numbers and names) and the status bar.
//! Areas render only when they have data, so while no guest transcript runs
//! the side column is the whole page (§8.1, §9.6) — `data-transcript="absent"`.
//! The transcript column (62 %, the side keeps 38 %) reads `GET /listen/ws`
//! (`ws::listen`, a snapshot on every (re)connect); C5a adds its ⏸ Pauza, the
//! Bible area, the "Čísla a mená" strip and A− / A+ (every text size times
//! `--interpreter-scale`, per device in localStorage — `state::session`
//! never throws, so the page works without storage). The column stays
//! English only (ROZHODNUTÉ 07.12.2026: no running Slovak suggestion, no
//! EN / SK toggle); a tapped word shows its sentence's Slovak translation at
//! the top of the side column (#852, `components/interpreter/words.rs`).
//!
//! Data: the main live hub through the per-event `ws::passive` socket
//! (`InterpreterTips` = the full active list, `InterpreterPlaces` = the
//! Bible places the GUEST named, #1042) and `GET /interpreter/tips` +
//! `GET /interpreter/places` on load and after every (re)connect (the hub
//! never replays). The page never follows the wall (ROZHODNUTÉ 6.12.2026):
//! no `BibleSlide` / `BibleCleared` is read here, and what he reads in the
//! side column is his own (`components/interpreter/reader.rs`).

use crate::components::interpreter::{
    NumbersStrip, PlaceReader, PlacesList, PlacesModel, TipsArea, TipsModel, TranscriptColumn,
    TranscriptModel, TvLayout, WordCard, WordsModel,
};
use crate::components::version_label::VersionLabel;
use crate::state::interpreter::InterpreterLayout;
use crate::state::interpreter_places::place_words;
use crate::state::interpreter_view::{can_step, parse_text_scale, step_text_scale, TEXT_SCALE_KEY};
use crate::state::session;
use crate::ws::listen::use_listen_websocket;
use crate::ws::passive::{
    use_passive_websocket, LiveEventHandler, PassiveWsHandle, PassiveWsState,
};
use leptos::prelude::*;
use presenter_core::LiveEvent;
use std::rc::Rc;

#[component]
pub fn InterpreterPage() -> impl IntoView {
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "interpreter");
    }
    let layout =
        InterpreterLayout::from_param(crate::utils::window::url_param("layout").as_deref());
    let model = TipsModel::new();
    let places = PlacesModel::new();
    let on_event: LiveEventHandler = Rc::new(move |event| match event {
        LiveEvent::InterpreterTips { tips, .. } => model.apply_live(tips),
        LiveEvent::InterpreterPlaces { items } => places.apply_live(items),
        _ => {}
    });
    let ws = use_passive_websocket("interpreter", on_event);
    // Resync on load (connects = 0) and after every (re)connect.
    Effect::new(move |_| {
        let _ = ws.connects.get();
        model.resync();
        places.resync();
    });
    let scale = RwSignal::new(parse_text_scale(
        session::get_persistent(TEXT_SCALE_KEY).as_deref(),
    ));
    view! {
        <div class="interpreter__root" data-role="interpreter" data-layout=layout.as_str()
            data-scale=move || scale.get().to_string()
            style=move || format!("--interpreter-scale: {}", scale.get())>
            {match layout {
                InterpreterLayout::Tablet => view! { <TabletLayout model=model places=places /> }.into_any(),
                InterpreterLayout::Tv => view! { <TvLayout tips=model places=places /> }.into_any(),
            }}
            <StatusBar ws=ws scale=scale controls=layout == InterpreterLayout::Tablet />
        </div>
    }
}

/// Spec §8.2: the EN transcript (62 %) once it has something to show, then
/// the side column (38 %; the whole page while `data-transcript="absent"`):
/// the sentence of the word he tapped in Slovak (#852, also while he reads),
/// the guest's places, tips, the numbers and names — or, while he reads a
/// place (#1042, mockup v1 screen 2), HIS reader in their stead. The list
/// and the tips stay mounted underneath (hidden), so nothing they hold is lost.
#[component]
fn TabletLayout(model: TipsModel, places: PlacesModel) -> impl IntoView {
    let transcript = TranscriptModel::new();
    let listen_ws = use_listen_websocket(Rc::new(move |message| transcript.apply(message)));
    let present = transcript.present();
    let reading = places.reading_open();
    let items = places.items();
    let words = Memo::new(move |_| items.with(|items| place_words(items)));
    let tapped = WordsModel::new();
    let on_word = Callback::new(move |tap| tapped.tap(tap));
    view! {
        <main class="interpreter__grid" data-role="interpreter-grid"
            data-transcript=move || if present.get() { "present" } else { "absent" }>
            <Show when=move || present.get()>
                <TranscriptColumn model=transcript ws=listen_ws places=words on_word=on_word />
            </Show>
            <aside class="interpreter__side" data-role="interpreter-side"
                data-reading=move || reading.get().to_string()>
                <WordCard model=tapped transcript=transcript />
                <PlacesList model=places />
                <TipsArea model=model />
                <NumbersStrip transcript=transcript />
                <Show when=move || reading.get()>
                    <PlaceReader model=places />
                </Show>
            </aside>
        </main>
    }
}

/// A− / A+: one step of `TEXT_SCALES`, stored per device (a blocked storage
/// only loses the memory, never the change).
fn change_scale(scale: RwSignal<f64>, up: bool) {
    let next = step_text_scale(scale.get_untracked(), up);
    scale.set(next);
    session::set_persistent(TEXT_SCALE_KEY, &next.to_string());
}

/// Connection dot, A− / A+ (tablet only) and the version (spec §8.2 bottom
/// bar; the TV keeps the dot small, §8.3).
#[component]
fn StatusBar(ws: PassiveWsHandle, scale: RwSignal<f64>, controls: bool) -> impl IntoView {
    let label = move || match ws.state.get() {
        PassiveWsState::Connected => "spojenie OK",
        PassiveWsState::Connecting => "pripájam…",
        PassiveWsState::Reconnecting => "bez spojenia — obnovujem…",
    };
    view! {
        <footer class="interpreter__status" data-role="interpreter-status">
            <span
                class="interpreter__dot"
                data-role="interpreter-ws"
                data-ws=move || ws.state.get().as_str()
            ></span>
            <span>{label}</span>
            <Show when=move || controls>
                <span class="interpreter__scale">
                    <button type="button" class="interpreter__scale-button" data-role="interpreter-text-smaller"
                        aria-label="Menšie písmo" prop:disabled=move || !can_step(scale.get(), false)
                        on:click=move |_| change_scale(scale, false)>"A−"</button>
                    <button type="button" class="interpreter__scale-button" data-role="interpreter-text-larger"
                        aria-label="Väčšie písmo" prop:disabled=move || !can_step(scale.get(), true)
                        on:click=move |_| change_scale(scale, true)>"A+"</button>
                </span>
            </Show>
            <span class="interpreter__version"><VersionLabel /></span>
        </footer>
    }
}
