//! The uploaded files of an element in the order they play (#1202): photographs
//! and videos as small pictures, songs as rows with their names.
//!
//! A pressed one is chosen, and its name and keys stand under the list. It changes
//! its place by these keys, by the arrows of the keyboard, or by being dragged: a
//! mouse drags any of them, a finger only the chosen one, because the others let
//! the page scroll. While it is dragged the list is already in the new order; the
//! draft gets it when it is let go.

use leptos::html::Ul;
use leptos::prelude::*;
use presenter_core::PlaybackPart;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, KeyboardEvent, Node, PointerEvent};

use super::fields::Value;
use super::playback_fields::role_of;
use super::uploaded::{Known, Library};
use crate::components::icon::{icon, BACK, BIN, DOWN, FORWARD, PICTURE, PLAY, UP};
use crate::components::talk::{Talk, Undoable};
use crate::utils::dom_attr::bool_attr;

/// A pointer that moves less only presses.
const DRAG_PX: f64 = 6.0;

/// One place of the list. A file may be there more times.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Place {
    id: String,
    nth: usize,
}

fn places(list: &[String]) -> Vec<Place> {
    let nth = |at: usize| list[..at].iter().filter(|id| **id == list[at]).count();
    let place = |(at, id): (usize, &String)| Place {
        id: id.clone(),
        nth: nth(at),
    };
    list.iter().enumerate().map(place).collect()
}

fn moved<T: Clone>(list: &[T], from: usize, to: usize) -> Vec<T> {
    let mut list = list.to_vec();
    if from < list.len() && to < list.len() {
        let one = list.remove(from);
        list.insert(to, one);
    }
    list
}

#[derive(Clone, Copy)]
struct Press {
    pointer: i32,
    x: f64,
    y: f64,
    at: usize,
}

#[derive(Clone, Copy)]
struct Files {
    list: Value<Vec<String>>,
    /// As it is seen, with the dragged one where the pointer is.
    places: Memo<Vec<Place>>,
    /// From where to where one is being dragged.
    drag: RwSignal<Option<(usize, usize)>>,
    press: StoredValue<Option<Press>>,
    chosen: RwSignal<Option<Place>>,
    library: Library,
    talk: Talk,
    /// What „Späť“ would put back into this list.
    taken: StoredValue<Option<Undoable>>,
    element: NodeRef<Ul>,
}

impl Files {
    fn chosen_at(self) -> Option<usize> {
        self.chosen.with(|chosen| {
            let chosen = chosen.as_ref()?;
            let is_it = |place: &Place| place == chosen;
            self.places.with(|places| places.iter().position(is_it))
        })
    }

    fn choose_at(self, at: usize) {
        let place = self.places.with_untracked(|places| places.get(at).cloned());
        self.chosen.set(place);
    }

    fn put(self, from: usize, to: usize) {
        let list = self.list.now.with_untracked(|list| moved(list, from, to));
        self.list.set.run(list);
    }

    /// The chosen one goes `by` places on, if there are so many.
    fn step(self, by: isize) -> Option<usize> {
        let from = untrack(|| self.chosen_at())?;
        let to = from.checked_add_signed(by)?;
        if to >= self.places.with_untracked(Vec::len) {
            return None;
        }
        self.put(from, to);
        self.choose_at(to);
        Some(to)
    }

    fn take_away(self) {
        let Some(at) = untrack(|| self.chosen_at()) else {
            return;
        };
        let mut list = self.list.now.get_untracked();
        let id = list.remove(at);
        self.chosen.set(None);
        self.list.set.run(list);
        let name = untrack(|| self.library.name(&id));
        let undo = move || {
            let mut list = self.list.now.get_untracked();
            list.insert(at.min(list.len()), id.clone());
            self.list.set.run(list);
        };
        self.said(format!("Odobraté zo zoznamu: {name}"), undo);
    }

    fn take_all_away(self) {
        let all = self.list.now.get_untracked();
        self.chosen.set(None);
        self.list.set.run(Vec::new());
        let undo = move || {
            let since = self.list.now.get_untracked();
            self.list.set.run([all.clone(), since].concat());
        };
        self.said("Zoznam je prázdny.".to_string(), undo);
    }

