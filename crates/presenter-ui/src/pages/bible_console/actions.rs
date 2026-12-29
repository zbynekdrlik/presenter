//! The keys ‹ · Zobraziť · › (spec §7.1 item 7): under the choice on a
//! computer, a bar over the tabs on a phone. Only the middle one sends to the
//! wall; ‹ / › move what is ready. On an iPhone the bar rides above the
//! keyboard (`--kb-inset`, `state::keyboard_inset`). A press keeps the focus
//! in the field: a blur removes the preview's own button, this one moves up
//! under the finger and the click lands on nothing. A show in flight only marks
//! it busy (`show` refuses a second one): `disabled` would drop the keyboard
//! focus, and Space would then go to the global search instead of the next
//! part; the same goes for every wait while a verse loads: `disabled` only with
//! nothing to show. Over a failed preview the key asks again. A held Enter or
//! Space sends nothing: Enter in the field brought the focus here, and its
//! auto-repeat would show the verse.

use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_core::bible::resolver::Step;

use super::stepping::{apply_move, neighbour, Move};
use super::wall::show;
use super::{Console, Preview};
use crate::components::icon::{icon, BACK, FORWARD};
use crate::state::app_context::AppContext;
use crate::state::bible_console_prepared::slide_name;
use crate::state::bible_console_step::short_label;
use crate::state::bible_grid::slide_verse_label;
use crate::utils::dom_attr::bool_attr;

#[component]
pub(in crate::pages) fn ConsoleActions() -> impl IntoView {
    let c = use_ctx!(Console);
    let ctx = use_ctx!(AppContext);
    let show_button = NodeRef::<leptos::html::Button>::new();

    // Desktop Enter asked for ZOBRAZIŤ's focus: give it once it is enabled,
    // deferred behind the render that enables it (#819).
    Effect::new(move |_| {
        if c.focus_show.get() && c.can_show.get() {
            c.focus_show.set(false);
            leptos::task::spawn_local(async move {
                if let Some(button) = show_button.get_untracked() {
                    let _ = button.focus();
                }
            });
        }
    });

    let failed = Memo::new(move |_| c.preview.with(|p| matches!(p, Preview::Failed { .. })));
    let label = Memo::new(move |_| {
        if c.showing.get() {
            return "Zobrazujem\u{2026}".to_string();
        }
        if c.at_end.get() {
            let is_sermon = c.prepared.with(Option::is_some);
            return if is_sermon {
                "Koniec kázne"
            } else {
                "Koniec knihy"
            }
            .to_string();
        }
        if failed.get() {
            return "Skúsiť znova".to_string();
        }
        // A computer has the ready slide beside, a phone may have it out of
        // sight.
        let what = if c.phone.get() {
            c.ready_name()
        } else {
            let part = c.part().filter(|(_, of)| *of > 1);
            part.map(|(at, of)| format!("{at} z {of}"))
        };
        let what = what.map(|what| format!(" {what}")).unwrap_or_default();
        format!("Zobraziť{what}")
    });
    // A phone's key has room for the longest name of a book in smaller letters.
    let length = move || match label.with(|label| label.chars().count()) {
        ..=24 => None,
        25..=40 => Some("long"),
        _ => Some("longest"),
    };

    view! {
        {move || {
            let error = c.show_error.get();
            error.map(|text| {
                view! {
                    <p class="verse-error" data-role="console-show-error" role="alert">{text}</p>
                }
            })
        }}
        <div class="verse-keys" data-role="console-bar">
            {step_key(c, Step::Prev)}
            <button
                type="button"
                class="verse-show"
                data-role="console-show"
                node_ref=show_button
                disabled=move || c.target_key.with(Option::is_none)
                aria-disabled=move || {
                    let retry = failed.get() && !c.showing.get();
                    bool_attr(!(c.can_show.get() || retry))
                }
                on:pointerdown=|ev: web_sys::PointerEvent| ev.prevent_default()
                on:mousedown=|ev: web_sys::MouseEvent| ev.prevent_default()
                on:keydown=|ev: web_sys::KeyboardEvent| {
                    if ev.repeat() && matches!(ev.key().as_str(), "Enter" | " ") {
                        ev.prevent_default();
                    }
                }
                on:click=move |ev| show(c, ctx, &ev)
            >
                <span data-length=length>{label}</span>
            </button>
            {step_key(c, Step::Next)}
        </div>
    }
}

/// ‹ or ›; its hint says where it goes.
fn step_key(c: Console, step: Step) -> impl IntoView {
    let (role, label, picture) = match step {
        Step::Prev => ("console-prev", "Predošlý verš", BACK),
        Step::Next => ("console-next", "Ďalší verš", FORWARD),
    };
    let to = Memo::new(move |_| neighbour(c, step));
    let hint = move || {
        let to = match to.get()? {
            Move::Slide(index) => format!("{} z {}", index + 1, c.part()?.1),
            Move::Target(target) => short_label(&target),
        };
        Some(format!("{label}: {to}"))
    };
    view! {
        <button
            type="button"
            data-role=role
            aria-disabled=move || bool_attr(c.showing.get())
            aria-label=label
            title=hint
            disabled=move || to.with(Option::is_none)
            on:pointerdown=|ev: web_sys::PointerEvent| ev.prevent_default()
            on:mousedown=|ev: web_sys::MouseEvent| ev.prevent_default()
            on:click=move |_| apply_move(c, step)
        >
            {icon(picture)}
        </button>
    }
}

impl Console {
    /// Which slide of the ready ones is next to be shown, and of how many.
    pub(in crate::pages) fn part(self) -> Option<(usize, usize)> {
        self.preview.with(|p| match p {
            Preview::Ready { slides, index, .. } => Some((index + 1, slides.len())),
            _ => None,
        })
    }

    /// What the next show puts on the wall, by its name.
    fn ready_name(self) -> Option<String> {
        // The preacher's own text and an empty slide have no verses to name.
        let name = |slide: &BibleSlide| match slide_verse_label(slide) {
            verses if verses.is_empty() => slide_name(slide),
            verses => verses,
        };
        let ready = self.preview.with(|p| p.slide().map(name));
        if ready.is_some() || self.prepared.with(Option::is_some) {
            return ready;
        }
        self.target
            .with(|target| Some(target.as_ref()?.label.clone()))
    }
}
