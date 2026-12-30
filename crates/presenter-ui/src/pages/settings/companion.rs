//! Companion (feature-flags) card for the settings page (#347).

use leptos::prelude::*;

use presenter_api::devices::buttons::{Buttons, ReadButtons, SetButtons};

use crate::api::call::call;
use crate::components::until_read::UntilRead;
use crate::state::read::{renew, Read};

#[component]
pub fn CompanionCard() -> impl IntoView {
    let enabled = RwSignal::new(false);
    let port = RwSignal::new(String::new());
    let read = RwSignal::new(Read::Underway);
    let status_msg = RwSignal::new(String::new());
    let status_state = RwSignal::new(String::from("idle"));
    let busy = RwSignal::new(false);

    let ask = move |()| {
        leptos::task::spawn_local(async move {
            let answer = call(ReadButtons, (), ()).await.map(|flags| {
                enabled.set(flags.companion_enabled);
                port.set(flags.companion_port.to_string());
            });
            let _ = renew(read, answer);
        });
    };

    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let parsed = port.get_untracked().trim().parse::<u16>();
        let port_val = match parsed {
            Ok(p) if p >= 1 => p,
            _ => {
                status_state.set("error".to_string());
                status_msg.set("Port musí byť od 1 do 65535.".to_string());
                return;
            }
        };
        let want_enabled = enabled.get_untracked();
        busy.set(true);
        status_state.set("info".to_string());
        status_msg.set("Ukladám…".to_string());
        leptos::task::spawn_local(async move {
            let ask = Buttons {
                companion_enabled: want_enabled,
                companion_port: Some(port_val),
            };
            match call(SetButtons, (), ask).await {
                Ok(flags) => {
                    enabled.set(flags.companion_enabled);
                    port.set(flags.companion_port.to_string());
                    status_state.set("success".to_string());
                    status_msg.set("Uložené.".to_string());
                }
                Err(err) => {
                    status_state.set("error".to_string());
                    status_msg.set(err.told("Nastavenia Companionu sa nepodarilo uložiť"));
                }
            }
            busy.set(false);
        });
    };

    view! {
        <section class="settings__card">
            <header class="settings__card-header">
                <div><h2>"Companion"</h2></div>
            </header>
            <form
                class="settings__form"
                data-role="feature-companion-form"
                autocomplete="off"
                on:submit=on_submit
            >
                <UntilRead read=read role="feature-unread" ask=ask>
                <div class="settings__form-row settings__form-row--inline">
                    <label class="settings__form-checkbox">
                        <input
                            type="checkbox"
                            data-role="feature-companion-toggle"
                            prop:checked=move || enabled.get()
                            prop:disabled=move || busy.get()
                            on:change=move |ev| {
                                enabled.set(event_target_checked(&ev));
                                status_state.set("idle".to_string());
                                status_msg.set(String::new());
                            }
                        />
                        <span>"Zapnuté"</span>
                    </label>
                    <label class="settings__form-control--tiny">
                        <span>"Port"</span>
                        <input
                            type="number"
                            class="ws-field"
                            min="1"
                            max="65535"
                            data-role="feature-companion-port"
                            prop:value=move || port.get()
                            prop:disabled=move || busy.get()
                            on:input=move |ev| {
                                port.set(event_target_value(&ev));
                                status_state.set("idle".to_string());
                                status_msg.set(String::new());
                            }
                            required
                            aria-required="true"
                            aria-describedby="feature-companion-status"
                            aria-invalid=move || (status_state.get() == "error").to_string()
                        />
                    </label>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="feature-submit"
                        prop:disabled=move || busy.get()
                    >"Uložiť"</button>
                </div>
                <p
                    id="feature-companion-status"
                    class="settings__form-status"
                    data-role="feature-status"
                    data-state=move || status_state.get()
                >{move || status_msg.get()}</p>
                </UntilRead>
            </form>
        </section>
    }
}
