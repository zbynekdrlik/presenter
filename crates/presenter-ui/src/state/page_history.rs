//! The entries of the tab's history. A phone's own Back closes what lies over the
//! page, the topmost thing first, and only then goes to the section before.
//!
//! So each thing that lies over the page has an entry of its own, and an entry
//! says what lies there on it. Nobody else writes into the history and nobody
//! counts the steps, because a step back is not done when the browser is told of
//! it: whenever the page changes and whenever the browser has moved, the entry is
//! compared with the page and brought to it ([`next_step`]).

use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::state::tap_shield::TapShield;

/// What can lie over the page of a phone, the lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Song,
    Prepared,
    /// A scene of the stream's editor.
    Scene,
    /// A sheet from the lower edge: "Viac", or a menu of the editor.
    Sheet,
    /// A dialog or a question; one can lie over another.
    Box,
}

impl Thing {
    const ALL: [Self; 5] = [
        Self::Song,
        Self::Prepared,
        Self::Scene,
        Self::Sheet,
        Self::Box,
    ];

    /// What the entries call it.
    const fn name(self) -> &'static str {
        match self {
            Self::Song => "song",
            Self::Prepared => "prepared",
            Self::Scene => "scene",
            Self::Sheet => "sheet",
            Self::Box => "boxes",
        }
    }

    /// It is gone for good when its section is left. A song is still open when
    /// the operator comes back to Piesne.
    const fn is_passing(self) -> bool {
        matches!(self, Self::Sheet | Self::Box)
    }
}

/// A page whose Back closes what lies over it.
pub trait Page: Copy + Send + Sync + 'static {
    /// Back goes to the section before. Where it does not, the address only says
    /// what is shown, for a bookmark and a reload.
    const SECTIONS_ARE_STEPS: bool = true;
    /// The address of what is shown.
    fn address(self) -> String;
    /// The address of the tab, as far as [`Self::address`] names it.
    fn address_here() -> String {
        crate::utils::window::current_pathname()
    }
    /// What lies over it, the lowest first; on a computer nothing does.
    fn over(self) -> Vec<Thing>;
    /// How many dialogs and questions are open, on a computer too.
    fn boxes(self) -> usize;
    /// The browser went to another address of the page: its section is shown, and
    /// what was asked or opened in the one before is gone.
    fn go_to(self, address: &str);
    /// Back took `thing` away.
    fn close(self, thing: Thing);
    /// The entry has `thing`: the page was loaded again, or the browser came back
    /// to it. What cannot be opened again stays closed.
    fn open(self, thing: Thing);
}

/// What an entry says, and what the page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Entry {
    address: String,
    over: Vec<Thing>,
}

impl Entry {
    /// The entry the tab is on; one that is not ours has nothing over the page.
    fn here<P: Page>() -> Self {
        let state = history().and_then(|history| history.state().ok());
        let state = state.unwrap_or(JsValue::NULL);
        let count = |thing: &Thing| {
            let said = js_sys::Reflect::get(&state, &thing.name().into());
            said.ok().and_then(|said| said.as_f64()).unwrap_or(0.0) as usize
        };
        Self {
            address: P::address_here(),
            over: Thing::ALL
                .iter()
                .flat_map(|thing| std::iter::repeat_n(*thing, count(thing)))
                .collect(),
        }
    }

    /// How many of the lowest things both have.
    fn common(&self, other: &Self) -> usize {
        let pairs = self.over.iter().zip(&other.over);
        pairs.take_while(|(one, two)| one == two).count()
    }
}

/// One step that brings the entry closer to the page.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Back over the entries of so many things.
    Back(usize),
    /// Another section. Picked in the sheet, it takes the place of its entry.
    Section { in_place: bool },
    /// The same entry under another address.
    Name,
    /// The lowest so many things lie over the page now.
    Lay(usize),
}

fn next_step(said: &Entry, shown: &Entry, sections_are_steps: bool) -> Option<Step> {
    let is_named = said.address == shown.address;
    if !is_named && sections_are_steps {
        let in_place = said.over.last().is_some_and(|thing| thing.is_passing());
        return Some(Step::Section { in_place });
    }
    let common = said.common(shown);
    if said.over.len() > common {
        return Some(Step::Back(said.over.len() - common));
    }
    if !is_named {
        return Some(Step::Name);
    }
    (shown.over.len() > common).then_some(Step::Lay(common + 1))
}

