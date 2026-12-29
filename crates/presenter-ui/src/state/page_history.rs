//! The entries of the tab's history. An entry says, besides its address, what
//! lies over the page of a phone: the sheet "Viac", the open song and the open
//! prepared presentation. So the
//! phone's own Back closes them, and a page loaded again looks as it did.

use wasm_bindgen::JsValue;

/// What lies over the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Over {
    pub sheet: bool,
    pub song: bool,
    pub prepared: bool,
}

const SHEET: &str = "sheet";
const SONG: &str = "song";
const PREPARED: &str = "prepared";
/// The entry was made only to put something over the page, so the entry before
/// it is the same page without it.
const LAID: &str = "laid";

/// What an entry's state says; one that is not ours says nothing.
pub fn read(state: &JsValue) -> Over {
    Over {
        sheet: says(state, SHEET),
        song: says(state, SONG),
        prepared: says(state, PREPARED),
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
    let entry = written(
        Over {
            sheet: false,
            ..was
        },
        false,
    );
    let _ = if was.sheet {
        history.replace_state_with_url(&entry, "", Some(path))
    } else {
        history.push_state_with_url(&entry, "", Some(path))
    };
}

/// `over` now lies over the page; Back takes it away.
pub fn lay(over: Over) {
    if let Some(history) = history() {
        let _ = history.push_state(&written(over, true), "");
    }
}

/// The page is as it was before [`lay`]. An entry that was not made for it (the
/// operator went to another section and came back) only stops saying so.
pub fn take_away(rest: Over) {
    let Some(history) = history() else {
        return;
    };
    let _ = if says(&state_here(), LAID) {
        history.back()
    } else {
        history.replace_state(&written(rest, false), "")
    };
}

fn history() -> Option<web_sys::History> {
    crate::utils::window::window().history().ok()
}

fn state_here() -> JsValue {
    history()
        .and_then(|history| history.state().ok())
        .unwrap_or(JsValue::NULL)
}

fn says(state: &JsValue, what: &str) -> bool {
    js_sys::Reflect::get(state, &what.into()).is_ok_and(|value| value.is_truthy())
}

fn written(over: Over, laid: bool) -> JsValue {
    let state = js_sys::Object::new();
    let says = [
        (SHEET, over.sheet),
        (SONG, over.song),
        (PREPARED, over.prepared),
        (LAID, laid),
    ];
    for (key, is) in says {
        let _ = js_sys::Reflect::set(&state, &key.into(), &is.into());
    }
    state.into()
}
