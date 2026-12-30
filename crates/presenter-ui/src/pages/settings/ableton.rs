//! Ableton control card (AbleSet + OSC) for the settings page (#347).

use crate::components::talk::Talk;
use leptos::prelude::*;

use super::row_status::state_label;
use super::{format_timestamp, parse_port_in_range, STATUS_REFRESH_MS};
use crate::api::call::call;
use crate::components::until_read::UntilRead;
use crate::state::poll::Poll;
use crate::state::read::{renew, Read};
use presenter_api::devices::ableton::{ReadAbleSet, ReadLastNote, ReadSongPlayed, SetAbleSet};
use presenter_core::{AbleSetSettings, AbleSetSettingsDraft, AbleSetStatusSnapshot};

/// The setting as it stands in the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Fields {
    enabled: bool,
    host: String,
    http_port: String,
    library: String,
    osc_port: String,
    song_prefix_length: u8,
}

impl From<AbleSetSettings> for Fields {
    fn from(stored: AbleSetSettings) -> Self {
        Self {
            enabled: stored.enabled,
            host: stored.host,
            http_port: stored.http_port.to_string(),
            library: stored.library_name,
            osc_port: stored.osc_port.to_string(),
            song_prefix_length: stored.song_prefix_length,
        }
    }
}

impl From<&AbleSetStatusSnapshot> for Fields {
    fn from(now: &AbleSetStatusSnapshot) -> Self {
        Self {
            enabled: now.enabled,
            host: now.host.clone(),
            http_port: now.http_port.to_string(),
            library: now.library_name.clone(),
            osc_port: now.osc_port.to_string(),
            song_prefix_length: now.song_prefix_length,
        }
    }
}

impl Fields {
    /// Somebody else changed the setting from `before` to `now`: the operator's
    /// key, another page. It shows here too, except in a field that was changed
    /// here and not saved yet (#1142).
    fn follow(&mut self, before: &Self, now: &Self) {
        fn field<T: PartialEq + Clone>(shown: &mut T, before: &T, now: &T) {
            if shown == before {
                shown.clone_from(now);
            }
        }
        field(&mut self.enabled, &before.enabled, &now.enabled);
        field(&mut self.host, &before.host, &now.host);
        field(&mut self.http_port, &before.http_port, &now.http_port);
        field(&mut self.library, &before.library, &now.library);
        field(&mut self.osc_port, &before.osc_port, &now.osc_port);
        self.song_prefix_length = now.song_prefix_length;
    }
}

