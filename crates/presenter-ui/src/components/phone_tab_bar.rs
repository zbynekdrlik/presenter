//! The sections at the bottom of a phone (#850), at its left edge when it lies
//! on its side (`frame.css`). Nastavenia are in "Viac": five fit under a thumb.

use leptos::prelude::*;

use crate::components::icon::{icon, of_section};
use crate::state::app_context::AppContext;
use crate::state::phone_over;
use crate::state::section::Section;

#[component]
pub fn PhoneTabBar() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let shown = ctx.section;
    let tab = move |section: Section| {
        let is_shown = move || shown.get() == section;
        view! {
            <button
                type="button"
                data-role="phone-tab"
                data-view=section.word()
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| {
                    // Piesne or Biblia once more: from what is open back to the
                    // lists.
                    if shown.get_untracked() == section {
                        phone_over::close(ctx);
                    }
                    section.show_in(shown);
                }
            >
                {icon(of_section(section))}
                <span>{section.label()}</span>
            </button>
        }
    };
    let tabs = move || {
        let sections = Section::ALL.into_iter();
        let sections = sections.filter(|section| *section != Section::Settings);
        sections.map(tab).collect_view()
    };
    view! {
        <Show when=move || ctx.phone_shell.get()>
            <nav class="phone-tabs" data-role="phone-tab-bar" aria-label="Sekcie">
                {tabs}
            </nav>
        </Show>
    }
}
