//! What is on the open scene (#714): its elements from the lowest to the
//! topmost, the values of the chosen one, and the keys that store them.
//!
//! A row reads everything by its element's id: the keyed list keeps it while the
//! elements change places.

use leptos::prelude::*;

use super::choice::Choice;
use super::element_form::ElementForm;
use super::prop_error;
use super::props_access::default_element_props;
use super::StreamEditorCtx;
use crate::components::icon::{
    icon, BIN, BOOK, CLOCK, COLOUR, DOWN, PICTURE, PLATE, PLAY, PLUS, SONGS, UP,
};
use crate::utils::dom_attr::bool_attr;

/// What an element can be: its kind, its name and its drawing.
const KINDS: [(&str, &str, &str); 7] = [
    ("image", "Obrázok", PICTURE),
    ("color", "Farba", COLOUR),
    ("countdown", "Odpočet", CLOCK),
    ("lyrics", "Text piesne", SONGS),
    ("verse", "Verš", BOOK),
    ("lower_third", "Menovka", PLATE),
    ("playback", "Prehrávanie", PLAY),
];

fn name_and_drawing(kind: &str) -> (&'static str, &'static str) {
    let known = KINDS.iter().find(|(id, _, _)| *id == kind);
    known.map_or(("Prvok", COLOUR), |(_, name, drawing)| (name, drawing))
}

#[component]
pub fn ElementPanel(ctx: StreamEditorCtx) -> impl IntoView {
    let is_open = Memo::new(move |_| ctx.selected_scene.get().is_some());
    let owner = Memo::new(move |_| ctx.selected_scene.get().and_then(|id| ctx.shared_from(id)));
    view! {
        <aside class="props">
            <Show when=move || is_open.get()>
                <div class="props-of-scene" data-role="stream-element-panel">
                    <Show
                        when=move || owner.with(Option::is_none)
                        fallback=move || view! { <OfAnother ctx=ctx owner=owner /> }
                    >
                        <div class="inside">
                            <Elements ctx=ctx />
                            // Another element, another form: what is typed in a field and
                            // what is said under it is about that one.
                            <For
                                each=move || ctx.selected_element.get()
                                key=|id| *id
                                children=move |_| view! { <ElementForm ctx=ctx /> }
                            />
                        </div>
                        <Show when=move || ctx.selected_element.get().is_some()>
                            <Foot ctx=ctx />
                        </Show>
                    </Show>
                </div>
            </Show>
        </aside>
    }
}

/// #1022: the scene is edited in the preset that has it, or as a copy here.
#[component]
fn OfAnother(ctx: StreamEditorCtx, owner: Memo<Option<String>>) -> impl IntoView {
    let fork = move |_| {
        if let Some(id) = ctx.selected_scene.get_untracked() {
            ctx.fork_scene(id);
        }
    };
    view! {
        <div class="inside of-another">
            <p>
                {move || format!(
                    "Táto scéna patrí predvoľbe „{}“. Tam sa upravuje a zmení sa všade, kde je zdieľaná.",
                    owner.get().unwrap_or_default(),
                )}
            </p>
            <button
                type="button"
                class="ws-button ws-main"
                data-role="stream-scene-fork"
                title="Urobí kópiu, ktorá patrí len tejto predvoľbe"
                on:click=fork
            >
                "Upraviť samostatne"
            </button>
        </div>
    }
}

#[component]
fn Elements(ctx: StreamEditorCtx) -> impl IntoView {
    let ids = Memo::new(move |_| {
        let ids = |id| {
            ctx.scene(id, |scene| {
                scene.elements.iter().map(|element| element.id).collect()
            })
        };
        ctx.selected_scene.get().and_then(ids).unwrap_or_default()
    });
    let add = move |kind: &'static str| {
        if let Some(scene) = ctx.selected_scene.get_untracked() {
            ctx.add_element(scene, default_element_props(kind));
        }
    };
    let kinds = move || {
        let row = move |(kind, name, drawing): (&'static str, &'static str, &'static str)| {
            view! {
                <button
                    type="button"
                    class="ws-row"
                    data-role=format!("stream-add-element-{kind}")
                    on:click=move |_| add(kind)
                >
                    {icon(drawing)}
                    <span>{name}</span>
                </button>
            }
        };
        KINDS.map(row).collect_view()
    };
    let label = || view! { {icon(PLUS)} <span>"Pridať"</span> };
    view! {
        <div class="scenes-head">
            <h2>"Prvky"</h2>
            <Choice ctx=ctx id="add" name="Pridať prvok" label=label>
                {kinds}
            </Choice>
        </div>
        <ul class="elements" data-role="stream-element-list">
            <For
                each=move || ids.get()
                key=|id| *id
                children=move |id| view! { <ElementRow ctx=ctx id=id ids=ids /> }
            />
        </ul>
        <Show when=move || ids.with(Vec::is_empty)>
            <p class="nothing" data-role="stream-element-empty">
                "Scéna je prázdna. Cez „Pridať“ do nej vlož verš, text piesne, obrázok alebo odpočet."
            </p>
        </Show>
    }
}

