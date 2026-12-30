//! The prepared presentations to choose from: beside the verses on a tablet, in
//! place of them on a phone.

use leptos::prelude::*;
use presenter_api::bible::prepared::PreparedRow;

use super::load_presentation_slides;
use crate::components::icon::{icon, CROSS};
use crate::components::unread::Unread;
use crate::state::read::Read;
use crate::state::sermon_list::sermon_badge;
use crate::state::tablet::TabletContext;
use crate::utils::dom_attr::bool_attr;

#[component]
pub(super) fn OpenList() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let (is_open, all, read) = (ctx.sidebar_open, ctx.presentations, ctx.list_read);
    let nothing = move || {
        nothing(
            &read,
            "list-unread",
            "Zatiaľ nie je pripravená žiadna prezentácia.",
        )
    };
    view! {
        <aside
            class="tablet-list"
            data-role="presentations"
            aria-label="Prezentácie"
            hidden=move || !is_open.get()
        >
            <div class="tablet-list__top">
                <h2>"Prezentácie"</h2>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="sidebar-close"
                    aria-label="Zavrieť zoznam"
                    on:click=move |_| is_open.set(false)
                >
                    {icon(CROSS)}
                </button>
            </div>
            <div data-role="presentation-list">
                {move || {
                    let all = all.get();
                    if all.is_empty() {
                        return nothing();
                    }
                    all.into_iter().map(|one| view! { <Row one=one /> }).collect_view().into_any()
                }}
            </div>
        </aside>
    }
}

/// Why there is nothing here.
pub(super) fn nothing(
    read: &RwSignal<Read<()>>,
    unread: &'static str,
    empty: &'static str,
) -> AnyView {
    let words = match read.get() {
        Read::Underway => "Načítavam…",
        Read::Here(()) => empty,
        Read::Failed(words) => return view! { <Unread role=unread words=words /> }.into_any(),
    };
    view! { <p class="tablet-empty">{words}</p> }.into_any()
}

#[component]
fn Row(one: PreparedRow) -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let id = one.id;
    let open = ctx.current_presentation_id;
    let is_open = move || open.get() == Some(id);
    let name = one.name.clone();
    let choose = move |_| {
        ctx.sidebar_open.set(false);
        if open.get_untracked() == Some(id) {
            return;
        }
        ctx.open(id, name.clone());
        let ctx = ctx.clone();
        leptos::task::spawn_local(async move {
            load_presentation_slides(&ctx, id).await;
        });
    };
    let sermon = one
        .sermon_date
        .map(|date| view! { <small data-role="presentation-sermon">{sermon_badge(date)}</small> });
    view! {
        <button
            type="button"
            class="ws-row"
            data-role="presentation-button"
            data-presentation-id=id.to_string()
            data-active=move || bool_attr(is_open())
            aria-current=move || bool_attr(is_open())
            on:click=choose
        >
            <span>
                <span data-role="presentation-name">{one.name}</span>
                {sermon}
            </span>
            <i data-role="presentation-count">{one.slide_count}</i>
        </button>
    }
}
