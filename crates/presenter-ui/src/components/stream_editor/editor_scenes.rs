//! Scene authoring UI for the stream editor (#713): the OVERLAY row on top,
//! BASE scenes as columns left→right below, and the add-scene form. Every
//! sub-component reads the live `def`/`active` signals from [`StreamEditorCtx`]
//! REACTIVELY by scene id, so a keyed `<For>` (keyed by the unique scene id,
//! per the Leptos `<For>` gotcha) never leaves a captured name/active flag
//! stale after a rename / reorder / activation.

use leptos::prelude::*;
use presenter_core::{SceneKind, StreamOutputDef, STREAM_TRANSITION_MAX_MS};

use super::StreamEditorCtx;

/// Initial ms shown in a kind-transition input before the def loads (or when the
/// layer is currently a cut and has no stored fade value) — matches the output's
/// migration-seeded `default_transition_ms`.
const DEFAULT_TRANSITION_DRAFT_MS: u32 = 400;

/// Root of the editor body. Renders only once the def has loaded.
#[component]
pub fn EditorScenes(ctx: StreamEditorCtx) -> impl IntoView {
    let has_def = move || ctx.def.get().is_some();
    view! {
        <Show
            when=has_def
            fallback=|| view! { <p class="stream-editor__loading" data-role="stream-loading">"Načítavam…"</p> }
        >
            // #1022: `data-preset-id` = the preset whose def is shown (the
            // settle signal after a preset pick).
            <div
                class="stream-editor__body"
                data-role="stream-editor"
                data-preset-id=move || {
                    ctx.def.get().and_then(|d| d.preset_id).map(|id| id.to_string()).unwrap_or_default()
                }
            >
                <super::preset_bar::PresetBar ctx=ctx />
                <OverlayRow ctx=ctx />
                <BaseColumns ctx=ctx />
                <AddSceneForm ctx=ctx />
            </div>
        </Show>
    }
}

/// The overlay-scene row (independent on/off toggles).
#[component]
fn OverlayRow(ctx: StreamEditorCtx) -> impl IntoView {
    let overlays = move || scene_ids_of_kind(ctx, SceneKind::Overlay);
    let empty = move || scene_ids_of_kind(ctx, SceneKind::Overlay).is_empty();
    view! {
        <section class="stream-editor__overlays" data-role="stream-overlay-row">
            <div class="stream-editor__bases-head">
                <h2 class="stream-editor__section-title">"Prekryvné scény"</h2>
                <KindTransitionControl ctx=ctx kind=SceneKind::Overlay />
            </div>
            <div class="stream-editor__overlay-list">
                <For each=overlays key=|id| *id children=move |id| view! { <OverlayChip ctx=ctx id=id /> } />
                <Show when=empty>
                    <p class="stream-editor__empty" data-role="stream-overlay-empty">"Žiadne prekryvné scény."</p>
                </Show>
            </div>
        </section>
    }
}

/// The base-scene columns (left→right by position; click activates exclusively).
#[component]
fn BaseColumns(ctx: StreamEditorCtx) -> impl IntoView {
    let bases = move || scene_ids_of_kind(ctx, SceneKind::Base);
    let empty = move || scene_ids_of_kind(ctx, SceneKind::Base).is_empty();
    view! {
        <section class="stream-editor__bases" data-role="stream-base-section">
            <div class="stream-editor__bases-head">
                <h2 class="stream-editor__section-title">"Základné scény"</h2>
                <KindTransitionControl ctx=ctx kind=SceneKind::Base />
                <button
                    type="button"
                    class="ui-button"
                    data-role="stream-clear-base"
                    prop:disabled=move || !ctx.editing_live()
                    on:click=move |_| ctx.activate_base(None)
                >
                    "Vyčistiť (transparentné)"
                </button>
            </div>
            <div class="stream-editor__columns" data-role="stream-base-columns">
                <For each=bases key=|id| *id children=move |id| view! { <BaseColumn ctx=ctx id=id /> } />
                <Show when=empty>
                    <p class="stream-editor__empty" data-role="stream-base-empty">"Žiadne základné scény."</p>
                </Show>
            </div>
        </section>
    }
}

