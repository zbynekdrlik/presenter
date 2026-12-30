use leptos::prelude::*;

/// What could not be read, in its place on the page, and a key that reads it
/// again. Where the page asks again by itself it has no key.
#[component]
pub fn Unread(
    role: &'static str,
    #[prop(into)] words: String,
    #[prop(default = "Skúsiť znova")] key: &'static str,
    #[prop(default = "read-again")] key_role: &'static str,
    #[prop(optional, into)] again: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <div class="unread" data-role=role role="alert">
            <p>{words}</p>
            {match again {
                None => view! { <p class="unread-note">"Skúša sa to znova samo."</p> }.into_any(),
                Some(again) => {
                    view! {
                        <button
                            type="button"
                            class="ws-button"
                            data-role=key_role
                            on:click=move |_| again.run(())
                        >
                            {key}
                        </button>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}