#[component]
pub fn AbletonCard() -> impl IntoView {
    let talk = use_ctx!(Talk);
    let fields = RwSignal::new(Fields::default());
    let stored = StoredValue::new(Fields::default());
    let read = RwSignal::new(Read::Underway);
    let form_status = RwSignal::new(String::new());
    let form_state = RwSignal::new(String::from("idle"));
    let busy = RwSignal::new(false);

    let song = Poll::of(ReadSongPlayed);
    song.every(STATUS_REFRESH_MS);
    let ableset_status = song.known;
    let note = Poll::of(ReadLastNote);
    note.every(STATUS_REFRESH_MS);
    let osc_status = note.known;

    let show = move |setting: AbleSetSettings| {
        let now = Fields::from(setting);
        stored.set_value(now.clone());
        fields.set(now);
    };
    Effect::new(move || {
        let Some(now) = ableset_status.with(|status| status.as_ref().map(Fields::from)) else {
            return;
        };
        let before = stored.get_value();
        if read.with_untracked(|read| read.here().is_some()) && before != now {
            fields.update(|fields| fields.follow(&before, &now));
            stored.set_value(now);
        }
    });
    let ask = move |()| {
        leptos::task::spawn_local(async move {
            let _ = renew(read, call(ReadAbleSet, (), ()).await.map(show));
        });
    };

    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let form = fields.get_untracked();
        let ports = (
            parse_port_in_range(&form.http_port),
            parse_port_in_range(&form.osc_port),
        );
        let (Some(http_port), Some(osc_port)) = ports else {
            form_state.set("error".to_string());
            form_status.set("Port musí byť od 1 do 65535.".to_string());
            return;
        };
        let draft = AbleSetSettingsDraft {
            enabled: form.enabled,
            host: form.host.trim().to_string(),
            osc_port,
            http_port,
            library_name: form.library.trim().to_string(),
            song_prefix_length: form.song_prefix_length,
        };
        busy.set(true);
        form_state.set("loading".to_string());
        form_status.set("Ukladám nastavenia Abletonu…".to_string());
        leptos::task::spawn_local(async move {
            match call(SetAbleSet, (), draft).await {
                Ok(cfg) => {
                    show(cfg);
                    form_state.set("success".to_string());
                    form_status.set("Nastavenia Abletonu sú uložené.".to_string());
                    talk.good("Nastavenia Abletonu sú uložené.");
                    song.ask();
                    note.ask();
                }
                Err(err) => {
                    form_state.set("error".to_string());
                    let failed = "Nastavenia Abletonu sa nepodarilo uložiť";
                    form_status.set(err.told(failed));
                    talk.failed(failed, &err);
                }
            }
            busy.set(false);
        });
    };

    let ableset_state_label = move || {
        ableset_status.with(|status| match status {
            None => "checking",
            Some(status) if !status.enabled => "disabled",
            Some(status) if status.tracking => "tracking",
            Some(_) => "enabled",
        })
    };
    let osc_state_label = move || {
        osc_status.with(|status| match status {
            None => "checking",
            Some(status) if !status.enabled => "disabled",
            Some(status) if status.listening => "listening",
            Some(_) => "enabled",
        })
    };

    view! {
        <section class="settings__card">
            <header class="settings__card-header">
                <div>
                    <h2>"Ovládanie z Abletonu"</h2>
                    <p>"Sledovanie AbleSetu a príjem OSC v Presenteri."</p>
                </div>
            </header>
            <form class="settings__form" data-role="ableset-form" autocomplete="off"
                data-mode=move || if fields.with(|f| f.enabled) { "enabled" } else { "disabled" }
                on:submit=on_submit>
                <UntilRead read=read role="ableset-unread" ask=ask>
                <div class="settings__form-row settings__form-row--single">
                    <label class="settings__form-checkbox">
                        <input type="checkbox" data-role="ableset-enabled"
                            prop:checked=move || fields.with(|f| f.enabled)
                            on:change=move |ev| fields.update(|f| f.enabled = event_target_checked(&ev)) />
                        <span>"Zapnúť automatiku z Abletonu"</span>
                    </label>
                </div>
                <div class="settings__form-row settings__form-row--port-middle">
                    <label>
                        <span>"Adresa AbleSetu"</span>
                        <input type="text" class="ws-field" data-role="ableset-host" required
                            aria-required="true"
                            aria-describedby="ableton-form-status"
                            aria-invalid=move || (form_state.get() == "error").to_string()
                            prop:value=move || fields.with(|f| f.host.clone())
                            on:input=move |ev| fields.update(|f| f.host = event_target_value(&ev)) />
                    </label>
                    <label class="settings__form-control--small">
                        <span>"Port HTTP"</span>
                        <input type="number" class="ws-field" data-role="ableset-http-port" min="1" max="65535" required
                            aria-required="true"
                            aria-describedby="ableton-form-status"
                            aria-invalid=move || (form_state.get() == "error").to_string()
                            prop:value=move || fields.with(|f| f.http_port.clone())
                            on:input=move |ev| fields.update(|f| f.http_port = event_target_value(&ev)) />
                    </label>
                    <label>
                        <span>"Názov knižnice"</span>
                        <input type="text" class="ws-field" data-role="ableset-library" required
                            aria-required="true"
                            aria-describedby="ableton-form-status"
                            aria-invalid=move || (form_state.get() == "error").to_string()
                            prop:value=move || fields.with(|f| f.library.clone())
                            on:input=move |ev| fields.update(|f| f.library = event_target_value(&ev)) />
                    </label>
                </div>
                <div class="settings__form-row settings__form-row--single">
                    <label class="settings__form-control--small">
                        <span>"Port pre OSC"</span>
                        <input type="number" class="ws-field" data-role="osc-port" min="1" max="65535" required
                            aria-required="true"
                            aria-describedby="ableton-form-status"
                            aria-invalid=move || (form_state.get() == "error").to_string()
                            prop:value=move || fields.with(|f| f.osc_port.clone())
                            on:input=move |ev| fields.update(|f| f.osc_port = event_target_value(&ev)) />
                    </label>
                </div>
                <div class="settings__form-actions">
                    <button type="submit" class="ws-button ws-main"
                        data-role="ableset-submit" prop:disabled=move || busy.get()>"Uložiť"</button>
                </div>
                <p id="ableton-form-status" class="settings__form-status" data-role="ableset-form-status" data-state=move || form_state.get()>
                    {move || form_status.get()}
                </p>
                </UntilRead>
            </form>
            <div class="settings__status-panel">
                <span class=move || format!("settings__status settings__status--{}", ableset_state_label())
                    data-role="ableset-status-indicator" data-state=ableset_state_label>
                    {move || state_label(ableset_state_label())}
                </span>
                <dl class="settings__status-list">
                    <div>
                        <dt>"Aktuálna pieseň"</dt>
                        <dd data-role="ableset-status-song">
                            {move || ableset_status.get()
                                .and_then(|s| s.last_song.map(|song| song.name))
                                .filter(|n| !n.is_empty())
                                .unwrap_or_else(|| "—".to_string())}
                        </dd>
                    </div>
                    <div>
                        <dt>"Posledná zmena"</dt>
                        <dd data-role="ableset-status-updated">
                            {move || ableset_status.get()
                                .and_then(|s| s.last_song.and_then(|song| song.last_seen_at))
                                .map(format_timestamp)
                                .unwrap_or_else(|| "—".to_string())}
                        </dd>
                    </div>
                </dl>
                <p class="settings__list-meta settings__list-meta--warning" data-role="ableset-status-error"
                    data-visible=move || if ableset_status.get().and_then(|s| s.last_error).is_some() { "true" } else { "false" }>
                    {move || ableset_status.get().and_then(|s| s.last_error)
                        .map(|e| format!("⚠ {e}")).unwrap_or_default()}
                </p>
            </div>
            <div class="settings__status-panel">
                <span class=move || format!("settings__status settings__status--{}", osc_state_label())
                    data-role="osc-status-indicator" data-state=osc_state_label>
                    {move || state_label(osc_state_label())}
                </span>
                <dl class="settings__status-list">
                    <div>
                        <dt>"Posledná udalosť"</dt>
                        <dd data-role="osc-status-last-message">
                            {move || osc_status.get()
                                .and_then(|s| s.last_message_at)
                                .map(format_timestamp)
                                .unwrap_or_else(|| "—".to_string())}
                        </dd>
                    </div>
                    <div>
                        <dt>"Posledná nota"</dt>
                        <dd data-role="osc-status-last-note">
                            {move || {
                                let status = osc_status.get();
                                match status.as_ref().and_then(|s| s.last_note) {
                                    Some(note) => {
                                        match status.as_ref().and_then(|s| s.last_velocity) {
                                            Some(vel) => format!("nota {note} (sila {vel})"),
                                            None => format!("nota {note}"),
                                        }
                                    }
                                    None => "—".to_string(),
                                }
                            }}
                        </dd>
                    </div>
                </dl>
                <p class="settings__list-meta settings__list-meta--warning" data-role="osc-status-error"
                    data-visible=move || if osc_status.get().and_then(|s| s.last_error).is_some() { "true" } else { "false" }>
                    {move || osc_status.get().and_then(|s| s.last_error)
                        .map(|e| format!("⚠ {e}")).unwrap_or_default()}
                </p>
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_from_elsewhere_leaves_what_is_being_written() {
        let before = Fields {
            enabled: true,
            host: "a.lan".to_string(),
            library: "Piesne".to_string(),
            ..Fields::default()
        };
        let mut shown = Fields {
            library: "Žalmy".to_string(),
            ..before.clone()
        };
        let now = Fields {
            enabled: false,
            host: "b.lan".to_string(),
            library: "Chvály".to_string(),
            ..before.clone()
        };

        shown.follow(&before, &now);

        assert_eq!(
            shown,
            Fields {
                library: "Žalmy".to_string(),
                ..now
            }
        );
    }
}
