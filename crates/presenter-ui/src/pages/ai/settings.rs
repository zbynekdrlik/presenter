//! Which AI the assistant asks: its address, key and model.

use leptos::prelude::*;
use presenter_api::assistant::{AiSettingsChange, ChangeAiSettings, ReadAiSettings};

use crate::api::call::call;
use crate::components::until_read::UntilRead;
use crate::state::app_context::AppContext;
use crate::state::read::{renew, Read};

#[component]
pub fn AiSettingsPanel(open: RwSignal<bool>, saved: Callback<()>) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let address = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let key_is_set = RwSignal::new(false);
    let model = RwSignal::new(String::new());
    let read = RwSignal::new(Read::Underway);
    let ask = move |()| {
        leptos::task::spawn_local(async move {
            let answer = call(ReadAiSettings, (), ()).await.map(|settings| {
                address.set(settings.api_url);
                model.set(settings.model);
                key_is_set.set(settings.api_key_set);
            });
            let _ = renew(read, answer);
        });
    };
    let save = move |_| {
        let change = AiSettingsChange {
            api_url: Some(address.get_untracked()),
            api_key: Some(key.get_untracked()).filter(|key| !key.is_empty()),
            model: Some(model.get_untracked()),
        };
        leptos::task::spawn_local(async move {
            match call(ChangeAiSettings, (), change).await {
                Ok(()) => {
                    ctx.talk.good("Nastavenie AI uložené");
                    saved.run(());
                }
                Err(err) => ctx.talk.failed("Uloženie zlyhalo", &err),
            }
        });
    };
    let field =
        move |role, caption, kind, placeholder: Signal<&'static str>, value: RwSignal<String>| {
            view! {
                <label class="ws-named">
                    <span>{caption}</span>
                    <input
                        type=kind
                        class="ws-field"
                        data-role=role
                        autocomplete="off"
                        placeholder=move || placeholder.get()
                        prop:value=move || value.get()
                        on:input=move |ev| value.set(event_target_value(&ev))
                    />
                </label>
            }
        };
    let said = |text: &'static str| Signal::derive(move || text);
    let of_the_key = Signal::derive(move || match key_is_set.get() {
        true => "••••••••",
        false => "nepovinné",
    });
    view! {
        // #677: a password field belongs in a form. The key sends nothing by
        // itself: Enter in a field would load the page anew.
        <form
            class="talk-settings"
            data-role="ai-settings-panel"
            autocomplete="off"
            hidden=move || !open.get()
            on:submit=move |ev| ev.prevent_default()
        >
            <UntilRead read=read role="ai-settings-unread" ask=ask>
            {field("ai-api-url", "Adresa API", "text", said("https://openrouter.ai/api/v1"), address)}
            {field("ai-api-key", "Kľúč API", "password", of_the_key, key)}
            {field("ai-model", "Model", "text", said("google/gemini-3.8-flash"), model)}
            <button type="button" class="ws-button ws-main" data-role="ai-save-settings" on:click=save>
                "Uložiť nastavenie"
            </button>
            </UntilRead>
        </form>
    }
}