#[derive(Clone, Copy)]
struct Entries<P: Page> {
    page: P,
    shown: Memo<Entry>,
    /// The browser was told to go back and has not moved yet.
    is_going: StoredValue<bool>,
}

/// From now on the history of the tab is that of `page`, and what comes or goes
/// over it raises `shield`.
pub fn follow<P: Page>(page: P, shield: TapShield) {
    let loaded = Entry::here::<P>();
    for thing in &loaded.over {
        page.open(*thing);
    }
    // A tab remembers its section also when the address names none.
    let address = untrack(|| page.address());
    if loaded.address != address {
        let _ = write(&loaded.over, Some(&address), true);
    }
    let entries = Entries {
        page,
        shown: Memo::new(move |_| Entry {
            address: page.address(),
            over: page.over(),
        }),
        is_going: StoredValue::new(false),
    };
    Effect::new(move |_| {
        entries.shown.get();
        entries.settle();
    });
    shield_what_changes(entries.shown, page, shield);
    let moved = Closure::<dyn Fn()>::new(move || entries.moved());
    let window = crate::utils::window::window();
    let _ = window.add_event_listener_with_callback("popstate", moved.as_ref().unchecked_ref());
    moved.forget();
}

/// What came or went under a finger does not take the second tap of a double
/// tap. Another section is no such thing: the finger is on the tabs, and its next
/// tap is for another one. (No memo: a dialog in place of another counts too.)
fn shield_what_changes(shown: Memo<Entry>, page: impl Page, shield: TapShield) {
    Effect::new(move |was: Option<(String, usize)>| {
        let Entry { address, over } = shown.get();
        let passing = over.iter().filter(|thing| thing.is_passing()).count();
        let passing = passing.max(page.boxes());
        let is_only_section = |was: &(String, usize)| was.0 != address && was.1 == passing;
        if was.is_some_and(|was| !is_only_section(&was)) {
            shield.raise();
        }
        (address, passing)
    });
}

impl<P: Page> Entries<P> {
    /// The entry becomes what the page shows. A step back ends it; the rest is
    /// done when the browser has moved.
    fn settle(self) {
        if self.is_going.get_value() {
            return;
        }
        let shown = self.shown.get_untracked();
        let mut said = Entry::here::<P>();
        while let Some(step) = next_step(&said, &shown, P::SECTIONS_ARE_STEPS) {
            let done = match step {
                Step::Back(count) => {
                    self.is_going.set_value(true);
                    if let Some(history) = history() {
                        let _ = history.go_with_delta(-(count as i32));
                    }
                    return;
                }
                Step::Section { in_place } => {
                    said = Entry {
                        address: shown.address.clone(),
                        over: Vec::new(),
                    };
                    write(&said.over, Some(&said.address), in_place)
                }
                Step::Name => {
                    said.address = shown.address.clone();
                    write(&said.over, Some(&said.address), true)
                }
                Step::Lay(count) => {
                    said.over = shown.over[..count].to_vec();
                    write(&said.over, None, false)
                }
            };
            // Safari refuses too many entries in a short time.
            if done.is_err() {
                break;
            }
        }
    }

    /// The tab is on another entry of its history. When nobody here sent it
    /// there, the operator pressed Back or Forward.
    fn moved(self) {
        let was_sent = self.is_going.get_value();
        self.is_going.set_value(false);
        if !was_sent {
            let now = Entry::here::<P>();
            untrack(|| self.show(&now));
        }
        self.settle();
    }

    /// The page shows what the entry says: its section, and over it what lies
    /// there on the entry.
    fn show(self, entry: &Entry) {
        if entry.address != self.page.address() {
            self.page.go_to(&entry.address);
        }
        let there = Entry {
            address: self.page.address(),
            over: self.page.over(),
        };
        let common = entry.common(&there);
        for thing in there.over[common..].iter().rev() {
            self.page.close(*thing);
        }
        for thing in &entry.over[common..] {
            self.page.open(*thing);
        }
    }
}

