//! The GUI's usage log (#913, #1061): every use of a control is counted by ONE
//! capture listener per action kind (`click`, `change`, `submit`, `input`) on
//! the document, so a new control is covered with no code of its own, and sent
//! in batches to `POST /ui/usage`; what gets a place on a screen, and whether a
//! control stays, is decided from use (`.claude/rules/ui-usage.md`). The control
//! is the nearest `[data-role]`. ONE gesture counts once, in the kind that
//! names it (`counted`): a button or link by its click, a choice (select,
//! checkbox, slider, date) by its change, a text field by its typing — once per
//! run, never its keys or its words — and a form by its submit. Only the role,
//! the page, the shell and the kind leave the browser, never text. Nothing is
//! counted in an automated browser
//! (`navigator.webdriver`: every Playwright run, the post-deploy checks on the
//! sites too). A lost batch costs a few counts and nothing else, so nothing
//! here can fail the page.

use std::cell::RefCell;
use std::collections::BTreeMap;

use gloo_timers::callback::Timeout;
use serde::Serialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

const URL: &str = "/ui/usage";
const SEND_AFTER_MS: u32 = 10_000;
/// The server's bound on a row's name.
const MAX_NAME: usize = 80;

/// How a control was used: the DOM event the listener heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Click,
    Change,
    Submit,
    Input,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Click, Kind::Change, Kind::Submit, Kind::Input];

    /// The DOM event's name, which is also the name the server stores.
    fn as_str(self) -> &'static str {
        match self {
            Kind::Click => "click",
            Kind::Change => "change",
            Kind::Submit => "submit",
            Kind::Input => "input",
        }
    }
}

/// What a control is, for which of its events names the gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// Typed into: counted by its `input`.
    Text,
    /// A pick or a toggle: counted by its `change` (its click and a slider's
    /// `input` are the same gesture).
    Choice,
    /// A button, a link, a form or anything else: counted by `click` / `submit`.
    Other,
}

/// `tag` = the element's upper-case tag name, `input_type` = an `<input>`'s type.
fn field_of(tag: &str, input_type: Option<&str>) -> Field {
    match tag {
        "TEXTAREA" => Field::Text,
        "SELECT" => Field::Choice,
        "INPUT" => match input_type.unwrap_or("text").to_ascii_lowercase().as_str() {
            "checkbox" | "radio" | "range" | "color" | "date" | "datetime-local" | "month"
            | "time" | "week" | "file" => Field::Choice,
            "button" | "submit" | "reset" | "image" => Field::Other,
            _ => Field::Text,
        },
        _ => Field::Other,
    }
}

/// Whether `kind` on a `field` is the one count of its gesture.
fn counted(kind: Kind, field: Field) -> bool {
    match field {
        Field::Text => kind == Kind::Input,
        Field::Choice => kind == Kind::Change,
        Field::Other => matches!(kind, Kind::Click | Kind::Submit),
    }
}

/// Typing counts once per run on one field: an `input` on the field that had
/// the last one is the same run, until the field loses the focus, a form is
/// sent, or the field was empty again (a search cleared by the page after
/// Enter while the focus stays).
#[derive(Debug)]
struct InputRun<T> {
    field: Option<T>,
}

impl<T: PartialEq> InputRun<T> {
    const fn new() -> Self {
        Self { field: None }
    }

    /// Whether this `input` starts a run (and so counts); `chars` = the
    /// field's text length after it.
    fn starts(&mut self, field: T, chars: usize) -> bool {
        if self.field.as_ref() == Some(&field) && chars > 1 {
            return false;
        }
        self.field = Some(field);
        true
    }

    fn end(&mut self) {
        self.field = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Control {
    page: String,
    shell: String,
    role: String,
    kind: Kind,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Row<'a> {
    page: &'a str,
    shell: &'a str,
    role: &'a str,
    kind: &'static str,
    count: u32,
}

#[derive(Default)]
struct Pending {
    counts: BTreeMap<Control, u32>,
    timer: Option<Timeout>,
    /// The leave listeners are on: they come with the first press, so a screen
    /// nobody presses (a stage display) holds none.
    leave_listening: bool,
}

thread_local! {
    static PENDING: RefCell<Pending> = RefCell::default();
    static TYPING: RefCell<InputRun<web_sys::Element>> = const { RefCell::new(InputRun::new()) };
}

fn batch_json(counts: &BTreeMap<Control, u32>) -> Option<String> {
    let rows: Vec<Row<'_>> = counts
        .iter()
        .map(|(control, count)| Row {
            page: &control.page,
            shell: &control.shell,
            role: &control.role,
            kind: control.kind.as_str(),
            count: *count,
        })
        .collect();
    serde_json::to_string(&rows).ok()
}

fn send_now() {
    let counts = PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        pending.timer = None;
        std::mem::take(&mut pending.counts)
    });
    if counts.is_empty() {
        return;
    }
    if let (Some(window), Some(batch)) = (web_sys::window(), batch_json(&counts)) {
        // `false` = the browser's queue is full: those counts are simply lost.
        let _ = window
            .navigator()
            .send_beacon_with_opt_str(URL, Some(&batch));
    }
}

fn count(control: Control) {
    PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        *pending.counts.entry(control).or_default() += 1;
        if !std::mem::replace(&mut pending.leave_listening, true) {
            install_leave_listeners();
        }
        if pending.timer.is_none() {
            pending.timer = Some(Timeout::new(SEND_AFTER_MS, send_now));
        }
    });
}

