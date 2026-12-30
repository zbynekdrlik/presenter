//! #819: the list card shared by the settings list cards — the Resolume
//! connections, the Android stage displays and (#852 C1b) the listening
//! microphones.
//!
//! [`ListCard`] owns everything the cards used to copy between them, so its
//! guards live in one place:
//! - the list fetch, numbered by `state::newest::Newest` (a poll sent before a
//!   save and answered after it is dropped) and followed by `forget_missing` (an
//!   editor on a row deleted elsewhere closes, with a toast);
//! - the 5 s status poll;
//! - save (on success: reload, then `finish_save`; a failed request settles at
//!   once), and delete;
//! - every keyed row: its live status / timestamp `Memo`s, the inline editor or the
//!   summary, the Edit / Delete buttons with their trigger locks and focus return.
//!
//! A card supplies its item type and API ([`CardItem`] — its `Form` is what the
//! inline editor edits, `host_editor::EditorForm`), its copy ([`CardText`]) and the
//! card-specific parts of a row ([`RowParts`]).

use std::hash::Hash;

use leptos::prelude::*;

use super::host_editor::{
    focus_on_close, render_editor, EditTarget, EditorForm, EditorSpec, ListEditor, RowId,
    TriggerLock,
};
use super::STATUS_REFRESH_MS;
use crate::api::ApiError;
use crate::components::talk::Talk;
use crate::state::newest::Newest;

/// One item of a list card, plus the API calls that list, save and delete it.
// `async fn` in a crate-private trait: the futures run on `spawn_local` and never
// need to be `Send`.
#[allow(async_fn_in_trait)]
pub(super) trait CardItem: Clone + Send + Sync + 'static {
    type Id: RowId;
    /// What the inline editor edits.
    type Form: EditorForm;
    /// The live status the row reads through a `Memo`.
    type Status: Clone + PartialEq + Send + Sync + 'static;
    /// The row's `<For>` key: the id plus every field the row shows or edits. Never
    /// the live status, so a poll never rebuilds a row (or touches its editor).
    type Key: Eq + Hash + 'static;

    fn id(&self) -> Self::Id;
    fn key(&self) -> Self::Key;
    /// The row's title; it also names the item in the delete confirmation.
    fn label(&self) -> &str;
    /// The address line: the `<code>` part and the text right after it
    /// (`host` + `:port` for a connection).
    fn address(&self) -> (String, String);
    /// The values the editor opens with for this item.
    fn values(&self) -> <Self::Form as EditorForm>::Values;
    /// The row's `data-enabled`; an item without such a switch is always enabled.
    fn is_enabled(&self) -> bool {
        true
    }
    fn status(&self) -> Option<Self::Status>;
    /// The muted "Updated … · Created …" line; `None` leaves the line out.
    fn timestamps(&self) -> Option<String>;

    async fn list() -> Result<Vec<Self>, ApiError>;
    /// Create (`id` is `None`) or update an item from a validated editor submission.
    async fn save(
        id: Option<Self::Id>,
        submission: <Self::Form as EditorForm>::Submission,
    ) -> Result<(), ApiError>;
    async fn delete(id: Self::Id) -> Result<(), ApiError>;
}

/// A list card's copy, roles and form config. `editor.role` prefixes the shared
/// `data-role`s: `<role>-add`, `<role>-new-item`, `<role>-empty`, `<role>-edit`,
/// `<role>-delete`.
pub(super) struct CardText<F: EditorForm> {
    pub(super) editor: EditorSpec,
    /// The card's form config (placeholders, the new item's port).
    pub(super) form: F::Config,
    /// `data-role` of the `<ul>`.
    pub(super) list_role: &'static str,
    pub(super) add_text: &'static str,
    pub(super) empty_text: &'static str,
    /// Names the item in the delete confirmation when its label is unknown.
    pub(super) fallback_name: &'static str,
    /// The row's buttons.
    pub(super) edit_text: &'static str,
    pub(super) delete_text: &'static str,
    /// What the question adds before the item is deleted.
    pub(super) delete_warning: &'static str,
    /// The editor's message line while an update / a create is in flight.
    pub(super) saving: &'static str,
    pub(super) creating: &'static str,
    /// Said after a successful update / create / delete.
    pub(super) updated: &'static str,
    pub(super) added: &'static str,
    pub(super) deleted: &'static str,
    /// Prefixes of the failure messages (the error follows).
    pub(super) save_failed: &'static str,
    pub(super) delete_failed: &'static str,
    /// The toast when the row being edited was deleted elsewhere.
    pub(super) removed_elsewhere: &'static str,
}

