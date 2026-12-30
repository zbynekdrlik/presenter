//! The outputs of the stream (#785): which one is edited, a new one, its name and
//! its end. An output is an address that OBS shows, `/stream/{slug}`.
//!
//! - The slug comes from the first name ([`presenter_core::slug_from_name`]) and
//!   never changes after that, so the buttons of Companion and the sources in OBS
//!   go on working under any later name (#842).
//! - The output `stream` is the one that Companion means when a button names none:
//!   it is not deleted here, and neither is the last one (#855).
//! - An output that is gone is left without a question: what was not saved in it
//!   cannot be saved any more.

use leptos::prelude::*;
use presenter_api::stream::outputs::{
    AddOutput, DeleteOutput, EditOutput, ListOutputs, NewOutput, OutputEdit,
};
use presenter_core::{slug_from_name, validate_slug, StreamOutputSummary, STREAM_SCENE_NAME_MAX};

use super::remembered::{read_stored, write_stored};
use super::{empty_show_state, StreamEditorCtx, DEFAULT_OUTPUT_SLUG};
use crate::api::call::call;
use crate::api::ApiError;

/// The server caps output names like scene names (`repository/stream.rs`).
pub const OUTPUT_NAME_MAX: usize = STREAM_SCENE_NAME_MAX;
/// What goes with a deleted output (#855).
const DELETE_EFFECTS: &str = "Zmažú sa jeho scény, prvky a menovky a prehliadačový zdroj v OBS, \
     ktorý na túto adresu ukazuje, zostane prázdny.";
/// Where this browser remembers the edited output.
const STORED_OUTPUT: &str = "stream-editor-output";

/// What is asked of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    New,
    Rename,
    Delete,
}

impl Asked {
    /// The noun for a failed request („Vytvorenie zlyhalo“).
    fn action(self) -> &'static str {
        match self {
            Asked::New => "Vytvorenie",
            Asked::Rename => "Premenovanie",
            Asked::Delete => "Zmazanie",
        }
    }
}

/// Whose name is being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Naming {
    New,
    /// The output with this slug.
    Existing(String),
}

/// The dialog in which an output gets its name (`output_dialog.rs`).
#[derive(Clone, Copy, Default)]
pub struct OutputForm {
    pub naming: RwSignal<Option<Naming>>,
    pub name: RwSignal<String>,
    pub error: RwSignal<Option<String>>,
    pub busy: RwSignal<bool>,
    /// Counts every opening: an answer that comes when the dialog was closed, or
    /// is open for another name by now, leaves it alone (#1142).
    opening: RwSignal<u32>,
}

impl OutputForm {
    fn open(self, naming: Naming, name: String) {
        self.name.set(name);
        self.error.set(None);
        self.busy.set(false);
        self.opening.update(|opening| *opening += 1);
        self.naming.set(Some(naming));
    }

    /// The name is being sent; the number of this opening.
    fn sends(self) -> u32 {
        self.busy.set(true);
        self.opening.get_untracked()
    }

    /// The answer is here. False when the dialog is not open for it any more.
    fn answered(self, opening: u32) -> bool {
        let is_open = self.naming.with_untracked(Option::is_some);
        let is_it = is_open && self.opening.get_untracked() == opening;
        if is_it {
            self.busy.set(false);
        }
        is_it
    }

    pub fn close(self) {
        self.naming.set(None);
        self.error.set(None);
    }
}

/// The output to open: the one in the address (`?output=`), the last one of this
/// browser, or `stream`.
pub fn initial_output_slug() -> String {
    crate::utils::window::url_param("output")
        .filter(|s| !s.is_empty())
        .or_else(|| read_stored(STORED_OUTPUT))
        .unwrap_or_else(|| DEFAULT_OUTPUT_SLUG.to_string())
}

/// A trimmed output name within the server's cap, or the inline message.
fn checked_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Zadaj názov výstupu.".to_string());
    }
    if name.chars().count() > OUTPUT_NAME_MAX {
        return Err(format!("Názov môže mať najviac {OUTPUT_NAME_MAX} znakov."));
    }
    Ok(name)
}

/// Whether another output (any but `except_slug`) already shows `name`.
fn name_taken(name: &str, outputs: &[StreamOutputSummary], except_slug: Option<&str>) -> bool {
    let wanted = name.to_lowercase();
    outputs
        .iter()
        .filter(|output| Some(output.slug.as_str()) != except_slug)
        .any(|output| output.name.trim().to_lowercase() == wanted)
}

