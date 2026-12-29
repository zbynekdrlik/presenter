//! The sheet "Viac" of a phone's bar (#850): the stage (its layout with a
//! question first), the connections, the other surfaces and Nastavenia. It
//! closes on ✕, a tap beside it, Escape and the phone's own Back.
//!
//! Mounted once and only shown or hidden, so the chips keep what they know and
//! ask once (a computer has its own copies in the bar). The stage controls mount
//! per open, so a closed sheet never keeps a half-answered question.

use leptos::prelude::*;
use wstack_look::page::Dialog;

use crate::components::ai_status::AiStatusChip;
use crate::components::header_menus::SETTINGS_VIEW;
use crate::components::icon::{icon, of_section};
use crate::components::resolume_status::ResolumeStatusChips;
use crate::components::stage_layout_select::StageLayoutSelect;
use crate::components::stage_text_mode_picker::StageTextModePicker;
use crate::components::surface_nav::SurfaceNav;
use crate::components::talk::role_of;
use crate::components::version_label::VersionLabel;
use crate::state::app_context::AppContext;
use crate::state::view_nav::{label_of, set_view};
use crate::utils::dom_attr::bool_attr;

/// The page's history has an entry for it, and no tap falls through it as it
/// comes or goes (`state::phone_over`).
pub fn open_more_sheet(ctx: AppContext) {
    ctx.sheet_open.set(true);
}

fn close(ctx: AppContext) {
    ctx.sheet_open.set(false);
}

#[component]
pub fn MoreSheet() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let open = ctx.sheet_open;
    let phone = ctx.phone_shell;

    // A window or tablet leaving the phone width takes the sheet with it.
    Effect::new(move |_| {
        if !phone.get() {
            close(ctx);
        }
    });

    view! {
        <Show when=move || phone.get()>
            <Dialog
                name="Viac"
                open=open
                close=move || close(ctx)
                closes="Zavrieť"
                cross=vec![role_of("more-sheet-close")]
                beside=true
                sheet=true
                attr:data-role="more-sheet"
                attr:data-open=move || bool_attr(open.get())
            >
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
                        on:click=move |_| {
                            close(ctx);
                            set_view(ctx.view, SETTINGS_VIEW);
                        }
                    >
                        <span>{label_of(SETTINGS_VIEW)}</span>
                        {icon(of_section(SETTINGS_VIEW))}
                    </button>
                    <span class="menu-version"><VersionLabel /></span>
                </div>
            </Dialog>
        </Show>
    }
}
