//! The sections at the bottom of a phone (#850), at its left edge when it lies
//! on its side (`frame.css`). Nastavenia are in "Viac": five fit under a thumb.

use leptos::prelude::*;

use crate::components::header_menus::SETTINGS_VIEW;
use crate::components::icon::{icon, of_section};
use crate::state::app_context::AppContext;
use crate::state::phone_over;
use crate::state::view_nav::{set_view, VIEWS};

#[component]
pub fn PhoneTabBar() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let view = ctx.view;
    let tab = move |(id, label): (&'static str, &'static str)| {
        let is_shown = move || view.with(|now| now == id);
        view! {
            <button
                type="button"
                data-role="phone-tab"
                data-view=id
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| {
                    // Piesne or Biblia once more: from what is open back to the
                    // lists.
                    if view.with_untracked(|now| now == id) {
                        phone_over::close(ctx);
                    }
                    set_view(view, id);
                }
            >
                {icon(of_section(id))}
                <span>{label}</span>
            </button>
        }
    };
    let tabs = move || {
        let sections = VIEWS.into_iter().filter(|(id, _)| *id != SETTINGS_VIEW);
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