    fn said(self, words: String, undo: impl Fn() + Send + Sync + 'static) {
        let undoable = self.talk.undoable(words, undo);
        self.taken.set_value(Some(undoable));
    }

    // ---- The pointer ------------------------------------------------------

    fn rows(self) -> Vec<Element> {
        let Some(list) = self.element.get_untracked() else {
            return Vec::new();
        };
        let Ok(rows) = list.query_selector_all(":scope > li") else {
            return Vec::new();
        };
        let rows = (0..rows.length()).filter_map(|at| rows.item(at));
        rows.filter_map(|row| row.dyn_into().ok()).collect()
    }

    fn row_of(self, target: Option<web_sys::EventTarget>) -> Option<usize> {
        let node = target?.dyn_into::<Node>().ok()?;
        self.rows().iter().position(|row| row.contains(Some(&node)))
    }

    /// The place under the pointer. All rows are equally large, so it is the same
    /// place whichever file is there. Over the first or under the last one it is
    /// that one.
    fn under(self, x: f64, y: f64) -> Option<usize> {
        let boxes: Vec<_> = self
            .rows()
            .iter()
            .map(Element::get_bounding_client_rect)
            .collect();
        let inside = |at: &web_sys::DomRect| {
            (at.left()..at.right()).contains(&x) && (at.top()..at.bottom()).contains(&y)
        };
        let last = boxes.len().checked_sub(1)?;
        if y < boxes[0].top() {
            return Some(0);
        }
        if y > boxes[last].bottom() || (y > boxes[last].top() && x > boxes[last].right()) {
            return Some(last);
        }
        boxes.iter().position(inside)
    }

    fn on_down(self, ev: &PointerEvent) {
        if ev.button() != 0 || !ev.is_primary() {
            return;
        }
        let Some(at) = self.row_of(ev.target()) else {
            return;
        };
        let is_chosen = untrack(|| self.chosen_at()) == Some(at);
        if ev.pointer_type() == "mouse" || is_chosen {
            self.press.set_value(Some(Press {
                pointer: ev.pointer_id(),
                x: f64::from(ev.client_x()),
                y: f64::from(ev.client_y()),
                at,
            }));
        }
    }

    fn on_move(self, ev: &PointerEvent) {
        let press = self.press.get_value();
        let Some(press) = press.filter(|press| press.pointer == ev.pointer_id()) else {
            return;
        };
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let now = self.drag.get_untracked();
        if now.is_none() {
            if (x - press.x).hypot(y - press.y) < DRAG_PX {
                return;
            }
            // The list keeps the pointer: the dragged row itself moves in the page.
            if let Some(list) = self.element.get_untracked() {
                let _ = list.set_pointer_capture(press.pointer);
            }
            self.choose_at(press.at);
        }
        let to = self.under(x, y);
        let to = to.unwrap_or(now.map_or(press.at, |(_, to)| to));
        if now != Some((press.at, to)) {
            self.drag.set(Some((press.at, to)));
            self.choose_at(to);
            if let Some(row) = self.rows().get(to) {
                let near = web_sys::ScrollIntoViewOptions::new();
                near.set_block(web_sys::ScrollLogicalPosition::Nearest);
                row.scroll_into_view_with_scroll_into_view_options(&near);
            }
        }
    }

    /// Let go: the draft gets the order that is seen.
    fn on_up(self) {
        self.press.set_value(None);
        if let Some((from, to)) = self.drag.get_untracked() {
            self.put(from, to);
            self.drag.set(None);
        }
    }

    fn give_up(self) {
        self.press.set_value(None);
        if let Some((from, _)) = self.drag.get_untracked() {
            self.drag.set(None);
            self.choose_at(from);
        }
    }

    // ---- The keyboard -----------------------------------------------------

    /// So many of them stand in one line.
    fn columns(self) -> usize {
        let tops = self
            .rows()
            .iter()
            .map(|row| row.get_bounding_client_rect().top())
            .collect::<Vec<_>>();
        let first = tops.first().copied();
        let in_first = tops.iter().take_while(|top| Some(**top) == first);
        in_first.count().max(1)
    }

