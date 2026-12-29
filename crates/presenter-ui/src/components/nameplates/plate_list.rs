//! The shared plate-list views (#871): the virtual "Pieseň" row, the person
//! rows and the form for a new one, over a [`NameplateStore`].
//!
//! Used by the stream editor's Menovky and the operator's Menovky.
//! [`RowOptions`] carries what one of the pages adds. A row has one key for the
//! stream: „Zobraziť“, and „Naživo“ (red) while its plate is there, which takes
//! it off. When the plate on the stream has another text than its row, both.

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::stream::nameplates::PlateText as PersonText;
use presenter_core::{ActiveNameplate, NameplateSource};
use wasm_bindgen::JsCast;
use web_sys::{KeyboardEvent, PointerEvent};

use super::drag::{capture, slot_under_pointer, PlateDrag, PRIMARY_BUTTON};
use super::numbering::{beyond_grid, button_title, person_button, SONG_BUTTON};
use super::order::drop_marker;
use super::row_save::{PlateText, RowSave, Why};
use super::save_rules::Texts;
use super::{song_line, NameplateStore};
use crate::components::icon::{icon, BIN, DOWN, HANDLE, PLAY, UP};
use crate::state::saves::page::look_after;
use crate::state::tap_shield::TurningKey;
use crate::utils::dom_attr::bool_attr;

/// A plate for a preview: its source, its id and its two lines.
pub type ToPreview = (NameplateSource, Option<i64>, String, String);

/// What one page adds to the shared rows.
#[derive(Clone, Copy)]
pub struct RowOptions {
    /// The editor's „Prehrať“: plays the plate in its own preview, never on the
    /// stream. The operator's page has none.
    pub preview: Option<Callback<ToPreview>>,
    /// After a plate was taken off (the editor clears its preview too).
    pub after_hide: Option<Callback<()>>,
    /// Each row shows its Stream Deck button (#870): only the output `stream` has
    /// them.
    pub numbered: Signal<bool>,
}

/// Take the plate off the stream, then what the page adds.
fn hide(store: NameplateStore, options: RowOptions) {
    store.hide();
    if let Some(after) = options.after_hide {
        after.run(());
    }
}

/// The keys of a row for the stream.
#[component]
fn OnStream(
    show_role: &'static str,
    /// Its plate is on the stream.
    is_on: Memo<bool>,
    /// With the text that the row has.
    #[prop(into)]
    is_same: Signal<bool>,
    show: Callback<()>,
    hide: Callback<()>,
) -> impl IntoView {
    let key = TurningKey::new(move || ((), is_on.get()));
    view! {
        <Show when=move || !is_on.get() || !is_same.get()>
            <button
                type="button"
                class="ws-button"
                data-role=show_role
                aria-disabled=move || key.rests()
                on:click=move |ev| if key.takes(&ev) { show.run(()) }
            >
                {move || if is_on.get() { "Zobraziť znova" } else { "Zobraziť" }}
            </button>
        </Show>
        <Show when=move || is_on.get()>
            <Off key=key hide=hide />
        </Show>
    }
}

/// „Naživo“: it takes the plate off the stream.
#[component]
fn Off(key: TurningKey, hide: Callback<()>) -> impl IntoView {
    view! {
        <button
            type="button"
            class="ws-button puts-live"
            data-role="stream-nameplate-hide"
            aria-pressed="true"
            title="Zložiť zo streamu"
            aria-disabled=move || key.rests()
            on:click=move |ev| if key.takes(&ev) { hide.run(()) }
        >
            "Naživo"
        </button>
    }
}

/// A person's plate that is on the stream while the list has no such person: it
/// was deleted, here or elsewhere. It can be taken off all the same.
#[component]
pub fn LooseNameplate(store: NameplateStore, options: RowOptions) -> impl IntoView {
    let shown = Memo::new(move |_| {
        // Before the list came it is not known who is in it.
        let active = store.active.get().filter(|_| store.is_listed.get())?;
        let is_song = active.source == NameplateSource::Song;
        (!is_song && !store.has_plate(active.nameplate_id))
            .then_some((active.primary, active.secondary))
    });
    let is_there = Memo::new(move |_| shown.with(Option::is_some));
    let words = move || {
        let (name, role) = shown.get().unwrap_or_default();
        song_line(&name, &role)
    };
    let key = TurningKey::new(move || ((), is_there.get()));
    view! {
        <Show when=move || is_there.get()>
            <div class="plate is-song" data-role="stream-nameplate-loose" data-active="true">
                <span class="plate-song">
                    <b>{words}</b>
                    <span>"Je na streame, ale v zozname nie je."</span>
                </span>
                <span class="plate-keys">
                    <Off key=key hide=Callback::new(move |()| hide(store, options)) />
                </span>
            </div>
        </Show>
    }
}

