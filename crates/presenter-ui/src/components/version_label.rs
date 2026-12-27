use leptos::prelude::*;
use presenter_api::pages::ReadHealth;

use crate::api::call::call;

/// Shared version label component. Fetches `/healthz` once on mount and
/// displays `v{version} ({channel})` for dev builds, or `v{version}` for
/// release builds.
///
/// Tagged with `data-testid="version"` so Playwright can target it
/// consistently across all UI routes.
#[component]
pub fn VersionLabel() -> impl IntoView {
    let version_text = RwSignal::new(String::new());
    leptos::task::spawn_local(async move {
        if let Ok(health) = call(ReadHealth, (), ()).await {
            version_text.set(health.label());
        }
    });
    view! {
        <span data-testid="version">{move || version_text.get()}</span>
    }
}
