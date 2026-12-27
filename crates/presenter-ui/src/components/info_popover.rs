use leptos::prelude::*;
use presenter_api::pages::NetworkMode;

use super::version_label::VersionLabel;

#[component]
pub fn InfoPopover(
    /// None = the server has not said it yet.
    network_mode: ReadSignal<Option<NetworkMode>>,
) -> impl IntoView {
    let (open, set_open) = signal(false);

    // Captured once at mount; it doesn't change during the session.
    let hostname = web_sys::window()
        .and_then(|w| w.location().host().ok())
        .unwrap_or_default();

    let reload = move |_| {
        if let Some(w) = web_sys::window() {
            let _ = w.location().reload();
        }
    };

    view! {
        <div class="info-popover-wrap">
            <button
                type="button"
                class="info-button"
                aria-label="Info"
                data-role="info-button"
                on:click=move |_| { let _ = set_open.try_update(|v| *v = !*v); }
            >"\u{24D8}"</button>
            <Show when=move || open.get() fallback=|| ()>
                <div class="info-popover" data-role="info-popover">
                    <dl>
                        <dt>"Version"</dt>
                        <dd><VersionLabel /></dd>
                        <dt>"Host"</dt>
                        <dd>{hostname.clone()}</dd>
                        <dt>"Network"</dt>
                        <dd>{move || match network_mode.get() {
                            Some(NetworkMode::Local) => "LAN",
                            Some(NetworkMode::Remote) => "WAN",
                            None => "unknown",
                        }}</dd>
                    </dl>
                    <button type="button" class="info-popover__reload" on:click=reload>"Reload"</button>
                </div>
            </Show>
        </div>
    }
}
