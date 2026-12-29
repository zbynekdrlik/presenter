//! A page left open while the server is replaced (#574): it says so and offers
//! to load itself again. It never does that alone, somebody may be working.
//!
//! The version to compare with is the first one the server told this tab, not
//! the crate's own: `presenter-ui` has another number than the server.

use leptos::prelude::*;
use presenter_api::pages::ReadHealth;

use crate::api::call::call;

const POLL_MS: u32 = 15_000;

/// What an answer of `/healthz` means for this tab. The first one that comes is
/// the one to compare with, also when the very first question failed (#640).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionPollOutcome {
    SeedBaseline,
    Mismatch,
    Unchanged,
}

fn classify_version_poll(observed: &str, baseline: &str) -> VersionPollOutcome {
    if baseline.is_empty() {
        VersionPollOutcome::SeedBaseline
    } else if observed != baseline {
        VersionPollOutcome::Mismatch
    } else {
        VersionPollOutcome::Unchanged
    }
}

/// The bar across the page; `label` gets the version for the people.
#[component]
pub fn NewVersion(label: RwSignal<String>) -> impl IntoView {
    let known = RwSignal::new(String::new());
    let is_new = RwSignal::new(false);
    let ask = move || {
        leptos::task::spawn_local(async move {
            let Ok(health) = call(ReadHealth, (), ()).await else {
                return;
            };
            if label.with_untracked(String::is_empty) {
                label.set(health.label());
            }
            let outcome =
                known.with_untracked(|known| classify_version_poll(&health.version, known));
            match outcome {
                VersionPollOutcome::SeedBaseline => known.set(health.version),
                VersionPollOutcome::Mismatch => is_new.set(true),
                VersionPollOutcome::Unchanged => {}
            }
        });
    };
    ask();
    // The page lives as long as the tab.
    gloo_timers::callback::Interval::new(POLL_MS, ask).forget();
    tell_the_tests(known);

    view! {
        <Show when=move || is_new.get()>
            <div class="new-version" data-role="version-update-banner">
                <span>"Je k dispozícii nová verzia."</span>
                <button
                    type="button"
                    class="ws-button"
                    data-role="version-update-reload"
                    on:click=move |_| {
                        let _ = crate::utils::window::window().location().reload();
                    }
                >
                    "Načítať znova"
                </button>
            </div>
        </Show>
    }
}

/// `__presenterVersionBaselineKnown()`: a browser test changes the version only
/// after the tab knows the first one (a slow start took 30 s once, #640).
fn tell_the_tests(known: RwSignal<String>) {
    use wasm_bindgen::prelude::*;

    let getter = Closure::<dyn Fn() -> JsValue>::new(move || {
        JsValue::from_bool(!known.with_untracked(String::is_empty))
    });
    let _ = js_sys::Reflect::set(
        &crate::utils::window::window(),
        &JsValue::from_str("__presenterVersionBaselineKnown"),
        getter.as_ref(),
    );
    getter.forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_baseline_seeds_regardless_of_observed_value() {
        assert_eq!(
            classify_version_poll("1.2.3", ""),
            VersionPollOutcome::SeedBaseline
        );
    }

    #[test]
    fn known_baseline_matching_observed_is_unchanged() {
        assert_eq!(
            classify_version_poll("1.2.3", "1.2.3"),
            VersionPollOutcome::Unchanged
        );
    }

    #[test]
    fn known_baseline_differing_observed_is_mismatch() {
        assert_eq!(
            classify_version_poll("1.2.4", "1.2.3"),
            VersionPollOutcome::Mismatch
        );
    }
}