/// The plate of the song that is on: its texts come with the song.
#[component]
pub fn NameplateSongRow(store: NameplateStore, options: RowOptions) -> impl IntoView {
    let on_air = Memo::new(move |_| {
        let active = store.active.get()?;
        (active.source == NameplateSource::Song).then_some((active.primary, active.secondary))
    });
    let is_on = Memo::new(move |_| on_air.with(Option::is_some));
    let is_same = Memo::new(move |_| on_air.get().is_none_or(|shown| shown == store.song.get()));
    let preview = options.preview.map(|preview| {
        let play = move |_| {
            let (name, library) = store.song.get_untracked();
            let name = if name.is_empty() {
                "Názov piesne".to_string()
            } else {
                name
            };
            preview.run((NameplateSource::Song, None, name, library));
        };
        view! {
            <button
                type="button"
                class="ws-button ws-icon ws-quiet"
                data-role="stream-nameplate-song-preview"
                title="Prehrať v ukážke"
                aria-label="Prehrať v ukážke"
                on:click=play
            >
                {icon(PLAY)}
            </button>
        }
    });
    view! {
        <div
            class="plate is-song"
            data-role="stream-nameplate-song"
            data-active=move || bool_attr(is_on.get())
        >
            <Show when=move || options.numbered.get()>
                <span class="plate-no" data-role="stream-nameplate-button" title=button_title(SONG_BUTTON)>
                    {SONG_BUTTON}
                </span>
            </Show>
            <span class="plate-song">
                <b>"Pieseň, ktorá práve ide"</b>
                <span data-role="stream-nameplate-song-live">
                    {move || store.song.with(|(name, library)| song_line(name, library))}
                </span>
            </span>
            <span class="plate-tools">{preview}</span>
            <span class="plate-keys">
                <OnStream
                    show_role="stream-nameplate-song-show"
                    is_on=is_on
                    is_same=is_same
                    show=Callback::new(move |()| store.show_song())
                    hide=Callback::new(move |()| hide(store, options))
                />
            </span>
        </div>
    }
}

/// The person plates in list order, keyed by plate id (a reorder moves rows).
/// Owns the one drag in progress, so every row can show the drop line, and
/// knows its rows: what is typed in them goes when the page is closed.
#[component]
pub fn NameplateRows(store: NameplateStore, options: RowOptions) -> impl IntoView {
    let rows = StoredValue::new(HashMap::<i64, RowSave>::new());
    look_after(store, move || {
        rows.with_value(|rows| {
            for row in rows.values() {
                row.commit(Why::PageHidden);
            }
        });
    });
    let drag = RwSignal::new(None::<PlateDrag>);
    // #871 review: a plate deleted elsewhere while it is dragged ends its
    // drag. Its handle is gone, so no release or cancel would ever reach it.
    Effect::new(move || {
        let gone = store.plates.with(|list| {
            drag.with_untracked(|d| d.is_some_and(|d| list.iter().all(|p| p.id != d.id)))
        });
        if gone {
            leptos::logging::log!("nameplates: the dragged plate was deleted; drag ended");
            drag.set(None);
        }
    });
    let plate_ids = move || {
        store
            .plates
            .with(|list| list.iter().map(|p| p.id).collect::<Vec<_>>())
    };
    view! {
        <ul class="plates" data-role="stream-nameplate-list">
            <For
                each=plate_ids
                key=|id| *id
                children=move |id| view! { <NameplateRow store=store id=id options=options drag=drag rows=rows /> }
            />
        </ul>
    }
}

/// Enter in a row field commits it, by leaving the field.
fn blur_on_enter(ev: KeyboardEvent) {
    if ev.key() != "Enter" {
        return;
    }
    ev.prevent_default();
    if let Some(input) = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = input.blur();
    }
}