/// The card-specific parts of a row's summary.
pub(super) struct RowParts {
    /// After the address on the address line: the status badge, then an aside.
    pub(super) line: AnyView,
    /// Muted lines above "Updated … · Created …".
    pub(super) meta: Option<AnyView>,
    /// The (reactive) warning under "Updated … · Created …".
    pub(super) warning: AnyView,
    /// Buttons before Edit / Delete.
    pub(super) actions: AnyView,
}

/// A failed request's line: the card's `prefix`, then the server's own (Slovak)
/// message when it sent one ([`ApiError::Refused`]) or the card's own refusal
/// ([`ApiError::NotFound`]), else the error as it is.
pub(super) fn failure_text(prefix: &str, err: &ApiError) -> String {
    match err {
        ApiError::Refused(_, message) | ApiError::NotFound(message) => {
            format!("{prefix} {message}")
        }
        other => format!("{prefix} {other}"),
    }
}

/// A list card's state. `Copy` (signals and a `'static` reference only).
pub(super) struct ListCard<T: CardItem> {
    /// The last applied list. Written only by [`Self::fetch`]; cards read it through
    /// [`Self::items`].
    items: RwSignal<Vec<T>>,
    editor: ListEditor<T::Form, T::Id>,
    answers: StoredValue<Newest>,
    talk: Talk,
    text: &'static CardText<T::Form>,
}

impl<T: CardItem> Clone for ListCard<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: CardItem> Copy for ListCard<T> {}

impl<T: CardItem> ListCard<T> {
    /// The card's state; loads the list and starts the 5 s status poll.
    pub(super) fn new(talk: Talk, text: &'static CardText<T::Form>) -> Self {
        let card = Self {
            items: RwSignal::new(Vec::new()),
            editor: ListEditor::new(text.form),
            answers: StoredValue::new(Newest::default()),
            talk,
            text,
        };
        card.reload();
        gloo_timers::callback::Interval::new(STATUS_REFRESH_MS, move || card.reload()).forget();
        card
    }

    fn reload(self) {
        leptos::task::spawn_local(self.fetch());
    }

    /// The list as last applied, read-only (the card header counts it): only
    /// [`Self::fetch`] writes it, so no card shows an older list over a newer one.
    pub(super) fn items(self) -> ReadSignal<Vec<T>> {
        self.items.read_only()
    }

    /// Every list fetch goes through here (poll, save, delete, a card's own Test):
    /// numbered, so a slow older response never overwrites a newer one, and an editor
    /// left open on an item deleted elsewhere closes, saying so.
    pub(super) async fn fetch(self) {
        let Some(number) = self.answers.try_update_value(Newest::ask) else {
            return;
        };
        let Ok(list) = T::list().await else {
            return;
        };
        let is_newest = self
            .answers
            .try_update_value(|answers| answers.is_newest(number));
        if is_newest != Some(true) {
            return;
        }
        if self.editor.forget_missing(list.iter().map(T::id)) {
            self.talk.plain(self.text.removed_elsewhere);
        }
        self.items.set(list);
    }

    fn open_new(self) {
        self.editor.open_new();
    }

    fn open_edit(self, id: &T::Id) {
        let values = self
            .items
            .with_untracked(|list| list.iter().find(|item| item.id() == *id).map(T::values));
        if let Some(values) = values {
            self.editor.open_item(id.clone(), values);
        }
    }

