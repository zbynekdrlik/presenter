//! The GUI's usage log (#913, #1061): every use of a control is counted by ONE
//! capture listener per action kind (`click`, `change`, `submit`, `input`) on
//! the document, so a new control is covered with no code of its own, and sent
//! in batches to `POST /ui/usage`; what gets a place on a screen, and whether a
//! control stays, is decided from use (`.claude/rules/ui-usage.md`). The control
//! is the nearest `[data-role]`. Only the role, the page, the shell and the kind
//! leave the browser, never text: typing counts once per run on one field, not
//! its keys or its words. Nothing is counted in an automated browser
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

/// Typing counts once per run on one field: an `input` on the field that had
/// the last one is the same run, until a `change` (the field was left or the
/// slider let go) ends it.
#[derive(Debug)]
struct InputRun<T> {
    field: Option<T>,
}

impl<T: PartialEq> InputRun<T> {
    const fn new() -> Self {
        Self { field: None }
    }

    /// Whether this `input` starts a run (and so counts).
    fn starts(&mut self, field: T) -> bool {
        if self.field.as_ref() == Some(&field) {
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
    let counts = TYPING.with(|typing| {
        let mut typing = typing.borrow_mut();
        match kind {
            Kind::Input => typing.starts(target.clone()),
            Kind::Change => {
                typing.end();
                true
            }
            Kind::Click | Kind::Submit => true,
        }
    });
    if !counts {
        return None;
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
        assert!(run.starts("search"));
        assert!(!run.starts("search"), "the next key of the same run");
        assert!(run.starts("title"), "another field");
        assert!(run.starts("search"), "back to the first field");
        run.end();
        assert!(run.starts("search"), "a change ended the run");
    }

    #[test]
    fn only_the_phone_shell_is_a_phone() {
        assert_eq!(shell_name(Some("phone")), "phone");
        assert_eq!(shell_name(Some("desktop")), "desktop");
        assert_eq!(shell_name(None), "desktop");
    }
}