/// One person: the handle, the number, the name and the role (saved as the field
/// is left), and its keys. Under the keyed `<For>` the row is reused across
/// reorders, so its texts and its number are read from the store by id, never
/// captured.
#[component]
fn NameplateRow(
    store: NameplateStore,
    id: i64,
    options: RowOptions,
    drag: RwSignal<Option<PlateDrag>>,
    rows: StoredValue<HashMap<i64, RowSave>>,
) -> impl IntoView {
    // A row's saved text. #871 review: it KEEPS its last value once the plate
    // is missing from the list (an output switch clears the list, a delete
    // elsewhere), so a save made as the row leaves still sends the field the
    // operator did not type in, never "".
    let field = move |pick: fn(&presenter_core::Nameplate) -> String| {
        Memo::new(move |previous: Option<&String>| {
            store
                .plates
                .with(|list| list.iter().find(|p| p.id == id).map(pick))
                .or_else(|| previous.cloned())
                .unwrap_or_default()
        })
    };
    // While a save of the plate is pending, its newest committed text (the
    // list can be older, e.g. in a row rebuilt by an output switch).
    let pending =
        move |pick: fn(Texts) -> String| Memo::new(move |_| store.pending_texts(id).map(pick));
    let name = PlateText::new(field(|p| p.primary_text.clone()), pending(|(name, _)| name));
    let role = PlateText::new(
        field(|p| p.secondary_text.clone()),
        pending(|(_, role)| role),
    );
    let save = RowSave::new(store, id, name, role);
    rows.update_value(|rows| {
        rows.insert(id, save);
    });
    // The row leaving the list hands its drafts over or reports them.
    on_cleanup(move || {
        let _ = rows.try_update_value(|rows| rows.remove(&id));
        save.leave();
    });
    let unsaved = move || save.unsaved();
    let on_air = Memo::new(move |_| match store.active.get()? {
        ActiveNameplate {
            source: NameplateSource::Person,
            nameplate_id: Some(on),
            primary,
            secondary,
            ..
        } if on == id => Some((primary, secondary)),
        _ => None,
    });
    let is_on = Memo::new(move |_| on_air.with(Option::is_some));
    // The plate keeps the text it was shown with.
    let is_same = Memo::new(move |_| {
        let written = (name.shown.get(), role.shown.get());
        on_air.with(|shown| shown.as_ref().is_none_or(|shown| *shown == written))
    });
    // The row's POSITION (its Stream Deck button, the drop line), which a
    // reorder or a delete elsewhere changes while the id (the key) stays.
    let position = Memo::new(move |_| {
        store
            .plates
            .with(|list| list.iter().position(|p| p.id == id))
    });
    let button = move || position.get().map(person_button);
    let beyond = move || button().is_some_and(beyond_grid);
    let dragging = move || drag.with(|d| d.is_some_and(|d| d.id == id));
    // The drop line on this row, measured on the list as it is NOW: the
    // dragged plate's place is looked up, so a plate deleted (or moved)
    // elsewhere mid-drag never leaves a stale line (#871 review).
    let marker = move || {
        let d = drag.get().filter(|d| d.id != id)?;
        let pos = position.get()?;
        store.plates.with(|list| {
            let from = list.iter().position(|p| p.id == d.id)?;
            drop_marker(from, d.slot, pos, list.len())
        })
    };

    // Drag by the handle (pointer events: mouse, finger, pen).
    let on_down = move |ev: PointerEvent| {
        if ev.button() != PRIMARY_BUTTON || !capture(&ev) {
            return;
        }
        ev.prevent_default();
        if let Some(from) = position.get_untracked() {
            drag.set(Some(PlateDrag { id, slot: from }));
        }
    };
    let on_move = move |ev: PointerEvent| {
        let Some(current) = drag.get_untracked().filter(|d| d.id == id) else {
            return;
        };
        // No button held any more (a lost release): the drag must end.
        if ev.buttons() == 0 {
            drag.set(None);
            return;
        }
        if let Some(slot) = slot_under_pointer(&ev) {
            if slot != current.slot {
                drag.set(Some(PlateDrag { slot, ..current }));
            }
        }
    };
    let on_up = move |ev: PointerEvent| {
        let Some(current) = drag.get_untracked().filter(|d| d.id == id) else {
            return;
        };
        drag.set(None);
        let slot = slot_under_pointer(&ev).unwrap_or(current.slot);
        store.drop_at(id, slot);
    };
    let on_cancel = move |_: PointerEvent| {
        if drag.get_untracked().is_some_and(|d| d.id == id) {
            drag.set(None);
        }
    };
    // The handle also moves the plate from the keyboard.
    let on_handle_key = move |ev: KeyboardEvent| match ev.key().as_str() {
        "ArrowUp" => {
            ev.prevent_default();
            store.move_plate(id, true);
        }
        "ArrowDown" => {
            ev.prevent_default();
            store.move_plate(id, false);
        }
        _ => {}
    };

    let preview = options.preview.map(|preview| {
        let play = move |_| {
            preview.run((
                NameplateSource::Person,
                Some(id),
                name.value(),
                role.value(),
            ))
        };
        view! {
            <button
                type="button"
                class="ws-button ws-icon ws-quiet"
                data-role="stream-nameplate-preview"
                title="Prehrať v ukážke"
                aria-label="Prehrať v ukážke"
                on:click=play
            >
                {icon(PLAY)}
            </button>
        }
    });

    view! {
        <li
            class="plate"
            data-role="stream-nameplate"
            data-nameplate-id=id.to_string()
            data-active=move || bool_attr(is_on.get())
            data-beyond-grid=move || options.numbered.get().then(|| bool_attr(beyond()))
            data-dragging=move || bool_attr(dragging())
            data-drop=marker
            data-unsaved=move || bool_attr(unsaved())
        >
            <button
                type="button"
                class="plate-handle"
                data-role="stream-nameplate-drag"
                title="Potiahni menovku na iné miesto (alebo šípkami hore a dole)"
                aria-label="Presunúť menovku"
                on:pointerdown=on_down
                on:pointermove=on_move
                on:pointerup=on_up
                on:pointercancel=on_cancel
                on:lostpointercapture=on_cancel
                on:keydown=on_handle_key
            >
                {icon(HANDLE)}
            </button>
            <Show when=move || options.numbered.get()>
                <span
                    class="plate-no"
                    data-role="stream-nameplate-button"
                    title=move || button().map(button_title).unwrap_or_default()
                >
                    {move || button().map(|b| b.to_string()).unwrap_or_default()}
                </span>
            </Show>
            <span class="plate-texts">
                <input type="text" class="plate-name" data-role="stream-nameplate-name" aria-label="Meno"
                    prop:value=move || name.shown.get()
                    on:input=move |ev| {
                        name.draft.set(Some(event_target_value(&ev)));
                        save.touched();
                    }
                    on:keydown=blur_on_enter
                    on:blur=move |ev| save.commit_on_leave(event_target(&ev)) />
                <input type="text" class="plate-role" data-role="stream-nameplate-role" aria-label="Pozícia"
                    placeholder="pozícia"
                    prop:value=move || role.shown.get()
                    on:input=move |ev| {
                        role.draft.set(Some(event_target_value(&ev)));
                        save.touched();
                    }
                    on:keydown=blur_on_enter
                    on:blur=move |ev| save.commit_on_leave(event_target(&ev)) />
                <Show when=unsaved>
                    <span class="plate-unsaved" data-role="stream-nameplate-unsaved"
                        title="Text sa neuložil. Uloží sa znova po obnovení siete alebo návrate na stránku, po stlačení Zobraziť alebo keď pole opustíš.">
                        "neuložené"
                    </span>
                </Show>
            </span>
            <span class="plate-tools">
                {preview}
                <button type="button" class="ws-button ws-icon ws-quiet" data-role="stream-nameplate-up"
                    title="Vyššie" aria-label="Vyššie" on:click=move |_| store.move_plate(id, true)>{icon(UP)}</button>
                <button type="button" class="ws-button ws-icon ws-quiet" data-role="stream-nameplate-down"
                    title="Nižšie" aria-label="Nižšie" on:click=move |_| store.move_plate(id, false)>{icon(DOWN)}</button>
                <button type="button" class="ws-button ws-icon ws-quiet" data-role="stream-nameplate-delete"
                    title="Zmazať" aria-label="Zmazať menovku" on:click=move |_| store.delete(id)>{icon(BIN)}</button>
            </span>
            <span class="plate-keys">
                <OnStream
                    show_role="stream-nameplate-show"
                    is_on=is_on
                    is_same=is_same
                    show=Callback::new(move |()| save.show())
                    hide=Callback::new(move |()| hide(store, options))
                />
            </span>
        </li>
    }
}