/// The `(slug, trimmed name)` a create would send, or the inline message
/// that explains why it cannot. Pure, so it is host-tested.
fn create_request(name: &str, outputs: &[StreamOutputSummary]) -> Result<(String, String), String> {
    let name = checked_name(name)?;
    let slug = slug_from_name(name);
    if slug.is_empty() {
        return Err("Názov musí obsahovať aspoň jedno písmeno a–z alebo číslo.".to_string());
    }
    if validate_slug(&slug).is_err() {
        return Err(format!(
            "Adresa /stream/{slug} je vyhradená, zvoľ iný názov."
        ));
    }
    if outputs.iter().any(|output| output.slug == slug) {
        return Err(format!("Výstup s adresou /stream/{slug} už existuje."));
    }
    if name_taken(name, outputs, None) {
        return Err(format!("Výstup s názvom {name} už existuje."));
    }
    Ok((slug, name.to_string()))
}

/// The trimmed name a rename of output `slug` would send, or the inline
/// message. Pure, so it is host-tested.
fn rename_request(
    name: &str,
    slug: &str,
    outputs: &[StreamOutputSummary],
) -> Result<String, String> {
    let name = checked_name(name)?;
    if name_taken(name, outputs, Some(slug)) {
        return Err(format!("Výstup s názvom {name} už existuje."));
    }
    Ok(name.to_string())
}

/// Why output `slug` cannot be deleted from the editor, or `None` when it can
/// (#855). Pure, so it is host-tested.
///
/// The seeded `stream` output is Companion's default (its stream commands name
/// it unless a button picks another), so deleting it would silently break
/// every such button. The editor also needs one output to show, so the last
/// one stays. The server DELETE itself is unrestricted.
pub(super) fn delete_blocked(slug: &str, outputs: &[StreamOutputSummary]) -> Option<&'static str> {
    if slug == DEFAULT_OUTPUT_SLUG {
        return Some("Predvolený výstup pre Companion – nedá sa zmazať");
    }
    if !outputs.iter().any(|output| output.slug == slug) {
        return Some("Zoznam výstupov sa ešte načítava");
    }
    if outputs.len() < 2 {
        return Some("Posledný výstup sa nedá zmazať");
    }
    None
}

/// The output the editor moves to once `deleted` is gone: the first remaining
/// one in list order (#855). `None` when nothing else is left.
fn next_output_after_delete(deleted: &str, outputs: &[StreamOutputSummary]) -> Option<String> {
    outputs
        .iter()
        .find(|output| output.slug != deleted)
        .map(|output| output.slug.clone())
}

/// The question before an output is deleted.
fn delete_title(name: &str) -> String {
    format!("Zmazať výstup „{name}“?")
}

/// What goes with it, each in a line of its own.
fn delete_effects(url: &str, loses_draft: bool) -> String {
    let mut lines = format!("Adresa v OBS: {url}\n{DELETE_EFFECTS}");
    if loses_draft {
        lines.push_str("\nNeuložené zmeny otvoreného prvku sa zahodia.");
    }
    lines
}

/// The OBS browser-source URL of output `slug`.
pub(super) fn obs_url(origin: &str, slug: &str) -> String {
    format!("{origin}/stream/{slug}")
}

/// The words for a refused create or rename (said in the dialog) or delete (a
/// message): the 409 and 422 texts are about names and addresses, so a delete
/// gets the generic status line instead.
fn refusal_message(asked: Asked, err: &ApiError) -> String {
    let action = asked.action();
    let (code, detail) = match err {
        ApiError::Status(code, detail) | ApiError::Refused(code, detail) => (*code, detail),
        ApiError::Network(_) => return "Server nie je dostupný, skús to znova.".to_string(),
        other => return format!("{action} zlyhalo: {other}"),
    };
    match code {
        404 => "Výstup už neexistuje.".to_string(),
        409 if asked != Asked::Delete => "Výstup s touto adresou už existuje.".to_string(),
        422 if asked != Asked::Delete => format!("Server názov odmietol ({detail})."),
        _ => format!("{action} zlyhalo (HTTP {code})."),
    }
}

/// The address of output `slug` on this server.
pub(super) fn address_for_obs(slug: &str) -> String {
    let origin = crate::utils::window::window().location().origin();
    obs_url(&origin.unwrap_or_default(), slug)
}

