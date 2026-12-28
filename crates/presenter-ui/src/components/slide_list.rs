//! The open song: its name, its map and its slides.

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::library::slides::{AddSlide, Position, ReadGroupColors};
use presenter_core::{Presentation, PresentationId, Slide, SlideId};

use crate::api::call::call;
use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::utils::color::part_style;
use crate::utils::dom_attr::bool_attr;

use super::icon::{icon, PLUS};
use super::presentation_list_drag::drag_song;
use super::slide_card::SlideCard;
use super::slide_changes::change_slides;
use super::slide_columns::SlideColumnsControl;
use super::slide_list_scroll::{
    handle_wheel_event, setup_scroll_on_song_shown, setup_scroll_on_stage_move,
};
use super::slide_list_utils::{song_groups, GroupDisplay};
use super::slide_reorder::handle_slide_drop;
use super::slide_selection::{
    render_insertion_bar, setup_clipboard_keyboard, setup_paste_chooser_clear_on_live,
    setup_selection_clear_on_switch, SlideSelectionPanel,
};
use super::slide_stage_layout_picker::use_slide_stage_markers;
use super::song_map::SongMap;

/// What the parts of the open song share.
#[derive(Clone, Copy)]
pub(super) struct SongView {
    pub ctx: AppContext,
    pub op: OperatorState,
    /// The colours of the parts, by their name.
    colors: RwSignal<HashMap<String, String>>,
    /// The part every slide belongs to. A saved text changes it without
    /// building the list of the slides again (`groups_version`, #556).
    pub groups: Memo<HashMap<SlideId, GroupDisplay>>,
    /// The layout a slide switches the displays to, if any (#515).
    pub markers: RwSignal<HashMap<SlideId, String>>,
    /// The slide that is on the wall.
    pub on_stage: Memo<Option<SlideId>>,
}

impl SongView {
    /// The colours of a part, for the style sheet.
    pub fn style_of(self, part: Option<&str>) -> String {
        let color = part.and_then(|part| self.colors.with(|colors| colors.get(part).cloned()));
        color.as_deref().and_then(part_style).unwrap_or_default()
    }

    pub fn part_of(self, slide: SlideId) -> Option<String> {
        self.groups.with(|groups| {
            groups
                .get(&slide)
                .and_then(|group| group.badge_text.clone())
        })
    }

    /// Sends a change of the slides; the operator is told when it was refused.
    pub fn change(
        self,
        song: PresentationId,
        sent: impl std::future::Future<Output = Result<Vec<Slide>, ApiError>> + 'static,
    ) {
        let Self { ctx, op, .. } = self;
        leptos::task::spawn_local(async move {
            if let Err(err) = change_slides(ctx, op, song, sent).await {
                ctx.show_toast(&format!("Slajdy sa nezmenili: {err}"), "error");
            }
        });
    }
}

#[component]
pub fn SlideList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let colors = RwSignal::new(HashMap::new());
    leptos::task::spawn_local(async move {
        if let Ok(read) = call(ReadGroupColors, (), ()).await {
            colors.set(read);
        }
    });
    let song = SongView {
        ctx,
        op,
        colors,
        groups: Memo::new(move |_| {
            op.groups_version.track();
            let shown = ctx.selected_presentation;
            shown.with(|song| song.as_ref().map(song_groups).unwrap_or_default())
        }),
        markers: use_slide_stage_markers(ctx),
        on_stage: Memo::new(move |_| {
            let stage = ctx.on_now.song;
            stage.with(|stage| stage.as_ref().and_then(|stage| stage.current_slide_id))
        }),
    };

    setup_scroll_on_stage_move(ctx);
    setup_scroll_on_song_shown(ctx);
    setup_selection_clear_on_switch(ctx, op);
    setup_clipboard_keyboard(ctx, op);
    setup_paste_chooser_clear_on_live(ctx, op);

    let is_edit = Memo::new(move |_| ctx.mode.with(|mode| mode != "live"));
    // The stage is not read here: a card follows it on its own, so the list
    // with the fields somebody writes in is not built again.
    let cards = move || {
        let Some(shown) = ctx.selected_presentation.get() else {
            return view! { <p class="song-none">"Vyber pieseň vľavo."</p> }.into_any();
        };
        slides(song, shown, is_edit.get()).into_any()
    };

    view! {
        <section class="song" data-role="song">
            <SongHead song=song is_edit=is_edit />
            <SlideSelectionPanel />
            <div
                class="slides"
                // One under another while a place to paste is being picked, so
                // every gap is one bar across (#554, #602).
                class:slides-in-one-column=move || op.choosing_paste_target.get()
                data-role="slides"
                on:wheel=handle_wheel_event
                on:dragover=move |ev: web_sys::DragEvent| {
                    if op.dragging_slide_id.get_untracked().is_some() {
                        ev.prevent_default();
                    }
                }
                on:drop=move |ev: web_sys::DragEvent| handle_slide_drop(ev, ctx, op)
            >
                {cards}
            </div>
        </section>
    }
}

/// The cards, with a bar in every gap while a place to paste is being picked.
fn slides(song: SongView, shown: Presentation, is_edit: bool) -> impl IntoView {
    let SongView { ctx, op, .. } = song;
    let picks_place = op.choosing_paste_target.get();
    let bar = move |gap| picks_place.then(|| render_insertion_bar(ctx, op, gap));
    let how_many = shown.slides.len();
    let line_limit = op.line_limit.get();
    let cards = shown.slides.into_iter().enumerate().map(|(index, slide)| {
        view! {
            {bar(index)}
            <SlideCard song=song at=shown.id slide=slide index=index is_edit=is_edit line_limit=line_limit />
        }
    });
    let cards = cards.collect_view();
    view! {
        {cards}
        {bar(how_many)}
    }
}

/// The song's name, which can be dragged into a playlist, and its map. A phone
/// has the name in the bar.
#[component]
fn SongHead(song: SongView, is_edit: Memo<bool>) -> impl IntoView {
    let SongView { ctx, op, .. } = song;
    let shown = Memo::new(move |_| {
        let shown = ctx.selected_presentation;
        shown.with(|shown| shown.as_ref().map(|song| (song.id, song.name.clone())))
    });
    let name = move || {
        shown.get().map(|(id, name)| {
            view! {
                <h1
                    data-role="slides-song-bubble"
                    data-presentation-id=id.to_string()
                    draggable="true"
                    title="Pretiahni do playlistu"
                    on:dragstart=move |ev: web_sys::DragEvent| {
                        drag_song(&ev, id, "copy");
                        op.dragging_from_search.set(true);
                    }
                    on:dragend=move |_| op.dragging_from_search.set(false)
                >
                    {name}
                </h1>
            }
        })
    };
    let add = move |_| {
        if let Some((id, _)) = shown.get_untracked() {
            song.change(id, call(AddSlide, id, Position::default()));
        }
    };
    view! {
        <header class="song-head" hidden=move || shown.with(Option::is_none)>
            <div class="song-title" data-edit=move || bool_attr(is_edit.get())>
                {name}
                <SlideColumnsControl />
                <button type="button" class="ws-button" data-role="add-slide" on:click=add>
                    {icon(PLUS)}
                    <span>"Slajd"</span>
                </button>
            </div>
            <SongMap song=song />
        </header>
    }
}