/// A new person, at the end of the list: name and role, added with the key or
/// Enter.
#[component]
pub fn NameplateAddForm(store: NameplateStore) -> impl IntoView {
    let new_name = RwSignal::new(String::new());
    let new_role = RwSignal::new(String::new());
    let add = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        // The fields are free for the next one at once. What the server refused is
        // written there again, unless somebody writes there already.
        let refused = move |text: PersonText| {
            let is_free = |field: RwSignal<String>| {
                field.try_with_untracked(String::is_empty).unwrap_or(false)
            };
            if is_free(new_name) && is_free(new_role) {
                new_name.set(text.primary_text);
                new_role.set(text.secondary_text);
            }
        };
        if store.add(new_name.get_untracked(), new_role.get_untracked(), refused) {
            new_name.set(String::new());
            new_role.set(String::new());
        }
    };
    view! {
        <form class="plate-new" data-role="stream-nameplate-add" on:submit=add>
            <input type="text" class="ws-field" placeholder="Meno" aria-label="Meno novej menovky"
                data-role="stream-nameplate-new-name" autocomplete="off"
                prop:value=move || new_name.get()
                on:input=move |ev| new_name.set(event_target_value(&ev)) />
            <input type="text" class="ws-field" placeholder="Pozícia, napríklad pastor" aria-label="Pozícia novej menovky"
                data-role="stream-nameplate-new-role" autocomplete="off"
                prop:value=move || new_role.get()
                on:input=move |ev| new_role.set(event_target_value(&ev)) />
            <button type="submit" class="ws-button" data-role="stream-nameplate-add-submit">
                "Pridať menovku"
            </button>
        </form>
    }
}