    /// True when the key was for the chosen file.
    fn on_key(self, ev: &KeyboardEvent) -> bool {
        if ev.key() == "Escape" && self.drag.get_untracked().is_some() {
            self.give_up();
            return true;
        }
        let at = untrack(|| self.chosen_at());
        let has_other = ev.ctrl_key() || ev.alt_key() || ev.meta_key() || ev.shift_key();
        if at.is_none() || at != self.row_of(ev.target()) || has_other {
            return false;
        }
        let row = self.columns() as isize;
        let by = match ev.key().as_str() {
            "ArrowLeft" => -1,
            "ArrowRight" => 1,
            "ArrowUp" => -row,
            "ArrowDown" => row,
            "Delete" | "Backspace" => {
                self.take_away();
                self.focus_on(at);
                return true;
            }
            _ => return false,
        };
        self.focus_on(self.step(by));
        true
    }

    /// A row that moved or went lost the focus.
    fn focus_on(self, at: Option<usize>) {
        let Some(at) = at else {
            return;
        };
        request_animation_frame(move || {
            let Some(places) = self.places.try_with_untracked(Vec::len) else {
                return;
            };
            let rows = self.rows();
            let row = rows.get(at.min(places.saturating_sub(1)));
            let key = row.and_then(|row| row.query_selector("button").ok().flatten());
            if let Some(key) = key.and_then(|key| key.dyn_into::<HtmlElement>().ok()) {
                let _ = key.focus();
            }
        });
    }
}

#[component]
pub fn UploadedList(
    part: PlaybackPart,
    list: Value<Vec<String>>,
    library: Library,
    talk: Talk,
) -> impl IntoView {
    let drag = RwSignal::new(None);
    let places = Memo::new(move |_| {
        list.now.with(|list| match drag.get() {
            Some((from, to)) => places(&moved(list, from, to)),
            None => places(list),
        })
    });
    let files = Files {
        list,
        places,
        drag,
        press: StoredValue::new(None),
        chosen: RwSignal::new(None),
        library,
        talk,
        taken: StoredValue::new(None),
        element: NodeRef::new(),
    };
    // „Späť“ would put it into the list of another element.
    on_cleanup(move || {
        if let Some(taken) = files.taken.try_get_value().flatten() {
            talk.withdraw(taken);
        }
    });
    let class = match part {
        PlaybackPart::Pictures => "tiles",
        PlaybackPart::Songs => "songs-to-play",
    };
    let on_key = move |ev: KeyboardEvent| {
        if files.on_key(&ev) {
            ev.prevent_default();
            ev.stop_propagation();
        }
    };
    let line = move || list.now.with(|list| library.line(part, list));
    view! {
        <ul
            class=class
            data-role=role_of(part, "files")
            data-dragging=move || bool_attr(drag.get().is_some())
            node_ref=files.element
            on:pointerdown=move |ev| files.on_down(&ev)
            on:pointermove=move |ev| files.on_move(&ev)
            on:pointerup=move |_| files.on_up()
            on:pointercancel=move |_| files.give_up()
            on:keydown=on_key
        >
            <For each=move || places.get() key=Place::clone let:place>
                <li><FileOfList part=part place=place files=files /></li>
            </For>
        </ul>
        <Show when=move || files.chosen_at().is_some()>
            <ChosenFile part=part files=files />
        </Show>
        <div class="folder-state">
            <span data-role=role_of(part, "status") data-state=move || line().state>
                {move || line().text}
            </span>
            <button
                type="button"
                class="ws-button"
                data-role=role_of(part, "take-all")
                on:click=move |_| files.take_all_away()
            >
                "Odobrať všetky"
            </button>
        </div>
    }
}

