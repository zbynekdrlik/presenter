use leptos::prelude::*;

use super::unread::Unread;
use crate::state::read::Read;

/// A form over what the server holds. It is closed until that was read: a form
/// that shows something else would store it with the next Save (#1142).
#[component]
pub fn UntilRead(
    read: RwSignal<Read<()>>,
    role: &'static str,
    /// Reads it, now and when somebody presses the key.
    #[prop(into)]
    ask: Callback<()>,
    children: Children,
) -> impl IntoView {
    ask.run(());
    let again = move |()| {
        read.set(Read::Underway);
        ask.run(());
    };
    let unread = move || {
        let words = read.with(|read| read.failed().map(str::to_string))?;
        Some(view! { <Unread role=role words=words again=again /> })
    };
    view! {
        {unread}
        <fieldset
            class="until-read"
            prop:disabled=move || read.with(|read| read.here().is_none())
        >
            {children()}
        </fieldset>
    }
}