    /// Save the open editor: request; on success reload the list, THEN settle the
    /// editor; a failed request settles at once, with no reload (`finish_save`
    /// re-enables Save last and touches only the editor the save started from).
    fn save(self) {
        let Some((ticket, submission)) = self.editor.begin_save() else {
            return;
        };
        let updating = ticket.updating();
        let creating = updating.is_none();
        let text = self.text;
        self.editor
            .mark_saving(if creating { text.creating } else { text.saving });
        leptos::task::spawn_local(async move {
            match T::save(updating, submission).await {
                Ok(()) => {
                    self.fetch().await;
                    self.talk
                        .good(if creating { text.added } else { text.updated });
                    self.editor.finish_save(&ticket, None);
                }
                Err(err) => {
                    let message = failure_text(text.save_failed, &err);
                    if !self.editor.finish_save(&ticket, Some(&message)) {
                        self.talk.bad(message);
                    }
                }
            }
        });
    }

    fn delete(self, id: T::Id) {
        let name = self
            .items
            .with_untracked(|list| {
                list.iter()
                    .find(|item| item.id() == id)
                    .map(|item| item.label().to_string())
            })
            .unwrap_or_else(|| self.text.fallback_name.to_string());
        let question = format!("Odstrániť „{name}“?");
        let warning = self.text.delete_warning;
        self.talk.ask_with(question, warning, "Odstrániť", move || {
            let id = id.clone();
            leptos::task::spawn_local(async move {
                match T::delete(id.clone()).await {
                    Ok(()) => {
                        self.editor.discard_if_open_on(&id);
                        self.fetch().await;
                        self.talk.good(self.text.deleted);
                    }
                    Err(err) => self.talk.bad(failure_text(self.text.delete_failed, &err)),
                }
            });
        });
    }

    /// The "+ Add …" toolbar and the list: the new-item editor first, then the rows,
    /// keyed by [`CardItem::key`]. `row` builds each row's card-specific parts.
    pub(super) fn render_list<R>(self, row: R) -> impl IntoView
    where
        R: Fn(&T, Memo<Option<T::Status>>) -> RowParts + Copy + Send + Sync + 'static,
    {
        let editor = self.editor;
        let text = self.text;
        let spec = text.editor;
        let role = spec.role;
        let list_role = text.list_role;
        let add_text = text.add_text;
        let empty_text = text.empty_text;
        let items = self.items;
        let save = move || self.save();
        let adding = move || editor.is_new();
        let add_lock = Memo::new(move |_| editor.trigger_lock(&EditTarget::New));
        let add_ref = NodeRef::<leptos::html::Button>::new();
        focus_on_close(editor, add_ref, EditTarget::New);
        let each_item = move || items.get();
        let row_view = move |item: T| self.render_row(item, row);

        view! {
            <>
                <div class="settings__list-toolbar">
                    <button type="button" class="ws-button"
                        node_ref=add_ref data-role=format!("{role}-add")
                        data-lock=move || add_lock.get().map(TriggerLock::data_lock)
                        title=move || add_lock.get().and_then(|lock| lock.title(&spec))
                        prop:disabled=move || add_lock.get().is_some()
                        on:click=move |_| self.open_new()>{add_text}</button>
                </div>
                <ul class="settings__list" data-role=list_role>
                    <Show when=adding>
                        <li class="settings__list-item" data-role=format!("{role}-new-item")
                            data-editing="true">
                            {render_editor(spec, editor, true, save)}
                        </li>
                    </Show>
                    <Show when=move || items.with(Vec::is_empty) && !adding()>
                        <li class="settings__list-empty" data-role=format!("{role}-empty")>
                            {empty_text}
                        </li>
                    </Show>
                    <For each=each_item key=T::key children=row_view />
                </ul>
            </>
        }
    }

    /// One keyed row: the inline editor while it is open on this item, its summary
    /// otherwise. Status and timestamps are re-read on every poll through `Memo`s (ui
    /// skill: key on identity, read the changing state through a Memo).
    fn render_row<R>(self, item: T, row: R) -> impl IntoView
    where
        R: Fn(&T, Memo<Option<T::Status>>) -> RowParts + Copy + Send + Sync + 'static,
    {
        let editor = self.editor;
        let spec = self.text.editor;
        let items = self.items;
        let id = item.id();
        let editing_this = {
            let id = id.clone();
            Memo::new(move |_| editor.is_open_on(&id))
        };
        let status = {
            let id = id.clone();
            Memo::new(move |_| {
                items.with(|list| list.iter().find(|x| x.id() == id).and_then(T::status))
            })
        };
        let timestamps = {
            let id = id.clone();
            Memo::new(move |_| {
                items.with(|list| list.iter().find(|x| x.id() == id).and_then(T::timestamps))
            })
        };
        let enabled = item.is_enabled().to_string();
        let save = move || self.save();
        let summary = move || self.render_summary(&item, status, timestamps, row);

        view! {
            <li class="settings__list-item" data-id=id.to_string() data-enabled=enabled
                data-editing=move || editing_this.get().to_string()>
                {move || if editing_this.get() {
                    render_editor(spec, editor, false, save)
                } else {
                    summary()
                }}
            </li>
        }
    }