fn history() -> Option<web_sys::History> {
    crate::utils::window::window().history().ok()
}

/// An entry with `over`: a new one, or `in_place` of the one the tab is on.
fn write(over: &[Thing], address: Option<&str>, in_place: bool) -> Result<(), JsValue> {
    let state = js_sys::Object::new();
    for thing in Thing::ALL {
        let count = over.iter().filter(|one| **one == thing).count();
        js_sys::Reflect::set(&state, &thing.name().into(), &(count as u32).into())?;
    }
    let history = crate::utils::window::window().history()?;
    if in_place {
        history.replace_state_with_url(&state, "", address)
    } else {
        history.push_state_with_url(&state, "", address)
    }
}

#[cfg(test)]
mod tests {
    use super::Thing::{Box, Prepared, Scene, Sheet, Song};
    use super::*;

    fn entry(address: &str, over: &[Thing]) -> Entry {
        Entry {
            address: address.to_string(),
            over: over.to_vec(),
        }
    }

    /// The steps from an entry to the page, as `settle` and the browser do them.
    fn steps(from: &[Thing], to: &[Thing]) -> Vec<Step> {
        steps_between(entry("a", from), entry("a", to), true)
    }

    fn steps_between(mut said: Entry, shown: Entry, sections_are_steps: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        while let Some(step) = next_step(&said, &shown, sections_are_steps) {
            match step {
                Step::Back(count) => said.over.truncate(said.over.len() - count),
                Step::Lay(count) => said.over = shown.over[..count].to_vec(),
                Step::Name => said.address = shown.address.clone(),
                Step::Section { .. } => panic!("the section is the same"),
            }
            steps.push(step);
            assert!(steps.len() < 10, "it never ends: {steps:?}");
        }
        assert_eq!(said, shown);
        steps
    }

    #[test]
    fn each_thing_gets_an_entry_of_its_own() {
        assert_eq!(
            steps(&[], &[Song, Box, Box]),
            [Step::Lay(1), Step::Lay(2), Step::Lay(3)]
        );
        assert_eq!(steps(&[Song], &[Song, Sheet]), [Step::Lay(2)]);
        assert_eq!(steps(&[Song], &[Song]), []);
    }

    #[test]
    fn what_closed_takes_its_entries_away_at_once() {
        assert_eq!(steps(&[Song, Box, Box], &[Song]), [Step::Back(2)]);
        assert_eq!(steps(&[Song, Box, Box], &[]), [Step::Back(3)]);
        assert_eq!(steps(&[Prepared, Box], &[]), [Step::Back(2)]);
    }

    #[test]
    fn something_that_came_or_went_under_a_box_makes_the_entries_anew() {
        // A phone turned upright, or on its side, with a dialog open.
        assert_eq!(
            steps(&[Box], &[Song, Box]),
            [Step::Back(1), Step::Lay(1), Step::Lay(2)]
        );
        assert_eq!(steps(&[Song, Box], &[Box]), [Step::Back(2), Step::Lay(1)]);
    }

    #[test]
    fn a_section_picked_in_the_sheet_takes_the_place_of_the_sheet() {
        let picked = entry("settings", &[]);
        let in_place = |over| next_step(&entry("songs", over), &picked, true);
        assert_eq!(
            in_place(&[Song, Sheet]),
            Some(Step::Section { in_place: true })
        );
        assert_eq!(in_place(&[Song]), Some(Step::Section { in_place: false }));
        assert_eq!(in_place(&[]), Some(Step::Section { in_place: false }));
    }

    #[test]
    fn an_address_that_is_no_step_is_written_over_the_one_before() {
        let turn = |from: &[Thing], to: &[Thing]| {
            steps_between(entry("?tab=scenes", from), entry("?tab=fonts", to), false)
        };
        assert_eq!(turn(&[], &[]), [Step::Name]);
        // The tab is left with a scene open, or a scene is opened under another
        // address than the entry had.
        assert_eq!(turn(&[Scene], &[]), [Step::Back(1), Step::Name]);
        assert_eq!(turn(&[], &[Scene]), [Step::Name, Step::Lay(1)]);
    }
}
