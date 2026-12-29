//! Tablet slide list rendering (#693).
//!
//! Split out of `pages/tablet.rs` to keep that file under the size cap. The
//! list is a keyed `<For>` (keyed by the stable `slide.id`) so a live content
//! edit reconciles in place instead of tearing down the `.tablet-main` scroll
//! subtree — preserving the user's scroll position and the marked slide. Per
//! the keyed-`<For>` gotcha (`.claude/skills/ui/SKILL.md` #496 / #693), every
//! mutable value is read REACTIVELY by id inside `children`.

use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_core::BibleSlideId;

use super::wall_sender::WallSender;
use super::{html_escape_multiline, trigger_slide};
use crate::state::tablet::{Reading, TabletContext};
use crate::state::wall_tap::TapAction;

/// #693: per-row striping metadata derived once from the ordered slide list.
/// Kept SEPARATE from slide content so a pure text edit (same ids, same
/// striping) yields an equal `Vec` — the backing `Memo` then never notifies and
/// the keyed `<For>` below stays completely untouched, preserving scroll.
#[derive(Clone, PartialEq)]
struct SlideRowMeta {
    id: BibleSlideId,
    is_light: bool,
    is_group_start: bool,
    /// An empty slide between two topics (#1150): a gap in the list.
    is_gap: bool,
}

/// A run of slides with one reference is a group: the groups take turns in
/// their shade, with a line between them. A gap ends a group by itself, so
/// what follows it needs no line.
fn compute_row_meta(slides: &[BibleSlide]) -> Vec<SlideRowMeta> {
    let mut before: Option<&BibleSlide> = None;
    let mut group = 0;
    let mut rows = Vec::with_capacity(slides.len());
    for slide in slides {
        let is_gap = slide.is_empty();
        let same = |before: &BibleSlide| {
            before.is_empty() == is_gap && before.bible_main_reference == slide.bible_main_reference
        };
        let is_new = before.is_some_and(|before| !same(before));
        if is_new && !is_gap {
            group += 1;
        }
        rows.push(SlideRowMeta {
            id: slide.id,
            is_light: group % 2 == 0,
            is_group_start: is_new && !is_gap && !before.is_some_and(BibleSlide::is_empty),
            is_gap,
        });
        before = Some(slide);
    }
    rows
}

/// Reactive reader for a string field of the slide identified by `id`. Returns
/// a `Fn` closure so the value is RE-READ from the source signal on every edit
/// and patched in place — a keyed `<For>` does not re-run `children` for an
/// unchanged key (ui skill, #496), so captured-once text would go stale.
fn slide_field(
    slides: RwSignal<Vec<BibleSlide>>,
    id: BibleSlideId,
    pick: impl Fn(&BibleSlide) -> String + 'static,
) -> impl Fn() -> String {
    move || {
        slides.with(|list| {
            list.iter()
                .find(|slide| slide.id == id)
                .map(&pick)
                .unwrap_or_default()
        })
    }
}

/// Reactive reader for a boolean striping flag of the row identified by `id`.
fn row_flag(
    row_meta: Memo<Vec<SlideRowMeta>>,
    id: BibleSlideId,
    pick: impl Fn(&SlideRowMeta) -> bool + 'static,
    default: bool,
) -> impl Fn() -> bool {
    move || {
        row_meta.with(|rows| {
            rows.iter()
                .find(|row| row.id == id)
                .map(&pick)
                .unwrap_or(default)
        })
    }
}

#[component]
pub(super) fn SlideList() -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let slides = ctx.slides;
    let current_pid = ctx.current_presentation_id;
    let row_meta = Memo::new(move |_| compute_row_meta(&slides.get()));
    let read = ctx.slides_read;
    let nothing = move || match read.get() {
        Reading::Underway => "Načítavam…",
        Reading::Done => "V tejto prezentácii zatiaľ nič nie je.",
        Reading::Failed => "Slajdy sa nepodarilo načítať, skúšam to znova.",
    };

    view! {
        <Show
            when=move || current_pid.get().is_some()
            fallback=|| view! {
                <p class="tablet-empty">"Vyber prezentáciu a tu uvidíš jej verše."</p>
            }
        >
            <Show
                when=move || !row_meta.get().is_empty()
                fallback=move || view! { <p class="tablet-empty">{nothing}</p> }
            >
                <For
                    each=move || row_meta.get()
                    key=|meta| meta.id
                    children=move |meta: SlideRowMeta| {
                        view! { <TabletSlideCard slide_id=meta.id row_meta=row_meta /> }
                    }
                />
            </Show>
        </Show>
    }
}