    /// A row's summary: label, the address + the card's line parts, the card's meta,
    /// "Updated … · Created …" (when the item has it), the warning, then the card's
    /// buttons + Edit / Delete.
    fn render_summary<R>(
        self,
        item: &T,
        status: Memo<Option<T::Status>>,
        timestamps: Memo<Option<String>>,
        row: R,
    ) -> AnyView
    where
        R: Fn(&T, Memo<Option<T::Status>>) -> RowParts,
    {
        let editor = self.editor;
        let text = self.text;
        let spec = text.editor;
        let role = spec.role;
        let id = item.id();
        let edit_ref = NodeRef::<leptos::html::Button>::new();
        focus_on_close(editor, edit_ref, EditTarget::Item(id.clone()));
        let lock = {
            let target = EditTarget::Item(id.clone());
            Memo::new(move |_| editor.trigger_lock(&target))
        };
        let parts = row(item, status);
        let label = item.label().to_string();
        let (code, after) = item.address();
        let (id_edit, id_delete) = (id.clone(), id);

        view! {
            <div class="settings__list-summary">
                <div class="settings__list-primary">
                    <div>
                        <span class="settings__host-label">{label}</span>
                    </div>
                    <p class="settings__list-line">
                        <span class="settings__host-addr">
                            <code>{code}</code>
                            {after}
                        </span>
                        {parts.line}
                    </p>
                    {parts.meta}
                    {move || timestamps.get().map(|line| view! {
                        <p class="settings__list-meta settings__list-meta--muted">{line}</p>
                    })}
                    {parts.warning}
                </div>
                <div class="settings__list-actions">
                    {parts.actions}
                    <button type="button" class="ws-button ws-quiet"
                        node_ref=edit_ref data-role=format!("{role}-edit") data-id=id_edit.to_string()
                        data-lock=move || lock.get().map(TriggerLock::data_lock)
                        title=move || lock.get().and_then(|lock| lock.title(&spec))
                        prop:disabled=move || lock.get().is_some()
                        on:click=move |_| self.open_edit(&id_edit)>{text.edit_text}</button>
                    <button type="button" class="ws-button ws-quiet settings__delete"
                        data-role=format!("{role}-delete") data-id=id_delete.to_string()
                        on:click=move |_| self.delete(id_delete.clone())>{text.delete_text}</button>
                </div>
            </div>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::failure_text;
    use crate::api::ApiError;

    #[test]
    fn a_refusal_shows_the_servers_own_words_and_anything_else_the_error() {
        let refused = ApiError::Refused(422, "Mikrofón „guest“: neplatná IP adresa.".into());
        assert_eq!(
            failure_text("Mikrofón sa nepodarilo uložiť.", &refused),
            "Mikrofón sa nepodarilo uložiť. Mikrofón „guest“: neplatná IP adresa."
        );
        let gone = ApiError::NotFound("Tento mikrofón medzitým niekto odstránil.".into());
        assert_eq!(
            failure_text("Mikrofón sa nepodarilo uložiť.", &gone),
            "Mikrofón sa nepodarilo uložiť. Tento mikrofón medzitým niekto odstránil."
        );
        let status = ApiError::Status(500, "Internal Server Error".into());
        assert_eq!(
            failure_text("Pripojenie sa nepodarilo uložiť.", &status),
            "Pripojenie sa nepodarilo uložiť. HTTP 500: Internal Server Error",
            "the connection cards' lines are unchanged"
        );
    }
}