#[component]
fn ElementRow(ctx: StreamEditorCtx, id: i64, ids: Memo<Vec<i64>>) -> impl IntoView {
    // The kind of an element never changes.
    let kind = untrack(|| ctx.stored_props(id)).map_or("", |props| props.kind_str());
    let (name, drawing) = name_and_drawing(kind);
    let is_chosen = move || ctx.selected_element.get() == Some(id);
    let is_first = move || ids.with(|ids| ids.first() == Some(&id));
    let is_last = move || ids.with(|ids| ids.last() == Some(&id));
    view! {
        <li
            class="element"
            data-role="stream-element"
            data-element-id=id.to_string()
            data-kind=kind
            data-selected=move || bool_attr(is_chosen())
        >
            <button
                type="button"
                class="element-name"
                data-role="stream-element-select"
                aria-current=move || is_chosen().then_some("true")
                on:click=move |_| { ctx.select_element(id); }
            >
                {icon(drawing)}
                <span>{name}</span>
            </button>
            <button
                type="button"
                class="ws-button ws-icon ws-quiet"
                data-role="stream-element-up"
                title="Dozadu"
                aria-label=format!("{name}: dozadu")
                prop:disabled=is_first
                on:click=move |_| ctx.move_element(id, true)
            >
                {icon(UP)}
            </button>
            <button
                type="button"
                class="ws-button ws-icon ws-quiet"
                data-role="stream-element-down"
                title="Dopredu"
                aria-label=format!("{name}: dopredu")
                prop:disabled=is_last
                on:click=move |_| ctx.move_element(id, false)
            >
                {icon(DOWN)}
            </button>
            <button
                type="button"
                class="ws-button ws-icon ws-quiet"
                data-role="stream-element-delete"
                title="Zmazať"
                aria-label=format!("{name}: zmazať")
                on:click=move |_| ctx.delete_element(id)
            >
                {icon(BIN)}
            </button>
        </li>
    }
}

/// „Uložiť“ and „Vrátiť“ stay in sight however far the values scroll.
#[component]
fn Foot(ctx: StreamEditorCtx) -> impl IntoView {
    let is_dirty = Memo::new(move |_| ctx.draft_is_dirty());
    let is_on = Memo::new(move |_| {
        ctx.editing_live() && ctx.selected_scene.get().is_some_and(|id| ctx.is_on(id))
    });
    let error = Memo::new(move |_| {
        ctx.prop_error
            .with(|error| prop_error::message_for(error.as_ref(), ctx.selected_element.get()))
    });
    let words = move || match (is_dirty.get(), is_on.get()) {
        (false, _) => "Uložené",
        (true, false) => "Neuložené zmeny",
        (true, true) => "Neuložené, naživo je starý vzhľad",
    };
    view! {
        <footer class="props-foot" data-dirty=move || bool_attr(is_dirty.get())>
            <Show when=move || error.with(Option::is_some)>
                <p class="refused" role="alert" data-role="stream-prop-error">
                    {move || error.get()}
                </p>
            </Show>
            <span data-role="stream-unsaved">{words}</span>
            <Show when=move || is_dirty.get()>
                <button
                    type="button"
                    class="ws-button"
                    data-role="stream-prop-restore"
                    on:click=move |_| ctx.restore_draft()
                >
                    "Vrátiť"
                </button>
            </Show>
            <button
                type="button"
                class="ws-button ws-main"
                data-role="stream-prop-save"
                data-dirty=move || bool_attr(is_dirty.get())
                prop:disabled=move || !is_dirty.get()
                on:click=move |_| ctx.save_draft()
            >
                "Uložiť"
            </button>
        </footer>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_that_can_be_added_has_a_name_and_a_drawing_of_its_own() {
        for (kind, name, drawing) in KINDS {
            assert_eq!(default_element_props(kind).kind_str(), kind);
            assert_eq!(name_and_drawing(kind), (name, drawing));
        }
        assert_eq!(name_and_drawing("later").0, "Prvok");
    }
}