#[component]
fn FileOfList(part: PlaybackPart, place: Place, files: Files) -> impl IntoView {
    let id = StoredValue::new(place.id.clone());
    let place = StoredValue::new(place);
    let known = Memo::new(move |_| files.library.get(&id.get_value()));
    let name = move || files.library.name(&id.get_value());
    let nr = Memo::new(move |_| {
        let is_it = |one: &Place| place.with_value(|place| place == one);
        let at = files.places.with(|places| places.iter().position(is_it));
        at.map_or(0, |at| at + 1)
    });
    let is_chosen = Memo::new(move |_| {
        files
            .chosen
            .with(|chosen| place.with_value(|place| chosen.as_ref() == Some(place)))
    });
    let press = move |_| {
        let new = (!is_chosen.get_untracked()).then(|| place.get_value());
        files.chosen.set(new);
    };
    let state = move || {
        known.with(|known| match known {
            Known::Reading => "reading",
            Known::Here(_) => "here",
            Known::Gone => "gone",
        })
    };
    let picture = move || {
        let (small, is_film) = known.with(|known| match known {
            Known::Here(stored) => (stored.small.clone(), stored.is_film),
            _ => (None, false),
        });
        let drawing = if is_film { PLAY } else { PICTURE };
        match small {
            Some(small) => view! {
                <img src=small alt="" draggable="false" />
                {is_film.then(|| view! { <span class="is-film">{icon(PLAY)}</span> })}
            }
            .into_any(),
            None => view! {
                <span class="no-picture">{icon(drawing)} <small>{name}</small></span>
            }
            .into_any(),
        }
    };
    let content = match part {
        PlaybackPart::Pictures => picture.into_any(),
        PlaybackPart::Songs => view! { <i>{move || nr.get()}</i> <span>{name}</span> }.into_any(),
    };
    view! {
        <button
            type="button"
            data-role=role_of(part, "file")
            data-state=state
            aria-pressed=move || is_chosen.get().to_string()
            aria-label=move || format!("{}. {}", nr.get(), name())
            title=name
            on:click=press
        >
            {content}
        </button>
    }
}

/// The name of the chosen file and what can be done with it.
#[component]
fn ChosenFile(part: PlaybackPart, files: Files) -> impl IntoView {
    let name = move || {
        let chosen = files.chosen.get();
        chosen.map_or(String::new(), |place| files.library.name(&place.id))
    };
    let cannot = move |by: isize| {
        let to = files.chosen_at().and_then(|at| at.checked_add_signed(by));
        to.is_none_or(|to| to >= files.places.with(Vec::len))
    };
    let (earlier, later) = match part {
        PlaybackPart::Pictures => (BACK, FORWARD),
        PlaybackPart::Songs => (UP, DOWN),
    };
    let step = move |by: isize, label: &'static str, role: &str, drawing: &'static str| {
        view! {
            <button
                type="button"
                class="ws-button ws-icon"
                data-role=role_of(part, role)
                aria-label=label
                title=label
                prop:disabled=move || cannot(by)
                on:click=move |_| {
                    files.step(by);
                }
            >
                {icon(drawing)}
            </button>
        }
    };
    view! {
        <div class="chosen-file" data-role=role_of(part, "chosen")>
            <span>{name}</span>
            {step(-1, "Hrať skôr", "earlier", earlier)}
            {step(1, "Hrať neskôr", "later", later)}
            <button
                type="button"
                class="ws-button ws-icon"
                data-role=role_of(part, "take")
                aria-label="Odobrať zo zoznamu"
                title="Odobrať zo zoznamu"
                on:click=move |_| files.take_away()
            >
                {icon(BIN)}
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ids: &str) -> Vec<String> {
        ids.chars().map(String::from).collect()
    }

    #[test]
    fn a_file_that_is_there_twice_has_two_places() {
        let places = places(&list("abaa"));
        let named: Vec<(&str, usize)> = places.iter().map(|p| (p.id.as_str(), p.nth)).collect();
        assert_eq!(named, [("a", 0), ("b", 0), ("a", 1), ("a", 2)]);
    }

    #[test]
    fn a_moved_file_stands_where_it_was_put_and_the_others_make_room() {
        let after = |from, to| moved(&list("abcd"), from, to).concat();
        assert_eq!(after(0, 2), "bcad");
        assert_eq!(after(3, 0), "dabc");
        assert_eq!(after(1, 1), "abcd");
        // The list became shorter meanwhile.
        assert_eq!(after(1, 4), "abcd");
        assert_eq!(after(4, 1), "abcd");
    }
}
