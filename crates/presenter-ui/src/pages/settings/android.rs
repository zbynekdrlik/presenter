//! Android stage launchers card for the settings page (#347).
//!
//! #819: the list, its inline editor (Edit in the row, "+ Pridať obrazovku" at the top),
//! the fetch / save / delete flow and the keyed rows are the shared
//! `list_card::ListCard`, the same as the Resolume card. This file supplies the
//! Android API and copy and the row's own parts (launch status badge, attempts, error,
//! Test). What opens on the TV is not asked for (#879): the server launches the Presenter
//! Stage app. Rows are keyed on identity plus the fields they show or edit ([`row_key`]),
//! never on the live launch status.

use chrono::{DateTime, Utc};
use leptos::prelude::*;
use presenter_api::devices::displays::{
    AddDisplay, AndroidStageDisplayStatusSnapshot, DeleteDisplay, Display, DisplayDraft,
    EditDisplay, LaunchDisplay, ListDisplays,
};
use presenter_core::AndroidStageDisplayId;

use super::connection_form::{
    ConnectionForm, ConnectionSpec, DraftValues, Submission, SAVING_TITLE, UNSAVED_TITLE,
};
use super::host_editor::EditorSpec;
use super::list_card::{CardItem, CardText, ListCard, RowParts};
use super::row_status::{
    android_announced, android_attempts, android_state, state_label, updated_created,
};
use super::ToastHandle;
use crate::api::call::call;
use crate::api::ApiError;

static TEXT: CardText<ConnectionForm> = CardText {
    editor: EditorSpec {
        role: "android",
        message_id: "android-form-status",
        message_role: "android-form-status",
        new_title: "Nová pódiová obrazovka Android",
        new_submit: "Pridať obrazovku",
        edit_title: "Upraviť pódiovú obrazovku Android",
        save_text: "Uložiť",
        cancel_text: "Zrušiť",
        unsaved_title: UNSAVED_TITLE,
        saving_title: SAVING_TITLE,
    },
    form: ConnectionSpec {
        label_placeholder: "Pódium vľavo",
        host_placeholder: "sd1l.lan",
        // The adb port.
        default_port: 5555,
    },
    list_role: "android-display-list",
    add_text: "+ Pridať obrazovku",
    empty_text: "Zatiaľ žiadna pódiová obrazovka Android.",
    fallback_name: "túto obrazovku",
    edit_text: "Upraviť",
    delete_text: "Odstrániť",
    delete_question: ("Odstrániť „", "“? Presenter sa na ňu prestane pripájať."),
    saving: "Ukladám obrazovku…",
    creating: "Pridávam obrazovku…",
    updated: "Obrazovka je uložená.",
    added: "Obrazovka je pridaná.",
    deleted: "Obrazovka je odstránená.",
    save_failed: "Obrazovku sa nepodarilo uložiť.",
    delete_failed: "Obrazovku sa nepodarilo odstrániť.",
    removed_elsewhere: "Túto obrazovku medzitým niekto odstránil.",
};

/// A row's `<For>` key: its id plus every field the row shows or edits — never the
/// live launch status, so a poll never rebuilds a row.
fn row_key(d: &Display) -> RowKey {
    (
        d.id,
        d.label.clone(),
        d.host.clone(),
        d.port,
        d.is_enabled,
        (d.device_bound, d.announced_host.clone(), d.announced_at),
    )
}

/// Identity, the edited fields and (#1062) the announcement the row shows.
type RowKey = (
    AndroidStageDisplayId,
    String,
    String,
    u16,
    bool,
    (bool, Option<String>, Option<DateTime<Utc>>),
);

impl CardItem for Display {
    type Id = AndroidStageDisplayId;
    type Form = ConnectionForm;
    type Status = AndroidStageDisplayStatusSnapshot;
    type Key = RowKey;

    fn id(&self) -> AndroidStageDisplayId {
        self.id
    }

