//! The sheet "Viac" of a phone's bar (#850): the stage (its layout with a
//! question first), the connections, the other surfaces and Nastavenia. It
//! closes on ✕, a tap beside it, Escape and the phone's own Back: it has an
//! entry in the history (`state::page_history`) and every close takes it away.
//!
//! Mounted once and only shown or hidden, so the chips keep what they know and
//! ask once (a computer has its own copies in the bar). The stage controls mount
//! per open, so a closed sheet never keeps a half-answered question.

use leptos::prelude::*;

use crate::components::ai_status::AiStatusChip;
use crate::components::header_menus::SETTINGS_VIEW;
use crate::components::icon::{icon, of_section, CROSS};
use crate::components::resolume_status::ResolumeStatusChips;
use crate::components::stage_layout_select::StageLayoutSelect;
use crate::components::stage_text_mode_picker::StageTextModePicker;
use crate::components::surface_nav::SurfaceNav;
use crate::components::version_label::VersionLabel;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::page_history::{self, Over};
use crate::state::view_nav::{label_of, set_view};
use crate::utils::dom_attr::bool_attr;

pub fn open_more_sheet(op: &OperatorState) {
    if op.more_sheet_open.get_untracked() {
        return;
    }
    op.more_sheet_open.set(true);
    page_history::lay(Over {
        sheet: true,
        ..page_history::here()
    });
}

/// How long a closed sheet keeps catching taps: a second tap of a double tap
/// on ✕ or the backdrop lands within this.
const SHIELD_MS: u32 = 350;

/// Close it and take its entry away. Closed at once, not when the browser has
/// gone back: a double tap on ✕ must not go back twice and leave the page.
pub fn close_more_sheet(op: &OperatorState) {
    if op.more_sheet_open.get_untracked() {
        hide(op);
        drop_entry();
    }
}

/// The shield takes the second tap, which would otherwise send the slide
/// underneath to the wall.
fn hide(op: &OperatorState) {
    op.more_sheet_open.set(false);
    let shield = op.more_sheet_shield;
    shield.set(true);
    gloo_timers::callback::Timeout::new(SHIELD_MS, move || shield.set(false)).forget();
}

fn drop_entry() {
    let over = page_history::here();
    if over.sheet {
        page_history::take_away(Over {
            sheet: false,
            ..over
        });
    }
}

/// A section picked in the sheet takes the place of the sheet's entry.
fn go_to(ctx: AppContext, op: &OperatorState, view: &str) {
    if ctx.view.with_untracked(|now| now == view) {
        return close_more_sheet(op);
    }
    hide(op);
    set_view(ctx.view, view);
}

#[component]
pub fn MoreSheet() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let open = op.more_sheet_open;
    let shield = op.more_sheet_shield;
    // Loaded again with the sheet open, the page comes back without it.
    drop_entry();
    let phone = ctx.phone_shell;
    let close = move |_| close_more_sheet(&op);

    // A window or tablet leaving the phone width takes the sheet with it.
    Effect::new(move |_| {
        if !phone.get() {
            close_more_sheet(&op);
        }
    });

    view! {
        <div class="more-sheet-shield" data-role="more-sheet-shield" hidden=move || !shield.get()></div>
        <Show when=move || phone.get()>
            <div
                class="more-sheet"
                data-role="more-sheet"
                data-open=move || bool_attr(open.get())
                aria-hidden=move || bool_attr(!open.get())
            >
                <div class="more-sheet__backdrop" data-role="more-sheet-backdrop" on:click=close></div>
                <section class="more-sheet__panel" role="dialog" aria-label="Viac">
                    <header>
                        <h2>"Viac"</h2>
                        <button
                            type="button"
                            class="ws-button ws-quiet ws-icon"
                            data-role="more-sheet-close"
                            aria-label="Zavrieť"
                            on:click=close
                        >
                            {icon(CROSS)}
                        </button>
                    </header>
                    <Show when=move || open.get()>
                        <div>
                            <StageLayoutSelect confirm=true />
                            <StageTextModePicker />
                        </div>
                    </Show>
                    <div data-role="more-sheet-status">
                        <ResolumeStatusChips />
                        <AiStatusChip />
                    </div>
                    <SurfaceNav />
                    <div>
                        <button
                            type="button"
                            class="ws-row"
                            data-role="view-toggle"
                            data-view=SETTINGS_VIEW
                            aria-current=move || {
                                ctx.view.with(|view| view == SETTINGS_VIEW).then_some("page")
                            }
                            on:click=move |_| go_to(ctx, &op, SETTINGS_VIEW)
                        >
                            <span>{label_of(SETTINGS_VIEW)}</span>
                            {icon(of_section(SETTINGS_VIEW))}
                        </button>
                        <span class="menu-version"><VersionLabel /></span>
                    </div>
                </section>
            </div>
        </Show>
    }
}