/// One base scene rendered as a column: exclusive activate + shared controls.
#[component]
fn BaseColumn(ctx: StreamEditorCtx, id: i64) -> impl IntoView {
    let is_active = move || ctx.active.get().active_scene_id == Some(id);
    let active_str = move || crate::utils::dom_attr::bool_attr(is_active());
    let selected_str =
        move || crate::utils::dom_attr::bool_attr(ctx.selected_scene.get() == Some(id));
    view! {
        <div
            class="stream-editor__scene stream-editor__scene--base"
            data-role="stream-scene"
            data-kind="base"
            data-scene-id=id.to_string()
            data-active=active_str
            data-selected=selected_str
        >
            <SceneHead ctx=ctx id=id />
            // #875 H4: ONE label, the state is the look (`ui-toggle`, H3).
            <button
                type="button"
                class="ui-toggle stream-editor__activate"
                data-role="stream-activate"
                data-state=move || if is_active() { "on" } else { "off" }
                aria-pressed=move || is_active().to_string()
                title=live_title(ctx, "Pustiť túto scénu na výstup")
                prop:disabled=move || !ctx.editing_live()
                on:click=move |_| ctx.activate_base(Some(id))
            >
                "Naživo"
            </button>
            <div class="stream-editor__scene-actions">
                <SceneControls ctx=ctx id=id />
            </div>
        </div>
    }
}

/// One overlay scene rendered as a chip: on/off toggle + shared controls.
#[component]
fn OverlayChip(ctx: StreamEditorCtx, id: i64) -> impl IntoView {
    let is_active = move || ctx.active.get().active_overlay_ids.contains(&id);
    let active_str = move || crate::utils::dom_attr::bool_attr(is_active());
    let selected_str =
        move || crate::utils::dom_attr::bool_attr(ctx.selected_scene.get() == Some(id));
    view! {
        <div
            class="stream-editor__scene stream-editor__scene--overlay"
            data-role="stream-scene"
            data-kind="overlay"
            data-scene-id=id.to_string()
            data-active=active_str
            data-selected=selected_str
        >
            <SceneHead ctx=ctx id=id />
            <button
                type="button"
                class="ui-toggle stream-editor__activate"
                data-role="stream-overlay-toggle"
                data-state=move || if is_active() { "on" } else { "off" }
                aria-pressed=move || is_active().to_string()
                title=live_title(ctx, "Zapnúť alebo vypnúť túto prekryvnú scénu na výstupe")
                prop:disabled=move || !ctx.editing_live()
                on:click=move |_| {
                    let now = ctx.active.get_untracked().active_overlay_ids.contains(&id);
                    ctx.toggle_overlay(id, !now);
                }
            >
                "Naživo"
            </button>
            <div class="stream-editor__scene-actions">
                <SceneControls ctx=ctx id=id />
            </div>
        </div>
    }
}

/// Scene name + inline rename + read-only element count.
#[component]
fn SceneHead(ctx: StreamEditorCtx, id: i64) -> impl IntoView {
    let editing = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let name = move || scene_name(ctx, id);
    let count = move || scene_element_count(ctx, id);
    let start = move |_| {
        let current = ctx
            .def
            .get_untracked()
            .and_then(|d| d.scenes.iter().find(|s| s.id == id).map(|s| s.name.clone()))
            .unwrap_or_default();
        draft.set(current);
        editing.set(true);
    };
    let save = move |_| {
        ctx.rename_scene(id, draft.get_untracked());
        editing.set(false);
    };
    view! {
        <div class="stream-editor__scene-head">
            <Show
                when=move || editing.get()
                fallback=move || view! {
                    <span class="stream-editor__scene-name" data-role="stream-scene-name">{name}</span>
                    <Show when=move || shared_from(ctx, id).is_none()>
                        <button
                            type="button"
                            class="ui-button"
                            data-role="stream-scene-rename"
                            on:click=start
                        >
                            "Premenovať"
                        </button>
                    </Show>
                }
            >
                <input
                    type="text"
                    class="stream-editor__rename-input"
                    data-role="stream-scene-name-input"
                    prop:value=move || draft.get()
                    on:input=move |ev| draft.set(event_target_value(&ev))
                />
                <button
                    type="button"
                    class="ui-button"
                    data-role="stream-scene-rename-save"
                    on:click=save
                >
                    "Uložiť"
                </button>
                <button
                    type="button"
                    class="ui-button"
                    on:click=move |_| editing.set(false)
                >
                    "Zrušiť"
                </button>
            </Show>
            <span class="stream-editor__scene-count" data-role="stream-scene-element-count">
                {move || element_count_text(count())}
            </span>
            // #1022: a scene linked from the preset that owns it is edited there.
            <Show when=move || shared_from(ctx, id).is_some()>
                <span class="stream-editor__scene-shared" data-role="stream-scene-shared">
                    {move || format!("zdieľaná z {}", shared_from(ctx, id).unwrap_or_default())}
                </span>
            </Show>
        </div>
    }
}