fn used_control(kind: Kind, ev: &web_sys::Event) -> Option<Control> {
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    if kind == Kind::Submit {
        end_typing();
    }
    let input_type = target.get_attribute("type");
    if !counted(kind, field_of(&target.tag_name(), input_type.as_deref())) {
        return None;
    }
    if kind == Kind::Input {
        let chars = text_length(&target);
        if !TYPING.with(|typing| typing.borrow_mut().starts(target.clone(), chars)) {
            return None;
        }
    }
    let role = target
        .closest("[data-role]")
        .ok()??
        .get_attribute("data-role")?;
    let document = target.owner_document()?;
    let page = document.location()?.pathname().ok()?;
    let shell = document.body()?.get_attribute("data-shell");
    (role.len() <= MAX_NAME).then_some(Control {
        page,
        shell: shell_name(shell.as_deref()).to_string(),
        role,
        kind,
    })
}

/// A text field's length in characters, never its text.
fn text_length(field: &web_sys::Element) -> usize {
    js_sys::Reflect::get(field, &JsValue::from_str("value"))
        .ok()
        .and_then(|value| value.as_string())
        .map_or(0, |value| value.chars().count())
}

fn end_typing() {
    TYPING.with(|typing| typing.borrow_mut().end());
}

/// Pages without the phone shell are desktop pages.
fn shell_name(shell: Option<&str>) -> &'static str {
    match shell {
        Some("phone") => "phone",
        _ => "desktop",
    }
}

/// Once, at the app's start. Before the page's own handlers (capture), so a
/// control that removes itself is still counted. Not in an automated browser.
pub fn install() {
    let Some(window) = web_sys::window() else {
        return;
    };
    if automated(&window) {
        return;
    }
    let Some(document) = window.document() else {
        return;
    };
    for kind in Kind::ALL {
        let on_use = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
            if let Some(control) = used_control(kind, &ev) {
                count(control);
            }
        });
        let _ = document.add_event_listener_with_callback_and_bool(
            kind.as_str(),
            on_use.as_ref().unchecked_ref(),
            true,
        );
        on_use.forget();
    }
    // Leaving a field ends its typing run (and lets the field go).
    let on_focusout = Closure::<dyn FnMut()>::new(end_typing);
    let _ = document.add_event_listener_with_callback_and_bool(
        "focusout",
        on_focusout.as_ref().unchecked_ref(),
        true,
    );
    on_focusout.forget();
}

/// `navigator.webdriver === true` (web-sys has no binding for it).
fn automated(window: &web_sys::Window) -> bool {
    js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("webdriver"))
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

/// A phone leaves without closing anything: a hidden page may never run again.
fn install_leave_listeners() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let on_leave = Closure::<dyn FnMut()>::new(|| {
        let hidden = web_sys::window()
            .and_then(|window| window.document())
            .is_some_and(|document| document.hidden());
        if hidden {
            send_now();
        }
    });
    let _ = document
        .add_event_listener_with_callback("visibilitychange", on_leave.as_ref().unchecked_ref());
    on_leave.forget();
    let on_pagehide = Closure::<dyn FnMut()>::new(send_now);
    let _ =
        window.add_event_listener_with_callback("pagehide", on_pagehide.as_ref().unchecked_ref());
    on_pagehide.forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_names_the_control_and_its_count_only() {
        let mut counts = BTreeMap::new();
        counts.insert(
            Control {
                page: "/ui/study".to_string(),
                shell: "phone".to_string(),
                role: "study-fav".to_string(),
                kind: Kind::Click,
            },
            3,
        );
        assert_eq!(
            batch_json(&counts).as_deref(),
            Some(
                r#"[{"page":"/ui/study","shell":"phone","role":"study-fav","kind":"click","count":3}]"#
            )
        );
    }

    #[test]
    fn each_kind_is_named_as_its_dom_event() {
        let names: Vec<&str> = Kind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(names, ["click", "change", "submit", "input"]);
    }

    #[test]
    fn typing_counts_once_per_run_on_one_field() {
        let mut run = InputRun::new();
        assert!(run.starts("search", 1));
        assert!(!run.starts("search", 2), "the next key of the same run");
        assert!(!run.starts("search", 9), "a paste into the same run");
        assert!(run.starts("title", 4), "another field");
        assert!(run.starts("search", 5), "back to the first field");
        run.end();
        assert!(run.starts("search", 6), "leaving the field ended the run");
        assert!(
            run.starts("search", 1),
            "the field was emptied and typing starts again"
        );
        assert!(
            run.starts("search", 0),
            "a field typed empty starts again too"
        );
    }

    #[test]
    fn one_gesture_counts_once_in_the_kind_that_names_it() {
        let all = |field| {
            Kind::ALL
                .into_iter()
                .filter(|kind| counted(*kind, field))
                .collect::<Vec<_>>()
        };
        assert_eq!(all(field_of("BUTTON", None)), [Kind::Click, Kind::Submit]);
        assert_eq!(all(field_of("A", None)), [Kind::Click, Kind::Submit]);
        assert_eq!(all(field_of("FORM", None)), [Kind::Click, Kind::Submit]);
        assert_eq!(all(field_of("INPUT", None)), [Kind::Input]);
        assert_eq!(all(field_of("INPUT", Some("search"))), [Kind::Input]);
        assert_eq!(all(field_of("TEXTAREA", None)), [Kind::Input]);
        assert_eq!(all(field_of("SELECT", None)), [Kind::Change]);
        assert_eq!(all(field_of("INPUT", Some("Checkbox"))), [Kind::Change]);
        assert_eq!(all(field_of("INPUT", Some("range"))), [Kind::Change]);
        assert_eq!(
            all(field_of("INPUT", Some("submit"))),
            [Kind::Click, Kind::Submit]
        );
    }

    #[test]
    fn only_the_phone_shell_is_a_phone() {
        assert_eq!(shell_name(Some("phone")), "phone");
        assert_eq!(shell_name(Some("desktop")), "desktop");
        assert_eq!(shell_name(None), "desktop");
    }
}