#[component]
fn TabletSlideCard(slide_id: BibleSlideId, row_meta: Memo<Vec<SlideRowMeta>>) -> impl IntoView {
    let ctx = use_ctx!(TabletContext);
    let slides = ctx.slides;
    let wall = use_ctx!(WallSender);

    // #693: EVERY mutable value is read reactively by id (see `slide_field` /
    // `row_flag`) so a live content edit patches this card in place instead of
    // tearing down and rebuilding it — which is what reset the user's scroll.
    let main_ref = slide_field(slides, slide_id, |s| s.bible_main_reference.clone());
    let main_text = slide_field(slides, slide_id, |s| s.bible_main.clone());
    let translation_text = slide_field(slides, slide_id, |s| s.bible_translation.clone());

    let is_light = row_flag(row_meta, slide_id, |m| m.is_light, true);
    let is_dark = row_flag(row_meta, slide_id, |m| !m.is_light, false);
    let is_group_start = row_flag(row_meta, slide_id, |m| m.is_group_start, false);
    let is_gap = Memo::new(move |_| row_flag(row_meta, slide_id, |m| m.is_gap, false)());

    let is_active = {
        let ctx = ctx.clone();
        Memo::new(move |_| ctx.is_on_wall(slide_id))
    };

    let on_click = {
        let ctx = ctx.clone();
        move |_| trigger_slide(&ctx, wall, slide_id, is_gap.get_untracked())
    };

    // #1009: pending / failed are about the TAP. Only `is-active` says what
    // is on the wall, and only the server sets it; a tap that failed does not
    // deny it.
    let is_tap = |tap: RwSignal<Option<TapAction>>, id: BibleSlideId| {
        move || tap.with(|tap| tap.as_ref().and_then(TapAction::slide_id) == Some(id))
    };
    let is_pending = is_tap(ctx.pending_tap, slide_id);
    let has_failed = is_tap(ctx.failed_tap, slide_id);
    let is_failed = move || has_failed() && !is_active.get();

    let ref_view = move || {
        let value = main_ref();
        (!value.is_empty()).then(move || {
            view! { <header class="tablet-slide__ref">{value}</header> }
        })
    };
    let main_view = move || {
        let value = main_text();
        (!value.is_empty())
            .then(move || view! { <p class="tablet-slide__main" inner_html=html_escape_multiline(&value) /> })
    };
    let translation_view = move || {
        let value = translation_text();
        (!value.is_empty())
            .then(move || view! { <p class="tablet-slide__translation" inner_html=html_escape_multiline(&value) /> })
    };

    // Said in words as well as by the colour of the edge.
    let state = move || match () {
        () if is_failed() => "nie je na stene",
        () if is_pending() => "posielam…",
        () if is_active.get() => "na stene",
        () => "",
    };

    view! {
        <article
            class="tablet-slide"
            class:tablet-slide--light=is_light
            class:tablet-slide--dark=is_dark
            class:tablet-slide--group-start=is_group_start
            class:tablet-slide--gap=move || is_gap.get()
            class:is-active=move || is_active.get()
            class:is-pending=is_pending
            class:is-failed=is_failed
            data-role="tablet-slide"
            data-slide-id=slide_id.to_string()
            on:click=on_click
        >
            {move || {
                is_gap
                    .get()
                    .then(|| view! { <p class="tablet-slide__gap" data-role="tablet-gap">"prázdny slajd"</p> })
            }}
            <span class="tablet-slide__state" data-role="slide-state">{state}</span>
            {ref_view}
            <section class="tablet-slide__body">
                {main_view}
                {translation_view}
            </section>
        </article>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_ids;

    fn slide(id: &str, reference: &str) -> BibleSlide {
        BibleSlide {
            id: test_ids::slide(id),
            order: 0,
            bible_main: reference.to_string(),
            bible_translation: String::new(),
            metadata: None,
            bible_main_reference: reference.to_string(),
            bible_translation_reference: String::new(),
        }
    }

    #[test]
    fn a_gap_separates_two_topics_without_a_line() {
        let slides = [
            slide("a", "Ján 3:16"),
            slide("b", "Ján 3:16"),
            slide("c", "Ján 4:1"),
            slide("gap", ""),
            slide("d", "Ján 5:1"),
            slide("gap 2", ""),
            slide("gap 3", ""),
            slide("e", "Ján 5:1"),
        ];
        let rows = compute_row_meta(&slides);
        let shades: Vec<bool> = rows.iter().map(|row| row.is_light).collect();
        let lines: Vec<bool> = rows.iter().map(|row| row.is_group_start).collect();
        let gaps: Vec<bool> = rows.iter().map(|row| row.is_gap).collect();
        assert_eq!(shades, [true, true, false, false, true, true, true, false]);
        assert_eq!(
            lines,
            [false, false, true, false, false, false, false, false]
        );
        assert_eq!(gaps, [false, false, false, true, false, true, true, false]);
    }
}