/// Reorder (up/down within kind) + edit-elements + delete controls, shared by
/// base + overlay.
#[component]
fn SceneControls(ctx: StreamEditorCtx, id: i64) -> impl IntoView {
    let linked = move || shared_from(ctx, id).is_some();
    let forked = move || {
        ctx.def
            .get()
            .and_then(|d| {
                d.scenes
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.forked_from_scene_id.is_some())
            })
            .unwrap_or(false)
    };
    view! {
        <Show
            when=linked
            fallback=move || view! {
                <button
                    type="button"
                    class="ui-button ui-button--primary"
                    data-role="stream-scene-edit"
                    title="Upraviť prvky scény"
                    on:click=move |_| ctx.select_scene(id)
                >
                    "Upraviť prvky"
                </button>
            }
        >
            <button
                type="button"
                class="ui-button ui-button--primary"
                data-role="stream-scene-fork"
                title="Vytvoriť vlastnú kópiu, ktorú upravíte len v tejto predvoľbe"
                on:click=move |_| ctx.fork_scene(id)
            >
                "Upraviť samostatne"
            </button>
        </Show>
        <Show when=forked>
            <button
                type="button"
                class="ui-button"
                data-role="stream-scene-reshare"
                title="Zahodiť vlastnú kópiu a znova použiť zdieľanú scénu"
                on:click=move |_| ctx.reshare_scene(id)
            >
                "Znova zdieľať"
            </button>
        </Show>
        <button
            type="button"
            class="ui-button"
            data-role="stream-scene-up"
            title="Posunúť skôr"
            on:click=move |_| ctx.move_scene(id, true)
        >
            "←"
        </button>
        <button
            type="button"
            class="ui-button"
            data-role="stream-scene-down"
            title="Posunúť neskôr"
            on:click=move |_| ctx.move_scene(id, false)
        >
            "→"
        </button>
        <Show
            when=linked
            fallback=move || view! {
                <button
                    type="button"
                    class="ui-button ui-button--danger"
                    data-role="stream-scene-delete"
                    on:click=move |_| ctx.delete_scene(id)
                >
                    "Zmazať"
                </button>
            }
        >
            <button
                type="button"
                class="ui-button ui-button--danger"
                data-role="stream-scene-unlink"
                on:click=move |_| ctx.unlink_scene(id)
            >
                "Odobrať z predvoľby"
            </button>
        </Show>
    }
}

/// #1022: the owner preset's name of a scene LINKED into the edited preset.
fn shared_from(ctx: StreamEditorCtx, id: i64) -> Option<String> {
    ctx.def.get().and_then(|d| {
        d.scenes
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.shared_from.as_ref().map(|o| o.name.clone()))
    })
}

/// A live control's tooltip: the edited preset may not be on air (#1022), then
/// the control is disabled and says why.
fn live_title(ctx: StreamEditorCtx, text: &'static str) -> impl Fn() -> &'static str + Copy {
    move || {
        if ctx.editing_live() {
            text
        } else {
            "Táto predvoľba nie je naživo — najprv ju prepnite"
        }
    }
}

/// Add-scene form: name + kind (base/overlay).
#[component]
fn AddSceneForm(ctx: StreamEditorCtx) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let kind = RwSignal::new(String::from("base"));
    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let k = if kind.get_untracked() == "overlay" {
            SceneKind::Overlay
        } else {
            SceneKind::Base
        };
        ctx.add_scene(name.get_untracked(), k);
        name.set(String::new());
    };
    view! {
        <form class="stream-editor__add" data-role="stream-add-form" on:submit=on_submit>
            <input
                type="text"
                class="stream-editor__add-name"
                data-role="stream-add-name"
                placeholder="Názov scény"
                prop:value=move || name.get()
                on:input=move |ev| name.set(event_target_value(&ev))
            />
            <select
                class="stream-editor__add-kind"
                data-role="stream-add-kind"
                prop:value=move || kind.get()
                on:change=move |ev| kind.set(event_target_value(&ev))
            >
                <option value="base">"Základná scéna"</option>
                <option value="overlay">"Prekryvná scéna"</option>
            </select>
            <button
                type="submit"
                class="ui-button ui-button--primary"
                data-role="stream-add-submit"
            >
                "Pridať scénu"
            </button>
        </form>
    }
}

