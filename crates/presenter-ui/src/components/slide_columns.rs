//! #832: the slides-per-row stepper of the operator slide toolbars (worship
//! and Bible) and the `body` sync that applies the choice to every
//! grid of slides. The decision helpers live in the host-tested
//! `state::slide_columns`.

use leptos::prelude::*;

use super::icon::{icon, MINUS, PLUS};
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::session;
use crate::state::slide_columns::{
    default_slide_columns, is_dense, is_single, step_slide_columns, SLIDE_COLUMNS_KEY,
};

/// Apply this browser's choice to `body`: the inherited
/// `--operator-slide-columns-choice` (removed without a choice, so the CSS
/// default — 3, or 2 on a phone — applies), the dense-card flag and the
/// one-per-row flag.
pub fn apply_slide_columns(body: &web_sys::HtmlElement, choice: Option<u8>) {
    let style = body.style();
    match choice {
        Some(columns) => {
            let _ = style.set_property("--operator-slide-columns-choice", &columns.to_string());
        }
        None => {
            let _ = style.remove_property("--operator-slide-columns-choice");
        }
    }
    let dense = choice.is_some_and(is_dense);
    let _ = body.set_attribute(
        "data-slide-columns-dense",
        if dense { "true" } else { "false" },
    );
    let single = choice.is_some_and(is_single);
    let _ = body.set_attribute(
        "data-slide-columns-single",
        if single { "true" } else { "false" },
    );
}

/// "− N +" — slides per row for every slide grid on the page, remembered in
/// this browser only. Without a choice it shows (and steps from) what the grid
/// shows: 2 on a phone, 3 otherwise. A click past 1 or 8 keeps the bound.
#[component]
pub fn SlideColumnsControl() -> impl IntoView {
    let op = use_ctx!(OperatorState);
    let slide_columns = op.slide_columns;
    let phone = use_ctx!(AppContext).phone_shell;

    let shown = move || {
        slide_columns
            .get()
            .unwrap_or_else(|| default_slide_columns(phone.get()))
    };
    let change = move |delta: i8| {
        let default = default_slide_columns(phone.get_untracked());
        let next = step_slide_columns(slide_columns.get_untracked(), default, delta);
        slide_columns.set(Some(next));
        // Unavailable storage (private mode, blocked site data) only means
        // the choice is not remembered; it still applies to this page.
        session::set_persistent(SLIDE_COLUMNS_KEY, &next.to_string());
    };

    view! {
        <div
            class="step"
            data-role="slide-columns-control"
            title="Slajdov v riadku (pamätá si to tento prehliadač)"
        >
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="slide-columns-decrease"
                aria-label="Menej slajdov v riadku"
                on:click=move |_| change(-1)
            >
                {icon(MINUS)}
            </button>
            <output data-role="slide-columns-value">{shown}</output>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-role="slide-columns-increase"
                aria-label="Viac slajdov v riadku"
                on:click=move |_| change(1)
            >
                {icon(PLUS)}
            </button>
        </div>
    }
}