    fn key(&self) -> Self::Key {
        row_key(self)
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn address(&self) -> (String, String) {
        (self.host.clone(), format!(":{}", self.port))
    }

    fn values(&self) -> DraftValues {
        DraftValues {
            label: self.label.clone(),
            host: self.host.clone(),
            port: self.port.to_string(),
            enabled: self.is_enabled,
        }
    }

    fn is_enabled(&self) -> bool {
        self.is_enabled
    }

    fn status(&self) -> Option<AndroidStageDisplayStatusSnapshot> {
        Some(self.status.clone())
    }

    fn timestamps(&self) -> Option<String> {
        Some(updated_created(self.updated_at, self.created_at))
    }

    async fn list() -> Result<Vec<Self>, ApiError> {
        call(ListDisplays, (), ()).await
    }

    async fn save(
        id: Option<AndroidStageDisplayId>,
        submission: Submission,
    ) -> Result<(), ApiError> {
        let draft = DisplayDraft {
            label: submission.fields.label,
            host: submission.fields.host,
            port: submission.fields.port,
            launch_component: None,
            is_enabled: submission.enabled,
        };
        match id {
            Some(id) => call(EditDisplay, id, draft).await.map(drop),
            None => call(AddDisplay, (), draft).await.map(drop),
        }
    }

    async fn delete(id: AndroidStageDisplayId) -> Result<(), ApiError> {
        call(DeleteDisplay, id, ()).await
    }
}

#[component]
pub fn AndroidCard(toast: ToastHandle) -> impl IntoView {
    let card = ListCard::<Display>::new(toast, &TEXT);

    let test_display = move |id: AndroidStageDisplayId| {
        leptos::task::spawn_local(async move {
            match call(LaunchDisplay, id, ()).await {
                Ok(()) => {
                    toast.show("Spustenie je zaradené — obnovujem stav…", "success");
                    gloo_timers::future::TimeoutFuture::new(600).await;
                    card.fetch().await;
                }
                Err(err) => toast.show(&format!("Spustenie sa nepodarilo. {err}"), "error"),
            }
        });
    };

    // The Android parts of a row: launch status badge, the
    // attempts line, the error, and Test before the shared Edit / Delete.
    let row = move |d: &Display, status: Memo<Option<AndroidStageDisplayStatusSnapshot>>| {
        let (id, is_enabled) = (d.id, d.is_enabled);
        let state = move || status.with(|s| android_state(s.as_ref(), is_enabled).as_str());
        let status_class = move || format!("settings__status settings__status--{}", state());
        let status_label = move || state_label(state());
        let attempts = move || status.with(|s| android_attempts(s.as_ref()));
        let warning = move || {
            status
                .with(|s| s.as_ref().and_then(|s| s.last_error.clone()))
                .map(|err| {
                    view! {
                        <p class="settings__list-meta settings__list-meta--warning"
                            data-role="android-error">{format!("⚠ {err}")}</p>
                    }
                })
        };
        let announced =
            android_announced(d.device_bound, d.announced_host.as_deref(), d.announced_at);
        RowParts {
            line: view! {
                <span class=status_class data-role="android-status" data-state=state>
                    {status_label}
                </span>
            }
            .into_any(),
            meta: Some(
                view! {
                    <p class="settings__list-meta settings__list-meta--muted"
                        data-role="android-attempts">{attempts}</p>
                    <p class="settings__list-meta settings__list-meta--muted"
                        data-role="android-announced">{announced}</p>
                }
                .into_any(),
            ),
            warning: warning.into_any(),
            actions: view! {
                <button type="button" class="ui-button"
                    data-role="android-test" data-id=id.to_string()
                    on:click=move |_| test_display(id)>"Otestovať"</button>
            }
            .into_any(),
        }
    };
    let displays = card.items();

    view! {
        <section class="settings__card">
            <header class="settings__card-header">
                <div>
                    <h2>"Pódiové obrazovky Android"</h2>
                    <p>"Každý televízor Android ostane na pódiovej obrazovke: Presenter sa naň znova pripojí a otvorí pódium vždy, keď sa zariadenie objaví."</p>
                </div>
                <div class="settings__badge-group">
                    <span class="settings__badge" data-role="android-count">
                        {move || displays.with(Vec::len).to_string()}
                    </span>
                    <span class="settings__badge-label">"Obrazovky"</span>
                </div>
            </header>
            {card.render_list(row)}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::row_key;
    use presenter_api::devices::displays::{
        AndroidStageDisplayState, AndroidStageDisplayStatusSnapshot, Display,
    };
    use presenter_core::{AndroidStageDisplayId, DEFAULT_LAUNCH_PACKAGE};

    fn display(state: AndroidStageDisplayState, updated_at: &str) -> Display {
        Display {
            id: AndroidStageDisplayId::from_uuid(uuid::Uuid::nil()),
            label: "Stage Left".into(),
            host: "sd1l.lan".into(),
            port: 5555,
            launch_component: DEFAULT_LAUNCH_PACKAGE.into(),
            is_enabled: true,
            created_at: "2026-12-24T18:00:00Z".parse().unwrap(),
            updated_at: updated_at.parse().unwrap(),
            status: AndroidStageDisplayStatusSnapshot {
                state,
                ..AndroidStageDisplayStatusSnapshot::disabled()
            },
            device_bound: false,
            announced_host: None,
            announced_at: None,
        }
    }

    #[test]
    fn a_launch_status_change_keeps_the_row() {
        assert_eq!(
            row_key(&display(
                AndroidStageDisplayState::Connecting,
                "2026-12-27T07:00:00Z"
            )),
            row_key(&display(
                AndroidStageDisplayState::Running,
                "2026-12-27T08:00:00Z"
            ))
        );
    }

    #[test]
    fn every_shown_or_edited_field_re_keys_the_row() {
        let base = display(AndroidStageDisplayState::Running, "2026-12-27T07:00:00Z");
        let changed = [
            Display {
                label: "Stage Right".into(),
                ..base.clone()
            },
            Display {
                host: "sd1r.lan".into(),
                ..base.clone()
            },
            Display {
                port: 5556,
                ..base.clone()
            },
            Display {
                is_enabled: false,
                ..base.clone()
            },
            Display {
                device_bound: true,
                ..base.clone()
            },
            Display {
                announced_host: Some("tv.example".into()),
                ..base.clone()
            },
        ];
        for edited in &changed {
            assert_ne!(row_key(&base), row_key(edited));
        }
    }
}