/// LAYER-level scene-transition control (#752): one zap/vyp toggle + čas (ms)
/// input that applies to ALL scenes of one kind at once (base OR overlay).
/// Toggle OFF stores `0` = cut (no extra boolean flag — 0 means cut per #716).
/// The number auto-commits on change; the toggle auto-commits immediately.
#[component]
fn KindTransitionControl(ctx: StreamEditorCtx, kind: SceneKind) -> impl IntoView {
    let slot = match kind {
        SceneKind::Base => "base",
        SceneKind::Overlay => "overlay",
    };
    let wrap_role = format!("stream-{slot}-transition");
    let toggle_role = format!("stream-{slot}-transition-toggle");
    let ms_role = format!("stream-{slot}-transition-ms");

    // Local draft for the ms input. A persisted fade (col > 0) always seeds it;
    // otherwise it seeds ONCE from the output's real `default_transition_ms`
    // (#752 review 🔵 — not a hardcoded guess) and is then kept across a
    // toggle-off so re-enabling restores the last value. Seeding None only once
    // (via `seeded`) avoids a reactive clobber of an in-progress edit on an
    // unrelated def refetch.
    let draft = RwSignal::new(DEFAULT_TRANSITION_DRAFT_MS);
    let seeded = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(def) = ctx.def.get() {
            match kind_transition_col(&def, kind) {
                Some(n) if n > 0 => draft.set(n),
                _ if !seeded.get_untracked() => draft.set(def.default_transition_ms),
                _ => {}
            }
            seeded.set(true);
        }
    });

    let on_toggle = move |_| {
        if kind_transition_enabled(ctx, kind, false) {
            ctx.set_kind_transition(kind, 0); // turning OFF -> cut
        } else {
            ctx.set_kind_transition(kind, draft.get_untracked().max(1)); // ON -> restore fade
        }
    };

    let on_ms_change = move |ev: leptos::ev::Event| {
        let value = event_target_value(&ev)
            .trim()
            .parse::<u32>()
            .unwrap_or(0)
            .min(STREAM_TRANSITION_MAX_MS);
        draft.set(value);
        if kind_transition_enabled(ctx, kind, false) {
            ctx.set_kind_transition(kind, value);
        }
    };

    view! {
        <div class="stream-editor__transition-ctl" data-role=wrap_role>
            <label class="stream-editor__transition-toggle">
                <input
                    type="checkbox"
                    data-role=toggle_role
                    prop:checked=move || kind_transition_enabled(ctx, kind, true)
                    on:change=on_toggle
                />
                "Prechod"
            </label>
            <input
                type="number"
                class="stream-editor__transition-ms"
                data-role=ms_role
                min="0"
                max=STREAM_TRANSITION_MAX_MS.to_string()
                prop:value=move || draft.get().to_string()
                prop:disabled=move || !kind_transition_enabled(ctx, kind, true)
                on:change=on_ms_change
            />
            <span class="stream-editor__transition-unit">"ms"</span>
        </div>
    }
}

/// "1 prvok", "2 prvky" … "4 prvky", "0 / 5 prvkov" (#875 H4: Slovak plural).
fn element_count_text(count: usize) -> String {
    let noun = match count {
        1 => "prvok",
        2..=4 => "prvky",
        _ => "prvkov",
    };
    format!("{count} {noun}")
}

// ---- Reactive readers (track the def signal) ------------------------------

/// The stored kind-level column for a scene kind (`None` = inherit default).
fn kind_transition_col(def: &StreamOutputDef, kind: SceneKind) -> Option<u32> {
    match kind {
        SceneKind::Base => def.base_transition_ms,
        SceneKind::Overlay => def.overlay_transition_ms,
    }
}

/// Whether the kind's transition is a FADE (enabled) rather than a cut. A `None`
/// column inherits `default_transition_ms` (a fade), so it reads as enabled;
/// `Some(0)` is a cut (disabled). `tracked` picks a reactive vs untracked read.
fn kind_transition_enabled(ctx: StreamEditorCtx, kind: SceneKind, tracked: bool) -> bool {
    let def = if tracked {
        ctx.def.get()
    } else {
        ctx.def.get_untracked()
    };
    def.map(|d| kind_transition_col(&d, kind).map(|n| n > 0).unwrap_or(true))
        .unwrap_or(true)
}

/// Scene ids of one kind, in current def order (base<overlay, then position).
fn scene_ids_of_kind(ctx: StreamEditorCtx, kind: SceneKind) -> Vec<i64> {
    ctx.def
        .get()
        .map(|d| {
            d.scenes
                .iter()
                .filter(|s| s.kind == kind)
                .map(|s| s.id)
                .collect()
        })
        .unwrap_or_default()
}

fn scene_name(ctx: StreamEditorCtx, id: i64) -> String {
    ctx.def
        .get()
        .and_then(|d| d.scenes.iter().find(|s| s.id == id).map(|s| s.name.clone()))
        .unwrap_or_default()
}

fn scene_element_count(ctx: StreamEditorCtx, id: i64) -> usize {
    ctx.def
        .get()
        .and_then(|d| {
            d.scenes
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.elements.len())
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::element_count_text;

    #[test]
    fn the_element_count_takes_the_slovak_plural() {
        assert_eq!(element_count_text(0), "0 prvkov");
        assert_eq!(element_count_text(1), "1 prvok");
        assert_eq!(element_count_text(2), "2 prvky");
        assert_eq!(element_count_text(4), "4 prvky");
        assert_eq!(element_count_text(5), "5 prvkov");
    }
}
