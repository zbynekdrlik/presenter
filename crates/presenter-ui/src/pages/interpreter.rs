//! Interpreter display `/ui/interpreter` (#852 spec §8). Its own page, NOT a
//! stage layout: it never follows the global layout, so the preacher's
//! `preach` timer keeps working. `?layout=tablet` (default) and `?layout=tv`
//! (spec §8.3, no controls) share the models and the sockets.
//!
//! The tablet layout is a grid with a slot per area (§8.2): transcript
//! (left), side column (tips, Bible, numbers and names) and the status bar.
//! Areas render only when they have data, so while no guest transcript runs
//! the side column is the whole page (§8.1, §9.6) — `data-transcript="absent"`.
//! The transcript column (62 %, the side keeps 38 %) reads `GET /listen/ws`
//! (`ws::listen`, a snapshot on every (re)connect); C5a adds its ⏸ Pauza, the
//! Bible area, the "Čísla a mená" strip and A− / A+ (every text size times
//! `--interpreter-scale`, per device in localStorage — `state::session`
//! never throws, so the page works without storage). The EN / EN+SK / SK
//! toggle waits for a Slovak suggestion in the data (spec §22.10).
//!
//! Data: the main live hub through the per-event `ws::passive` socket
//! (`InterpreterTips` = the full active list, `BibleSlide` / `BibleCleared`
//! = the wall, `BibleSuggestions` = the newest detected reference for the
//! Bible area, #852 C4) and `GET /interpreter/tips` + `GET /bible/active-slide` on
//! load and after every (re)connect (the hub never replays).

use crate::components::interpreter::{
    BibleArea, BibleAreaModel, NumbersStrip, TipsArea, TipsModel, TranscriptColumn,
    TranscriptModel, TvLayout,
};
use crate::components::version_label::VersionLabel;
use crate::state::bible_console_suggested::{newest_for_interpreter, HearingKey};
use crate::state::interpreter::InterpreterLayout;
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
    let bible = BibleAreaModel::new();
    // #852 C4: the newest detected reference, once per hearing.
    let last_hearing = StoredValue::new(None::<HearingKey>);
    let on_event: LiveEventHandler = Rc::new(move |event| match event {
        LiveEvent::InterpreterTips { tips, .. } => model.apply_live(tips),
        LiveEvent::BibleSlide { output } => bible.apply_wall(output),
        LiveEvent::BibleCleared => bible.wall_cleared(),
        LiveEvent::BibleSuggestions { items } => {
            let last = last_hearing.get_value();
            if let Some((key, reference, text, note)) = newest_for_interpreter(&items, last) {
                last_hearing.set_value(Some(key));
                bible.show_detected(reference, text, note);
            }
        }
        _ => {}
    });
    let ws = use_passive_websocket("interpreter", on_event);
    // Resync on load (connects = 0) and after every (re)connect.
    Effect::new(move |_| {
        let _ = ws.connects.get();
        model.resync();
        bible.resync();
        // #852 C4: a card heard before this page (or while it was away) is
        // no new hearing: seed the key, show nothing. A live event that came
        // with a newer hearing keeps its own.
        leptos::task::spawn_local(async move {
            if let Ok(items) = crate::api::bible::suggestions().await {
                if let Some(first) = items.first() {
                    let _ = last_hearing.try_update_value(|last| {
                        if last.is_none_or(|(_, at)| first.detected_at > at) {
                            *last = Some((first.id, first.detected_at));
                        }
                    });
                }
            }
        });
    });
    let scale = RwSignal::new(parse_text_scale(
        session::get_persistent(TEXT_SCALE_KEY).as_deref(),
    ));
    view! {
        <div class="interpreter__root" data-role="interpreter" data-layout=layout.as_str()
            data-scale=move || scale.get().to_string()
            style=move || format!("--interpreter-scale: {}", scale.get())>
            {match layout {
                InterpreterLayout::Tablet => view! { <TabletLayout model=model bible=bible /> }.into_any(),
                InterpreterLayout::Tv => view! { <TvLayout tips=model bible=bible /> }.into_any(),
            }}
            <StatusBar ws=ws scale=scale controls=layout == InterpreterLayout::Tablet />
        </div>
    }
}

/// Spec §8.2: the EN transcript (62 %) once it has something to show, then
/// the side column (38 %; the whole page while `data-transcript="absent"`):
/// tips, the Bible area, the numbers and names.
#[component]
fn TabletLayout(model: TipsModel, bible: BibleAreaModel) -> impl IntoView {
    let transcript = TranscriptModel::new();
    let listen_ws = use_listen_websocket(Rc::new(move |message| transcript.apply(message)));
    let present = transcript.present();
    view! {
        <main class="interpreter__grid" data-role="interpreter-grid"
            data-transcript=move || if present.get() { "present" } else { "absent" }>
            <Show when=move || present.get()>
                <TranscriptColumn model=transcript ws=listen_ws />
            </Show>
            <aside class="interpreter__side" data-role="interpreter-side">
                <TipsArea model=model />
                <BibleArea model=bible />
                <NumbersStrip transcript=transcript />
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
