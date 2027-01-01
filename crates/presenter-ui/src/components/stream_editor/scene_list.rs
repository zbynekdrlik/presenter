//! The scenes of the output (#713): those that lie over the others, and the base
//! ones, of which one is on the stream or none. The mark before a name puts the
//! scene on the stream and takes it off; the name opens it.
//!
//! A row is made once for its scene and reads everything by the scene's id, so a
//! new name or a new place shows in the row that is there.

use leptos::prelude::*;
use presenter_core::words::counted;
use presenter_core::{SceneKind, StreamOutputDef, STREAM_TRANSITION_MAX_MS};

use super::choice::Choice;
use super::fields::{Tick, Value};
use super::StreamEditorCtx;
use crate::components::icon::{icon, PLUS};
use crate::components::unread::Unread;
use crate::state::tap_shield::TurningKey;
use crate::utils::dom_attr::bool_attr;

/// Until the output's own is known.
const DEFAULT_FADE_MS: u32 = 400;
/// Why a mark cannot be pressed while the preset on the stream is another one.
pub(super) const NOT_LIVE: &str = "Táto predvoľba nie je naživo, najprv prepni výstupy";

#[component]
pub fn SceneLists(ctx: StreamEditorCtx) -> impl IntoView {
    view! {
        <Show
            when=move || ctx.def.with(Option::is_some)
            fallback=move || match ctx.def_failed.get() {
                None => view! {
                    <p class="nothing" data-role="stream-loading">"Načítavam…"</p>
                }.into_any(),
                Some(words) => {
                    let again = move |()| ctx.refresh();
                    view! { <Unread role="stream-unread" words=words again=again /> }.into_any()
                }
            }
        >
            <Group ctx=ctx kind=SceneKind::Overlay />
            <Group ctx=ctx kind=SceneKind::Base />
        </Show>
    }
}

/// The scenes of one kind under their name.
#[component]
fn Group(ctx: StreamEditorCtx, kind: SceneKind) -> impl IntoView {
    let is_base = kind == SceneKind::Base;
    let (title, role, nothing_role, nothing) = if is_base {
        (
            "Základné scény",
            "stream-base-section",
            "stream-base-empty",
            "Zatiaľ tu nie je žiadna základná scéna.",
        )
    } else {
        (
            "Prekryvné scény",
            "stream-overlay-row",
            "stream-overlay-empty",
            "Zatiaľ tu nie je žiadna prekryvná scéna.",
        )
    };
    let ids = Memo::new(move |_| ctx.scenes_of(kind));
    view! {
        <section data-role=role>
            <div class="scenes-head">
                <h2>{title}</h2>
                <KindTransition ctx=ctx kind=kind />
                <button
                    type="button"
                    class="ws-button ws-icon ws-quiet"
                    data-role="stream-scene-new"
                    data-kind=kind_name(kind)
                    title="Nová scéna"
                    aria-label=format!("{title}: nová scéna")
                    on:click=move |_| ctx.new_scene(kind)
                >
                    {icon(PLUS)}
                </button>
            </div>
            <div class="scenes" role="group" aria-label=title>
                {is_base.then(|| view! { <NoBase ctx=ctx /> })}
                <For
                    each=move || ids.get()
                    key=|id| *id
                    children=move |id| view! { <SceneRow ctx=ctx id=id kind=kind /> }
                />
            </div>
            <Show when=move || ids.with(Vec::is_empty)>
                <p class="nothing" data-role=nothing_role>{nothing}</p>
            </Show>
        </section>
    }
}

fn kind_name(kind: SceneKind) -> &'static str {
    match kind {
        SceneKind::Base => "base",
        SceneKind::Overlay => "overlay",
    }
}

/// No base scene is on the stream: what OBS has under it is seen. Only the mark
/// does something, as in every row: under this name there is nothing to open.
#[component]
fn NoBase(ctx: StreamEditorCtx) -> impl IntoView {
    const NAME: &str = "Žiadna (priehľadné)";
    let is_on = move || ctx.active.with(|active| active.active_scene_id.is_none());
    view! {
        <div
            class="scene is-none"
            title=move || if ctx.editing_live() { "Vidno, čo je v OBS pod ňou" } else { NOT_LIVE }
        >
            <button
                type="button"
                class="mark"
                data-role="stream-clear-base"
                aria-pressed=move || is_on().to_string()
                aria-label=format!("{NAME} naživo")
                prop:disabled=move || !ctx.editing_live()
                on:click=move |_| ctx.activate_base(None)
            ></button>
            <span class="scene-name"><span>{NAME}</span></span>
        </div>
    }
}

