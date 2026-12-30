//! The bottom sheet every study sheet sits in (a side panel at ≥ 1024 px). The
//! ✕ and the backdrop close it with a Back, like the system gesture.

use leptos::prelude::*;

use super::{nav, Study};
use crate::components::icon::{self, icon};

/// `modal` dims the page. The verse sheet is not modal: the text stays
/// tappable, so another verse number extends the selection.
#[component]
pub(super) fn Sheet(
    s: Study,
    role: &'static str,
    title: Signal<String>,
    #[prop(optional)] modal: bool,
    /// The word sheet's `data-state`.
    #[prop(optional, into)]
    state: Option<Signal<&'static str>>,
    /// The word sheet's `data-strongs`.
    #[prop(optional, into)]
    strongs: Option<Signal<String>>,
    /// The head's own content in place of the title (Záložky's folder and its
    /// buttons, #1110); the title still names the dialog.
    #[prop(optional, into)]
    head: Option<ViewFn>,
    /// A row fixed under the scrolling body (Záložky's add button, #1110).
    #[prop(optional, into)]
    footer: Option<ViewFn>,
    children: Children,
) -> impl IntoView {
    // Only a press that STARTED here closes: the finger of the long press that
    // opened this sheet lifts over the backdrop, and that click is not a tap.
    let pressed_here = StoredValue::new(false);
    view! {
        {modal
            .then(|| {
                view! {
                    <div
                        class="study-backdrop"
                        data-role="study-backdrop"
                        on:pointerdown=move |_| pressed_here.set_value(true)
                        on:click=move |_| {
                            if pressed_here.get_value() {
                                pressed_here.set_value(false);
                                nav::close_sheet(s);
                            }
                        }
                    ></div>
                }
            })}
        <section
            class="study-sheet"
            data-role=role
            data-state=move || state.map(|state| state.get())
            data-strongs=move || strongs.map(|strongs| strongs.get())
            role="dialog"
            aria-label=move || title.get()
        >
            <div class="study-sheet__head">
                {match head {
                    Some(head) => head.run(),
                    None => {
                        view! { <h2 class="study-sheet__title">{move || title.get()}</h2> }
                            .into_any()
                    }
                }}
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="study-sheet-close"
                    aria-label="Zavrieť"
                    on:click=move |_| nav::close_sheet(s)
                >
                    {icon(icon::CROSS)}
                </button>
            </div>
            <div class="study-sheet__body">{children()}</div>
            {footer.map(|footer| footer.run())}
        </section>
    }
}
