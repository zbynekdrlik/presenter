//! The uploaded files of an element in the order they play (#1202): photographs
//! and videos as small pictures, songs as rows with their names.
//!
//! A pressed one is chosen, and its name and keys stand under the list. It changes
//! its place by these keys, by the arrows of the keyboard, or by being dragged: a
//! mouse drags any of them, a finger only the chosen one, because the others let
//! the page scroll. While it is dragged the list is already in the new order; the
//! draft gets it when it is let go.

use leptos::html::{Div, Ul};
use leptos::prelude::*;
use presenter_core::PlaybackPart;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, KeyboardEvent, Node, PointerEvent};

use super::fields::Value;
use super::playback_fields::role_of;
use super::uploaded::{Known, Library};
use super::uploaded_files::Uploads;
use crate::components::icon::{icon, BACK, BIN, DOWN, FORWARD, PICTURE, PLAY, UP};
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

fn at_of(list: &[String], what: &Place) -> Option<usize> {
    places(list).iter().position(|place| place == what)
}

fn moved<T: Clone>(list: &[T], from: usize, to: usize) -> Vec<T> {
    let mut list = list.to_vec();
    if from < list.len() && to < list.len() {
        let one = list.remove(from);
        list.insert(to, one);
    }
    list
}

/// It is named by its place before the drag: the list can change meanwhile, when a
/// file arrives or somebody else saves theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drag {
    what: Place,
    to: usize,
}

impl Drag {
    fn done(&self, list: &[String]) -> Option<Vec<String>> {
        let last = list.len().checked_sub(1)?;
        Some(moved(list, at_of(list, &self.what)?, self.to.min(last)))
    }
}

#[derive(Clone)]
struct Press {
    pointer: i32,
    x: f64,
    y: f64,
    what: Place,
}

#[derive(Clone, Copy)]
struct Files {
    uploads: Uploads,
    list: Value<Vec<String>>,
    library: Library,
    /// As it is seen, with the dragged one where the pointer is.
    places: Memo<Vec<Place>>,
    drag: RwSignal<Option<Drag>>,
    press: StoredValue<Option<Press>>,
    chosen: RwSignal<Option<Place>>,
    element: NodeRef<Ul>,
    /// The line with the name of the chosen one, which lies over the lower edge.
    line: NodeRef<Div>,
}

impl Files {
    fn chosen_at(self) -> Option<usize> {
        self.chosen.with(|chosen| {
            let chosen = chosen.as_ref()?;
            let is_it = |place: &Place| place == chosen;
            self.places.with(|places| places.iter().position(is_it))
        })
    }

    fn chosen_at_now(self) -> Option<usize> {
        untrack(|| self.chosen_at())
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
        let from = self.chosen_at_now()?;
        let to = from.checked_add_signed(by)?;
        if to >= self.places.with_untracked(Vec::len) {
            return None;
        }
        self.put(from, to);
        self.choose_at(to);
        Some(to)
    }

    /// Another one that is chosen stays chosen.
    fn take_away(self, at: usize) {
        let Self { uploads, list, .. } = self;
        let chosen = self.chosen_at_now().filter(|chosen| *chosen != at);
        let mut files = list.now.get_untracked();
        let id = files.remove(at);
        let name = untrack(|| self.library.name(&id));
        list.set.run(files);
        match chosen {
            Some(chosen) => self.choose_at(chosen - usize::from(chosen > at)),
            None => self.chosen.set(None),
        }
        uploads.say_taken(format!("Odobraté zo zoznamu: {name}"), move || {
            let mut files = list.now.get_untracked();
            files.insert(at.min(files.len()), id.clone());
            list.set.run(files);
        });
    }

    fn take_all_away(self) {
        let Self { uploads, list, .. } = self;
        let all = list.now.get_untracked();
        self.chosen.set(None);
        list.set.run(Vec::new());
        uploads.say_taken("Zoznam je prázdny.".to_string(), move || {
            let since = list.now.get_untracked();
            list.set.run([all.clone(), since].concat());
        });
    }

    /// The chosen one is seen wherever it goes, and the line with its name does not
    /// lie over it. The room for that line is `scroll-margin` in the sheet; a browser
    /// that finds the whole row in the window does not look at it by itself.
    fn keep_in_sight(self) {
        let at = Memo::new(move |_| self.chosen_at());
        Effect::new(move |_| {
            let Some(at) = at.get() else {
                return;
            };
            request_animation_frame(move || {
                let line = self.line.try_get_untracked().flatten();
                let (Some(row), Some(line)) = (self.rows().get(at).cloned(), line) else {
                    return;
                };
                let seen_to = line.get_bounding_client_rect().top();
                let is_covered = row.get_bounding_client_rect().bottom() > seen_to;
                let how = web_sys::ScrollIntoViewOptions::new();
                how.set_block(if is_covered {
                    web_sys::ScrollLogicalPosition::End
                } else {
                    web_sys::ScrollLogicalPosition::Nearest
                });
                row.scroll_into_view_with_scroll_into_view_options(&how);
            });
        });
    }

    // ---- The pointer ------------------------------------------------------