#[component]
fn SceneRow(ctx: StreamEditorCtx, id: i64, kind: SceneKind) -> impl IntoView {
    let is_base = kind == SceneKind::Base;
    let is_on = Memo::new(move |_| ctx.is_on(id));
    let turning = TurningKey::new(move || ((), is_on.get()));
    let is_open = Memo::new(move |_| ctx.selected_scene.get() == Some(id) && !ctx.watches.get());
    let name = Memo::new(move |_| {
        ctx.scene(id, |scene| scene.name.clone())
            .unwrap_or_default()
    });
    let count = move || ctx.scene(id, |scene| scene.elements.len()).unwrap_or(0);
    let owner = Memo::new(move |_| ctx.shared_from(id));
    let mark_title = move || match (ctx.editing_live(), is_on.get(), is_base) {
        (false, _, _) => NOT_LIVE,
        (true, true, true) => "Je naživo",
        (true, true, false) => "Zložiť zo streamu",
        (true, false, _) => "Pustiť na stream",
    };
    view! {
        <div
            class="scene"
            data-role="stream-scene"
            data-kind=kind_name(kind)
            data-scene-id=id.to_string()
            data-active=move || bool_attr(is_on.get())
            data-selected=move || bool_attr(is_open.get())
        >
            <button
                type="button"
                class="mark"
                data-role=if is_base { "stream-activate" } else { "stream-overlay-toggle" }
                data-state=move || if is_on.get() { "on" } else { "off" }
                aria-pressed=move || is_on.get().to_string()
                aria-label=move || format!("{} naživo", name.get())
                title=mark_title
                prop:disabled=move || !ctx.editing_live()
                aria-disabled=move || turning.rests()
                on:click=move |ev| if turning.takes(&ev) { ctx.show_or_hide(id, kind) }
            ></button>
            <button
                type="button"
                class="scene-name"
                data-role="stream-scene-edit"
                aria-current=move || is_open.get().then_some("true")
                on:click=move |_| ctx.select_scene(id)
            >
                <span data-role="stream-scene-name">{move || name.get()}</span>
                {move || match owner.get() {
                    // #1022: it is edited in the preset that has it.
                    Some(owner) => view! {
                        <i data-role="stream-scene-shared">{format!("zdieľaná z {owner}")}</i>
                    }
                    .into_any(),
                    None => view! {
                        <i
                            data-role="stream-scene-element-count"
                            title=move || counted(count(), "prvok", "prvky", "prvkov")
                        >
                            {count}
                        </i>
                    }
                    .into_any(),
                }}
            </button>
        </div>
    }
}

/// How all scenes of one kind change (#752): a cut, or a fade of so many
/// milliseconds. The server keeps a cut as 0.
#[component]
fn KindTransition(ctx: StreamEditorCtx, kind: SceneKind) -> impl IntoView {
    let (id, toggle_role, ms_role, name) = match kind {
        SceneKind::Base => (
            "transition-base",
            "stream-base-transition-toggle",
            "stream-base-transition-ms",
            "Prechod medzi základnými scénami",
        ),
        SceneKind::Overlay => (
            "transition-overlay",
            "stream-overlay-transition-toggle",
            "stream-overlay-transition-ms",
            "Prechod prekryvných scén",
        ),
    };
    // What was asked for and is not answered yet. Refused, it goes, and the fields
    // say again what holds.
    let asked = RwSignal::new(None::<u32>);
    let ask = move |ms: u32| {
        asked.set(Some(ms));
        leptos::task::spawn_local(async move {
            ctx.set_kind_transition(kind, ms).await;
            let _ = asked.try_update(|asked| asked.take_if(|asked| *asked == ms));
        });
    };
    let fades = Memo::new(move |_| {
        let is_stored = || {
            ctx.def
                .with(|def| def.as_ref().is_none_or(|def| fades(def, kind)))
        };
        asked.get().map_or_else(is_stored, |ms| ms > 0)
    });
    // The last fade that was seen, so that a cut turned back has it again.
    let fade = Memo::new(move |last: Option<&u32>| {
        let stored = ctx
            .def
            .with(|def| def.as_ref().map(|def| stored_fade(def, kind)));
        match (stored, last) {
            (Some(Stored::Fade(ms)), _) | (Some(Stored::Default(ms)), None) => ms,
            (_, Some(last)) => *last,
            _ => DEFAULT_FADE_MS,
        }
    });
    let set_fades = Callback::new(move |on: bool| {
        ask(if on { fade.get_untracked().max(1) } else { 0 });
    });
    let shown = move || {
        let asked = asked.get().filter(|ms| *ms > 0);
        asked.unwrap_or_else(|| fade.get()).to_string()
    };
    // Stored when the number is whole, not with each digit. What is no time, and
    // the nought of a cut, leave the place to the fade that is known.
    let write = move |ev: web_sys::Event| {
        let field = event_target::<web_sys::HtmlInputElement>(&ev);
        let ms = field.value().trim().parse::<u32>().ok();
        let ms = ms.map(|ms| ms.min(STREAM_TRANSITION_MAX_MS));
        if let Some(ms) = ms {
            ask(ms);
        }
        field.set_value(&untrack(shown));
    };
    let label = move || {
        view! {
            <span>{move || if fades.get() { format!("{} ms", fade.get()) } else { "Strih".to_string() }}</span>
        }
    };
    view! {
        <Choice ctx=ctx id=id name=name label=label>
            <div class="transition">
                <Tick label="Prelínať" role=toggle_role value=Value { now: fades, set: set_fades } />
                <label class="ws-named">
                    <span>"Ako dlho (ms)"</span>
                    <input
                        type="number"
                        class="ws-field"
                        data-role=ms_role
                        min="0"
                        max=STREAM_TRANSITION_MAX_MS.to_string()
                        step="50"
                        prop:value=shown
                        prop:disabled=move || !fades.get()
                        on:change=write
                    />
                </label>
            </div>
        </Choice>
    }
}

/// What the output has stored for one kind.
enum Stored {
    Fade(u32),
    Cut,
    /// Nothing of its own: the default of the output.
    Default(u32),
}

fn stored_fade(def: &StreamOutputDef, kind: SceneKind) -> Stored {
    let own = match kind {
        SceneKind::Base => def.base_transition_ms,
        SceneKind::Overlay => def.overlay_transition_ms,
    };
    match own {
        Some(0) => Stored::Cut,
        Some(ms) => Stored::Fade(ms),
        None => Stored::Default(def.default_transition_ms),
    }
}

fn fades(def: &StreamOutputDef, kind: SceneKind) -> bool {
    !matches!(stored_fade(def, kind), Stored::Cut)
}
