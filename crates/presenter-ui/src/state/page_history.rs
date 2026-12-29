//! The entries of the tab's history. An entry says, besides its address, what
//! lies over the page of a phone: the sheet "Viac", the open song, the open
//! prepared presentation and the boxes (`state::boxes`). So the phone's own Back
//! closes them, and a page loaded again looks as it did.

use wasm_bindgen::JsValue;

/// What an entry can be made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Sheet,
    Song,
    Prepared,
    /// A dialog or a question; one can lie over another.
    Box,
}

impl Thing {
    const fn name(self) -> &'static str {
        match self {
            Self::Sheet => "sheet",
            Self::Song => "song",
            Self::Prepared => "prepared",
            Self::Box => "boxes",
        }
    }
}

/// What lies over the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Over {
    pub sheet: bool,
    pub song: bool,
    pub prepared: bool,
    pub boxes: u32,
}

impl Over {
    pub const fn has(self, thing: Thing) -> bool {
        match thing {
            Thing::Sheet => self.sheet,
            Thing::Song => self.song,
            Thing::Prepared => self.prepared,
            Thing::Box => self.boxes > 0,
        }
    }

    const fn with(mut self, thing: Thing) -> Self {
        match thing {
            Thing::Sheet => self.sheet = true,
            Thing::Song => self.song = true,
            Thing::Prepared => self.prepared = true,
            Thing::Box => self.boxes += 1,
        }
        self
    }

    const fn without(mut self, thing: Thing) -> Self {
        match thing {
            Thing::Sheet => self.sheet = false,
            Thing::Song => self.song = false,
            Thing::Prepared => self.prepared = false,
            Thing::Box => self.boxes = 0,
        }
        self
    }
}

/// The name of the thing the entry was made for: the entry before it is the
/// same page without it.
const LAID: &str = "laid";

/// What an entry's state says; one that is not ours says nothing.
pub fn read(state: &JsValue) -> Over {
    let has = |thing: Thing| get(state, thing.name()).is_truthy();
    let boxes = get(state, Thing::Box.name()).as_f64().unwrap_or(0.0);
    Over {
        sheet: has(Thing::Sheet),
        song: has(Thing::Song),
        prepared: has(Thing::Prepared),
        boxes: boxes as u32,
    }
}

/// What the entry the tab is on says.
pub fn here() -> Over {
    read(&state_here())
}

/// Another section of the page. Picked in the sheet, it takes the place of the
/// sheet's entry.
pub fn go(path: &str) {
    let Some(history) = history() else {
        return;
    };
    let was = here();
    let entry = written(was.without(Thing::Sheet).without(Thing::Box), None);
    let _ = if was.sheet || was.boxes > 0 {
        history.replace_state_with_url(&entry, "", Some(path))
    } else {
        history.push_state_with_url(&entry, "", Some(path))
    };
}

/// `thing` now lies over the page; Back takes it away. What a dialog has made
/// takes the place of the dialog's entry: the dialog closes with it.
pub fn lay(thing: Thing) {
    let Some(history) = history() else {
        return;
    };
    let was = here();
    let _ = if was.boxes > 0 && thing != Thing::Box {
        let over = was.without(Thing::Box).with(thing);
        history.replace_state(&written(over, Some(thing.name())), "")
    } else {
        history.push_state(&written(was.with(thing), Some(thing.name())), "")
    };
}

/// `thing` lies over the page no more. An entry that was not made for it (the
/// operator went to another section and came back) only stops saying so.
pub fn take_away(thing: Thing) {
    let Some(history) = history() else {
        return;
    };
    let laid = get(&state_here(), LAID).as_string();
    let _ = if laid.as_deref() == Some(thing.name()) {
        history.back()
    } else {
        history.replace_state(&written(here().without(thing), laid.as_deref()), "")
    };
}

/// Back over the entries of `count` boxes.
pub fn leave_boxes(count: u32) {
    if let Some(history) = history() {
        let _ = history.go_with_delta(-(count as i32));
    }
}

fn history() -> Option<web_sys::History> {
    crate::utils::window::window().history().ok()
}

fn state_here() -> JsValue {
    history()
        .and_then(|history| history.state().ok())
        .unwrap_or(JsValue::NULL)
}

fn get(state: &JsValue, what: &str) -> JsValue {
    js_sys::Reflect::get(state, &what.into()).unwrap_or(JsValue::UNDEFINED)
}

fn written(over: Over, laid: Option<&str>) -> JsValue {
    let state = js_sys::Object::new();
    let says = [
        (Thing::Sheet.name(), over.sheet.into()),
        (Thing::Song.name(), over.song.into()),
        (Thing::Prepared.name(), over.prepared.into()),
        (Thing::Box.name(), over.boxes.into()),
        (LAID, laid.into()),
    ];
    for (key, value) in says {
        let _ = js_sys::Reflect::set(&state, &key.into(), &value);
    }
    state.into()
}