    fn rows(self) -> Vec<Element> {
        let Some(list) = self.element.try_get_untracked().flatten() else {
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
        let is_chosen = self.chosen_at_now() == Some(at);
        if ev.pointer_type() == "mouse" || is_chosen {
            let what = self.places.with_untracked(|places| places.get(at).cloned());
            self.press.set_value(what.map(|what| Press {
                pointer: ev.pointer_id(),
                x: f64::from(ev.client_x()),
                y: f64::from(ev.client_y()),
                what,
            }));
        }
    }

    fn on_move(self, ev: &PointerEvent) {
        let press = self.press.get_value();
        let Some(press) = press.filter(|press| press.pointer == ev.pointer_id()) else {
            return;
        };
        if ev.buttons() == 0 {
            // It was let go where the page did not hear it.
            self.give_up();
            return;
        }
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let now = self.drag.get_untracked();
        if now.is_none() {
            if (x - press.x).hypot(y - press.y) < DRAG_PX {
                return;
            }
            // The list keeps the pointer and hears Escape: the dragged row itself
            // moves in the page, and with that it loses both.
            if let Some(list) = self.element.get_untracked() {
                let _ = list.set_pointer_capture(press.pointer);
                let as_it_is = web_sys::FocusOptions::new();
                as_it_is.set_prevent_scroll(true);
                let _ = list.focus_with_options(&as_it_is);
            }
        }
        let was = now.as_ref().map(|drag| drag.to);
        let from = || {
            self.list
                .now
                .with_untracked(|list| at_of(list, &press.what))
        };
        let Some(to) = self.under(x, y).or(was).or_else(from) else {
            return;
        };
        if was != Some(to) {
            let what = press.what.clone();
            self.drag.set(Some(Drag { what, to }));
            self.choose_at(to);
        }
    }

    /// Let go: the draft gets the order that is seen.
    fn on_up(self) {
        self.press.set_value(None);
        if let Some(drag) = self.drag.get_untracked() {
            if let Some(list) = self.list.now.with_untracked(|list| drag.done(list)) {
                self.list.set.run(list);
            }
            self.drag.set(None);
            self.focus_on(self.chosen_at_now());
        }
    }

    fn give_up(self) {
        self.press.set_value(None);
        if let Some(drag) = self.drag.get_untracked() {
            self.drag.set(None);
            self.chosen.set(Some(drag.what));
            self.focus_on(self.chosen_at_now());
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

    /// True when the key was for one of the files: the arrows move the chosen one,
    /// the others go away where they stand.
    fn on_key(self, ev: &KeyboardEvent) -> bool {
        if ev.key() == "Escape" && self.drag.get_untracked().is_some() {
            self.give_up();
            return true;
        }
        let has_other = ev.ctrl_key() || ev.alt_key() || ev.meta_key() || ev.shift_key();
        let Some(at) = self.row_of(ev.target()).filter(|_| !has_other) else {
            return false;
        };
        if matches!(ev.key().as_str(), "Delete" | "Backspace") {
            self.take_away(at);
            self.focus_on(Some(at));
            return true;
        }
        if self.chosen_at_now() != Some(at) {
            return false;
        }
        let row = self.columns() as isize;
        let by = match ev.key().as_str() {
            "ArrowLeft" => -1,
            "ArrowRight" => 1,
            "ArrowUp" => -row,
            "ArrowDown" => row,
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
pub fn UploadedList(uploads: Uploads) -> impl IntoView {
    let Uploads {
        part,
        list,
        library,
        ..
    } = uploads;
    let drag = RwSignal::new(None::<Drag>);
    let places = Memo::new(move |_| {
        list.now.with(|list| {
            let dragged = drag.with(|drag| drag.as_ref().and_then(|drag| drag.done(list)));
            places(dragged.as_ref().unwrap_or(list))
        })
    });
    let files = Files {
        uploads,
        list,
        library,
        places,
        drag,
        press: StoredValue::new(None),
        chosen: RwSignal::new(None),
        element: NodeRef::new(),
        line: NodeRef::new(),
    };
    files.keep_in_sight();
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
            data-dragging=move || bool_attr(drag.with(Option::is_some))
            tabindex="-1"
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
        <div class="chosen-file" data-role=role_of(part, "chosen") node_ref=files.line>
            <span>{name}</span>
            {step(-1, "Hrať skôr", "earlier", earlier)}
            {step(1, "Hrať neskôr", "later", later)}
            <button
                type="button"
                class="ws-button ws-icon"
                data-role=role_of(part, "take")
                aria-label="Odobrať zo zoznamu"
                title="Odobrať zo zoznamu"
                on:click=move |_| {
                    if let Some(at) = files.chosen_at_now() {
                        files.take_away(at);
                    }
                }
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

    #[test]
    fn a_dragged_file_is_found_also_when_the_list_changed_meanwhile() {
        let what = places(&list("abca"))[3].clone();
        let drag = Drag { what, to: 0 };
        let seen = |ids| drag.done(&list(ids)).map(|list| list.concat());
        assert_eq!(seen("abca").as_deref(), Some("aabc"));
        assert_eq!(seen("abxca").as_deref(), Some("aabxc"));
        assert_eq!(seen("baa").as_deref(), Some("aba"));
        let last = Drag {
            to: 3,
            ..drag.clone()
        };
        let shorter = last.done(&list("aab")).map(|list| list.concat());
        assert_eq!(shorter.as_deref(), Some("aba"));
        assert_eq!(seen("abc"), None, "somebody took it away");
    }
}