/// #827: the output to switch to once the outputs list is known — the FIRST
/// listed output when `current` is not in the list (deleted / mistyped /
/// remembered from another server), else `None` (keep editing `current`).
fn fallback_output(current: &str, outputs: &[StreamOutputSummary]) -> Option<String> {
    if outputs.iter().any(|o| o.slug == current) {
        return None;
    }
    outputs.first().map(|o| o.slug.clone())
}

thread_local! {
    /// #842: the number of the newest output-list request (`reload_outputs`).
    static OUTPUTS_REQUEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Start a new output-list request and return its number.
fn next_outputs_request() -> u64 {
    OUTPUTS_REQUEST.with(|newest| {
        let request = newest.get() + 1;
        newest.set(request);
        request
    })
}

/// Whether `request` is still the newest output-list request.
fn is_latest_outputs_request(request: u64) -> bool {
    OUTPUTS_REQUEST.with(|newest| newest.get() == request)
}

/// Whether two output lists show the same entries (slug + name, in order).
/// The switcher, the rename prefill and the duplicate checks read only those,
/// while `config_revision` changes on every config write.
fn same_entries(shown: &[StreamOutputSummary], fetched: &[StreamOutputSummary]) -> bool {
    shown.len() == fetched.len()
        && shown
            .iter()
            .zip(fetched)
            .all(|(a, b)| a.slug == b.slug && a.name == b.name)
}

impl StreamEditorCtx {
    /// The name of an output, as the list has it.
    fn name_of_output(self, slug: &str) -> String {
        self.outputs.with_untracked(|outputs| {
            let mut outputs = outputs.iter();
            let output = outputs.find(|output| output.slug == slug);
            output.map_or(String::new(), |output| output.name.clone())
        })
    }

    pub fn name_new_output(self) {
        self.output_form.open(Naming::New, String::new());
    }

    pub fn rename_output(self) {
        let slug = self.slug();
        let name = self.name_of_output(&slug);
        self.output_form.open(Naming::Existing(slug), name);
    }

    /// The dialog's own key.
    pub fn send_output_name(self) {
        let form = self.output_form;
        if form.busy.get_untracked() {
            return;
        }
        match form.naming.get_untracked() {
            Some(Naming::New) => self.create_output(),
            Some(Naming::Existing(slug)) => self.send_new_name(slug),
            None => {}
        }
    }

    fn create_output(self) {
        let form = self.output_form;
        let request = self
            .outputs
            .with_untracked(|outputs| create_request(&form.name.get_untracked(), outputs));
        let (slug, name) = match request {
            Ok(request) => request,
            Err(message) => return form.error.set(Some(message)),
        };
        let opening = form.sends();
        leptos::task::spawn_local(async move {
            let result = call(AddOutput, (), NewOutput { slug, name }).await;
            let is_awaited = form.answered(opening);
            match result {
                Ok(created) => {
                    leptos::logging::log!("stream editor: created output {:?}", created.slug);
                    // In the list BEFORE the switch (#827); the reload then
                    // confirms the list.
                    self.outputs.update(|outputs| {
                        if !outputs.iter().any(|output| output.slug == created.slug) {
                            outputs.push(created.clone());
                            outputs.sort_by(|a, b| a.slug.cmp(&b.slug));
                        }
                    });
                    self.talk
                        .good(format!("Výstup {} bol vytvorený.", created.name));
                    // Taken back while it was being made: it is in the list only.
                    if is_awaited {
                        form.close();
                        self.switch_output(created.slug);
                    }
                    self.reload_outputs();
                }
                Err(err) => self.refused_name(refusal_message(Asked::New, &err), is_awaited),
            }
        });
    }

    fn send_new_name(self, slug: String) {
        let form = self.output_form;
        let request = self
            .outputs
            .with_untracked(|outputs| rename_request(&form.name.get_untracked(), &slug, outputs));
        let name = match request {
            Ok(name) => name,
            Err(message) => return form.error.set(Some(message)),
        };
        let opening = form.sends();
        leptos::task::spawn_local(async move {
            let edit = OutputEdit {
                name: Some(name),
                ..OutputEdit::default()
            };
            let result = call(EditOutput, slug, edit).await;
            let is_awaited = form.answered(opening);
            match result {
                Ok(renamed) => {
                    leptos::logging::log!(
                        "stream editor: renamed output {:?} to {:?}",
                        renamed.slug,
                        renamed.name
                    );
                    if is_awaited {
                        form.close();
                    }
                    self.reload_outputs();
                    self.talk
                        .good(format!("Výstup premenovaný na {}.", renamed.name));
                }
                Err(err) => self.refused_name(refusal_message(Asked::Rename, &err), is_awaited),
            }
        });
    }

    /// Said in the dialog, or as a message when nobody waits there any more.
    fn refused_name(self, message: String, is_awaited: bool) {
        leptos::logging::log!("stream editor: output request refused: {message}");
        if is_awaited {
            self.output_form.error.set(Some(message));
        } else {
            self.talk.bad(message);
        }
    }

    /// Why the edited output cannot be deleted here, tracked.
    pub fn output_stays(self) -> Option<&'static str> {
        let slug = self.output_slug.get();
        self.outputs.with(|outputs| delete_blocked(&slug, outputs))
    }

    /// One question names the output, its address and all that goes with it, also
    /// values that nobody saved.
    pub fn delete_output(self) {
        if untrack(|| self.output_stays()).is_some() {
            return;
        }
        let slug = self.slug();
        let name = self.name_of_output(&slug);
        let loses_draft = untrack(|| self.draft_is_dirty());
        let effects = delete_effects(&address_for_obs(&slug), loses_draft);
        self.talk
            .ask_with(delete_title(&name), effects, "Zmazať", move || {
                self.send_delete(slug.clone(), name.clone());
            });
    }

    fn send_delete(self, slug: String, name: String) {
        // Another operator may have deleted the others while the question was open.
        let stays = self
            .outputs
            .with_untracked(|outputs| delete_blocked(&slug, outputs));
        if let Some(reason) = stays {
            return self.talk.bad(reason);
        }
        // #787: nothing of it is written in while it is being deleted. Its scene
        // stays open until it is gone: without one the large picture would open
        // the output itself, and that page would ask for what is gone.
        self.let_go_of_element();
        leptos::task::spawn_local(async move {
            match call(DeleteOutput, slug.clone(), ()).await {
                Ok(()) => {
                    self.talk.good(format!("Výstup {name} bol zmazaný."));
                    self.drop_output(&slug);
                }
                Err(err) => {
                    let message = refusal_message(Asked::Delete, &err);
                    leptos::logging::log!(
                        "stream editor: deleting output {slug:?} refused: {message}"
                    );
                    self.talk.bad(message);
                    // Somebody else was first.
                    if err.is_not_found() {
                        self.drop_output(&slug);
                    }
                }
            }
        });
    }

    /// The server has no such output any more. An editor that shows it goes to the
    /// first one that is left.
    fn drop_output(self, slug: &str) {
        leptos::logging::log!("stream editor: output {slug:?} is gone");
        let next = self
            .outputs
            .with_untracked(|outputs| next_output_after_delete(slug, outputs));
        self.outputs
            .update(|outputs| outputs.retain(|output| output.slug != slug));
        if self.output_slug.get_untracked() == slug {
            if let Some(next) = next {
                self.enter_output(next);
            }
        }
        self.reload_outputs();
    }

    /// The list of outputs, read at the start and after every change of the
    /// configuration. When the edited one is not in it (#827: deleted, or from an
    /// old bookmark), the first one is edited.
    ///
    /// #842: only the newest answer counts, and a list with the same entries is
    /// not set again.
    pub fn reload_outputs(self) {
        let request = next_outputs_request();
        leptos::task::spawn_local(async move {
            let result = call(ListOutputs, (), ()).await;
            if !is_latest_outputs_request(request) {
                leptos::logging::log!("stream editor: dropping an outdated output list");
                return;
            }
            match result {
                Ok(list) => {
                    let current = self.output_slug.get_untracked();
                    let fallback = fallback_output(&current, &list);
                    let is_same = self
                        .outputs
                        .with_untracked(|shown| same_entries(shown, &list));
                    if !is_same {
                        self.outputs.set(list);
                    }
                    if let Some(slug) = fallback {
                        leptos::logging::log!(
                            "stream editor: output {current:?} does not exist; switching to {slug:?}"
                        );
                        self.enter_output(slug);
                    }
                }
                Err(e) => self.talk.bad(format!("Načítanie výstupov zlyhalo: {e}")),
            }
        });
    }

    /// Edit another output.
    pub fn switch_output(self, slug: String) {
        if slug != self.output_slug.get_untracked() {
            self.without_draft(move || self.enter_output(slug.clone()));
        }
    }

    /// Nothing is asked: what was not saved was asked about, or its output is gone.
    fn enter_output(self, slug: String) {
        write_stored(STORED_OUTPUT, &slug);
        self.output_slug.set(slug);
        // A name that is being written belongs to the output before.
        self.output_form.close();
        // #787, #871: until the new def and the new list came, nothing of the
        // output before is there to be pressed.
        self.close_scene();
        self.watches.set(false);
        self.def.set(None);
        self.active.set(empty_show_state());
        self.plates.clear();
        self.refresh();
        self.plates.reload_list();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(slug: &str, name: &str) -> StreamOutputSummary {
        StreamOutputSummary {
            id: 1,
            slug: slug.to_string(),
            name: name.to_string(),
            default_transition_ms: 300,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: None,
            config_revision: 0,
        }
    }

    fn outputs() -> Vec<StreamOutputSummary> {
        vec![output("stream", "Strih"), output("timer", "Timer")]
    }

    #[test]
    fn a_create_sends_the_trimmed_name_and_its_derived_slug() {
        assert_eq!(
            create_request("  Moderátor 2 ", &outputs()),
            Ok(("moderator-2".to_string(), "Moderátor 2".to_string()))
        );
    }

    #[test]
    fn a_create_is_refused_inline_before_any_request() {
        let outputs = outputs();
        let refused = |name: &str| create_request(name, &outputs).unwrap_err();
        assert_eq!(refused("   "), "Zadaj názov výstupu.");
        assert_eq!(
            refused(&"x".repeat(OUTPUT_NAME_MAX + 1)),
            "Názov môže mať najviac 100 znakov."
        );
        assert_eq!(
            refused("***"),
            "Názov musí obsahovať aspoň jedno písmeno a–z alebo číslo."
        );
        assert_eq!(
            refused("API"),
            "Adresa /stream/api je vyhradená, zvoľ iný názov."
        );
        assert_eq!(
            refused("Timer"),
            "Výstup s adresou /stream/timer už existuje."
        );
        assert_eq!(
            refused("strih"),
            "Výstup s názvom strih už existuje.",
            "the name of output `stream` is taken, whatever the case"
        );
    }

    #[test]
    fn a_rename_keeps_its_own_name_and_refuses_another_outputs() {
        let outputs = outputs();
        assert_eq!(
            rename_request(" Strih  ", "stream", &outputs),
            Ok("Strih".to_string())
        );
        assert_eq!(
            rename_request("Nový", "stream", &outputs),
            Ok("Nový".to_string())
        );
        assert_eq!(
            rename_request("TIMER", "stream", &outputs),
            Err("Výstup s názvom TIMER už existuje.".to_string())
        );
        assert_eq!(
            rename_request("  ", "stream", &outputs),
            Err("Zadaj názov výstupu.".to_string())
        );
        assert_eq!(
            rename_request(&"é".repeat(OUTPUT_NAME_MAX), "stream", &outputs).map(|n| n.len()),
            Ok(OUTPUT_NAME_MAX * 2),
            "the cap counts characters, not bytes"
        );
    }

    #[test]
    fn the_obs_url_is_the_output_page_on_this_server() {
        assert_eq!(
            obs_url("http://10.77.9.205", "stream"),
            "http://10.77.9.205/stream/stream"
        );
    }

    #[test]
    fn refusals_read_in_slovak_for_each_action() {
        let status = |code: u16, detail: &str| ApiError::Refused(code, detail.to_string());
        assert_eq!(
            refusal_message(Asked::New, &status(409, "exists")),
            "Výstup s touto adresou už existuje."
        );
        assert_eq!(
            refusal_message(Asked::Rename, &status(404, "stream output not found")),
            "Výstup už neexistuje."
        );
        assert_eq!(
            refusal_message(
                Asked::Rename,
                &status(422, "output name must be 1..=100 characters")
            ),
            "Server názov odmietol (output name must be 1..=100 characters)."
        );
        assert_eq!(
            refusal_message(Asked::New, &status(500, "boom")),
            "Vytvorenie zlyhalo (HTTP 500)."
        );
        assert_eq!(
            refusal_message(Asked::Rename, &status(503, "busy")),
            "Premenovanie zlyhalo (HTTP 503)."
        );
    }

    #[test]
    fn a_refused_delete_never_reads_like_a_refused_create_or_rename() {
        let status = |code: u16, detail: &str| ApiError::Refused(code, detail.to_string());
        let refused = |code: u16| refusal_message(Asked::Delete, &status(code, "detail"));
        assert_eq!(
            refused(404),
            "Výstup už neexistuje.",
            "another operator was first"
        );
        assert_eq!(refused(500), "Zmazanie zlyhalo (HTTP 500).");
        assert_eq!(
            refused(409),
            "Zmazanie zlyhalo (HTTP 409).",
            "not the create message about an existing address"
        );
        assert_eq!(
            refused(422),
            "Zmazanie zlyhalo (HTTP 422).",
            "not the rename message about a rejected name"
        );
    }

    #[test]
    fn the_seeded_stream_output_is_never_deletable_from_the_editor() {
        let companion = Some("Predvolený výstup pre Companion – nedá sa zmazať");
        assert_eq!(delete_blocked("stream", &outputs()), companion);
        assert_eq!(
            delete_blocked("stream", &[output("stream", "Strih")]),
            companion,
            "the Companion reason wins over the last-output one"
        );
    }

    #[test]
    fn another_listed_output_is_deletable_while_a_second_one_remains() {
        assert_eq!(delete_blocked("timer", &outputs()), None);
    }

    #[test]
    fn the_last_output_and_an_unlisted_one_are_not_deletable() {
        assert_eq!(
            delete_blocked("timer", &[output("timer", "Timer")]),
            Some("Posledný výstup sa nedá zmazať")
        );
        let loading = Some("Zoznam výstupov sa ešte načítava");
        assert_eq!(delete_blocked("timer", &[]), loading, "list not loaded yet");
        assert_eq!(delete_blocked("gone", &outputs()), loading, "stale slug");
    }

    #[test]
    fn after_a_delete_the_editor_moves_to_the_first_remaining_output() {
        let list = vec![
            output("moderator", "Moderátor"),
            output("stream", "Strih"),
            output("timer", "Timer"),
        ];
        assert_eq!(
            next_output_after_delete("moderator", &list),
            Some("stream".to_string()),
            "the deleted first entry is skipped"
        );
        assert_eq!(
            next_output_after_delete("timer", &list),
            Some("moderator".to_string())
        );
        assert_eq!(
            next_output_after_delete("only", &[output("only", "Jediný")]),
            None
        );
    }

    #[test]
    fn the_delete_question_names_the_output() {
        assert_eq!(delete_title("Strih 2"), "Zmazať výstup „Strih 2“?");
    }

    #[test]
    fn the_delete_question_says_all_that_goes_with_the_output() {
        let url = "http://presenter/stream/timer";
        let effects = delete_effects(url, false);
        assert!(effects.starts_with("Adresa v OBS: http://presenter/stream/timer\n"));
        assert!(effects.contains("scény, prvky a menovky"));
        assert!(!effects.contains("Neuložené"));
        assert!(delete_effects(url, true).ends_with("Neuložené zmeny otvoreného prvku sa zahodia."));
    }

    #[test]
    fn a_listed_output_stays_selected() {
        let list = [
            output("moderator", "moderator"),
            output("stream", "stream"),
            output("timer", "timer"),
        ];
        assert_eq!(fallback_output("timer", &list), None);
        assert_eq!(fallback_output("moderator", &list), None);
    }

    #[test]
    fn a_missing_output_falls_back_to_the_first_listed() {
        let list = [output("moderator", "moderator"), output("stream", "stream")];
        assert_eq!(
            fallback_output("gone", &list),
            Some("moderator".to_string())
        );
    }

    #[test]
    fn only_the_newest_output_list_request_counts() {
        let first = next_outputs_request();
        let second = next_outputs_request();
        assert!(
            !is_latest_outputs_request(first),
            "an older request is outdated"
        );
        assert!(is_latest_outputs_request(second));
    }

    #[test]
    fn lists_with_the_same_slugs_and_names_are_the_same_entries() {
        let shown = [output("stream", "stream"), output("timer", "timer")];
        let mut fetched = shown.clone();
        fetched[0].config_revision = 9;
        assert!(
            same_entries(&shown, &fetched),
            "a revision bump is not a change"
        );
        fetched[1].name = "Hodiny".to_string();
        assert!(!same_entries(&shown, &fetched), "a rename is a change");
        assert!(
            !same_entries(&shown, &shown[..1]),
            "a removed output is a change"
        );
    }

    #[test]
    fn an_empty_list_has_nothing_to_fall_back_to() {
        assert_eq!(fallback_output("stream", &[]), None);
    }
}
